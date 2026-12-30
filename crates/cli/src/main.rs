//! Command-line program. Results go to stdout, everything else to stderr.

mod output;

use std::error::Error;
use std::io::{self, IsTerminal};
use std::net::IpAddr;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use dns_derby_core::addresses::{AddressBook, Addresses};
use dns_derby_core::model::{Model, Network};
use dns_derby_core::rank::Verdict;
use dns_derby_core::run::{Event, Report, run_test};
use dns_derby_core::servers::{DnsServer, ServerStore, StoreError};
use dns_derby_core::target::Target;
use dns_derby_core::verdict::verdict_text;
use dns_derby_platform::{self as platform, Adapter, Change, ChangeError};
use tokio::sync::mpsc::unbounded_channel;

use output::{exit_code, table};

/// Finds the best DNS server for one address.
///
/// Exit codes: 0 success, 1 error, 2 wrong usage, 3 no verdict possible, 4 admin prompt declined.
#[derive(Parser)]
#[command(name = "dns-derby", version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Test an address with every DNS that is switched on. In a terminal it then offers to set the best one
    Test {
        /// A website, web link, game server or IP, or the name of a saved address or game such as "Fortnite EU"
        address: String,
        /// Print every measurement as JSON
        #[arg(long)]
        json: bool,
    },
    /// Show the DNS list
    List,
    /// Add your own DNS
    Add {
        name: String,
        /// One or two IPv4 addresses, and up to two IPv6 addresses
        #[arg(required = true)]
        ips: Vec<IpAddr>,
    },
    /// Change one of your own DNS entries
    Edit {
        name: String,
        /// New name
        #[arg(long = "name", value_name = "NEW NAME")]
        new_name: Option<String>,
        /// The new addresses, replacing all old ones
        #[arg(required = true)]
        ips: Vec<IpAddr>,
    },
    /// Remove one of your own DNS entries
    Remove { name: String },
    /// Include a DNS in tests
    Enable { name: String },
    /// Skip a DNS in tests
    Disable { name: String },
    /// Show the DNS in use
    Status,
    /// Use a DNS from the list. Asks for admin rights
    Set {
        name: String,
        /// Change this network adapter instead of the connected one
        #[arg(long)]
        adapter: Option<String>,
    },
    /// Go back to the DNS from before DNS Derby changed it. Asks for admin rights
    Restore {
        /// Change this network adapter instead of the connected one
        #[arg(long)]
        adapter: Option<String>,
    },
    /// Use the router's DNS. Asks for admin rights
    Auto {
        /// Change this network adapter instead of the connected one
        #[arg(long)]
        adapter: Option<String>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = platform::run_elevated_if_requested(&args) {
        std::process::exit(code);
    }
    match run(Args::parse().command).await {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{e}");
            let declined = matches!(e.downcast_ref(), Some(ChangeError::Declined));
            ExitCode::from(if declined { 4 } else { 1 })
        }
    }
}

async fn run(command: Command) -> Result<u8, Box<dyn Error>> {
    let store = ServerStore::open_default()?;
    match command {
        Command::Test { address, json } => {
            let book = AddressBook::open_default()?;
            // A damaged file must not stop a test.
            let addresses = book.all().unwrap_or_else(|e| {
                eprintln!("{e}");
                Addresses::default()
            });
            let target = addresses.target(&address)?;
            let servers = store.all()?;
            if !servers.iter().any(|s| s.enabled) {
                return Err("Turn on at least one DNS first, with: dns-derby enable <name>".into());
            }
            if !json {
                // If it can't be saved, only the shortcut in the other two programs is lost.
                let _ = book.set_last(&target);
            }
            let report = test(target, servers.clone()).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print_report(&report);
                let asks = io::stdin().is_terminal() && io::stdout().is_terminal();
                if let Some(best) = offer(&report).filter(|_| asks) {
                    eprint!("\nSet {best} now? Windows asks for admin rights. [y/N] ");
                    let mut answer = String::new();
                    io::stdin().read_line(&mut answer)?;
                    if is_yes(&answer) {
                        set(&servers, best, None)?;
                    }
                }
            }
            return Ok(exit_code(&report));
        }
        Command::List => {
            for s in store.all()? {
                println!("{:<4}{:<16}{}", if s.enabled { "on" } else { "off" }, s.name, s.ips().join(", "));
            }
        }
        Command::Add { name, ips } => store.add(DnsServer::own(name, ips))?,
        Command::Edit { name, new_name, ips } => {
            store.update(&name, DnsServer::own(new_name.unwrap_or_else(|| name.clone()), ips))?;
        }
        Command::Remove { name } => store.remove(&name)?,
        Command::Enable { name } => store.set_enabled(&name, true)?,
        Command::Disable { name } => store.set_enabled(&name, false)?,
        Command::Status => status(store.all()?)?,
        Command::Set { name, adapter } => {
            set(&store.all()?, &name, adapter)?;
        }
        Command::Restore { adapter } => {
            let adapter = find_adapter(adapter)?;
            platform::apply(&Change::Restore { adapter: adapter.id })?;
            println!("{} is back to its previous DNS.", adapter.name);
        }
        Command::Auto { adapter } => {
            let adapter = find_adapter(adapter)?;
            platform::apply(&Change::Automatic { adapter: adapter.id })?;
            println!("{} now uses the router's DNS.", adapter.name);
        }
    }
    Ok(0)
}

