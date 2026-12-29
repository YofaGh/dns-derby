//! What each key and each result does. No drawing and no side effects, so it can be tested.

use dns_derby_core::model::{DnsChange, Model, Network};
use dns_derby_core::run::Event;
use dns_derby_core::servers::{DnsServer, presets};
use dns_derby_core::target::{Target, parse_target};
use dns_derby_platform::{Change, ChangeError};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

pub enum Msg {
    Key(KeyEvent),
    Test {
        run: u64,
        event: Event,
    },
    Network(Option<Network>),
    /// The result of `Action::Apply` and the network after it.
    Changed(Result<(), ChangeError>, Option<Network>),
    /// The new list after `Action::Save`, or why it wasn't saved.
    Saved(Result<Vec<DnsServer>, String>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    StartTest { run: u64, target: Target },
    Cancel,
    Apply(Change),
    Save(StoreChange),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreChange {
    Enabled(String, bool),
    Add(DnsServer),
    Update(String, DnsServer),
    Remove(String),
}

#[derive(Debug, Clone)]
pub struct Note {
    pub text: String,
    pub bad: bool,
}

#[derive(Debug)]
pub enum Mode {
    List,
    /// Typing the address. `before` comes back on Esc.
    Address {
        before: String,
    },
    /// Typing a name and IPs. `editing` is the entry's name before the change.
    Form {
        text: String,
        editing: Option<String>,
    },
}

pub struct App {
    pub model: Model,
    pub address: String,
    pub mode: Mode,
    /// Name of the selected DNS, because the order changes.
    pub selected: String,
    pub note: Option<Note>,
    pub busy: Option<DnsChange>,
    saving: Option<StoreChange>,
}

impl App {
    pub fn new(model: Model) -> Self {
        let selected = model.items().first().map(|i| i.name.clone()).unwrap_or_default();
        Self {
            model,
            address: presets()[0].1.into(),
            mode: Mode::List,
            selected,
            note: None,
            busy: None,
            saving: None,
        }
    }

    pub fn update(&mut self, msg: Msg) -> Option<Action> {
        match msg {
            Msg::Key(key) => return self.key(key),
            Msg::Test { run, event } => {
                let was_running = self.model.running();
                self.model.event(run, event);
                if was_running && !self.model.running() {
                    self.selected = self.model.items().first().map(|i| i.name.clone()).unwrap_or_default();
                }
            }
            Msg::Network(network) => self.model.network = network,
            Msg::Changed(result, network) => {
                // If it can't be read right now, the adapter is still known, and with it the way back.
                if network.is_some() {
                    self.model.network = network;
                }
                let change = self.busy.take()?;
                match result {
                    Ok(()) => self.say(self.model.changed(&change), false),
                    Err(e) => self.say(e.to_string(), e != ChangeError::Declined),
                }
            }
            Msg::Saved(result) => self.saved(result),
        }
        None
    }

    fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.note = Some(Note { text: text.into(), bad });
    }

    fn key(&mut self, key: KeyEvent) -> Option<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if ctrl && key.code == KeyCode::Char('c') {
            return Some(Action::Quit);
        }
        // AltGr, which types characters such as @ on some keyboards, arrives as Ctrl and Alt together.
        if ctrl != key.modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        self.note = None;
        if self.model.running() {
            return self.key_while_testing(key.code);
        }
        match &mut self.mode {
            Mode::List => self.key_in_list(key.code),
            Mode::Address { before } => {
                match key.code {
                    KeyCode::Enter => return self.test(),
                    KeyCode::Esc => {
                        self.address = std::mem::take(before);
                        self.mode = Mode::List;
                    }
                    code => edit(&mut self.address, code),
                }
                None
            }
            Mode::Form { text, .. } => {
                match key.code {
                    KeyCode::Enter => return self.submit_form(),
                    KeyCode::Esc => self.mode = Mode::List,
                    code => edit(text, code),
                }
                None
            }
        }
    }

    fn key_while_testing(&mut self, code: KeyCode) -> Option<Action> {
        match code {
            KeyCode::Esc => {
                self.model.cancel();
                Some(Action::Cancel)
            }
            KeyCode::Char('q') => Some(Action::Quit),
            _ => None,
        }
    }

