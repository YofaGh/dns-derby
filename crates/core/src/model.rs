//! What the TUI and GUI show: the DNS list, the DNS in use and the last test as one picture.

use std::io;
use std::net::IpAddr;

use dns_derby_platform::{self as platform, Adapter, Change, ChangeError};

use crate::rank::{Row, Verdict, rank};
use crate::run::{Event, Report, in_use};
use crate::servers::{CURRENT, DnsServer};

/// The adapter in use and its DNS.
#[derive(Debug, Clone)]
pub struct Network {
    pub adapter: Adapter,
    pub effective: Vec<IpAddr>,
    pub by_hand: bool,
    pub tunnel: bool,
    pub can_restore: bool,
    /// The adapters the user can choose from.
    pub adapters: Vec<Adapter>,
}

impl Network {
    /// Reads the adapter with the ID `chosen`, or the one that reaches the internet if there is no such one.
    pub fn read(chosen: Option<&str>) -> io::Result<Self> {
        let adapters = platform::connected_adapters()?;
        let adapter = match adapters.iter().find(|a| Some(a.id.as_str()) == chosen) {
            Some(adapter) => adapter.clone(),
            None => platform::active_adapter()?,
        };
        let set = platform::configured_dns(&adapter.id)?;
        // Without a readable backup there is nothing to restore, but the rest still works.
        let backups = platform::backups().unwrap_or_default();
        Ok(Self {
            effective: platform::effective_dns(&adapter.id)?,
            by_hand: [&set.v4, &set.v6].iter().any(|f| !f.servers.is_empty() || !f.profile.is_empty()),
            tunnel: platform::route_uses_tunnel().unwrap_or(false),
            can_restore: backups.contains(&adapter.id.to_uppercase()),
            adapter,
            adapters,
        })
    }
}

/// Makes a change, unless the computer has moved to another network since it was shown. Blocks.
pub fn apply_change(change: &Change, chosen: Option<&str>) -> (Result<(), ChangeError>, Option<Network>) {
    let connected = Network::read(chosen).is_ok_and(|n| n.adapter.id.eq_ignore_ascii_case(change.adapter()));
    let result = if connected { platform::apply(change) } else { Err(ChangeError::AdapterGone) };
    (result, Network::read(chosen).ok())
}

/// A change of the DNS as the user asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsChange {
    /// Name of a listed DNS.
    Use(String),
    Restore,
    Automatic,
}

/// One line of the DNS list.
#[derive(Debug, Clone, Default)]
pub struct Item {
    pub name: String,
    pub ips: Vec<String>,
    /// `None` for a DNS in use that isn't in the list: it is always tested.
    pub switch: Option<bool>,
    pub own: bool,
    pub is_current: bool,
    pub best: bool,
    /// Whether it is part of tests.
    pub active: bool,
    /// The last test's result.
    pub row: Option<Row>,
    /// Pings so far while testing, or all of them after it.
    pub samples: Vec<Option<f64>>,
}

#[derive(Debug, Default)]
struct Live {
    names: Vec<String>,
    pings: Vec<Vec<Option<f64>>>,
    expected: usize,
}

#[derive(Debug, Default)]
pub struct Model {
    pub servers: Vec<DnsServer>,
    pub network: Option<Network>,
    /// ID of the adapter the user picked. Without one, it is the one that reaches the internet.
    pub chosen: Option<String>,
    /// The last test, and the DNS in use when it ended.
    tested: Option<(Report, Option<IpAddr>)>,
    live: Option<Live>,
    run: u64,
}

impl Model {
    pub fn new(servers: Vec<DnsServer>, network: Option<Network>) -> Self {
        Self { servers, network, ..Self::default() }
    }

    /// Starts a new test and returns its number. Events of older ones are ignored from now on.
    pub fn start(&mut self) -> u64 {
        self.cancel();
        self.live = Some(Live::default());
        self.run
    }

    pub fn cancel(&mut self) {
        self.run += 1;
        self.live = None;
        self.tested = None;
    }

    pub fn running(&self) -> bool {
        self.live.is_some()
    }

    /// Share of the pings that is done.
    pub fn progress(&self) -> Option<f32> {
        let live = self.live.as_ref()?;
        let done: usize = live.pings.iter().map(Vec::len).sum();
        Some(done as f32 / live.expected.max(1) as f32)
    }

