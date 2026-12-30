//! The window: shows the model and passes what the user does on to it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod instance;
mod titlebar;
mod update;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dns_derby_core::addresses::{AddressBook, Addresses, GAMES};
use dns_derby_core::model::{DnsChange, Item, Model, Network, apply_change};
use dns_derby_core::rank::Verdict;
use dns_derby_core::run::{Event, Report, run_test};
use dns_derby_core::servers::{DnsServer, ServerStore, StoreError};
use dns_derby_core::settings::{Accent, Settings, Theme as ThemeChoice, palette};
use dns_derby_core::target::parse_target;
use dns_derby_core::verdict::{explain, headline, percent};
use dns_derby_platform::{self as platform, ChangeError};
use slint::winit_030::{WinitWindowAccessor, winit::window::ResizeDirection};
use slint::{Color, ComponentHandle, Model as _, ModelRc, SharedString, VecModel};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::AbortHandle;

use update::Kind;

slint::include_modules!();

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Auto, ThemeChoice::Light, ThemeChoice::Dark];
const ACCENTS: [Accent; 5] = [Accent::Sunset, Accent::Rose, Accent::Violet, Accent::Ocean, Accent::Forest];

enum Msg {
    Test {
        run: u64,
        event: Event,
    },
    Network(Option<Network>),
    Changed(Result<(), ChangeError>, Option<Network>),
    Checked(Result<Option<String>, String>),
    /// How far a download is, and its end. The number tells a cancelled one apart.
    Loading(u64, f32),
    Loaded(u64, Result<(), String>),
}

/// What is known about a newer version. The first text is its number.
#[derive(Default)]
enum Update {
    #[default]
    Unchecked,
    Checking,
    Newest,
    Unknown(String),
    Found(String),
    Loading(String, f32),
    Broken(String, String),
}

impl Update {
    fn version(&self) -> Option<&str> {
        match self {
            Self::Found(version) | Self::Loading(version, _) | Self::Broken(version, _) => Some(version),
            _ => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Unchecked => String::new(),
            Self::Checking => "Looking for a newer version".into(),
            Self::Newest => "You have the newest version".into(),
            Self::Unknown(why) => format!("Couldn't check: {why}"),
            Self::Found(version) => format!("DNS Derby {version} is out"),
            Self::Loading(version, done) => format!("Downloading DNS Derby {version}, {:.0}%", done * 100.0),
            Self::Broken(_, why) => format!("The update failed: {why}"),
        }
    }

    fn button(&self, kind: Kind) -> &'static str {
        match self {
            Self::Found(_) | Self::Broken(..) if kind == Kind::OwnBuild => "Open download page",
            Self::Found(_) => "Install now",
            Self::Broken(..) => "Try again",
            Self::Loading(..) => "Cancel",
            _ => "Check now",
        }
    }
}

