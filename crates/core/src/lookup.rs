//! Asks one DNS server directly, past the system's cache and hosts file.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use hickory_proto::op::{Message, MessageType, Query, ResponseCode};
use hickory_proto::rr::rdata::{A, AAAA};
use hickory_proto::rr::{Name, RData, Record, RecordType};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::{Instant, timeout};

use crate::rank::median;

const TIMEOUT: Duration = Duration::from_secs(2);
const TIMED_QUERIES: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Empty when the name exists but has no address of the requested type.
    Ips(Vec<IpAddr>),
    NotFound,
    /// The server answered, but with an error.
    Refused,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lookup {
    pub reply: Reply,
    pub median_ms: Option<f64>,
    pub fail_pct: f64,
}

/// One query, over UDP and then TCP if the reply was cut short.
pub async fn query(server: SocketAddr, host: &str, rtype: RecordType, limit: Duration) -> Reply {
    match timeout(limit, exchange(server, host, rtype)).await {
        Ok(Ok(message)) => read_reply(&message),
        _ => Reply::Failed,
    }
}

/// Whether anything at all comes back from `server`, given as long as a real lookup gets.
pub async fn answered(server: SocketAddr) -> bool {
    query(server, "example.com", RecordType::A, TIMEOUT).await != Reply::Failed
}

/// A discarded warm-up query, then five timed ones. IPv6 addresses are used only if there are no IPv4 ones.
pub async fn lookup(server: SocketAddr, host: &str) -> Lookup {
    lookup_within(server, host, TIMEOUT).await
}

async fn lookup_within(server: SocketAddr, host: &str, limit: Duration) -> Lookup {
    let mut rtype = RecordType::A;
    let mut warm_up = query(server, host, rtype, limit).await;
    if warm_up == Reply::Ips(Vec::new()) {
        rtype = RecordType::AAAA;
        warm_up = query(server, host, rtype, limit).await;
    }

    let mut ips = Vec::new();
    let mut times = Vec::new();
    let is_failure = |reply: &Reply| matches!(reply, Reply::Refused | Reply::Failed);
    let mut refused = warm_up == Reply::Refused;
    for sent in 0..TIMED_QUERIES {
        if sent == 2 && times.is_empty() && is_failure(&warm_up) {
            break; // three failures in a row: this server isn't answering
        }
        let start = Instant::now();
        let reply = query(server, host, rtype, limit).await;
        if is_failure(&reply) {
            refused |= reply == Reply::Refused;
            continue;
        }
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        match reply {
            // The warm-up got lost, so this is the first sign that there is no IPv4 address.
            Reply::Ips(found) if found.is_empty() => rtype = RecordType::AAAA,
            Reply::Ips(found) => ips.extend(found),
            _ => {}
        }
    }
    ips.sort();
    ips.dedup();

    let fail_pct = (TIMED_QUERIES - times.len()) as f64 / TIMED_QUERIES as f64 * 100.0;
    let reply = match (ips.is_empty(), times.is_empty()) {
        (false, _) => Reply::Ips(ips),
        (true, false) => Reply::NotFound,
        (true, true) if refused => Reply::Refused,
        (true, true) => Reply::Failed,
    };
    Lookup { reply, median_ms: median(times), fail_pct }
}