    pub fn event(&mut self, run: u64, event: Event) {
        let Some(live) = self.live.as_mut().filter(|_| run == self.run) else { return };
        match event {
            Event::Started(names) => {
                live.pings = vec![Vec::new(); names.len()];
                live.names = names;
            }
            Event::LookedUp { .. } => {}
            Event::Pinging(expected) => live.expected = expected,
            Event::Pinged { row, ms } => live.pings[row].push(ms),
            Event::Finished(report) => {
                self.tested = Some((report, self.current().map(|(ip, _)| ip)));
                self.live = None;
            }
        }
    }

    /// Drops the result of an entry that was edited or removed.
    pub fn forget(&mut self, name: &str) {
        if let Some((report, _)) = &mut self.tested {
            report.rows.retain(|r| r.name.to_lowercase() != name.to_lowercase());
        }
    }

    /// The last test, ranked for the servers that are on and the DNS in use now.
    pub fn report(&self) -> Option<Report> {
        let (report, tested_ip) = self.tested.as_ref()?;
        let mut report = report.clone();
        if report.ip_link.is_some() || report.ranking.order.is_empty() {
            return Some(report);
        }
        let current = self.current_name();
        let same_dns = self.current().map(|(ip, _)| ip) == *tested_ip;
        report.rows.retain(|r| {
            let is_current = current == Some(&r.name);
            let on = self.servers.iter().any(|s| s.name == r.name && s.enabled);
            on || is_current && (r.name != CURRENT || same_dns)
        });
        if report.rows.is_empty() {
            return None;
        }
        for row in &mut report.rows {
            row.is_current = current == Some(&row.name);
        }
        report.ranking = rank(&report.rows, report.interception.is_some());
        Some(report)
    }

    /// The list with ranked servers first and switched-off ones last.
    pub fn items(&self) -> Vec<Item> {
        let report = self.report();
        let current = self.current();
        let current_name = self.current_name();
        let mut items: Vec<Item> = self
            .servers
            .iter()
            .map(|s| Item {
                name: s.name.clone(),
                ips: s.ips(),
                switch: Some(s.enabled),
                own: !s.builtin,
                is_current: current_name == Some(&s.name),
                active: s.enabled || current_name == Some(&s.name),
                ..Item::default()
            })
            .collect();
        if let Some((ip, None)) = current {
            items.push(Item {
                name: CURRENT.into(),
                ips: vec![ip.to_string()],
                is_current: true,
                active: true,
                ..Item::default()
            });
        }
        if let Some(live) = &self.live {
            for (name, pings) in live.names.iter().zip(&live.pings) {
                if let Some(item) = items.iter_mut().find(|i| i.name == *name) {
                    item.samples.clone_from(pings);
                }
            }
        }
        let place = |item: &Item| {
            let report = report.as_ref()?;
            report.ranking.order.iter().position(|&i| report.rows[i].name == item.name)
        };
        if let Some(report) = &report {
            for item in &mut items {
                let Some(i) = report.rows.iter().position(|r| r.name == item.name) else { continue };
                item.best = report.ranking.verdict == Verdict::Best(i);
                item.samples.clone_from(&report.rows[i].samples);
                item.row = Some(report.rows[i].clone());
            }
        }
        items.sort_by_key(|item| (!item.active, place(item).unwrap_or(usize::MAX)));
        items
    }

    /// What Windows has to be asked for, or why it can't be done.
    pub fn change(&self, what: &DnsChange) -> Result<Change, String> {
        let network = self.network.as_ref().ok_or("There is no active network connection")?;
        let adapter = network.adapter.id.clone();
        match what {
            DnsChange::Use(name) => {
                let server = self.servers.iter().find(|s| s.name == *name);
                let server = server.ok_or_else(|| format!("{name} is already in use"))?;
                Ok(Change::Set { adapter, v4: server.v4.clone(), v6: server.v6.clone() })
            }
            DnsChange::Restore if network.can_restore => Ok(Change::Restore { adapter }),
            DnsChange::Restore => Err("Nothing to restore yet".into()),
            DnsChange::Automatic => Ok(Change::Automatic { adapter }),
        }
    }

