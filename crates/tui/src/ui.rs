//! Draws the screen.

use dns_derby_core::model::Item;
use dns_derby_core::rank::{Metric, NoVerdict, Verdict};
use dns_derby_core::run::Report;
use dns_derby_core::servers::{CURRENT, presets};
use dns_derby_core::settings::Palette;
use dns_derby_core::verdict::{explain, millis, percent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};

use crate::app::{App, Mode};

const NAME_WIDTH: usize = 16;
/// Everything in a row except the ping line.
const OTHER_COLUMNS: usize = 60;

pub fn draw(frame: &mut Frame, app: &App, colors: &Palette) {
    let base = Style::new().fg(color(colors.ink)).bg(color(colors.bg));
    let muted = Style::new().fg(color(colors.ink3));
    let accent = Style::new().fg(color(colors.accent));
    frame.render_widget(Block::new().style(base), frame.area());

    let area = frame.area();
    let inner = Rect { x: area.x + 1.min(area.width), width: area.width.saturating_sub(2), ..area };
    let [top, address, verdict, head, list, note, keys] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(2),
        Constraint::Length(4),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(2),
        Constraint::Length(2),
    ])
    .areas(inner);

    let adapter = app.model.network.as_ref().map_or("", |n| &n.adapter.name);
    frame.render_widget(Line::from("DNS Derby").bold(), top);
    let in_use = format!("{adapter}  {}", app.model.in_use_text());
    frame.render_widget(
        Line::styled(in_use, muted).right_aligned(),
        Rect { x: top.x + top.width.min(9), width: top.width.saturating_sub(9), ..top },
    );

    let mut line = vec!["Address  ".into(), Span::from(&app.address).bold()];
    if matches!(app.mode, Mode::Address { .. }) {
        line.push(cursor(base));
    } else if let Some((game, _)) = presets().iter().find(|(_, host)| *host == app.address) {
        line.push(Span::styled(format!("  {game}"), muted));
    }
    frame.render_widget(Line::from(line), address);

    let report = app.model.report();
    let (dot, title, detail) = status(app, report.as_ref(), colors);
    let title = Line::from(vec![Span::styled("● ", Style::new().fg(dot)), Span::from(title).bold()]);
    let text = vec![title, Line::styled(detail, muted)];
    frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), verdict);

    let items = app.model.items();
    let line_width = (inner.width as usize).saturating_sub(OTHER_COLUMNS).clamp(8, 48);
    let end = scale_end(items.iter().filter_map(lowest));
    let by_tcp = report.as_ref().is_some_and(|r| r.ranking.metric == Metric::Tcp);
    let on = app.model.servers.iter().filter(|s| s.enabled).count();
    let title = format!("DNS, {on} of {} on", app.model.servers.len());
    let scale = format!("0{:>1$}", format!("{end:.0} ms"), line_width - 1);
    let link = if by_tcp { "Connect" } else { "Ping" };
    let heading = format!("  {title:<20}{scale}{link:>9}{:>7}{:>8}", "Loss", "Reply");
    frame.render_widget(Line::styled(heading, muted), head);

    let selected = items.iter().position(|i| i.name == app.selected).unwrap_or(0);
    let height = list.height as usize;
    let first = (selected + 1).saturating_sub(height);
    let faked = report.as_ref().is_some_and(|r| r.interception.is_some());
    for (i, item) in items.iter().enumerate().skip(first).take(height) {
        let here = i == selected && !app.model.running();
        let line_style = if item.best {
            accent
        } else if faked {
            muted
        } else {
            Style::new()
        };
        let marker = if here { "› " } else { "  " };
        let switch = match item.switch {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "    ",
        };
        let name = fit(&item.name, NAME_WIDTH);
        let link = item.row.as_ref().zip(report.as_ref()).and_then(|(row, report)| report.link(row));
        let problem = item.row.as_ref().and_then(|r| r.answer.problem());
        let middle = if !item.active || problem.is_some() {
            format!("{:<1$}", problem.filter(|_| item.active).unwrap_or("off"), line_width + 24)
        } else {
            let ping = link.map(|l| millis(l.latency_ms)).unwrap_or_default();
            let loss = link.map(|l| percent(l.loss_pct)).unwrap_or_default();
            let reply = item.row.as_ref().and_then(|r| r.reply_ms).map(millis).unwrap_or_default();
            format!("{}{ping:>9}{loss:>7}{reply:>8}", ping_line(&item.samples, end, line_width))
        };
        let tag = match (item.best, item.is_current && item.name != CURRENT) {
            (true, true) => "best, current",
            (true, false) => "best",
            (false, true) => "current",
            (false, false) => "",
        };
        let mut line = Line::from(vec![
            format!("{marker}{switch}{name}").into(),
            Span::styled(middle, line_style),
            Span::styled(format!("  {tag}"), if item.best { accent } else { muted }),
        ]);
        if here {
            line = line.bg(mix(colors.accent, colors.bg, 20));
        } else if !item.active {
            line = line.style(muted);
        }
        let row = Rect { y: list.y + (i - first) as u16, height: 1, ..list };
        frame.render_widget(line, row);
    }

    let message = message(app, items.get(selected), base, colors);
    frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: true }), note);
    let hints: Vec<Line> = hints(app)
        .iter()
        .map(|line| {
            let spans = line.iter().flat_map(|(key, does)| {
                [Span::styled(*key, accent).bold(), Span::styled(format!(" {does}  "), muted)]
            });
            Line::from_iter(spans)
        })
        .collect();
    frame.render_widget(Paragraph::new(hints), keys);
}