struct App {
    model: Model,
    store: ServerStore,
    book: AddressBook,
    addresses: Addresses,
    settings: Settings,
    rows: Rc<VecModel<UiRow>>,
    shortcuts: Rc<VecModel<MenuItem>>,
    adapters: Rc<VecModel<MenuItem>>,
    test: Option<AbortHandle>,
    busy: Option<DnsChange>,
    note: String,
    note_bad: bool,
    update: Update,
    /// "Later" was chosen, so don't ask again until the next start.
    later: bool,
    download: u64,
    stop_download: Arc<AtomicBool>,
    runtime: Runtime,
    tx: UnboundedSender<Msg>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = platform::run_elevated_if_requested(&args) {
        std::process::exit(code);
    }
    // After the line above: the copy that changes the DNS runs next to the window.
    // After an update the old window may still be closing, so give it a moment.
    let mut tries = if args.iter().any(|a| a == update::UPDATED) { 40 } else { 0 };
    let instance = loop {
        match instance::Instance::claim(platform::APP_NAME) {
            Some(instance) => break instance,
            None if tries > 0 => std::thread::sleep(Duration::from_millis(250)),
            None => return Ok(()),
        }
        tries -= 1;
    };
    let ui = AppWindow::new()?;
    let store = ServerStore::open_default()?;
    let (tx, mut messages) = unbounded_channel();
    let mut app = App {
        model: Model::new(Vec::new(), Network::read(None).ok()),
        store,
        book: AddressBook::open_default()?,
        addresses: Addresses::default(),
        settings: Settings::load(),
        rows: Rc::default(),
        shortcuts: Rc::default(),
        adapters: Rc::default(),
        test: None,
        busy: None,
        note: String::new(),
        note_bad: false,
        update: Update::default(),
        later: false,
        download: 0,
        stop_download: Arc::default(),
        runtime: Runtime::new()?,
        tx,
    };
    match app.store.all() {
        Ok(servers) => app.model.servers = servers,
        Err(e) => app.say(e.to_string(), true),
    }
    match app.book.all() {
        Ok(addresses) => app.addresses = addresses,
        Err(e) => app.say(e.to_string(), true),
    }
    app.look_for_update(app.settings.check_updates);
    ui.set_version(update::VERSION.into());
    ui.set_rows(ModelRc::from(app.rows.clone()));
    ui.set_shortcuts(ModelRc::from(app.shortcuts.clone()));
    ui.set_adapters(ModelRc::from(app.adapters.clone()));
    ui.set_address(app.addresses.last.as_str().into());
    let app = Rc::new(RefCell::new(app));
    app.borrow().paint(&ui);
    app.borrow().show(&ui);
    wire_window(&ui);
    wire_actions(&ui, &app);

    let weak = ui.as_weak();
    slint::spawn_local(async move {
        while let Some(first) = messages.recv().await {
            let mut app = app.borrow_mut();
            app.receive(first);
            // Pings arrive in bursts: draw once for all that are waiting.
            while let Ok(next) = messages.try_recv() {
                app.receive(next);
            }
            if let Some(ui) = weak.upgrade() {
                app.show(&ui);
            }
        }
    })?;

    ui.show()?;
    blend_soon(&ui, 40);
    let weak = ui.as_weak();
    instance.on_show(move || {
        let _ = weak.upgrade_in_event_loop(|ui| {
            ui.window().set_minimized(false);
            ui.window().with_winit_window(|w| w.focus_window());
        });
    });
    slint::run_event_loop()?;
    // The Windows prompt may still be open, and waiting for it must not keep the program alive.
    std::process::exit(0);
}

impl App {
    fn say(&mut self, text: impl Into<String>, bad: bool) {
        (self.note, self.note_bad) = (text.into(), bad);
    }

    fn receive(&mut self, msg: Msg) {
        match msg {
            Msg::Test { run, event } => self.model.event(run, event),
            Msg::Network(network) => self.model.network = network,
            Msg::Changed(result, network) => {
                // If it can't be read right now, the adapter is still known, and with it the way back.
                if network.is_some() {
                    self.model.network = network;
                }
                let Some(change) = self.busy.take() else { return };
                match result {
                    Ok(()) => self.say(self.model.changed(&change), false),
                    Err(e) => self.say(e.to_string(), e != ChangeError::Declined),
                }
            }
            Msg::Checked(Ok(Some(version))) => self.update = Update::Found(version),
            Msg::Checked(Ok(None)) => self.update = Update::Newest,
            Msg::Checked(Err(why)) => self.update = Update::Unknown(why),
            Msg::Loading(download, part) if download == self.download => {
                if let Update::Loading(_, done) = &mut self.update {
                    *done = part;
                }
            }
            Msg::Loaded(download, result) if download == self.download => {
                let Some(version) = self.update.version().map(str::to_owned) else { return };
                match result.and_then(|()| update::install().map_err(|e| e.to_string())) {
                    Ok(()) => {
                        let _ = slint::quit_event_loop();
                    }
                    Err(why) => self.update = Update::Broken(version, why),
                }
            }
            Msg::Loading(..) | Msg::Loaded(..) => {}
        }
    }

    /// Clears what the last update left behind, and then looks for a newer version if `check`.
    fn look_for_update(&mut self, check: bool) {
        if check {
            (self.update, self.later) = (Update::Checking, false);
        }
        let tx = self.tx.clone();
        self.runtime.spawn_blocking(move || {
            update::tidy();
            if check {
                let _ = tx.send(Msg::Checked(update::check()));
            }
        });
    }

