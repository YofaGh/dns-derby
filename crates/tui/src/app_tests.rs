use dns_derby_core::rank::{Answer, Link, Row, rank};
use dns_derby_core::run::Report;
use dns_derby_core::servers::builtin;
use dns_derby_platform::Adapter;
use ratatui::crossterm::event::KeyModifiers;

use super::*;

pub fn app() -> App {
    let network = Network {
        adapter: Adapter { id: "{1}".into(), name: "Wi-Fi".into(), index: 1, is_tunnel: false },
        effective: vec!["192.168.1.1".parse().unwrap()],
        by_hand: false,
        tunnel: false,
        can_restore: true,
        adapters: vec![],
    };
    let mut servers = builtin();
    servers.push(DnsServer::typed("Mine", ["5.5.5.5"]).unwrap());
    let addresses = Addresses { last: "x.com".into(), saved: vec![] };
    App::new(Model::new(servers, Some(network)), addresses)
}

pub fn row(name: &str, ping: f64) -> Row {
    Row {
        name: name.into(),
        is_current: false,
        answer: Answer::Ok,
        ips: vec![],
        reply_ms: Some(12.0),
        lookup_fail_pct: 0.0,
        ping: Some(Link { loss_pct: 0.0, latency_ms: ping }),
        tcp: None,
        different_servers: false,
        samples: vec![Some(ping), Some(ping + 9.0), None],
    }
}

pub fn finish(app: &mut App, run: u64, rows: Vec<Row>) {
    let ranking = rank(&rows, false);
    let report = Report {
        target: "x".into(),
        rows,
        ranking,
        interception: None,
        through_tunnel: false,
        ip_link: None,
    };
    app.update(Msg::Test { run, event: Event::Finished(report) });
}

fn key(app: &mut App, code: KeyCode) -> Option<Action> {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}
fn typed(app: &mut App, text: &str) -> Vec<Action> {
    text.chars().filter_map(|c| key(app, KeyCode::Char(c))).collect()
}
fn select(app: &mut App, name: &str) {
    app.selected = name.into();
}
fn address(app: &mut App, text: &str) {
    typed(app, "/");
    key(app, KeyCode::Delete);
    typed(app, text);
}

#[test]
fn enter_tests_a_valid_address_only() {
    let mut a = app();
    address(&mut a, "Example.com");
    let Some(Action::StartTest { target, .. }) = key(&mut a, KeyCode::Enter) else { panic!("no test") };
    assert_eq!(target, parse_target("example.com").unwrap());

    let mut a = app();
    address(&mut a, "two words");
    assert_eq!(key(&mut a, KeyCode::Enter), None);
    assert!(a.note.is_some_and(|n| n.bad));
}

#[test]
fn late_events_ignored() {
    let mut a = app();
    let start = |a: &mut App| match key(a, KeyCode::Enter) {
        Some(Action::StartTest { run, .. }) => run,
        other => panic!("{other:?}"),
    };
    let first = start(&mut a);
    assert_eq!(key(&mut a, KeyCode::Esc), Some(Action::Cancel));
    let second = start(&mut a);
    finish(&mut a, first, vec![row("Google", 1.0)]);
    assert!(a.model.running() && a.model.report().is_none());
    finish(&mut a, second, vec![row("Google", 1.0)]);
    assert!(a.model.report().is_some());
}

#[test]
fn keys_change_the_dns() {
    let mut a = app();
    select(&mut a, "Google");
    assert!(matches!(key(&mut a, KeyCode::Char('s')), Some(Action::Apply(Change::Set { .. }))));
    assert_eq!(key(&mut a, KeyCode::Char('a')), None, "one change at a time");
    a.update(Msg::Changed(Err(ChangeError::Declined), None));
    let note = a.note.clone().unwrap();
    assert!(note.text.contains("Cancelled") && !note.bad);
    assert!(matches!(key(&mut a, KeyCode::Char('r')), Some(Action::Apply(Change::Restore { .. }))));
    a.update(Msg::Changed(Err(ChangeError::RolledBack), None));
    assert!(a.note.as_ref().unwrap().bad);
    assert!(matches!(key(&mut a, KeyCode::Char('a')), Some(Action::Apply(Change::Automatic { .. }))));
}

#[test]
fn typing_never_triggers_actions() {
    let mut a = app();
    address(&mut a, "");
    assert_eq!(typed(&mut a, "sraqxen g"), []);
    assert_eq!(a.address, "sraqxen g");
    let before = app().address;
    key(&mut a, KeyCode::Esc);
    assert_eq!(a.address, before);
}

#[test]
fn releases_and_shortcuts_are_not_typing() {
    let mut a = app();
    let mut release = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;
    assert_eq!(a.update(Msg::Key(release)), None);
    assert_eq!(a.update(Msg::Key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))), None);
    typed(&mut a, "/");
    let quit = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(a.update(Msg::Key(quit)), Some(Action::Quit));
}

#[test]
fn space_switches_a_dns() {
    let mut a = app();
    select(&mut a, "Google");
    let off = Action::Save(StoreChange::Enabled("Google".into(), false));
    assert_eq!(key(&mut a, KeyCode::Char(' ')), Some(off));
    select(&mut a, "Current");
    assert_eq!(key(&mut a, KeyCode::Char(' ')), None);
}

