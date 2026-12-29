//! Runs a whole test of one address and reports progress.

use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use dnspick_platform as platform;
use hickory_proto::rr::RecordType;
use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{MissedTickBehavior, interval};

use crate::lookup::{Lookup, Reply, lookup, query};
use crate::rank::{
    Answer, Link, NoVerdict, Ranking, Row, Verdict, combine_ips, mark_overlap, median, needs_confirming, rank,
};
use crate::servers::{CURRENT, DnsServer};
use crate::target::{Host, Scheme, Target};
use crate::verify::{is_public, tcp_link, tls_valid};

/// Reserved for documentation, so nothing may answer here. If something does, results are faked.
const NOBODY: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const PINGS: usize = 20;
const PING_INTERVAL: Duration = Duration::from_millis(200);
const PING_TIMEOUT: Duration = Duration::from_secs(1);
const IPS_AT_ONCE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Interception {
    Vpn,
    Network,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub target: String,
    pub rows: Vec<Row>,
    pub ranking: Ranking,
    pub interception: Option<Interception>,
    pub through_tunnel: bool,
    /// Set only when the target is an IP.
    pub ip_link: Option<Link>,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// Names of the DNS servers under test. Row numbers in later events point into this list.
    Started(Vec<String>),
    LookedUp {
        row: usize,
        reply_ms: Option<f64>,
    },
    Pinged {
        row: usize,
        ms: Option<f64>,
    },
    Finished(Report),
}

/// Tests `target` against the switched-on servers and the DNS in use. Abort the task to cancel.
pub async fn run_test(target: Target, servers: Vec<DnsServer>, tx: UnboundedSender<Event>) {
    // A send fails only when nobody listens any more, and then there is nobody to tell.
    let send = |event| drop(tx.send(event));
    let host = match &target.host {
        Host::Ip(ip) => {
            send(Event::Started(Vec::new()));
            send(Event::Finished(test_ip(*ip, &target).await));
            return;
        }
        Host::Name(name) => name.clone(),
    };

    let (effective, through_tunnel) = spawn_blocking(|| {
        let dns = platform::active_adapter().and_then(|a| platform::effective_dns(&a.id));
        (dns.unwrap_or_default(), platform::route_uses_tunnel().unwrap_or(false))
    })
    .await
    .unwrap_or_default();
    let servers = to_test(servers, &effective);
    send(Event::Started(servers.iter().map(|(s, _)| s.name.clone()).collect()));

    let (dns_answered, pinged) = tokio::join!(
        query((NOBODY, 53).into(), "example.com", RecordType::A, PROBE_TIMEOUT),
        ping_once(NOBODY)
    );
    let interception = interception(dns_answered != Reply::Failed, pinged.is_some(), through_tunnel);

    let mut lookups = JoinSet::new();
    for (row, (server, _)) in servers.iter().enumerate() {
        let (address, host) = ((address(server), 53).into(), host.clone());
        lookups.spawn(async move { (row, lookup(address, &host).await) });
    }
    let mut found: Vec<Option<Lookup>> = vec![None; servers.len()];
    while let Some(done) = lookups.join_next().await {
        if let Ok((row, result)) = done {
            send(Event::LookedUp { row, reply_ms: result.median_ms });
            found[row] = Some(result);
        }
    }
    let mut rows: Vec<Row> =
        servers.into_iter().zip(found).map(|((s, current), l)| new_row(s, current, l)).collect();

    check_answers(&mut rows, &target, &host).await;

    let ips = usable_ips(&rows);
    let owners: Arc<HashMap<IpAddr, Vec<usize>>> = Arc::new(
        ips.iter().map(|ip| (*ip, (0..rows.len()).filter(|&r| rows[r].ips.contains(ip)).collect())).collect(),
    );
    let pings = for_each_ip(ips.clone(), |ip| {
        let (tx, owners) = (tx.clone(), owners.clone());
        ping_many(ip, move |ms| {
            for &row in &owners[&ip] {
                let _ = tx.send(Event::Pinged { row, ms });
            }
        })
    })
    .await;
    for row in rows.iter_mut().filter(|r| r.answer == Answer::Ok) {
        let answering =
            || row.ips.iter().filter_map(|ip| pings.get(ip)).filter(|s| s.iter().any(Option::is_some));
        let samples = answering().next().cloned().unwrap_or_default();
        row.ping = combine_ips(&answering().filter_map(|s| summarize(s)).collect::<Vec<_>>());
        row.samples = samples;
    }

    if rows.iter().any(|r| r.answer == Answer::Ok && r.ping.is_none()) {
        let port = connect_port(&target);
        let links = for_each_ip(ips, |ip| tcp_link(ip, port)).await;
        for row in rows.iter_mut().filter(|r| r.answer == Answer::Ok) {
            let links: Vec<Link> = row.ips.iter().filter_map(|ip| *links.get(ip)?).collect();
            row.tcp = combine_ips(&links);
            if row.ping.is_none() && row.tcp.is_none() {
                row.answer = Answer::Unreachable;
            }
        }
    }

    let ranking = rank(&rows, interception.is_some());
    send(Event::Finished(Report {
        target: host,
        rows,
        ranking,
        interception,
        through_tunnel,
        ip_link: None,
    }));
}