async fn exchange(server: SocketAddr, host: &str, rtype: RecordType) -> io::Result<Message> {
    let mut name = Name::from_ascii(host).map_err(io::Error::other)?;
    name.set_fqdn(true);
    let mut request = Message::query();
    request.metadata.recursion_desired = true;
    request.add_query(Query::query(name, rtype));
    let bytes = request.to_vec().map_err(io::Error::other)?;

    let local: IpAddr =
        if server.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((local, 0)).await?;
    socket.connect(server).await?;
    socket.send(&bytes).await?;
    let mut buffer = [0; 4096];
    let reply = loop {
        let size = socket.recv(&mut buffer).await?;
        // Anything that isn't the answer to our question may be forged. Keep waiting.
        if let Ok(reply) = Message::from_vec(&buffer[..size])
            && answers(&reply, &request)
        {
            break reply;
        }
    };
    if !reply.metadata.truncation {
        return Ok(reply);
    }

    let mut stream = TcpStream::connect(server).await?;
    stream.write_all(&[&(bytes.len() as u16).to_be_bytes()[..], &bytes].concat()).await?;
    let mut buffer = vec![0; stream.read_u16().await?.into()];
    stream.read_exact(&mut buffer).await?;
    let reply = Message::from_vec(&buffer).map_err(io::Error::other)?;
    if answers(&reply, &request) {
        Ok(reply)
    } else {
        Err(io::Error::other("not the answer to our question"))
    }
}

fn answers(reply: &Message, request: &Message) -> bool {
    reply.metadata.id == request.metadata.id
        && reply.metadata.message_type == MessageType::Response
        && reply.queries == request.queries
}

fn read_reply(message: &Message) -> Reply {
    match message.metadata.response_code {
        ResponseCode::NoError => Reply::Ips(message.answers.iter().filter_map(ip_of).collect()),
        ResponseCode::NXDomain => Reply::NotFound,
        _ => Reply::Refused,
    }
}