    /// The update button: check, install or cancel, whichever it says.
    fn update_action(&mut self) {
        let version = match &self.update {
            Update::Checking => return,
            Update::Loading(version, _) => {
                self.stop_download.store(true, Ordering::Relaxed);
                self.download += 1;
                self.update = Update::Found(version.clone());
                return;
            }
            Update::Found(_) | Update::Broken(..) if update::kind() == Kind::OwnBuild => {
                return update::open_page();
            }
            Update::Found(version) | Update::Broken(version, _) => version.clone(),
            _ => return self.look_for_update(true),
        };
        // Installing closes the window, and a download would spoil the pings.
        if self.model.running() || self.busy.is_some() {
            return;
        }
        self.download += 1;
        self.stop_download = Arc::default();
        self.update = Update::Loading(version.clone(), 0.0);
        let (download, stop, tx) = (self.download, self.stop_download.clone(), self.tx.clone());
        self.runtime.spawn_blocking(move || {
            let result = update::fetch(&version, |part| {
                let _ = tx.send(Msg::Loading(download, part));
                !stop.load(Ordering::Relaxed)
            });
            let _ = tx.send(Msg::Loaded(download, result));
        });
    }

    /// Nothing else may start during an update. Says so if there is one.
    fn updating(&mut self) -> bool {
        let updating = matches!(self.update, Update::Loading(..));
        if updating {
            self.say("Wait for the update or cancel it first", true);
        }
        updating
    }

    fn stop_test(&mut self) {
        if let Some(test) = self.test.take() {
            test.abort();
        }
    }

    fn start_test(&mut self, address: &str) {
        self.note.clear();
        if self.updating() {
            return;
        }
        if !self.model.servers.iter().any(|s| s.enabled) {
            return self.say("Turn on at least one DNS first", true);
        }
        let target = match self.addresses.target(address) {
            Ok(target) => target,
            Err(e) => return self.say(e.to_string(), true),
        };
        if let Err(e) = self.book.set_last(&target) {
            self.say(e.to_string(), true);
        }
        self.stop_test();
        let (run, servers, tx) = (self.model.start(), self.model.servers.clone(), self.tx.clone());
        let chosen = self.model.chosen.clone();
        let task = self.runtime.spawn(async move {
            // The network may have changed since the last test.
            let id = chosen.clone();
            let read = tokio::task::spawn_blocking(move || Network::read(id.as_deref()).ok());
            let network = read.await.ok().flatten();
            let _ = tx.send(Msg::Network(network));
            let (events, mut received) = unbounded_channel();
            let forward = async {
                while let Some(event) = received.recv().await {
                    let _ = tx.send(Msg::Test { run, event });
                }
            };
            tokio::join!(run_test(target, servers, chosen, events), forward);
        });
        self.test = Some(task.abort_handle());
    }

    fn change_dns(&mut self, what: DnsChange) {
        if self.busy.is_some() {
            return;
        }
        self.note.clear();
        if self.updating() {
            return;
        }
        let change = match self.model.change(&what) {
            Ok(change) => change,
            Err(why) => return self.say(why, true),
        };
        self.busy = Some(what);
        let (tx, chosen) = (self.tx.clone(), self.model.chosen.clone());
        self.runtime.spawn_blocking(move || {
            let (result, network) = apply_change(&change, chosen.as_deref());
            let _ = tx.send(Msg::Changed(result, network));
        });
    }

    fn reload(&mut self) -> Result<(), StoreError> {
        self.model.servers = self.store.all()?;
        Ok(())
    }

    fn switch(&mut self, name: &str) {
        self.note.clear();
        let on = self.model.servers.iter().any(|s| s.name == name && s.enabled);
        if let Err(e) = self.store.set_enabled(name, !on).and_then(|()| self.reload()) {
            self.say(e.to_string(), true);
        }
    }

