//! Checks that an answer is a real, reachable address for the host.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring, pki_types::ServerName};

use crate::rank::{Link, median};

const TLS_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const CONNECTS: usize = 5;

/// False for private, reserved, test and multicast addresses, which no public host really has.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or_else(|| is_public_v6(ip), is_public_v4),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(matches!(a, 0 | 10 | 127 | 224..)
        || (a == 100 && (64..128).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 168)
        || (a == 198 && matches!(b, 18 | 19))
        || matches!((a, b, c), (192, 0, 0 | 2) | (198, 51, 100) | (203, 0, 113)))
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    // Only 2000::/3 is handed out for public use, and 2001:db8::/32 in it is for examples.
    let [a, b, ..] = ip.segments();
    a & 0xe000 == 0x2000 && (a, b) != (0x2001, 0xdb8)
}

// Deprecated only for lacking post-quantum key exchange. No secret is sent here, and the alternative needs a
// C toolchain to build.
#[expect(deprecated)]
static TLS: LazyLock<TlsConnector> = LazyLock::new(|| {
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
});

/// Whether this IP completes a TLS connection with a valid certificate for `host`.
pub async fn tls_valid(ip: IpAddr, port: u16, host: &str) -> bool {
    let Ok(name) = ServerName::try_from(host.to_owned()) else { return false };
    let connect = async { TLS.connect(name, TcpStream::connect((ip, port)).await?).await };
    matches!(timeout(TLS_TIMEOUT, connect).await, Ok(Ok(_)))
}

/// Connection time, for hosts that don't answer ping. `None` if it never connects.
pub async fn tcp_link(ip: IpAddr, port: u16) -> Option<Link> {
    let mut times = Vec::new();
    for tried in 0..CONNECTS {
        if tried == 2 && times.is_empty() {
            return None;
        }
        let start = Instant::now();
        if let Ok(Ok(_)) = timeout(CONNECT_TIMEOUT, TcpStream::connect((ip, port))).await {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let loss_pct = (CONNECTS - times.len()) as f64 / CONNECTS as f64 * 100.0;
    median(times).map(|latency_ms| Link { loss_pct, latency_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_public_addresses_from_others() {
        for ip in [
            "0.0.0.0",
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "224.0.0.1",
            "::",
            "::1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "3.66.90.156", "172.32.0.1", "2606:4700:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn measures_connecting() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let link = tcp_link([127, 0, 0, 1].into(), port).await.unwrap();
        assert_eq!(link.loss_pct, 0.0);
        drop(listener);
        assert_eq!(tcp_link([127, 0, 0, 1].into(), port).await, None);
    }
}