/// The verdict for only the rows named in `active`, without testing again.
pub fn rerank(report: &Report, active: &[String]) -> Ranking {
    if report.ip_link.is_some() || report.rows.is_empty() {
        return report.ranking.clone();
    }
    let (kept, mut left_out): (Vec<usize>, Vec<usize>) =
        (0..report.rows.len()).partition(|&i| active.contains(&report.rows[i].name));
    let rows: Vec<Row> = kept.iter().map(|&i| report.rows[i].clone()).collect();
    let mut ranking = rank(&rows, report.interception.is_some());
    ranking.order = ranking.order.iter().map(|&i| kept[i]).collect();
    ranking.order.append(&mut left_out);
    ranking.verdict = match ranking.verdict {
        Verdict::Best(i) => Verdict::Best(kept[i]),
        Verdict::ReplyOnly { quickest } => Verdict::ReplyOnly { quickest: kept[quickest] },
        Verdict::NoRealDifference { quickest } => Verdict::NoRealDifference { quickest: kept[quickest] },
        same @ (Verdict::None(_) | Verdict::KeepCurrent) => same,
    };
    ranking
}

async fn test_ip(ip: IpAddr, target: &Target) -> Report {
    let through_tunnel =
        spawn_blocking(|| platform::route_uses_tunnel().unwrap_or(false)).await.unwrap_or(false);
    let ip_link = match summarize(&ping_many(ip, |_| {}).await) {
        Some(link) => Some(link),
        None => tcp_link(ip, connect_port(target)).await,
    };
    Report {
        target: ip.to_string(),
        rows: Vec::new(),
        ranking: Ranking::none(0, NoVerdict::IpAddress),
        interception: None,
        through_tunnel,
        ip_link,
    }
}

fn connect_port(target: &Target) -> u16 {
    target.port.unwrap_or(if target.scheme == Scheme::Http { 80 } else { 443 })
}

/// The servers to test and whether each is the one in use, which is always included.
fn to_test(all: Vec<DnsServer>, effective: &[IpAddr]) -> Vec<(DnsServer, bool)> {
    let real = |ip: &&IpAddr| match ip {
        IpAddr::V4(_) => true,
        // Windows lists placeholder fec0:: servers when it has no IPv6 DNS.
        IpAddr::V6(v6) => !matches!(v6.segments()[0] & 0xffc0, 0xfe80 | 0xfec0),
    };
    let current = effective.iter().find(|ip| ip.is_ipv4()).or_else(|| effective.iter().find(real)).copied();
    let lists = |s: &DnsServer, ip| match ip {
        IpAddr::V4(ip) => s.v4.contains(&ip),
        IpAddr::V6(ip) => s.v6.contains(&ip),
    };
    let in_use = current.and_then(|ip| all.iter().position(|s| lists(s, ip)));
    let mut rows: Vec<_> = all
        .into_iter()
        .enumerate()
        .map(|(i, s)| (s, in_use == Some(i)))
        .filter(|(s, current)| s.enabled || *current)
        .collect();
    if let (Some(ip), None) = (current, in_use) {
        let (v4, v6) = match ip {
            IpAddr::V4(ip) => (vec![ip], vec![]),
            IpAddr::V6(ip) => (vec![], vec![ip]),
        };
        rows.push((DnsServer { name: CURRENT.into(), v4, v6, builtin: false, enabled: true }, true));
    }
    rows
}