    /// The message after a change worked.
    pub fn changed(&self, what: &DnsChange) -> String {
        let mut text = match what {
            DnsChange::Use(name) => format!("{name} is set"),
            DnsChange::Restore => "Previous DNS restored".into(),
            DnsChange::Automatic => "DNS is automatic again".into(),
        };
        let without_v6 = |name: &String| self.servers.iter().any(|s| s.name == *name && s.v6.is_empty());
        if self.network.as_ref().is_some_and(|n| n.tunnel && !n.adapter.is_tunnel) {
            text += ", but it may do nothing until the VPN is off";
        } else if matches!(what, DnsChange::Use(name) if without_v6(name)) {
            text += ". It has no IPv6 address, so Windows may still use the router's IPv6 DNS";
        }
        text
    }

    /// Whether an entry may be edited or removed now.
    pub fn editable(&self, name: &str) -> Result<(), String> {
        if !self.servers.iter().any(|s| s.name == name && !s.builtin) {
            Err("Only DNS servers you added can be changed. You can switch the others off".into())
        } else if self.current_name() == Some(name) {
            Err(format!("{name} is in use. Set another DNS before changing it"))
        } else {
            Ok(())
        }
    }

    pub fn in_use_text(&self) -> String {
        let Some(network) = &self.network else { return "No network connection".into() };
        let ips: Vec<String> = network.effective.iter().map(ToString::to_string).collect();
        match self.current() {
            Some((_, Some(i))) => format!("{} ({})", self.servers[i].name, ips.join(", ")),
            Some((ip, None)) if network.by_hand => format!("Set by hand ({ip})"),
            Some((ip, None)) => format!("Automatic ({ip})"),
            None => "None".into(),
        }
    }

    fn current(&self) -> Option<(IpAddr, Option<usize>)> {
        in_use(&self.servers, &self.network.as_ref()?.effective)
    }