fn set(all: &[DnsServer], name: &str, adapter: Option<String>) -> Result<(), Box<dyn Error>> {
    let server = all.iter().find(|s| s.name.to_lowercase() == name.to_lowercase());
    let server = server.ok_or(StoreError::NotFound)?.clone();
    let adapter = find_adapter(adapter)?;
    if server.v6.is_empty() {
        eprintln!("{} has no IPv6 address, so Windows may still use the router's IPv6 DNS.", server.name);
    }
    platform::apply(&Change::Set { adapter: adapter.id, v4: server.v4, v6: server.v6 })?;
    println!("{} now uses {}.", adapter.name, server.name);
    warn_about_vpn(adapter.is_tunnel);
    Ok(())
}

/// The DNS worth setting: only a clear winner, and not while a VPN would ignore it.
fn offer(report: &Report) -> Option<&str> {
    match report.ranking.verdict {
        Verdict::Best(i) if !report.through_tunnel => Some(&report.rows[i].name),
        _ => None,
    }
}

fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

async fn test(target: Target, servers: Vec<DnsServer>) -> Result<Report, Box<dyn Error>> {
    let (tx, mut events) = unbounded_channel();
    tokio::spawn(run_test(target, servers, None, tx));
    while let Some(event) = events.recv().await {
        match event {
            Event::Started(names) if names.is_empty() => eprintln!("Pinging..."),
            Event::Started(names) => {
                eprintln!("Testing {} DNS servers. This takes about 10 seconds...", names.len());
            }
            Event::Finished(report) => return Ok(report),
            Event::LookedUp { .. } | Event::Pinging(_) | Event::Pinged { .. } => {}
        }
    }
    Err("The test stopped unexpectedly".into())
}

fn print_report(report: &Report) {
    if !report.rows.is_empty() {
        println!("{}\n", table(report));
    }
    println!("{}", verdict_text(report));
}

fn find_adapter(name: Option<String>) -> Result<Adapter, Box<dyn Error>> {
    let Some(name) = name else { return Ok(platform::active_adapter()?) };
    let all = platform::adapters()?;
    let names: Vec<String> = all.iter().map(|a| a.name.clone()).collect();
    all.into_iter().find(|a| a.name.to_lowercase() == name.to_lowercase()).ok_or_else(|| {
        format!("No network adapter is called \"{name}\". There are: {}", names.join(", ")).into()
    })
}

fn warn_about_vpn(changed_the_vpn: bool) {
    if !changed_the_vpn && platform::route_uses_tunnel().unwrap_or(false) {
        eprintln!("A VPN is on and may use its own DNS, so this may do nothing until it is off.");
    }
}

fn status(all: Vec<DnsServer>) -> Result<(), Box<dyn Error>> {
    let network = Network::read(None)?;
    let model = Model::new(all, Some(network.clone()));
    println!("Adapter  {}", network.adapter.name);
    println!("DNS      {}", model.in_use_text());
    let backups = platform::backups()?;
    let restorable: Vec<String> = platform::adapters()?
        .into_iter()
        .filter(|a| backups.contains(&a.id.to_uppercase()))
        .map(|a| a.name)
        .collect();
    if !restorable.is_empty() {
        println!("Restore  possible for {}", restorable.join(", "));
    }
    if network.tunnel {
        println!("VPN      on. It may use its own DNS instead");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use dns_derby_core::rank::{Answer, Link, Row, rank};

    use super::*;

    #[test]
    fn arguments_are_consistent() {
        Args::command().debug_assert();
    }

    #[test]
    fn offers_only_a_clear_winner_that_would_work() {
        let row = |name: &str, ping: f64, is_current| Row {
            name: name.into(),
            is_current,
            answer: Answer::Ok,
            ips: vec![],
            reply_ms: Some(10.0),
            lookup_fail_pct: 0.0,
            ping: Some(Link { loss_pct: 0.0, latency_ms: ping }),
            tcp: None,
            different_servers: false,
            samples: vec![],
        };
        let report = |google: f64, through_tunnel| {
            let rows = vec![row("Google", google, false), row("Quad9", 80.0, true)];
            let ranking = rank(&rows, false);
            Report { target: "x".into(), rows, ranking, interception: None, through_tunnel, ip_link: None }
        };
        assert_eq!(offer(&report(20.0, false)), Some("Google"));
        assert_eq!(offer(&report(20.0, true)), None, "the VPN has its own DNS");
        assert_eq!(offer(&report(200.0, false)), None, "the current one is best");
        assert_eq!(offer(&report(80.0, false)), None, "no real difference");
    }

    #[test]
    fn only_yes_is_yes() {
        assert!(["y", "Y\r\n", " yes "].iter().all(|a| is_yes(a)));
        assert!(["", "\n", "n", "yep", "no"].iter().all(|a| !is_yes(a)));
    }

    #[test]
    fn sorts_addresses_by_family() {
        let args = Args::try_parse_from(["dns-derby", "add", "Mine", "1.2.3.4", "::1", "5.6.7.8"]).unwrap();
        let Command::Add { name, ips } = args.command else { panic!() };
        let server = DnsServer::own(name, ips);
        assert_eq!((server.v4.len(), server.v6.len(), server.enabled), (2, 1, true));
    }

    #[test]
    fn bad_usage_is_exit_code_2() {
        for bad in [&["dns-derby"][..], &["dns-derby", "nope"], &["dns-derby", "add", "Mine", "not-an-ip"]] {
            assert_eq!(Args::try_parse_from(bad).err().map(|e| e.exit_code()), Some(2), "{bad:?}");
        }
    }
}
