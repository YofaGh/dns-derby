//! Results in words, the same in every program.

use crate::rank::{Answer, Link, Metric, NoVerdict, Row, Verdict};
use crate::run::{Interception, Report};

const SAME_SERVERS: &str = "Every DNS that replied leads to the same servers, so your ping won't change.";

/// The result in a few words, for a big heading.
pub fn headline(report: &Report) -> String {
    match report.ranking.verdict {
        Verdict::Best(i) => return format!("{} wins", report.rows[i].name),
        Verdict::KeepCurrent => "Keep your DNS",
        Verdict::NoRealDifference { .. } => "No real difference",
        Verdict::ReplyOnly { .. } => "Can't compare",
        Verdict::None(NoVerdict::Intercepted) => match report.interception {
            Some(Interception::Vpn) => "VPN in the way",
            _ => "Results are faked",
        },
        Verdict::None(NoVerdict::IpAddress) => "DNS not needed",
        Verdict::None(NoVerdict::NameNotFound) => "No such address",
        Verdict::None(NoVerdict::NoDnsReachable) => "No DNS answers",
        Verdict::None(NoVerdict::NothingUsable) => "No usable answer",
    }
    .into()
}

/// The result as one plain statement and the detail behind it, which can be empty.
pub fn explain(report: &Report) -> (String, String) {
    let (title, mut detail) = explain_verdict(report);
    let compared = !matches!(report.ranking.verdict, Verdict::None(_));
    if report.through_tunnel && compared {
        let space = if detail.is_empty() { "" } else { " " };
        detail += &format!("{space}A VPN is on, so this is only true for the connection through it.");
    }
    (title, detail)
}

fn explain_verdict(report: &Report) -> (String, String) {
    let (target, name) = (&report.target, |i: usize| &report.rows[i].name);
    let (title, detail) = match report.ranking.verdict {
        Verdict::Best(i) => return (format!("Best for {target}: {}", name(i)), gain(report, i)),
        Verdict::KeepCurrent if same_servers(report) => ("Keep your current DNS", SAME_SERVERS.into()),
        Verdict::KeepCurrent => {
            ("Keep your current DNS", format!("Nothing else gives you a better connection to {target}."))
        }
        Verdict::NoRealDifference { quickest } if same_servers(report) => {
            ("No real difference", format!("{SAME_SERVERS} {} only answers lookups quicker.", name(quickest)))
        }
        Verdict::NoRealDifference { quickest } => (
            "No real difference",
            format!(
                "Your connection to {target} is as good as with any other DNS. {} only answers lookups quicker.",
                name(quickest)
            ),
        ),
        Verdict::ReplyOnly { quickest } => (
            "We couldn't compare the connection",
            format!(
                "The servers for {target} can't all be measured the same way. {} answers lookups quickest.",
                name(quickest)
            ),
        ),
        Verdict::None(NoVerdict::Intercepted) => match report.interception {
            Some(Interception::Vpn) => (
                "A VPN is answering instead of the DNS servers",
                "These numbers aren't real. Turn it off and test again.".into(),
            ),
            _ => (
                "Something in your network is answering instead of the DNS servers",
                "These numbers aren't real.".into(),
            ),
        },
        Verdict::None(NoVerdict::IpAddress) => ("DNS doesn't apply to an IP address", direct(report)),
        Verdict::None(NoVerdict::NameNotFound) => {
            return (format!("{target} doesn't exist"), "Check the spelling.".into());
        }
        Verdict::None(NoVerdict::NoDnsReachable) => {
            ("We couldn't reach any DNS server", "Check your internet connection.".into())
        }
        Verdict::None(NoVerdict::NothingUsable)
            if report.rows.iter().any(|r| r.answer == Answer::Unreachable) =>
        {
            let title = format!("{target} doesn't answer ping or connections");
            return (title, "So the DNS servers can't be compared for it.".into());
        }
        Verdict::None(NoVerdict::NothingUsable) => {
            ("No DNS server gave a usable address", format!("{target} may be blocked or offline."))
        }
    };
    (title.into(), detail)
}

pub fn verdict_text(report: &Report) -> String {
    let (title, detail) = explain(report);
    format!("{title}. {detail}").trim_end().to_owned()
}