fn status(app: &App, report: Option<&Report>, colors: &Palette) -> (Color, String, String) {
    if let Some(progress) = app.model.progress() {
        let count = app.model.items().iter().filter(|i| i.active).count();
        let detail = if progress == 0.0 {
            "Looking up the address".into()
        } else {
            format!("{:.0}% done", progress * 100.0)
        };
        return (color(colors.accent), format!("Testing {count} DNS servers"), detail);
    }
    let Some(report) = report else {
        let detail = "Your DNS settings don't change during a test".into();
        return (color(colors.ink3), "Press Enter to test this address".into(), detail);
    };
    let dot = match report.ranking.verdict {
        Verdict::Best(_) | Verdict::KeepCurrent => colors.ok,
        Verdict::None(NoVerdict::Intercepted) => colors.warn,
        Verdict::None(NoVerdict::IpAddress)
        | Verdict::NoRealDifference { .. }
        | Verdict::ReplyOnly { .. } => colors.ink3,
        Verdict::None(_) => colors.bad,
    };
    let (title, detail) = explain(report);
    (color(dot), title, detail)
}

fn message<'a>(app: &App, selected: Option<&Item>, base: Style, colors: &Palette) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    if let Mode::Form { text, editing } = &app.mode {
        let what = if editing.is_some() { "Edit" } else { "Add" };
        let form = vec![
            format!("{what}: name, then its IPs  ").into(),
            Span::from(text.clone()).bold(),
            cursor(base),
        ];
        lines.push(Line::from(form));
    }
    if app.busy.is_some() {
        lines.push("Waiting for you to approve the Windows prompt".into());
    } else if let Some(note) = &app.note {
        lines.push(Line::styled(
            note.text.clone(),
            Style::new().fg(color(if note.bad { colors.bad } else { colors.ok })),
        ));
    } else if let (Some(item), Mode::List) = (selected, &app.mode) {
        let elsewhere = item.row.as_ref().is_some_and(|r| r.different_servers);
        let more = if elsewhere { ". Sends you to different servers (a nearby one, or a proxy)" } else { "" };
        lines.push(Line::styled(
            format!("{}{more}", item.ips.join(", ")),
            Style::new().fg(color(colors.ink3)),
        ));
    }
    lines
}

type Hint = (&'static str, &'static str);