#[test]
fn adds_edits_and_removes() {
    let mut a = app();
    typed(&mut a, "n");
    typed(&mut a, "My DNS 7.7.7.7 2606::1");
    let new = DnsServer::typed("My DNS", ["7.7.7.7", "2606::1"]).unwrap();
    assert_eq!(key(&mut a, KeyCode::Enter), Some(Action::Save(StoreChange::Add(new))));
    a.update(Msg::Saved(Err("A DNS with this name already exists".into())));
    assert!(a.note.as_ref().unwrap().bad);
    assert!(matches!(&a.mode, Mode::Form { text, .. } if text.starts_with("My DNS")), "the text is kept");
    a.update(Msg::Saved(Ok((builtin(), Addresses::default()))));
    assert!(matches!(a.mode, Mode::List));

    let mut a = app();
    select(&mut a, "Mine");
    typed(&mut a, "e");
    typed(&mut a, "5");
    let edited = DnsServer::typed("Mine", ["5.5.5.55"]).unwrap();
    assert_eq!(key(&mut a, KeyCode::Enter), Some(Action::Save(StoreChange::Update("Mine".into(), edited))));

    let mut a = app();
    select(&mut a, "Mine");
    assert_eq!(key(&mut a, KeyCode::Char('x')), Some(Action::Save(StoreChange::Remove("Mine".into()))));
}

#[test]
fn a_bad_ip_is_not_saved() {
    let mut a = app();
    typed(&mut a, "n");
    typed(&mut a, "My DNS 7.7.7");
    assert_eq!(key(&mut a, KeyCode::Enter), None);
    assert!(a.note.unwrap().text.contains("7.7.7"));
}

#[test]
fn protected_entries_stay() {
    let mut a = app();
    for k in ['e', 'x'] {
        select(&mut a, "Google");
        assert_eq!(key(&mut a, KeyCode::Char(k)), None);
        assert!(a.note.take().unwrap().bad);
        select(&mut a, "Mine");
        a.model.network.as_mut().unwrap().effective = vec!["5.5.5.5".parse().unwrap()];
        assert_eq!(key(&mut a, KeyCode::Char(k)), None);
        assert!(a.note.take().unwrap().text.contains("in use"));
    }
}

#[test]
fn needs_one_dns_switched_on() {
    let mut a = app();
    a.model.servers.iter_mut().for_each(|s| s.enabled = false);
    assert_eq!(key(&mut a, KeyCode::Enter), None);
    assert_eq!(a.note.unwrap().text, "Turn on at least one DNS first");
}

fn click(app: &mut App, hit: Hit) -> Option<Action> {
    app.spots = vec![(Rect::new(0, 0, 80, 1), Hit::Key(KeyCode::Char('q'))), (Rect::new(5, 0, 3, 1), hit)];
    app.update(Msg::Click(6, 0))
}

#[test]
fn a_click_does_what_is_on_top_there() {
    let mut a = app();
    assert_eq!(click(&mut a, Hit::Select("Google".into())), None);
    assert_eq!(a.selected, "Google");
    let off = Action::Save(StoreChange::Enabled("Quad9".into(), false));
    assert_eq!(click(&mut a, Hit::Switch("Quad9".into())), Some(off));
    assert_eq!(a.selected, "Quad9");
    assert!(matches!(click(&mut a, Hit::Key(KeyCode::Enter)), Some(Action::StartTest { .. })));
    a.spots = vec![(Rect::new(0, 0, 5, 1), Hit::Key(KeyCode::Char('q')))];
    assert_eq!(a.update(Msg::Click(5, 0)), None, "next to it");
}

#[test]
fn a_fast_second_click_does_not_hit_what_was_there() {
    let mut a = app();
    click(&mut a, Hit::Key(KeyCode::Char('/')));
    a.update(Msg::Click(6, 0));
    assert_eq!(a.address, "x.com");
}

#[test]
fn an_empty_address_asks_for_one() {
    let mut a = app();
    a.address.clear();
    assert_eq!(key(&mut a, KeyCode::Enter), None);
    assert!(matches!(a.mode, Mode::Address { .. }) && a.note.is_none());
}

#[test]
fn bookmarks_an_address() {
    let mut a = app();
    typed(&mut a, "b");
    typed(&mut a, "My site");
    let save = StoreChange::SaveAddress { name: "My site".into(), address: "x.com".into() };
    assert_eq!(key(&mut a, KeyCode::Enter), Some(Action::Save(save)));
    let saved = vec![dns_derby_core::addresses::Saved { name: "My site".into(), address: "x.com".into() }];
    a.update(Msg::Saved(Ok((builtin(), Addresses { last: String::new(), saved }))));
    assert!(matches!(a.mode, Mode::List) && a.note.as_ref().unwrap().text == "My site is saved");
    assert_eq!(typed(&mut a, "b"), [Action::Save(StoreChange::RemoveAddress("My site".into()))]);

    typed(&mut a, "g");
    assert_eq!(typed(&mut a, "b"), [], "a game is there already");
    assert!(matches!(a.mode, Mode::List) && a.note.is_some());
    a.address = "two words".into();
    typed(&mut a, "b");
    assert!(matches!(a.mode, Mode::List) && a.note.unwrap().bad);
}

#[test]
fn goes_through_the_adapters() {
    let mut a = app();
    assert_eq!(typed(&mut a, "c"), [Action::ReadNetwork]);
    assert!(a.note.is_some() && a.model.chosen.is_none());
    let network = a.model.network.as_mut().unwrap();
    let vpn = Adapter { id: "{2}".into(), name: "VPN".into(), index: 2, is_tunnel: true };
    network.adapters = vec![vpn, network.adapter.clone()];
    assert_eq!(typed(&mut a, "c"), [Action::ReadNetwork]);
    assert_eq!(a.model.chosen.as_deref(), Some("{2}"));
    a.busy = Some(DnsChange::Automatic);
    assert_eq!(typed(&mut a, "c"), [], "not during a change");
}