    /// Adds an entry, or replaces the one called `old`.
    fn save(&mut self, old: &str, server: DnsServer) -> Result<(), StoreError> {
        let name = server.name.trim().to_owned();
        if old.is_empty() {
            self.store.add(server)?;
        } else {
            self.store.update(old, server)?;
            self.model.forget(old);
        }
        self.reload()?;
        self.say(format!("{name} is {}", if old.is_empty() { "added" } else { "saved" }), false);
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<(), StoreError> {
        self.store.remove(name)?;
        self.model.forget(name);
        self.reload()?;
        self.say(format!("{name} is removed"), false);
        Ok(())
    }

    fn read_network(&self) {
        let (tx, chosen) = (self.tx.clone(), self.model.chosen.clone());
        self.runtime.spawn_blocking(move || {
            let _ = tx.send(Msg::Network(Network::read(chosen.as_deref()).ok()));
        });
    }

    /// Saves an address, or replaces the one called `old`.
    fn save_address(&mut self, old: &str, name: &str, address: &str) -> Result<(), StoreError> {
        self.book.put(Some(old).filter(|old| !old.is_empty()), name, address)?;
        self.addresses = self.book.all()?;
        self.say(format!("{} is saved", name.trim()), false);
        Ok(())
    }

    fn remove_address(&mut self, name: &str) -> Result<(), StoreError> {
        self.book.remove(name)?;
        self.addresses = self.book.all()?;
        self.say(format!("{name} is removed"), false);
        Ok(())
    }

    fn show(&self, ui: &AppWindow) {
        let report = self.model.report();
        let (heading, detail) = words(&self.model, report.as_ref());
        ui.set_heading(heading.into());
        ui.set_detail(detail.into());
        let winner = match report.as_ref().map(|r| (r, r.ranking.verdict)) {
            Some((r, Verdict::Best(i) | Verdict::NoRealDifference { quickest: i })) => {
                r.rows[i].name.as_str()
            }
            _ => "",
        };
        ui.set_winner(winner.into());
        ui.set_winner_is_better(matches!(report.as_ref().map(|r| r.ranking.verdict), Some(Verdict::Best(_))));
        ui.set_testing(self.model.running());
        ui.set_progress(self.model.progress().unwrap_or_default());
        let on = self.model.servers.iter().filter(|s| s.enabled).count();
        ui.set_count(format!("{on} of {} on", self.model.servers.len()).into());
        ui.set_note(self.note.as_str().into());
        ui.set_note_bad(self.note_bad);
        ui.set_busy(self.busy.is_some());
        ui.set_update_text(self.update.text().into());
        ui.set_update_button(self.update.button(update::kind()).into());
        ui.set_update_offered(self.update.version().is_some());
        ui.set_update_loading(matches!(self.update, Update::Loading(..)));
        ui.set_update_later(self.later);
        ui.set_check_updates(self.settings.check_updates);
        let network = self.model.network.as_ref();
        ui.set_adapter(network.map(|n| n.adapter.name.as_str()).unwrap_or_default().into());
        update(&self.adapters, network.map(adapter_items).unwrap_or_default());
        let address = ui.get_address();
        ui.set_shortcut(self.addresses.name_of(&address).unwrap_or_default().into());
        update(&self.shortcuts, shortcut_items(&self.addresses, &address));
        ui.set_in_use(self.model.in_use_text().into());
        ui.set_can_restore(network.is_some_and(|n| n.can_restore));
        ui.set_can_automate(network.is_some_and(|n| n.by_hand));
        update(&self.rows, to_rows(&self.model));
    }

    /// Applies the theme and accent.
    fn paint(&self, ui: &AppWindow) {
        let dark = self.is_dark(ui);
        let p = palette(self.settings.accent, dark);
        let theme = ui.global::<Theme>();
        let c = Color::from_argb_encoded;
        theme.set_dark(dark);
        theme.set_bg(c(p.bg));
        theme.set_raised(c(p.raised));
        theme.set_ink(c(p.ink));
        theme.set_ink2(c(p.ink2));
        theme.set_ink3(c(p.ink3));
        theme.set_hover(c(p.hover));
        theme.set_press(c(p.press));
        theme.set_accent(c(p.accent));
        theme.set_on_accent(c(p.on_accent));
        theme.set_button(c(p.button));
        theme.set_on_button(c(p.on_button));
        theme.set_ok(c(p.ok));
        theme.set_bad(c(p.bad));
        let place = THEMES.iter().position(|t| *t == self.settings.theme);
        ui.set_theme(place.unwrap_or_default() as i32);
        let place = ACCENTS.iter().position(|a| *a == self.settings.accent);
        ui.set_accent(place.unwrap_or_default() as i32);
        titlebar::blend(ui.window(), c(p.bg), c(p.ink));
    }

    fn is_dark(&self, ui: &AppWindow) -> bool {
        match self.settings.theme {
            ThemeChoice::Auto => ui.get_system_dark(),
            theme => theme == ThemeChoice::Dark,
        }
    }

    fn restyle(&mut self, ui: &AppWindow, settings: Settings) {
        self.settings = settings;
        self.paint(ui);
        if let Err(e) = settings.save() {
            self.say(format!("Couldn't save the settings: {e}"), true);
            self.show(ui);
        }
    }
}

/// The heading and the line below it.
fn words(model: &Model, report: Option<&Report>) -> (String, String) {
    if let Some(progress) = model.progress() {
        let count = model.items().iter().filter(|i| i.active).count();
        let detail = match progress {
            0.0 => "Looking up the address".into(),
            done => format!("{:.0}% done", done * 100.0),
        };
        return (format!("Testing {count} DNS servers"), detail);
    }
    let Some(report) = report else {
        return (
            "Find the best DNS for any address".into(),
            "Your DNS settings don't change during a test".into(),
        );
    };
    let (title, detail) = explain(report);
    // The heading already says these.
    let detail = match report.ranking.verdict {
        Verdict::KeepCurrent | Verdict::NoRealDifference { .. } => detail,
        _ if detail.is_empty() => title,
        Verdict::Best(_) => detail,
        _ => format!("{title}. {detail}"),
    };
    (headline(report), detail)
}

fn to_rows(model: &Model) -> Vec<UiRow> {
    let report = model.report();
    model.items().iter().map(|item| to_row(item, report.as_ref(), model.running())).collect()
}

fn to_row(item: &Item, report: Option<&Report>, testing: bool) -> UiRow {
    let link = item.row.as_ref().zip(report).and_then(|(row, report)| report.link(row));
    let problem = item.row.as_ref().and_then(|r| r.answer.problem());
    let detail = if !item.active {
        "Off, skipped in tests".into()
    } else if testing {
        match item.samples.len() {
            0 => "Looking up".into(),
            n => format!("{n} pings"),
        }
    } else if let Some(problem) = problem {
        problem[..1].to_uppercase() + &problem[1..]
    } else if let Some(row) = &item.row {
        let reply =
            row.reply_ms.map_or("can't measure replies".into(), |ms| format!("replies in {ms:.0} ms"));
        let loss = link.map_or("Ping: can't measure".into(), |l| format!("{} loss", percent(l.loss_pct)));
        format!("{loss}, {reply}")
    } else if report.is_some_and(|r| !r.rows.is_empty()) {
        "Not tested yet".into()
    } else {
        item.ips[0].clone()
    };
    let tag = match (item.best, item.is_current) {
        (true, true) => "Best, current",
        (true, false) => "Best",
        (false, true) if item.switch.is_some() => "Current",
        _ => "",
    };
    let elsewhere = item.row.as_ref().is_some_and(|r| r.different_servers);
    let note = if elsewhere { ". Sends you to different servers (a nearby one, or a proxy)" } else { "" };
    UiRow {
        name: item.name.as_str().into(),
        ips: format!("{}{note}", item.ips.join(", ")).into(),
        tag: tag.into(),
        detail: detail.into(),
        ms: link
            .filter(|_| problem.is_none())
            .map(|l| format!("{:.0}", l.latency_ms))
            .unwrap_or_default()
            .into(),
        listed: item.switch.is_some(),
        on: item.switch == Some(true),
        active: item.active,
        own: item.own,
        current: item.is_current,
        best: item.best,
        faked: report.is_some_and(|r| r.interception.is_some()),
    }
}

/// The address menu: the user's own first, then the games.
fn shortcut_items(addresses: &Addresses, address: &str) -> Vec<MenuItem> {
    let title = |text: &str| MenuItem { text: text.into(), title: true, ..MenuItem::default() };
    let item = |text: &str, name: &str, value: &str| MenuItem {
        text: text.into(),
        label: name.into(),
        value: value.into(),
        ..MenuItem::default()
    };
    let mut items = vec![title("Saved")];
    for saved in &addresses.saved {
        items.push(MenuItem { editable: true, ..item(&saved.name, &saved.name, &saved.address) });
    }
    if addresses.name_of(address).is_none() && parse_target(address).is_ok() {
        items.push(item("Save this address", "Save this address", ""));
    }
    if items.len() == 1 {
        items.clear();
    }
    items.push(title("Fortnite"));
    let (fortnite, others): (Vec<_>, Vec<_>) = GAMES.iter().partition(|g| g.name.starts_with("Fortnite "));
    items.extend(fortnite.iter().map(|g| item(&g.name["Fortnite ".len()..], g.name, g.address)));
    items.push(title("Other games"));
    items.extend(others.iter().map(|g| item(g.name, g.name, g.address)));
    items
}

fn adapter_items(network: &Network) -> Vec<MenuItem> {
    let item = |a: &platform::Adapter| MenuItem {
        text: a.name.as_str().into(),
        label: a.name.as_str().into(),
        value: a.id.as_str().into(),
        chosen: a.id == network.adapter.id,
        ..MenuItem::default()
    };
    network.adapters.iter().map(item).collect()
}

/// Changes only the rows that differ, so the others keep the keyboard focus and mouse.
fn update<T: Clone + PartialEq + 'static>(shown: &VecModel<T>, rows: Vec<T>) {
    while shown.row_count() > rows.len() {
        shown.remove(shown.row_count() - 1);
    }
    for (i, row) in rows.into_iter().enumerate() {
        match shown.row_data(i) {
            Some(old) if old == row => {}
            Some(_) => shown.set_row_data(i, row),
            None => shown.push(row),
        }
    }
}