/// Whether every usable DNS gave exactly the same addresses, so that none of them can change the ping.
fn same_servers(report: &Report) -> bool {
    let mut usable = report.rows.iter().filter(|r| r.answer == Answer::Ok).map(|r| &r.ips);
    let first = usable.next();
    first.is_some_and(|ips| !ips.is_empty())
        && usable.clone().count() > 0
        && usable.all(|ips| Some(ips) == first)
}

/// What the winner improves over the DNS in use.
fn gain(report: &Report, best: usize) -> String {
    let Some(current) = report.rows.iter().find(|r| r.is_current) else { return String::new() };
    if current.answer != Answer::Ok {
        return "Your current DNS gave no usable answer.".into();
    }
    let (Some(new), Some(old)) = (report.link(&report.rows[best]), report.link(current)) else {
        return String::new();
    };
    let quicker = (old.latency_ms - new.latency_ms).round();
    if quicker >= 1.0 {
        let what = if report.ranking.metric == Metric::Tcp { "quicker connection" } else { "lower ping" };
        format!("{quicker} ms {what} than your current DNS.")
    } else {
        format!("{} instead of {} loss with your current DNS.", percent(new.loss_pct), percent(old.loss_pct))
    }
}

fn direct(report: &Report) -> String {
    let target = &report.target;
    let Some(link) = report.ip_link else {
        return format!("{target} is reached directly, whichever DNS you use. It didn't answer.");
    };
    let faked = match report.interception {
        Some(_) => " These numbers aren't real, because a VPN or your network is answering.",
        None => "",
    };
    format!(
        "{target} is reached directly, whichever DNS you use. It answers in {} with {} loss.{faked}",
        millis(link.latency_ms),
        percent(link.loss_pct)
    )
}

impl Report {
    /// The measurement that the ranking is based on.
    pub fn link(&self, row: &Row) -> Option<Link> {
        if self.ranking.metric == Metric::Tcp { row.tcp } else { row.ping }
    }
}

impl Answer {
    /// What is wrong with the answer, or nothing when it is fine.
    pub fn problem(self) -> Option<&'static str> {
        Some(match self {
            Self::Ok => return None,
            Self::Unconfirmed => "unconfirmed address",
            Self::Blocked => "blocked or invalid",
            Self::NotFound => "address not found",
            Self::Refused => "refused to answer",
            Self::NoReply => "no reply",
            Self::Unreachable => "address doesn't respond",
        })
    }
}

pub fn millis(ms: f64) -> String {
    format!("{ms:.0} ms")
}

