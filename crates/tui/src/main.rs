//! Terminal program: runs what `App` asks for and redraws after every message.

mod app;
mod ui;

use std::error::Error;

use dns_derby_core::addresses::{AddressBook, Addresses};
use dns_derby_core::model::{Model, Network, apply_change};
use dns_derby_core::run::run_test;
use dns_derby_core::servers::{DnsServer, ServerStore, StoreError};
use dns_derby_core::settings::{Settings, Theme, palette};
use dns_derby_core::target::Target;
use dns_derby_platform as platform;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event as Input, KeyCode, MouseButton, MouseEventKind,
};
use ratatui::crossterm::execute;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::{AbortHandle, spawn_blocking};

use app::{Action, App, Msg, Note, StoreChange};

struct Stores {
    servers: ServerStore,
    addresses: AddressBook,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = platform::run_elevated_if_requested(&args) {
        std::process::exit(code);
    }
    let store = Stores { servers: ServerStore::open_default()?, addresses: AddressBook::open_default()? };
    let (servers, addresses) = store.all().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let app = App::new(Model::new(servers, Network::read(None).ok()), addresses);
    // Also puts the terminal back if the program panics.
    let mut terminal = ratatui::try_init()?;
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        restore(info);
    }));
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let result = run(&mut terminal, app, &store).await;
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    if result.is_ok() {
        // Threads may still wait for a key or the Windows prompt, and those must not keep the program open.
        std::process::exit(0);
    }
    result
}

async fn run(
    terminal: &mut ratatui::DefaultTerminal,
    mut app: App,
    store: &Stores,
) -> Result<(), Box<dyn Error>> {
    let settings = Settings::load();
    // A terminal can't say whether the system is light, and most are dark.
    let colors = palette(settings.accent, settings.theme != Theme::Light);
    let (tx, mut messages) = unbounded_channel::<Option<Msg>>();
    let keys = tx.clone();
    std::thread::spawn(move || {
        while let Ok(input) = event::read() {
            let msg = match input {
                Input::Key(key) => Some(Msg::Key(key)),
                Input::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::Down(MouseButton::Left) => Some(Msg::Click(mouse.column, mouse.row)),
                    MouseEventKind::ScrollUp => Some(Msg::Key(KeyCode::Up.into())),
                    MouseEventKind::ScrollDown => Some(Msg::Key(KeyCode::Down.into())),
                    _ => continue,
                },
                // Anything else, such as a new size, only needs a redraw.
                _ => None,
            };
            if keys.send(msg).is_err() {
                return;
            }
        }
    });

    let mut test: Option<AbortHandle> = None;
    loop {
        let mut spots = Vec::new();
        terminal.draw(|frame| spots = ui::draw(frame, &app, &colors))?;
        app.spots = spots;
        let Some(first) = messages.recv().await else { return Ok(()) };
        let mut next = Some(first);
        // Pings arrive in bursts: draw once for all that are waiting.
        while let Some(msg) = next {
            match msg.and_then(|msg| app.update(msg)) {
                None => {}
                Some(Action::Quit) => return Ok(()),
                Some(Action::Cancel) => stop(&mut test),
                Some(Action::StartTest { run, target }) => {
                    stop(&mut test);
                    if let Err(e) = store.addresses.set_last(&target) {
                        app.note = Some(Note { text: e.to_string(), bad: true });
                    }
                    let (tx, servers) = (tx.clone(), app.model.servers.clone());
                    let chosen = app.model.chosen.clone();
                    test = Some(tokio::spawn(start_test(run, target, servers, chosen, tx)).abort_handle());
                }
                Some(Action::Apply(change)) => {
                    let (tx, chosen) = (tx.clone(), app.model.chosen.clone());
                    spawn_blocking(move || {
                        let (result, network) = apply_change(&change, chosen.as_deref());
                        let _ = tx.send(Some(Msg::Changed(result, network)));
                    });
                }
                Some(Action::ReadNetwork) => {
                    let (tx, chosen) = (tx.clone(), app.model.chosen.clone());
                    spawn_blocking(move || {
                        let _ = tx.send(Some(Msg::Network(Network::read(chosen.as_deref()).ok())));
                    });
                }
                Some(Action::Save(change)) => {
                    let saved = store.save(change).map_err(|e| e.to_string());
                    app.update(Msg::Saved(saved));
                }
            }
            next = messages.try_recv().ok();
        }
    }
}

fn stop(test: &mut Option<AbortHandle>) {
    if let Some(test) = test.take() {
        test.abort();
    }
}

async fn start_test(
    run: u64,
    target: Target,
    servers: Vec<DnsServer>,
    chosen: Option<String>,
    tx: UnboundedSender<Option<Msg>>,
) {
    // The network may have changed since the last test.
    let id = chosen.clone();
    let network = spawn_blocking(move || Network::read(id.as_deref()).ok()).await.ok().flatten();
    let _ = tx.send(Some(Msg::Network(network)));
    let (events, mut received) = unbounded_channel();
    let forward = async {
        while let Some(event) = received.recv().await {
            let _ = tx.send(Some(Msg::Test { run, event }));
        }
    };
    tokio::join!(run_test(target, servers, chosen, events), forward);
}

impl Stores {
    fn all(&self) -> Result<(Vec<DnsServer>, Addresses), StoreError> {
        Ok((self.servers.all()?, self.addresses.all()?))
    }

    fn save(&self, change: StoreChange) -> Result<(Vec<DnsServer>, Addresses), StoreError> {
        match change {
            StoreChange::Enabled(name, on) => self.servers.set_enabled(&name, on)?,
            StoreChange::Add(server) => self.servers.add(server)?,
            StoreChange::Update(name, server) => self.servers.update(&name, server)?,
            StoreChange::Remove(name) => self.servers.remove(&name)?,
            StoreChange::SaveAddress { name, address } => self.addresses.put(None, &name, &address)?,
            StoreChange::RemoveAddress(name) => self.addresses.remove(&name)?,
        }
        self.all()
    }
}