fn wire_actions(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    /// A callback that changes the app and then shows it.
    macro_rules! on {
        ($set:ident, |$app:ident, $ui:ident $(, $arg:ident)*| $body:expr) => {{
            let (weak, state) = (ui.as_weak(), app.clone());
            ui.$set(move |$($arg),*| {
                let $ui = weak.unwrap();
                #[allow(unused_mut)]
                let mut $app = state.borrow_mut();
                $body;
                $app.show(&$ui);
            });
        }};
    }
    on!(on_test, |app, ui| app.start_test(&ui.get_address()));
    on!(on_cancel, |app, _ui| {
        app.stop_test();
        app.model.cancel();
    });
    on!(on_use, |app, _ui, name| app.change_dns(DnsChange::Use(name.into())));
    on!(on_restore, |app, _ui| app.change_dns(DnsChange::Restore));
    on!(on_automate, |app, _ui| app.change_dns(DnsChange::Automatic));
    on!(on_update_action, |app, _ui| app.update_action());
    on!(on_postpone_update, |app, _ui| app.later = true);
    on!(on_flip_check_updates, |app, ui| {
        let settings = Settings { check_updates: !app.settings.check_updates, ..app.settings };
        app.restyle(&ui, settings);
    });
    on!(on_switched, |app, _ui, name| app.switch(&name));
    on!(on_edit, |app, ui, name| match app.model.editable(&name) {
        Ok(()) => open_dialog(&ui, app.model.servers.iter().find(|s| s.name == name.as_str())),
        Err(why) => app.say(why, true),
    });
    on!(on_look_for_adapters, |app, _ui| app.read_network());
    on!(on_pick_adapter, |app, _ui, id| {
        app.model.chosen = Some(id.into());
        app.read_network();
    });
    on!(on_address_edited, |app, _ui| {});
    on!(on_pick_address, |app, ui, address| {
        if address.is_empty() {
            open_address_dialog(&ui, "", &ui.get_address());
        } else {
            ui.set_address(address.clone());
            app.start_test(&address);
        }
    });
    on!(on_edit_address, |app, ui, name| {
        open_address_dialog(&ui, &name, app.addresses.address_of(&name).unwrap_or_default());
    });
    on!(on_save, |app, ui| {
        if ui.get_dialog_is_address() {
            let saved = app.save_address(&ui.get_editing(), &ui.get_dialog_name(), &ui.get_dialog_a());
            close_dialog(&ui, saved);
            return app.show(&ui);
        }
        let ips = [ui.get_dialog_a(), ui.get_dialog_b(), ui.get_dialog_c(), ui.get_dialog_d()];
        let server = DnsServer::typed(&ui.get_dialog_name(), ips.iter().map(SharedString::as_str));
        close_dialog(&ui, server.and_then(|server| app.save(&ui.get_editing(), server)));
    });
    on!(on_remove, |app, ui| {
        let name = ui.get_editing();
        let removed = if ui.get_dialog_is_address() { app.remove_address(&name) } else { app.remove(&name) };
        close_dialog(&ui, removed);
    });

    let weak = ui.as_weak();
    ui.on_add(move || open_dialog(&weak.unwrap(), None));

    let (weak, state) = (ui.as_weak(), app.clone());
    ui.on_flip_theme(move || {
        let (ui, mut app) = (weak.unwrap(), state.borrow_mut());
        let theme = if app.is_dark(&ui) { ThemeChoice::Light } else { ThemeChoice::Dark };
        let settings = Settings { theme, ..app.settings };
        app.restyle(&ui, settings);
    });
    let (weak, state) = (ui.as_weak(), app.clone());
    ui.on_pick_theme(move |i| {
        let mut app = state.borrow_mut();
        let settings = Settings { theme: THEMES[i as usize], ..app.settings };
        app.restyle(&weak.unwrap(), settings);
    });
    let (weak, state) = (ui.as_weak(), app.clone());
    ui.on_pick_accent(move |i| {
        let mut app = state.borrow_mut();
        let settings = Settings { accent: ACCENTS[i as usize], ..app.settings };
        app.restyle(&weak.unwrap(), settings);
    });
    let (weak, state) = (ui.as_weak(), app.clone());
    ui.on_system_theme_changed(move || state.borrow().paint(&weak.unwrap()));
}