pub fn percent(pct: f64) -> String {
    format!("{}%", (pct * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rank::rank;

    fn row(name: &str, ping: f64, loss_pct: f64) -> Row {
        Row {
            name: name.into(),
            is_current: false,
            answer: Answer::Ok,
            ips: vec![],
            reply_ms: Some(10.0),
            lookup_fail_pct: 0.0,
            ping: Some(Link { loss_pct, latency_ms: ping }),
            tcp: None,
            different_servers: false,
            samples: vec![],
        }
    }

    fn report(verdict: Verdict, change: impl FnOnce(&mut Report)) -> Report {
        let rows = vec![row("A", 20.0, 0.0), row("B", 90.0, 0.0)];
        let ranking = rank(&rows, false);
        let mut report = Report {
            target: "x".into(),
            rows,
            ranking,
            interception: None,
            through_tunnel: false,
            ip_link: None,
        };
        report.ranking.verdict = verdict;
        change(&mut report);
        report
    }
    fn text(verdict: Verdict, change: impl FnOnce(&mut Report)) -> String {
        verdict_text(&report(verdict, change))
    }

    #[test]
    fn says_the_verdict() {
        let plain = |v| text(v, |_| {});
        assert_eq!(plain(Verdict::Best(0)), "Best for x: A.");
        assert!(plain(Verdict::KeepCurrent).contains("Keep your current DNS"));
        let same = plain(Verdict::NoRealDifference { quickest: 1 });
        assert!(same.contains("No real difference") && same.contains('B'), "{same}");
        let reply_only = plain(Verdict::ReplyOnly { quickest: 1 });
        assert!(reply_only.contains("couldn't compare the connection") && reply_only.contains('B'));
        assert!(!reply_only.to_lowercase().contains("best"));
        let none = |why| plain(Verdict::None(why));
        assert!(none(NoVerdict::IpAddress).contains("DNS doesn't apply to an IP address"));
        assert!(none(NoVerdict::NameNotFound).contains("doesn't exist"));
        assert!(none(NoVerdict::NoDnsReachable).contains("couldn't reach any DNS server"));
        assert!(!none(NoVerdict::NothingUsable).is_empty());
    }

    #[test]
    fn says_why_every_ping_is_the_same() {
        let with = |verdict, second: &str| {
            text(verdict, |r| {
                r.rows[0].ips = vec!["1.1.1.1".parse().unwrap()];
                r.rows[1].ips = vec![second.parse().unwrap()];
            })
        };
        for verdict in [Verdict::KeepCurrent, Verdict::NoRealDifference { quickest: 1 }] {
            assert!(with(verdict, "1.1.1.1").contains("leads to the same servers"));
            assert!(!with(verdict, "2.2.2.2").contains("leads to the same servers"));
        }
        let quicker = with(Verdict::NoRealDifference { quickest: 1 }, "1.1.1.1");
        assert!(quicker.ends_with("B only answers lookups quicker."), "{quicker}");
    }

    #[test]
    fn says_what_the_winner_improves() {
        let than = |change: fn(&mut Row)| {
            text(Verdict::Best(0), |r| {
                r.rows[1].is_current = true;
                change(&mut r.rows[1]);
            })
        };
        assert_eq!(than(|_| {}), "Best for x: A. 70 ms lower ping than your current DNS.");
        assert!(than(|r| r.answer = Answer::Blocked).contains("Your current DNS gave no usable answer"));
        let loss = than(|r| r.ping = Some(Link { loss_pct: 12.5, latency_ms: 20.0 }));
        assert!(loss.contains("0% instead of 12.5% loss"), "{loss}");
    }

    #[test]
    fn says_when_a_vpn_carried_the_test() {
        let through = |v| text(v, |r| r.through_tunnel = true);
        assert!(through(Verdict::Best(0)).contains("VPN"));
        assert!(through(Verdict::KeepCurrent).contains("VPN"));
        assert!(!through(Verdict::None(NoVerdict::NoDnsReachable)).contains("VPN"));
    }

    #[test]
    fn silent_servers_are_not_called_blocked() {
        let silent =
            text(Verdict::None(NoVerdict::NothingUsable), |r| r.rows[0].answer = Answer::Unreachable);
        assert!(silent.contains("doesn't answer ping or connections") && !silent.contains("blocked"));
        let mixed = text(Verdict::ReplyOnly { quickest: 0 }, |_| {});
        assert!(!mixed.contains("doesn't answer"), "{mixed}");
    }

    #[test]
    fn says_who_intercepts() {
        let by = |who| text(Verdict::None(NoVerdict::Intercepted), |r| r.interception = Some(who));
        assert!(by(Interception::Vpn).contains("VPN"));
        let network = by(Interception::Network);
        assert!(network.contains("your network") && !network.contains("VPN"), "{network}");
    }

    #[test]
    fn a_faked_ping_of_an_ip_is_called_out() {
        let ip = |who| {
            text(Verdict::None(NoVerdict::IpAddress), |r| {
                r.ip_link = Some(Link { loss_pct: 0.0, latency_ms: 52.4 });
                r.interception = who;
            })
        };
        assert!(ip(None).ends_with("It answers in 52 ms with 0% loss."));
        assert!(ip(Some(Interception::Vpn)).contains("aren't real"));
    }

    #[test]
    fn headlines_fit_the_window() {
        assert_eq!(headline(&report(Verdict::Best(0), |_| {})), "A wins");
        for verdict in [
            Verdict::KeepCurrent,
            Verdict::NoRealDifference { quickest: 0 },
            Verdict::ReplyOnly { quickest: 0 },
            Verdict::None(NoVerdict::Intercepted),
            Verdict::None(NoVerdict::NothingUsable),
        ] {
            assert!(headline(&report(verdict, |_| {})).len() <= 20);
        }
    }
}
