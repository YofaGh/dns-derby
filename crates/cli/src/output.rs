use dns_derby_core::rank::{Metric, Row, Verdict};
use dns_derby_core::run::Report;
use dns_derby_core::verdict::{millis, percent};

/// 3 when no verdict was possible, so scripts can tell it from success and from errors.
pub fn exit_code(report: &Report) -> u8 {
    if matches!(report.ranking.verdict, Verdict::None(_)) { 3 } else { 0 }
}

pub fn table(report: &Report) -> String {
    let by_tcp = report.ranking.metric == Metric::Tcp;
    let link = if by_tcp { "Connect" } else { "Ping" };
    let mut lines = vec![["DNS", "Reply", link, "Loss", "Note"].map(String::from)];
    lines.extend(report.ranking.order.iter().map(|&i| {
        let row = &report.rows[i];
        let link = report.link(row);
        let ms = |ms: Option<f64>| ms.map_or("can't measure".into(), millis);
        [
            row.name.clone(),
            ms(row.reply_ms),
            ms(link.map(|l| l.latency_ms)),
            link.map_or("-".into(), |l| percent(l.loss_pct)),
            note(row, report.ranking.verdict == Verdict::Best(i)),
        ]
    }));
    let widths: [usize; 5] =
        std::array::from_fn(|c| lines.iter().map(|l| l[c].chars().count()).max().unwrap_or(0));
    let print = |line: &[String; 5]| {
        let cells: Vec<String> = line.iter().zip(widths).map(|(cell, w)| format!("{cell:<w$}")).collect();
        cells.join("  ").trim_end().to_owned()
    };
    lines.iter().map(print).collect::<Vec<_>>().join("\n")
}

fn note(row: &Row, best: bool) -> String {
    let problem = row.answer.problem().unwrap_or_default();
    let different = "sends you to different servers (a nearby one, or a proxy)";
    [
        (best, "best"),
        (row.is_current, "current"),
        (!problem.is_empty(), problem),
        (row.different_servers, different),
    ]
    .iter()
    .filter(|(applies, _)| *applies)
    .map(|(_, text)| *text)
    .collect::<Vec<_>>()
    .join(", ")
}

#[cfg(test)]
mod tests {
    use dns_derby_core::rank::{Link, NoVerdict, Ranking, rank};

    use super::*;
    use dns_derby_core::rank::Answer;

    fn row(name: &str, answer: Answer, ping: Option<f64>) -> Row {
        Row {
            name: name.into(),
            is_current: name == "Mine",
            answer,
            ips: vec![],
            reply_ms: ping.map(|_| 12.4),
            lookup_fail_pct: 0.0,
            ping: ping.map(|latency_ms| Link { loss_pct: 2.5, latency_ms }),
            tcp: None,
            different_servers: false,
            samples: vec![],
        }
    }
    fn report(rows: Vec<Row>) -> Report {
        let ranking = rank(&rows, false);
        Report {
            target: "x.com".into(),
            rows,
            ranking,
            interception: None,
            through_tunnel: false,
            ip_link: None,
        }
    }

    #[test]
    fn table_is_ranked_and_says_what_is_missing() {
        let rows = vec![
            row("Dead", Answer::NoReply, None),
            row("Mine", Answer::Ok, Some(80.0)),
            row("A", Answer::Ok, Some(48.2)),
        ];
        let table = table(&report(rows));
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines[0].split_whitespace().collect::<Vec<_>>(), ["DNS", "Reply", "Ping", "Loss", "Note"]);
        assert_eq!(
            lines[1].split_whitespace().collect::<Vec<_>>(),
            ["A", "12", "ms", "48", "ms", "2.5%", "best"]
        );
        assert!(lines[2].starts_with("Mine") && lines[2].ends_with("current"));
        assert!(
            lines[3].starts_with("Dead")
                && lines[3].contains("can't measure")
                && lines[3].ends_with("no reply")
        );
    }

    #[test]
    fn exit_code_tells_whether_there_is_a_verdict() {
        assert_eq!(exit_code(&report(vec![row("Mine", Answer::Ok, Some(1.0))])), 0);
        let mut none = report(vec![]);
        none.ranking = Ranking::none(0, NoVerdict::IpAddress);
        assert_eq!(exit_code(&none), 3);
    }
}