fn open_dialog(ui: &AppWindow, server: Option<&DnsServer>) {
    let v4 = |i: usize| server.and_then(|s| s.v4.get(i)).map(ToString::to_string).unwrap_or_default();
    let v6 = |i: usize| server.and_then(|s| s.v6.get(i)).map(ToString::to_string).unwrap_or_default();
    let name = server.map(|s| s.name.as_str()).unwrap_or_default();
    ui.set_editing(name.into());
    ui.set_dialog_name(name.into());
    ui.set_dialog_a(v4(0).into());
    ui.set_dialog_b(v4(1).into());
    ui.set_dialog_c(v6(0).into());
    ui.set_dialog_d(v6(1).into());
    ui.set_dialog_error("".into());
    ui.set_dialog_is_address(false);
    ui.set_dialog_open(true);
}

/// `name` is empty for a new one.
fn open_address_dialog(ui: &AppWindow, name: &str, address: &str) {
    ui.set_editing(name.into());
    ui.set_dialog_name(name.into());
    ui.set_dialog_a(address.into());
    ui.set_dialog_error("".into());
    ui.set_dialog_is_address(true);
    ui.set_dialog_open(true);
}

fn close_dialog(ui: &AppWindow, result: Result<(), StoreError>) {
    match result {
        Ok(()) => ui.set_dialog_open(false),
        Err(e) => ui.set_dialog_error(e.to_string().into()),
    }
}