    fn key_in_list(&mut self, code: KeyCode) -> Option<Action> {
        match code {
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            KeyCode::Enter => return self.test(),
            KeyCode::Char('/') => self.mode = Mode::Address { before: self.address.clone() },
            KeyCode::Char('g') => {
                let games = presets();
                let next = games.iter().position(|(_, host)| *host == self.address).map_or(0, |i| i + 1);
                self.address = games[next % games.len()].1.into();
            }
            KeyCode::Char('s') => return self.apply(DnsChange::Use(self.selected.clone())),
            KeyCode::Char('r') => return self.apply(DnsChange::Restore),
            KeyCode::Char('a') => return self.apply(DnsChange::Automatic),
            KeyCode::Char(' ') => {
                let item = self.model.items().into_iter().find(|i| i.name == self.selected)?;
                return self.save(StoreChange::Enabled(item.name, !item.switch?));
            }
            KeyCode::Char('n') => self.mode = Mode::Form { text: String::new(), editing: None },
            KeyCode::Char(code @ ('e' | 'x')) => {
                if let Err(why) = self.model.editable(&self.selected) {
                    self.say(why, true);
                } else if code == 'x' {
                    return self.save(StoreChange::Remove(self.selected.clone()));
                } else {
                    let server = self.model.servers.iter().find(|s| s.name == self.selected)?;
                    let text = format!("{} {}", server.name, server.ips().join(" "));
                    self.mode = Mode::Form { text, editing: Some(self.selected.clone()) };
                }
            }
            KeyCode::Char('q') => return Some(Action::Quit),
            _ => {}
        }
        None
    }

    fn move_selection(&mut self, step: isize) {
        let items = self.model.items();
        let at = items.iter().position(|i| i.name == self.selected).unwrap_or(0);
        let next = (at as isize + step).rem_euclid(items.len().max(1) as isize) as usize;
        if let Some(item) = items.into_iter().nth(next) {
            self.selected = item.name;
        }
    }

    fn test(&mut self) -> Option<Action> {
        if !self.model.servers.iter().any(|s| s.enabled) {
            self.say("Turn on at least one DNS first", true);
            return None;
        }
        match parse_target(&self.address) {
            Ok(target) => {
                self.mode = Mode::List;
                Some(Action::StartTest { run: self.model.start(), target })
            }
            Err(e) => {
                self.say(e.to_string(), true);
                None
            }
        }
    }

    fn apply(&mut self, what: DnsChange) -> Option<Action> {
        if self.busy.is_some() {
            return None;
        }
        match self.model.change(&what) {
            Ok(change) => {
                self.busy = Some(what);
                Some(Action::Apply(change))
            }
            Err(why) => {
                self.say(why, true);
                None
            }
        }
    }

    /// The first word that looks like an IP ends the name, so names may contain spaces.
    fn submit_form(&mut self) -> Option<Action> {
        let Mode::Form { text, editing } = &self.mode else { return None };
        let words: Vec<&str> = text.split_whitespace().collect();
        let is_ip =
            |w: &&str| w.contains(':') || w.starts_with(|c: char| c.is_ascii_digit()) && w.contains('.');
        let at = words.iter().position(is_ip).unwrap_or(words.len());
        match (DnsServer::typed(&words[..at].join(" "), words[at..].iter().copied()), editing.clone()) {
            (Ok(server), Some(old)) => self.save(StoreChange::Update(old, server)),
            (Ok(server), None) => self.save(StoreChange::Add(server)),
            (Err(e), _) => {
                self.say(e.to_string(), true);
                None
            }
        }
    }

    fn save(&mut self, change: StoreChange) -> Option<Action> {
        self.saving = Some(change.clone());
        Some(Action::Save(change))
    }

    fn saved(&mut self, result: Result<Vec<DnsServer>, String>) {
        let change = self.saving.take();
        match result {
            Ok(servers) => self.model.servers = servers,
            Err(why) => return self.say(why, true),
        }
        self.mode = Mode::List;
        match change {
            Some(StoreChange::Add(server)) => {
                self.say(format!("{} is added", server.name), false);
                self.selected = server.name;
            }
            Some(StoreChange::Update(old, server)) => {
                self.model.forget(&old);
                self.say(format!("{} is saved", server.name), false);
                self.selected = server.name;
            }
            Some(StoreChange::Remove(name)) => {
                self.model.forget(&name);
                self.say(format!("{name} is removed"), false);
                self.selected = self.model.items().first().map(|i| i.name.clone()).unwrap_or_default();
            }
            Some(StoreChange::Enabled(..)) | None => {}
        }
    }
}

fn edit(text: &mut String, code: KeyCode) {
    match code {
        KeyCode::Char(c) => text.push(c),
        KeyCode::Backspace => drop(text.pop()),
        KeyCode::Delete => text.clear(),
        _ => {}
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
pub mod tests;
