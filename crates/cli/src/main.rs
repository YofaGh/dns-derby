//! Command-line program. Results go to stdout, everything else to stderr.

mod output;

use std::error::Error;
use std::net::IpAddr;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use dnspick_core::run::{Event, Report, run_test, verdict_text};
use dnspick_core::servers::{DnsServer, ServerStore};
use dnspick_core::target::{Target, parse_target};
use dnspick_platform as platform;
use tokio::sync::mpsc::unbounded_channel;

use output::{exit_code, millis, table};

/// Finds the best DNS server for one address.
///
/// Exit codes: 0 success, 1 error, 2 wrong usage, 3 no verdict possible.
#[derive(Parser)]
#[command(name = "dnspick", version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Test an address with every DNS that is switched on
    Test {
        /// A game server, website, web link or IP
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
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Args::parse().command).await {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

async fn run(command: Command) -> Result<u8, Box<dyn Error>> {
    let store = ServerStore::open_default()?;
    match command {
        Command::Test { address, json } => {
            let target = parse_target(&address)?;
            let servers = store.all()?;
            if !servers.iter().any(|s| s.enabled) {
                return Err("Turn on at least one DNS first, with: dnspick enable <name>".into());
            }
            let report = test(target, servers).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print_report(&report);
            }
            return Ok(exit_code(&report));
        }
        Command::List => {
            for s in store.all()? {
                let ips: Vec<String> =
                    s.v4.iter()
                        .map(ToString::to_string)
                        .chain(s.v6.iter().map(ToString::to_string))
                        .collect();
                println!("{:<4}{:<16}{}", if s.enabled { "on" } else { "off" }, s.name, ips.join(", "));
            }
        }
        Command::Add { name, ips } => store.add(entry(name, ips))?,
        Command::Edit { name, new_name, ips } => {
            store.update(&name, entry(new_name.unwrap_or_else(|| name.clone()), ips))?;
        }
        Command::Remove { name } => store.remove(&name)?,
        Command::Enable { name } => store.set_enabled(&name, true)?,
        Command::Disable { name } => store.set_enabled(&name, false)?,
        Command::Status => status()?,
    }
    Ok(0)
}

fn entry(name: String, ips: Vec<IpAddr>) -> DnsServer {
    let mut server = DnsServer { name, v4: Vec::new(), v6: Vec::new(), builtin: false, enabled: true };
    for ip in ips {
        match ip {
            IpAddr::V4(ip) => server.v4.push(ip),
            IpAddr::V6(ip) => server.v6.push(ip),
        }
    }
    server
}

async fn test(target: Target, servers: Vec<DnsServer>) -> Result<Report, Box<dyn Error>> {
    let (tx, mut events) = unbounded_channel();
    tokio::spawn(run_test(target, servers, tx));
    while let Some(event) = events.recv().await {
        match event {
            Event::Started(names) if names.is_empty() => eprintln!("Pinging..."),
            Event::Started(names) => {
                eprintln!("Testing {} DNS servers. This takes about 10 seconds...", names.len());
            }
            Event::Finished(report) => return Ok(report),
            Event::LookedUp { .. } | Event::Pinged { .. } => {}
        }
    }
    Err("The test stopped unexpectedly".into())
}

fn print_report(report: &Report) {
    if report.through_tunnel && report.interception.is_none() {
        eprintln!("A VPN is on, so these results are for the connection through it.");
    }
    if !report.rows.is_empty() {
        println!("{}\n", table(report));
    }
    println!("{}", verdict_text(report));
    if let Some(link) = report.ip_link {
        let faked = if report.interception.is_some() {
            " (not real: a VPN or your network is answering)"
        } else {
            ""
        };
        println!("Ping {}, loss {:.0}%{faked}", millis(Some(link.latency_ms)), link.loss_pct);
    }
}

fn status() -> Result<(), Box<dyn Error>> {
    let adapter = platform::active_adapter()?;
    let set = platform::configured_dns(&adapter.id)?;
    let by_hand = [&set.v4, &set.v6].iter().any(|f| !f.servers.is_empty() || !f.profile.is_empty());
    let in_use: Vec<String> = platform::effective_dns(&adapter.id)?.iter().map(ToString::to_string).collect();
    println!("Adapter  {}", adapter.name);
    println!("DNS      {} ({})", in_use.join(", "), if by_hand { "set by hand" } else { "automatic" });
    if platform::route_uses_tunnel().unwrap_or(false) {
        println!("VPN      on. It may use its own DNS instead");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn arguments_are_consistent() {
        Args::command().debug_assert();
    }

    #[test]
    fn sorts_addresses_by_family() {
        let args = Args::try_parse_from(["dnspick", "add", "Mine", "1.2.3.4", "::1", "5.6.7.8"]).unwrap();
        let Command::Add { name, ips } = args.command else { panic!() };
        let server = entry(name, ips);
        assert_eq!((server.v4.len(), server.v6.len(), server.enabled), (2, 1, true));
    }

    #[test]
    fn bad_usage_is_exit_code_2() {
        for bad in [&["dnspick"][..], &["dnspick", "nope"], &["dnspick", "add", "Mine", "not-an-ip"]] {
            assert_eq!(Args::try_parse_from(bad).err().map(|e| e.exit_code()), Some(2), "{bad:?}");
        }
    }
}