/// Title bar buttons, dragging and edge resizing for the frameless window.
fn wire_window(ui: &AppWindow) {
    let weak = ui.as_weak();
    let last_press = Cell::new(None::<Instant>);
    ui.on_drag(move || {
        let ui = weak.unwrap();
        // shortcut: fixed 500 ms double-click time, read the system's if someone needs a slower one.
        let double = last_press.get().is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        last_press.set(if double { None } else { Some(Instant::now()) });
        if double {
            ui.window().set_maximized(!ui.window().is_maximized());
        } else {
            ui.window().with_winit_window(|w| w.drag_window());
        }
    });
    let weak = ui.as_weak();
    ui.on_resize(move |edge| {
        let direction = match edge.as_str() {
            "n" => ResizeDirection::North,
            "s" => ResizeDirection::South,
            "w" => ResizeDirection::West,
            "e" => ResizeDirection::East,
            "nw" => ResizeDirection::NorthWest,
            "ne" => ResizeDirection::NorthEast,
            "sw" => ResizeDirection::SouthWest,
            _ => ResizeDirection::SouthEast,
        };
        weak.unwrap().window().with_winit_window(|w| w.drag_resize_window(direction));
    });
    let weak = ui.as_weak();
    ui.on_minimize(move || weak.unwrap().window().set_minimized(true));
    ui.on_close_window(|| {
        let _ = slint::quit_event_loop();
    });
}