/// Where to send test queries. Every entry has at least one address.
fn address(server: &DnsServer) -> IpAddr {
    server.v4.first().map_or_else(|| server.v6[0].into(), |ip| (*ip).into())
}

fn interception(dns_answered: bool, ping_answered: bool, tunnel: bool) -> Option<Interception> {
    (dns_answered || ping_answered).then_some(if tunnel { Interception::Vpn } else { Interception::Network })
}

fn row_status(reply: Reply) -> (Answer, Vec<IpAddr>) {
    match reply {
        Reply::Ips(ips) => {
            let public: Vec<_> = ips.into_iter().filter(|ip| is_public(*ip)).collect();
            (if public.is_empty() { Answer::Blocked } else { Answer::Ok }, public)
        }
        Reply::NotFound => (Answer::NotFound, Vec::new()),
        Reply::Failed => (Answer::NoReply, Vec::new()),
    }
}

fn new_row(server: DnsServer, is_current: bool, found: Option<Lookup>) -> Row {
    let found = found.unwrap_or(Lookup { reply: Reply::Failed, median_ms: None, fail_pct: 100.0 });
    let (answer, ips) = row_status(found.reply);
    Row {
        name: server.name,
        is_current,
        answer,
        ips,
        reply_ms: found.median_ms,
        lookup_fail_pct: found.fail_pct,
        ping: None,
        tcp: None,
        different_servers: false,
        samples: Vec::new(),
    }
}

/// Drops addresses that can't prove they belong to the host.
async fn check_answers(rows: &mut [Row], target: &Target, host: &str) {
    let valid = async |ips, port| {
        for_each_ip(ips, |ip| {
            let host = host.to_owned();
            async move { tls_valid(ip, port, &host).await }
        })
        .await
    };

    if target.scheme == Scheme::Https {
        let valid = valid(usable_ips(rows), target.port.unwrap_or(443)).await;
        for row in rows.iter_mut().filter(|r| r.answer == Answer::Ok) {
            row.ips.retain(|ip| valid.get(ip) == Some(&true));
            if row.ips.is_empty() {
                row.answer = Answer::Blocked;
            }
        }
        mark_overlap(rows);
        return;
    }
    mark_overlap(rows);
    let odd = needs_confirming(rows);
    let valid = valid(odd.iter().flat_map(|&i| rows[i].ips.clone()).collect(), 443).await;
    for i in odd {
        if !rows[i].ips.iter().any(|ip| valid.get(ip) == Some(&true)) {
            rows[i].answer = Answer::Unconfirmed;
        }
    }
}

fn usable_ips(rows: &[Row]) -> BTreeSet<IpAddr> {
    rows.iter().filter(|r| r.answer == Answer::Ok).flat_map(|r| r.ips.iter().copied()).collect()
}

/// Runs `work` once per IP, a limited number at a time. Dropping the future cancels all of it.
async fn for_each_ip<T, F>(ips: BTreeSet<IpAddr>, work: impl Fn(IpAddr) -> F) -> HashMap<IpAddr, T>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let slots = Arc::new(Semaphore::new(IPS_AT_ONCE));
    let mut tasks = JoinSet::new();
    for ip in ips {
        let (slots, work) = (slots.clone(), work(ip));
        tasks.spawn(async move {
            let _slot = slots.acquire_owned().await;
            (ip, work.await)
        });
    }
    let mut results = HashMap::new();
    while let Some(done) = tasks.join_next().await {
        results.extend(done);
    }
    results
}

async fn ping_once(ip: IpAddr) -> Option<f64> {
    // An error means the ping couldn't be sent, which for the user is the same as no reply.
    let reply = spawn_blocking(move || platform::ping(ip, PING_TIMEOUT)).await.ok()?.ok()??;
    Some(reply.as_secs_f64() * 1000.0)
}

async fn ping_many(ip: IpAddr, on_ping: impl Fn(Option<f64>)) -> Vec<Option<f64>> {
    let mut pace = interval(PING_INTERVAL);
    pace.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut samples = Vec::with_capacity(PINGS);
    for _ in 0..PINGS {
        pace.tick().await;
        let ms = ping_once(ip).await;
        on_ping(ms);
        samples.push(ms);
    }
    samples
}

