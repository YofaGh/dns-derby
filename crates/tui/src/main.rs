//! Terminal program: runs what `App` asks for and redraws after every message.

mod app;
mod ui;

use std::error::Error;

use dns_derby_core::model::{Model, Network, apply_change};
use dns_derby_core::run::run_test;
use dns_derby_core::servers::{ServerStore, StoreError};
use dns_derby_core::settings::{Settings, Theme, palette};
use dns_derby_platform as platform;
use ratatui::crossterm::event::{self, Event as Input};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::{AbortHandle, spawn_blocking};

use app::{Action, App, Msg, StoreChange};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = platform::run_elevated_if_requested(&args) {
        std::process::exit(code);
    }
    let store = ServerStore::open_default()?;
    let servers = store.all().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let app = App::new(Model::new(servers, Network::read().ok()));
    // Also puts the terminal back if the program panics.
    let mut terminal = ratatui::try_init()?;
    let result = run(&mut terminal, app, &store).await;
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
    store: &ServerStore,
) -> Result<(), Box<dyn Error>> {
    let settings = Settings::load();
    // A terminal can't say whether the system is light, and most are dark.
    let colors = palette(settings.accent, settings.theme != Theme::Light);
    let (tx, mut messages) = unbounded_channel::<Option<Msg>>();
    let keys = tx.clone();
    std::thread::spawn(move || {
        while let Ok(input) = event::read() {
            // Anything else, such as a new size, only needs a redraw.
            let msg = if let Input::Key(key) = input { Some(Msg::Key(key)) } else { None };
            if keys.send(msg).is_err() {
                return;
            }
        }
    });

    let mut test: Option<AbortHandle> = None;
    loop {
        terminal.draw(|frame| ui::draw(frame, &app, &colors))?;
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
                    let (tx, servers) = (tx.clone(), app.model.servers.clone());
                    test = Some(tokio::spawn(start_test(run, target, servers, tx)).abort_handle());
                }
                Some(Action::Apply(change)) => {
                    let tx = tx.clone();
                    spawn_blocking(move || {
                        let (result, network) = apply_change(&change);
                        let _ = tx.send(Some(Msg::Changed(result, network)));
                    });
                }
                Some(Action::Save(change)) => {
                    let saved = save(store, change).map_err(|e| e.to_string());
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
    target: dns_derby_core::target::Target,
    servers: Vec<dns_derby_core::servers::DnsServer>,
    tx: UnboundedSender<Option<Msg>>,
) {
    // The network may have changed since the last test.
    let network = spawn_blocking(|| Network::read().ok()).await.ok().flatten();
    let _ = tx.send(Some(Msg::Network(network)));
    let (events, mut received) = unbounded_channel();
    let forward = async {
        while let Some(event) = received.recv().await {
            let _ = tx.send(Some(Msg::Test { run, event }));
        }
    };
    tokio::join!(run_test(target, servers, events), forward);
}

fn save(
    store: &ServerStore,
    change: StoreChange,
) -> Result<Vec<dns_derby_core::servers::DnsServer>, StoreError> {
    match change {
        StoreChange::Enabled(name, on) => store.set_enabled(&name, on)?,
        StoreChange::Add(server) => store.add(server)?,
        StoreChange::Update(name, server) => store.update(&name, server)?,
        StoreChange::Remove(name) => store.remove(&name)?,
    }
    store.all()
}