/// The native window appears a moment after `show()`, so try until it is there.
fn blend_soon(ui: &AppWindow, tries: u32) {
    let theme = ui.global::<Theme>();
    if !titlebar::blend(ui.window(), theme.get_bg(), theme.get_ink()) && tries > 0 {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(50), move || {
            if let Some(ui) = weak.upgrade() {
                blend_soon(&ui, tries - 1);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use dns_derby_core::addresses::Saved;
    use dns_derby_core::rank::{Answer, Link, Row, rank};
    use dns_derby_core::run::{Event, Report};
    use dns_derby_core::servers::builtin;

    use super::*;

    fn row(name: &str, answer: Answer, ping: Option<f64>) -> Row {
        Row {
            name: name.into(),
            is_current: false,
            answer,
            ips: vec![],
            reply_ms: Some(12.4),
            lookup_fail_pct: 0.0,
            ping: ping.map(|latency_ms| Link { loss_pct: 0.0, latency_ms }),
            tcp: None,
            different_servers: false,
            samples: vec![],
        }
    }
    fn tested(rows: Vec<Row>) -> Vec<UiRow> {
        let mut model = Model::new(builtin(), None);
        let run = model.start();
        let ranking = rank(&rows, false);
        let report = Report {
            target: "x".into(),
            rows,
            ranking,
            interception: None,
            through_tunnel: false,
            ip_link: None,
        };
        model.event(run, Event::Finished(report));
        model.servers[4].enabled = false;
        to_rows(&model)
    }

    #[test]
    fn rows_follow_the_ranking() {
        let rows = tested(vec![
            row("Quad9", Answer::NoReply, None),
            row("Cloudflare", Answer::Ok, Some(90.0)),
            row("Google", Answer::Ok, Some(48.4)),
        ]);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Google", "Cloudflare", "Quad9", "OpenDNS", "AdGuard"]);
        assert_eq!((rows[0].tag.as_str(), rows[0].ms.as_str()), ("Best", "48"));
        assert_eq!(rows[0].detail, "0% loss, replies in 12 ms");
        assert_eq!((rows[2].ms.as_str(), rows[2].detail.as_str()), ("", "No reply"));
        assert_eq!(rows[3].detail, "Not tested yet");
        assert_eq!(rows[4].detail, "Off, skipped in tests");
    }

    #[test]
    fn the_address_menu_starts_with_saved_ones() {
        let texts = |items: Vec<MenuItem>| items.iter().map(|i| i.text.to_string()).collect::<Vec<_>>();
        let mut addresses = Addresses::default();
        assert_eq!(texts(shortcut_items(&addresses, ""))[..2], ["Fortnite", "EU"]);
        assert_eq!(
            texts(shortcut_items(&addresses, "example.com"))[..3],
            ["Saved", "Save this address", "Fortnite"]
        );
        addresses.saved.push(Saved { name: "Home".into(), address: "example.com".into() });
        assert_eq!(texts(shortcut_items(&addresses, "example.com"))[..3], ["Saved", "Home", "Fortnite"]);
        assert!(shortcut_items(&addresses, "").iter().all(|i| i.title == i.value.is_empty()));
    }

    #[test]
    fn missing_values_are_said() {
        let rows = tested(vec![row("Google", Answer::Ok, None)]);
        assert!(rows[0].detail.contains("can't measure") && rows[0].ms.is_empty());
    }
}