/// `None` if there was no reply at all: that says "doesn't answer ping", not "100% loss".
fn summarize(samples: &[Option<f64>]) -> Option<Link> {
    let replies: Vec<f64> = samples.iter().copied().flatten().collect();
    let loss_pct = (samples.len() - replies.len()) as f64 / samples.len() as f64 * 100.0;
    median(replies).map(|latency_ms| Link { loss_pct, latency_ms })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::builtin;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }
    fn currents(rows: &[(DnsServer, bool)]) -> Vec<&str> {
        rows.iter().filter(|(_, current)| *current).map(|(s, _)| s.name.as_str()).collect()
    }

    #[test]
    fn adds_the_current_dns() {
        let rows = to_test(builtin(), &[ip("fec0::1"), ip("fe80::1"), ip("192.168.1.1")]);
        assert_eq!(rows.len(), 6);
        assert_eq!(currents(&rows), ["Current"]);
        assert_eq!(address(&rows[5].0), ip("192.168.1.1"));

        let rows = to_test(builtin(), &[ip("2a02::1")]);
        assert_eq!(address(&rows[5].0), ip("2a02::1"));
        assert_eq!(to_test(builtin(), &[]).len(), 5);
    }

    #[test]
    fn a_listed_current_dns_keeps_its_name() {
        let rows = to_test(builtin(), &[ip("8.8.4.4"), ip("8.8.8.8")]);
        assert_eq!((rows.len(), currents(&rows)), (5, vec!["Google"]));
    }

    #[test]
    fn skips_switched_off_servers_but_not_the_current_one() {
        let mut all = builtin();
        all.iter_mut().for_each(|s| s.enabled = false);
        all[2].enabled = true;
        let rows = to_test(all, &[ip("1.1.1.1")]);
        assert_eq!(rows.iter().map(|(s, _)| s.name.as_str()).collect::<Vec<_>>(), ["Cloudflare", "Quad9"]);
        assert_eq!(currents(&rows), ["Cloudflare"]);
    }

    #[test]
    fn rejects_answers_without_a_public_ip() {
        let status = |ips: &[&str]| row_status(Reply::Ips(ips.iter().map(|i| ip(i)).collect()));
        assert_eq!(status(&["0.0.0.0", "10.0.0.1"]), (Answer::Blocked, vec![]));
        assert_eq!(status(&["10.0.0.1", "1.1.1.1"]), (Answer::Ok, vec![ip("1.1.1.1")]));
        assert_eq!(row_status(Reply::NotFound), (Answer::NotFound, vec![]));
        assert_eq!(row_status(Reply::Failed), (Answer::NoReply, vec![]));
    }

    #[test]
    fn names_the_interception() {
        for tunnel in [false, true] {
            assert_eq!(interception(false, false, tunnel), None);
        }
        assert_eq!(interception(true, false, true), Some(Interception::Vpn));
        assert_eq!(interception(false, true, false), Some(Interception::Network));
    }

    fn report(rows: &[(&str, f64)]) -> Report {
        let rows: Vec<Row> = rows
            .iter()
            .map(|(name, ping)| Row {
                name: (*name).into(),
                is_current: false,
                answer: Answer::Ok,
                ips: vec![],
                reply_ms: Some(10.0),
                lookup_fail_pct: 0.0,
                ping: Some(Link { loss_pct: 0.0, latency_ms: *ping }),
                tcp: None,
                different_servers: false,
                samples: vec![],
            })
            .collect();
        let ranking = rank(&rows, false);
        Report { target: "x".into(), rows, ranking, interception: None, through_tunnel: false, ip_link: None }
    }

    #[test]
    fn reranks_without_switched_off_rows() {
        let report = report(&[("A", 20.0), ("B", 90.0), ("C", 50.0)]);
        let ranking = rerank(&report, &["B".into(), "C".into()]);
        assert_eq!((ranking.verdict, ranking.order, ranking.top), (Verdict::Best(2), vec![2, 1, 0], 1));
        let all = rerank(&report, &["A".into(), "B".into(), "C".into()]);
        assert_eq!(all, report.ranking);
    }
}