    fn current_name(&self) -> Option<&str> {
        Some(self.current()?.1.map_or(CURRENT, |i| &self.servers[i].name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rank::{Answer, Link, NoVerdict, Ranking};
    use crate::servers::builtin;

    fn network(ip: &str, by_hand: bool) -> Network {
        Network {
            adapter: Adapter { id: "{1}".into(), name: "Wi-Fi".into(), index: 1, is_tunnel: false },
            effective: vec![ip.parse().unwrap()],
            by_hand,
            tunnel: false,
            can_restore: false,
            adapters: vec![],
        }
    }
    fn row(name: &str, ping: f64) -> Row {
        Row {
            name: name.into(),
            is_current: false,
            answer: Answer::Ok,
            ips: vec![],
            reply_ms: Some(10.0),
            lookup_fail_pct: 0.0,
            ping: Some(Link { loss_pct: 0.0, latency_ms: ping }),
            tcp: None,
            different_servers: false,
            samples: vec![],
        }
    }
    fn report(rows: Vec<Row>) -> Report {
        let ranking = rank(&rows, false);
        Report { target: "x".into(), rows, ranking, interception: None, through_tunnel: false, ip_link: None }
    }
    /// Google 20, Quad9 50, Current (the router) 80.
    fn tested() -> Model {
        let mut m = Model::new(builtin(), Some(network("192.168.1.1", false)));
        let run = m.start();
        m.event(
            run,
            Event::Finished(report(vec![row("Google", 20.0), row("Quad9", 50.0), row(CURRENT, 80.0)])),
        );
        m
    }
    fn names(m: &Model) -> Vec<String> {
        m.items().into_iter().map(|i| i.name).collect()
    }

    #[test]
    fn a_change_for_another_network_is_not_made() {
        // The user moved from a dock to Wi-Fi: the shown adapter isn't the connected one any more.
        let adapter = "{0A1B2C3D-0001-0203-0405-060708090A0B}".to_owned();
        let change = Change::Automatic { adapter: adapter.clone() };
        for chosen in [None, Some(adapter.as_str())] {
            assert_eq!(apply_change(&change, chosen).0, Err(ChangeError::AdapterGone));
        }
    }

    #[test]
    fn lists_ranked_then_untested_then_switched_off() {
        let mut m = tested();
        m.servers[0].enabled = false;
        assert_eq!(names(&m), ["Google", "Quad9", "Current", "OpenDNS", "AdGuard", "Cloudflare"]);
        let items = m.items();
        assert!(items[0].best && !items[1].best);
        assert_eq!((items[2].is_current, items[2].switch), (true, None));
        assert_eq!((items[5].switch, items[5].active), (Some(false), false));
    }

    #[test]
    fn switching_off_the_winner_picks_the_next() {
        let mut m = tested();
        m.servers[1].enabled = false;
        let report = m.report().unwrap();
        assert_eq!(report.ranking.verdict, Verdict::Best(0));
        assert_eq!(report.rows[0].name, "Quad9");
        m.servers[1].enabled = true;
        assert_eq!(m.report().unwrap().rows[0].name, "Google");
    }

    #[test]
    fn setting_the_winner_makes_it_the_one_to_keep() {
        let mut m = tested();
        m.network = Some(network("8.8.8.8", true));
        assert_eq!(m.report().unwrap().ranking.verdict, Verdict::KeepCurrent);
        assert!(!names(&m).contains(&CURRENT.to_owned()));
    }

    #[test]
    fn never_shows_old_numbers_for_another_server() {
        let mut m = tested();
        m.network = Some(network("7.7.7.7", true));
        assert!(m.report().unwrap().rows.iter().all(|r| r.name != CURRENT), "another unlisted DNS");
        m.forget("google");
        assert_eq!(m.report().unwrap().rows.len(), 1, "an edited entry");
    }

    #[test]
    fn late_events_are_ignored() {
        let mut m = tested();
        let first = m.start();
        let second = m.start();
        m.event(first, Event::Started(vec!["Old".into()]));
        m.event(first, Event::Finished(report(vec![row("Google", 1.0)])));
        assert!(m.running() && m.report().is_none());
        m.event(second, Event::Started(vec!["Google".into()]));
        m.event(second, Event::Pinging(4));
        m.event(second, Event::Pinged { row: 0, ms: Some(20.0) });
        assert_eq!(m.progress(), Some(0.25));
        assert_eq!(m.items()[1].samples, [Some(20.0)]);
        m.cancel();
        m.event(second, Event::Finished(report(vec![row("Google", 1.0)])));
        assert!(!m.running() && m.report().is_none());
    }

    #[test]
    fn an_ip_target_keeps_its_verdict() {
        let mut m = tested();
        let run = m.start();
        let mut ip = report(vec![]);
        ip.ranking = Ranking::none(0, NoVerdict::IpAddress);
        m.event(run, Event::Finished(ip));
        assert_eq!(m.report().unwrap().ranking.verdict, Verdict::None(NoVerdict::IpAddress));
    }

    #[test]
    fn plans_dns_changes() {
        let mut m = tested();
        let set = m.change(&DnsChange::Use("OpenDNS".into())).unwrap();
        assert!(matches!(set, Change::Set { v4, v6, .. } if v4.len() == 2 && v6.is_empty()));
        assert!(m.change(&DnsChange::Use(CURRENT.into())).unwrap_err().contains("already"));
        assert!(m.change(&DnsChange::Restore).unwrap_err().contains("Nothing to restore"));
        m.network.as_mut().unwrap().can_restore = true;
        assert!(m.change(&DnsChange::Restore).is_ok());
        m.network = None;
        assert!(m.change(&DnsChange::Automatic).unwrap_err().contains("network"));
    }

    #[test]
    fn says_what_a_change_did_not_reach() {
        let mut m = tested();
        let done = |m: &Model| m.changed(&DnsChange::Use("OpenDNS".into()));
        assert!(done(&m).starts_with("OpenDNS is set") && done(&m).contains("IPv6"));
        m.network.as_mut().unwrap().tunnel = true;
        assert!(done(&m).contains("until the VPN is off"));
        assert_eq!(m.changed(&DnsChange::Use("Google".into())).matches("IPv6").count(), 0);
        m.network.as_mut().unwrap().adapter.is_tunnel = true;
        assert!(!done(&m).contains("VPN"), "the VPN's own DNS was changed");
    }

    #[test]
    fn protects_builtin_and_used_entries() {
        let mut m = tested();
        m.servers.push(DnsServer::typed("Mine", ["5.5.5.5"]).unwrap());
        assert!(m.editable("Google").is_err());
        assert!(m.editable("Mine").is_ok());
        m.network = Some(network("5.5.5.5", true));
        assert!(m.editable("Mine").unwrap_err().contains("in use"));
        assert_eq!(m.in_use_text(), "Mine (5.5.5.5)");
        m.network = Some(network("192.168.1.1", false));
        assert_eq!(m.in_use_text(), "Automatic (192.168.1.1)");
    }
}
