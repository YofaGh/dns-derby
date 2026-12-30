//! Compares measured DNS servers. Pure: no network, so the honesty rules can be tested.

use std::net::IpAddr;

use serde::Serialize;

/// Loss within this many percentage points of the lowest counts as equal.
const LOSS_TIE_POINTS: f64 = 5.0;
/// Ping within 3 ms or 5% of the lowest, whichever is larger, counts as equal.
const PING_TIE_MS: f64 = 3.0;
const PING_TIE_RATIO: f64 = 0.05;
/// Replies less than this much slower than the quickest count as equal.
const REPLY_TIE_MS: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Ok,
    /// Its IPs differ from what other servers agree on, and nothing proved them right.
    Unconfirmed,
    /// Only non-public or invalid addresses.
    Blocked,
    NotFound,
    /// The DNS answered with an error.
    Refused,
    NoReply,
    /// The IPs answer neither ping nor TCP.
    Unreachable,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Link {
    pub loss_pct: f64,
    pub latency_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    pub is_current: bool,
    pub answer: Answer,
    pub ips: Vec<IpAddr>,
    pub reply_ms: Option<f64>,
    pub lookup_fail_pct: f64,
    pub ping: Option<Link>,
    pub tcp: Option<Link>,
    pub different_servers: bool,
    /// Each ping in ms, `None` when lost.
    pub samples: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Ping,
    Tcp,
    ReplyOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoVerdict {
    Intercepted,
    IpAddress,
    NameNotFound,
    NoDnsReachable,
    NothingUsable,
}

/// Indexes point into the rows that were ranked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    None(NoVerdict),
    ReplyOnly { quickest: usize },
    KeepCurrent,
    NoRealDifference { quickest: usize },
    Best(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ranking {
    /// Every row: ranked ones first, then the rest in input order.
    pub order: Vec<usize>,
    /// How many rows at the start of `order` are equally good.
    pub top: usize,
    pub metric: Metric,
    pub verdict: Verdict,
}

impl Ranking {
    pub fn none(rows: usize, why: NoVerdict) -> Self {
        Self { order: (0..rows).collect(), top: 0, metric: Metric::ReplyOnly, verdict: Verdict::None(why) }
    }
}

pub fn rank(rows: &[Row], intercepted: bool) -> Ranking {
    if intercepted {
        return Ranking::none(rows.len(), NoVerdict::Intercepted);
    }
    let usable: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].answer == Answer::Ok).collect();
    if usable.is_empty() {
        return Ranking::none(rows.len(), why_nothing(rows));
    }

    let reply = |i: usize| rows[i].reply_ms.unwrap_or(f64::INFINITY);
    let fails = |i: usize| rows[i].lookup_fail_pct;
    let metric = if usable.iter().all(|&i| rows[i].ping.is_some()) {
        Metric::Ping
    } else if usable.iter().all(|&i| rows[i].tcp.is_some()) {
        Metric::Tcp
    } else {
        Metric::ReplyOnly
    };
    let link = |i: usize| match metric {
        Metric::Ping => rows[i].ping,
        Metric::Tcp => rows[i].tcp,
        Metric::ReplyOnly => None,
    };

    let mut order = usable;
    if metric == Metric::ReplyOnly {
        sort_by_key(&mut order, |i| [fails(i), reply(i), 0.0, 0.0]);
        let (top, quickest) = (order.len(), order[0]);
        return Ranking {
            order: with_rest(order, rows),
            top,
            metric,
            verdict: Verdict::ReplyOnly { quickest },
        };
    }
    let loss = |i: usize| link(i).map_or(100.0, |l| l.loss_pct);
    let ping = |i: usize| link(i).map_or(f64::INFINITY, |l| l.latency_ms);

    let max_loss = min(order.iter().map(|&i| loss(i))) + LOSS_TIE_POINTS;
    let best_ping = min(order.iter().filter(|&&i| loss(i) <= max_loss).map(|&i| ping(i)));
    let max_ping = best_ping + PING_TIE_MS.max(best_ping * PING_TIE_RATIO);
    let (mut top, mut others): (Vec<_>, Vec<_>) =
        order.into_iter().partition(|&i| loss(i) <= max_loss && ping(i) <= max_ping);

    let fewest_fails = min(top.iter().map(|&i| fails(i)));
    let quickest = min(top.iter().filter(|&&i| fails(i) == fewest_fails).map(|&i| reply(i)));
    let ties = |i: usize| fails(i) == fewest_fails && reply(i) < quickest + REPLY_TIE_MS;
    sort_by_key(&mut top, |i| {
        if ties(i) { [-1.0, loss(i), ping(i), 0.0] } else { [fails(i), reply(i), loss(i), ping(i)] }
    });
    sort_by_key(&mut others, |i| [loss(i), ping(i), 0.0, 0.0]);

    let first = top[0];
    let verdict = match top.iter().find(|&&i| rows[i].is_current) {
        Some(&current) if current == first || ties(current) => Verdict::KeepCurrent,
        Some(_) => Verdict::NoRealDifference { quickest: first },
        None => Verdict::Best(first),
    };
    let group = top.len();
    top.append(&mut others);
    Ranking { order: with_rest(top, rows), top: group, metric, verdict }
}

