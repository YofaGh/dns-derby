//! Need the internet. Run with `cargo test -p dns-derby-core -- --ignored`.

use std::time::{Duration, Instant};

use dns_derby_core::rank::{NoVerdict, Verdict};
use dns_derby_core::run::{Event, Report, run_test};
use dns_derby_core::servers::{DnsServer, builtin};
use dns_derby_core::target::parse_target;
use tokio::sync::mpsc::unbounded_channel;

async fn run(address: &str, servers: Vec<DnsServer>) -> (Report, Duration) {
    let start = Instant::now();
    let (tx, mut rx) = unbounded_channel();
    tokio::spawn(run_test(parse_target(address).unwrap(), servers, None, tx));
    while let Some(event) = rx.recv().await {
        if let Event::Finished(report) = event {
            return (report, start.elapsed());
        }
    }
    panic!("ended without a report");
}

#[tokio::test]
#[ignore = "needs the internet"]
async fn finishes_with_a_verdict() {
    let (report, took) = run("example.com", builtin()).await;
    assert!(took < Duration::from_secs(30), "{took:?}");
    let decided = !matches!(report.ranking.verdict, Verdict::None(_));
    assert!(decided || report.interception.is_some(), "{report:#?}");
}

#[tokio::test]
#[ignore = "needs the internet"]
async fn an_unreachable_server_ends_quickly() {
    let dead = DnsServer {
        name: "Dead".into(),
        v4: vec![[192, 0, 2, 1].into()],
        v6: vec![],
        builtin: false,
        enabled: true,
    };
    let (report, took) = run("example.com", vec![dead]).await;
    assert!(took < Duration::from_secs(15), "{took:?}");
    assert_eq!(report.rows[0].name, "Dead");
}

#[tokio::test]
#[ignore = "needs the internet"]
async fn an_ip_needs_no_dns() {
    let (report, _) = run("1.1.1.1", builtin()).await;
    assert_eq!(report.ranking.verdict, Verdict::None(NoVerdict::IpAddress));
    assert!(report.ip_link.is_some());
    let (with_dns, _) = run("example.com", builtin()).await;
    assert_eq!(report.interception, with_dns.interception);
}