fn hints(app: &App) -> [&'static [Hint]; 2] {
    match app.mode {
        _ if app.model.running() => [&[("Esc", "cancel"), ("q", "quit")], &[]],
        Mode::Address { .. } => [&[("Enter", "test"), ("Del", "clear"), ("Esc", "cancel")], &[]],
        Mode::Form { .. } => [&[("Enter", "save"), ("Del", "clear"), ("Esc", "cancel")], &[]],
        Mode::List => [
            &[
                ("Enter", "test"),
                ("/", "address"),
                ("g", "games"),
                ("s", "set"),
                ("r", "restore"),
                ("a", "automatic"),
                ("q", "quit"),
            ],
            &[("↑↓", "select"), ("Space", "on/off"), ("n", "add DNS"), ("e", "edit"), ("x", "remove")],
        ],
    }
}

fn lowest(item: &Item) -> Option<f64> {
    item.samples.iter().copied().flatten().reduce(f64::min)
}

/// Where the ping lines end: a round number a little past the slowest DNS.
fn scale_end(pings: impl Iterator<Item = f64>) -> f64 {
    let slowest = pings.fold(0.0, f64::max);
    (slowest * 1.05 / 100.0).ceil().max(1.0) * 100.0
}

/// A line as long as the lowest ping, then dots for the others.
fn ping_line(samples: &[Option<f64>], end: f64, width: usize) -> String {
    let mut cells = vec![' '; width];
    let places = || samples.iter().flatten().map(|ms| ((ms / end * width as f64) as usize).min(width - 1));
    for at in places() {
        cells[at] = '·';
    }
    if let Some(first) = places().min() {
        cells[..first].fill('─');
        cells[first] = '●';
    }
    cells.into_iter().collect()
}

fn fit(text: &str, width: usize) -> String {
    if text.chars().count() < width {
        return format!("{text:<width$}");
    }
    let cut: String = text.chars().take(width - 2).collect();
    cut + "… "
}

fn cursor<'a>(base: Style) -> Span<'a> {
    Span::styled(" ", base.reversed())
}

fn color(argb: u32) -> Color {
    Color::from_u32(argb & 0x00ff_ffff)
}

/// `percent` of `top` over `under`.
fn mix(top: u32, under: u32, percent: u32) -> Color {
    let channel = |shift: u32| {
        let of = |argb: u32| argb >> shift & 0xff;
        ((of(top) * percent + of(under) * (100 - percent)) / 100) as u8
    };
    Color::Rgb(channel(16), channel(8), channel(0))
}

#[cfg(test)]
mod tests {
    use dns_derby_core::settings::{Accent, palette};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::app::tests::{app, finish, row};

    fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw(f, app, &palette(Accent::Sunset, true))).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect()).collect()
    }

    #[test]
    fn shows_a_finished_test() {
        let mut app = app();
        let run = app.model.start();
        finish(&mut app, run, vec![row("Quad9", 90.0), row("Google", 20.0), row("Current", 81.0)]);
        let screen = screen(&app, 80, 24);
        let line =
            |text: &str| screen.iter().find(|l| l.contains(text)).unwrap_or_else(|| panic!("{screen:#?}"));
        assert!(line("] Google").trim_end().ends_with("best"), "{screen:#?}");
        assert!(line("] Google").contains("20 ms"));
        assert!(!line("] Quad9").contains("best"));
        assert!(line("Best for x: Google").len() > 10);
        line("61 ms lower ping");
        line("Automatic (192.168.1.1)");
        line("quit");
    }

    #[test]
    fn the_selected_row_stays_visible() {
        let mut app = app();
        app.selected = "Current".into();
        assert!(screen(&app, 80, 18).iter().any(|l| l.contains("› ") && l.contains("Current")));
        for size in [(1, 1), (20, 5), (300, 80)] {
            screen(&app, size.0, size.1);
        }
    }

    #[test]
    fn pings_past_the_scale_stay_on_it() {
        assert_eq!(scale_end([20.0, 30.0].into_iter()), 100.0);
        assert_eq!(scale_end([112.0].into_iter()), 200.0);
        let line = ping_line(&[Some(50.0), Some(500.0), None], 100.0, 10);
        assert_eq!(line, "─────●   ·");
    }
}