fn why_nothing(rows: &[Row]) -> NoVerdict {
    let any = |answers: &[Answer]| rows.iter().any(|r| answers.contains(&r.answer));
    let doubtful = rows.iter().filter(|r| matches!(r.answer, Answer::Unconfirmed | Answer::Blocked)).count();
    if missing(rows) && doubtful <= 1 && !any(&[Answer::Unreachable]) {
        NoVerdict::NameNotFound
    } else if any(&[Answer::Unconfirmed, Answer::Blocked, Answer::Unreachable]) {
        NoVerdict::NothingUsable
    } else if any(&[Answer::NotFound]) {
        NoVerdict::NameNotFound
    } else if any(&[Answer::Refused]) {
        NoVerdict::NothingUsable
    } else {
        NoVerdict::NoDnsReachable
    }
}

fn with_rest(mut order: Vec<usize>, rows: &[Row]) -> Vec<usize> {
    order.extend((0..rows.len()).filter(|&i| rows[i].answer != Answer::Ok));
    order
}

fn sort_by_key(order: &mut [usize], key: impl Fn(usize) -> [f64; 4]) {
    order.sort_by(|&a, &b| {
        let (a, b) = (key(a), key(b));
        a.iter().zip(&b).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
    });
}

fn min(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(f64::INFINITY, f64::min)
}

pub(crate) fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    match values.len() {
        0 => None,
        n if n % 2 == 1 => Some(values[mid]),
        _ => Some((values[mid - 1] + values[mid]) / 2.0),
    }
}

/// One figure for a server that returned several IPs: mean loss, median latency.
pub fn combine_ips(ips: &[Link]) -> Option<Link> {
    let latency_ms = median(ips.iter().map(|l| l.latency_ms).collect())?;
    Some(Link { loss_pct: ips.iter().map(|l| l.loss_pct).sum::<f64>() / ips.len() as f64, latency_ms })
}

fn shares_ip(rows: &[Row], i: usize) -> bool {
    rows.iter().enumerate().any(|(j, other)| {
        j != i && other.answer == Answer::Ok && other.ips.iter().any(|ip| rows[i].ips.contains(ip))
    })
}

/// Sets `different_servers` on usable rows that share no IP with any other usable row.
pub fn mark_overlap(rows: &mut [Row]) {
    let usable = rows.iter().filter(|r| r.answer == Answer::Ok).count();
    for i in 0..rows.len() {
        rows[i].different_servers = usable > 1 && rows[i].answer == Answer::Ok && !shares_ip(rows, i);
    }
}

/// Whether at least two servers say that the name doesn't exist.
fn missing(rows: &[Row]) -> bool {
    rows.iter().filter(|r| r.answer == Answer::NotFound).count() >= 2
}