fn ip_of(record: &Record) -> Option<IpAddr> {
    match &record.data {
        RData::A(A(ip)) => Some((*ip).into()),
        RData::AAAA(AAAA(ip)) => Some((*ip).into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hickory_proto::op::OpCode;
    use hickory_proto::rr::rdata::CNAME;
    use tokio::net::TcpListener;

    use super::*;

    const HOST: &str = "game.example.com";
    const QUICK: Duration = Duration::from_millis(300);

    /// Answers each UDP query with the messages `respond` returns. Its first argument counts queries.
    async fn fake(respond: impl Fn(usize, &Message) -> Vec<Message> + Send + 'static) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buffer = [0; 1500];
            for n in 0..100 {
                let (size, from) = socket.recv_from(&mut buffer).await.unwrap();
                for reply in respond(n, &Message::from_vec(&buffer[..size]).unwrap()) {
                    socket.send_to(&reply.to_vec().unwrap(), from).await.unwrap();
                }
            }
        });
        address
    }
    fn answer(query: &Message, data: Vec<RData>) -> Message {
        let mut reply = Message::response(query.metadata.id, OpCode::Query);
        reply.add_queries(query.queries.clone());
        for data in data {
            reply.add_answer(Record::from_rdata(query.queries[0].name().clone(), 60, data));
        }
        reply
    }
    fn a(last: u8) -> RData {
        RData::A(A([1, 2, 3, last].into()))
    }
    fn ips(last: &[u8]) -> Reply {
        Reply::Ips(last.iter().map(|n| IpAddr::from([1, 2, 3, *n])).collect())
    }

    #[tokio::test]
    async fn a_slow_answer_still_counts_as_one() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server = socket.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buffer = [0; 1500];
            let (size, from) = socket.recv_from(&mut buffer).await.unwrap();
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let reply = answer(&Message::from_vec(&buffer[..size]).unwrap(), vec![a(4)]);
            socket.send_to(&reply.to_vec().unwrap(), from).await.unwrap();
        });
        assert!(answered(server).await);
    }

    #[tokio::test]
    async fn returns_a_records_through_cname() {
        let alias = RData::CNAME(CNAME(Name::from_ascii("real.example.com.").unwrap()));
        let server = fake(move |_, q| vec![answer(q, vec![alias.clone(), a(4), a(5)])]).await;
        assert_eq!(query(server, HOST, RecordType::A, QUICK).await, ips(&[4, 5]));
    }

    #[tokio::test]
    async fn falls_back_to_aaaa_when_no_a() {
        let v6: Ipv6Addr = "2606:4700::1".parse().unwrap();
        let server = fake(move |_, q| {
            let only_v6 = q.queries[0].query_type() == RecordType::AAAA;
            vec![answer(q, if only_v6 { vec![RData::AAAA(AAAA(v6))] } else { vec![] })]
        })
        .await;
        assert_eq!(lookup(server, HOST).await.reply, Reply::Ips(vec![v6.into()]));
    }

    #[tokio::test]
    async fn nxdomain_is_not_found() {
        let server = fake(|_, q| {
            let mut reply = answer(q, vec![]);
            reply.metadata.response_code = ResponseCode::NXDomain;
            vec![reply]
        })
        .await;
        assert_eq!(query(server, HOST, RecordType::A, QUICK).await, Reply::NotFound);
        assert_eq!(lookup(server, HOST).await.reply, Reply::NotFound);
    }

    #[tokio::test]
    async fn refusal_is_told_apart_from_silence() {
        let server = fake(|_, q| {
            let mut reply = answer(q, vec![]);
            reply.metadata.response_code = ResponseCode::Refused;
            vec![reply]
        })
        .await;
        assert_eq!(
            lookup(server, HOST).await,
            Lookup { reply: Reply::Refused, median_ms: None, fail_pct: 100.0 }
        );
    }

    #[tokio::test]
    async fn silent_server_fails_within_timeout() {
        let server = fake(|_, _| vec![]).await;
        let start = Instant::now();
        assert_eq!(query(server, HOST, RecordType::A, QUICK).await, Reply::Failed);
        assert_eq!(lookup_within(server, HOST, QUICK).await.fail_pct, 100.0);
        assert!(start.elapsed() < QUICK * 5, "gives up after three silent queries");
    }

    #[tokio::test]
    async fn ignores_reply_with_wrong_id_or_question() {
        let server = fake(|_, q| {
            let mut wrong_id = answer(q, vec![a(66)]);
            wrong_id.metadata.id ^= 1;
            let mut wrong_question = answer(q, vec![a(66)]);
            wrong_question.queries =
                vec![Query::query(Name::from_ascii("evil.com.").unwrap(), RecordType::A)];
            vec![wrong_id, wrong_question, answer(q, vec![a(4)])]
        })
        .await;
        assert_eq!(query(server, HOST, RecordType::A, QUICK).await, ips(&[4]));
    }

    #[tokio::test]
    async fn truncated_reply_retries_over_tcp() {
        let server = fake(|_, q| {
            let mut reply = answer(q, vec![]);
            reply.metadata.truncation = true;
            vec![reply]
        })
        .await;
        let tcp = TcpListener::bind(server).await.unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = tcp.accept().await.unwrap();
            let mut question = vec![0; stream.read_u16().await.unwrap().into()];
            stream.read_exact(&mut question).await.unwrap();
            let reply = answer(&Message::from_vec(&question).unwrap(), vec![a(7)]).to_vec().unwrap();
            stream.write_u16(reply.len() as u16).await.unwrap();
            stream.write_all(&reply).await.unwrap();
        });
        assert_eq!(query(server, HOST, RecordType::A, QUICK).await, ips(&[7]));
    }

    #[tokio::test]
    async fn counts_failures_and_merges_ips() {
        let server = fake(|n, q| if n == 3 { vec![] } else { vec![answer(q, vec![a(n as u8 % 2)])] }).await;
        let result = lookup_within(server, HOST, QUICK).await;
        assert_eq!(result.fail_pct, 20.0);
        assert_eq!(result.reply, ips(&[0, 1]));
    }

    #[tokio::test]
    async fn warm_up_not_counted() {
        let server = fake(|n, q| {
            if n == 0 {
                std::thread::sleep(Duration::from_millis(300));
            }
            vec![answer(q, vec![a(4)])]
        })
        .await;
        assert!(lookup(server, HOST).await.median_ms.unwrap() < 100.0);
    }
}