/// Usable rows that share no IP with the others, while at least two others agree. Also a single usable row
/// when the others say the name doesn't exist: some providers send typos to a page of their own.
pub fn needs_confirming(rows: &[Row]) -> Vec<usize> {
    let (agree, alone): (Vec<usize>, Vec<usize>) =
        (0..rows.len()).filter(|&i| rows[i].answer == Answer::Ok).partition(|&i| shares_ip(rows, i));
    if !agree.is_empty() || alone.len() == 1 && missing(rows) { alone } else { Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, reply: f64, ping: f64, loss: f64) -> Row {
        Row {
            name: name.into(),
            is_current: false,
            answer: Answer::Ok,
            ips: vec![],
            reply_ms: Some(reply),
            lookup_fail_pct: 0.0,
            ping: Some(Link { loss_pct: loss, latency_ms: ping }),
            tcp: None,
            different_servers: false,
            samples: vec![],
        }
    }
    fn current(row: Row) -> Row {
        Row { is_current: true, ..row }
    }
    fn answering(answer: Answer, row: Row) -> Row {
        Row { answer, ..row }
    }
    fn with_ips(ips: &[u8]) -> Row {
        Row { ips: ips.iter().map(|n| IpAddr::from([9, 9, 9, *n])).collect(), ..row("x", 1.0, 1.0, 0.0) }
    }
    fn verdict(rows: &[Row]) -> Verdict {
        rank(rows, false).verdict
    }

    #[test]
    fn lower_ping_wins() {
        let rows = [row("A", 30., 60., 0.), row("B", 10., 80., 0.), current(row("C", 10., 80., 0.))];
        let r = rank(&rows, false);
        assert_eq!(r.verdict, Verdict::Best(0));
        assert_eq!((r.order, r.top, r.metric), (vec![0, 1, 2], 1, Metric::Ping));
    }

    #[test]
    fn loss_beats_ping() {
        let rows = [row("A", 10., 40., 10.), row("B", 10., 60., 0.), current(row("C", 10., 40., 10.))];
        assert_eq!(verdict(&rows), Verdict::Best(1));
    }

    #[test]
    fn loss_within_5_points_is_equal() {
        let rows = [row("A", 10., 40., 5.), row("B", 10., 60., 0.), current(row("C", 10., 60., 0.))];
        assert_eq!(verdict(&rows), Verdict::Best(0));
    }

    #[test]
    fn ping_within_3ms_or_5pct_is_equal() {
        for (a, b, top) in [(100., 105., 2), (100., 106., 1), (10., 13., 2), (10., 14., 1)] {
            assert_eq!(rank(&[row("A", 1., a, 0.), row("B", 1., b, 0.)], false).top, top, "{a} vs {b}");
        }
    }

    #[test]
    fn current_ties_keeps() {
        assert_eq!(verdict(&[row("A", 10., 50., 0.), current(row("B", 14., 50., 0.))]), Verdict::KeepCurrent);
    }

    #[test]
    fn current_slower_reply_only() {
        let rows = [row("A", 10., 50., 0.), current(row("B", 15., 50., 0.))];
        assert_eq!(verdict(&rows), Verdict::NoRealDifference { quickest: 0 });
    }

    #[test]
    fn current_unusable_others_tie() {
        let c = answering(Answer::Blocked, current(row("C", 5., 1., 0.)));
        assert_eq!(verdict(&[row("A", 10., 50., 0.), row("B", 12., 50., 0.), c]), Verdict::Best(0));
    }

    #[test]
    fn tiny_reply_lead_loses_to_better_link() {
        let rows = [row("A", 27., 66., 0.8), row("B", 29., 63., 0.), current(row("C", 24., 79., 2.5))];
        assert_eq!(verdict(&rows), Verdict::Best(1));
    }

    #[test]
    fn failures_order_before_reply() {
        let a = Row { lookup_fail_pct: 20., ..row("A", 5., 50., 0.) };
        assert_eq!(rank(&[a, row("B", 9., 50., 0.)], false).order, [1, 0]);
    }

    #[test]
    fn unconfirmed_never_wins() {
        let a = answering(Answer::Unconfirmed, row("A", 5., 1., 0.));
        let r = rank(&[a, row("B", 10., 50., 0.), current(row("C", 10., 90., 0.))], false);
        assert_eq!((r.verdict, r.order), (Verdict::Best(1), vec![1, 2, 0]));
    }

    #[test]
    fn mixed_methods_not_compared() {
        let b = Row { tcp: row("", 1., 1., 0.).ping, ping: None, ..row("B", 5., 1., 0.) };
        let r = rank(&[row("A", 10., 50., 0.), b.clone()], false);
        assert_eq!((r.verdict, r.metric), (Verdict::ReplyOnly { quickest: 1 }, Metric::ReplyOnly));
        let a = Row { tcp: b.tcp, ..row("A", 1., 9., 0.) };
        assert_eq!(rank(&[a, b], false).metric, Metric::Tcp);
    }

    #[test]
    fn rows_without_a_verdict() {
        use Answer::*;
        let rows = |answers: &[Answer]| -> Vec<Row> {
            answers.iter().map(|a| answering(*a, row("A", 1., 1., 0.))).collect()
        };
        let r = rank(&rows(&[Ok, Ok]), true);
        assert_eq!((r.verdict, r.order, r.top), (Verdict::None(NoVerdict::Intercepted), vec![0, 1], 0));
        assert_eq!(verdict(&rows(&[NoReply, NotFound])), Verdict::None(NoVerdict::NameNotFound));
        assert_eq!(verdict(&rows(&[NoReply, NoReply])), Verdict::None(NoVerdict::NoDnsReachable));
        assert_eq!(verdict(&rows(&[Refused, NoReply])), Verdict::None(NoVerdict::NothingUsable));
        assert_eq!(verdict(&rows(&[NotFound, Refused])), Verdict::None(NoVerdict::NameNotFound));
        assert_eq!(verdict(&rows(&[Blocked, Blocked])), Verdict::None(NoVerdict::NothingUsable));
        assert_eq!(verdict(&rows(&[NotFound, Blocked])), Verdict::None(NoVerdict::NothingUsable));
        assert_eq!(verdict(&rows(&[NotFound, Unconfirmed])), Verdict::None(NoVerdict::NothingUsable));
        // A provider that sends typos to its own page doesn't make the name exist.
        assert_eq!(
            verdict(&rows(&[NotFound, NotFound, Unconfirmed])),
            Verdict::None(NoVerdict::NameNotFound)
        );
        let several = rows(&[NotFound, NotFound, Blocked, Blocked]);
        assert_eq!(verdict(&several), Verdict::None(NoVerdict::NothingUsable));
    }

    #[test]
    fn combines_ips() {
        let link = |loss_pct, latency_ms| Link { loss_pct, latency_ms };
        let ips = [link(0., 10.), link(10., 20.), link(20., 90.)];
        assert_eq!(combine_ips(&ips), Some(link(10., 20.)));
        assert_eq!(combine_ips(&ips[..2]), Some(link(5., 15.)));
        assert_eq!(combine_ips(&[]), None);
    }

    #[test]
    fn marks_rows_sharing_no_ip() {
        let mut rows = [with_ips(&[1, 2]), with_ips(&[2, 3]), with_ips(&[4])];
        mark_overlap(&mut rows);
        assert_eq!(rows.map(|r| r.different_servers), [false, false, true]);
        let mut single = [with_ips(&[1])];
        mark_overlap(&mut single);
        assert!(!single[0].different_servers);
    }

    #[test]
    fn confirms_only_the_odd_one_out() {
        assert_eq!(needs_confirming(&[with_ips(&[1]), with_ips(&[1]), with_ips(&[2])]), [2]);
        assert!(needs_confirming(&[with_ips(&[1]), with_ips(&[2]), with_ips(&[3])]).is_empty());
        assert!(needs_confirming(&[with_ips(&[1])]).is_empty());
        let missing = || answering(Answer::NotFound, with_ips(&[]));
        assert_eq!(needs_confirming(&[missing(), with_ips(&[1]), missing()]), [1]);
        assert!(needs_confirming(&[missing(), with_ips(&[1])]).is_empty());
        assert!(needs_confirming(&[missing(), missing(), with_ips(&[1]), with_ips(&[2])]).is_empty());
    }
}
