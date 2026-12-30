//! What each key and each result does. No drawing and no side effects, so it can be tested.

use dns_derby_core::addresses::Addresses;
use dns_derby_core::model::{DnsChange, Model, Network};
use dns_derby_core::run::Event;
use dns_derby_core::servers::DnsServer;
use dns_derby_core::target::{Target, parse_target};
use dns_derby_platform::{Change, ChangeError};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;

pub enum Msg {
    Key(KeyEvent),
    /// The left button went down at this column and row.
    Click(u16, u16),
    Test {
        run: u64,
        event: Event,
    },
    Network(Option<Network>),
    /// The result of `Action::Apply` and the network after it.
    Changed(Result<(), ChangeError>, Option<Network>),
    /// The new lists after `Action::Save`, or why it wasn't saved.
    Saved(Result<(Vec<DnsServer>, Addresses), String>),
}

/// What a click on a place does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// The same as this key.
    Key(KeyCode),
    /// Select this DNS.
    Select(String),
    /// Switch this DNS on or off.
    Switch(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    StartTest { run: u64, target: Target },
    Cancel,
    Apply(Change),
    ReadNetwork,
    Save(StoreChange),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreChange {
    Enabled(String, bool),
    Add(DnsServer),
    Update(String, DnsServer),
    Remove(String),
    SaveAddress { name: String, address: String },
    RemoveAddress(String),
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
    /// Typing a name for the address.
    Bookmark {
        name: String,
    },
}

pub struct App {
    pub model: Model,
    pub address: String,
    pub addresses: Addresses,
    /// What the last drawing put where. Empty once a key or click may have changed it.
    pub spots: Vec<(Rect, Hit)>,
    pub mode: Mode,
    /// Name of the selected DNS, because the order changes.
    pub selected: String,
    pub note: Option<Note>,
    pub busy: Option<DnsChange>,
    saving: Option<StoreChange>,
}

impl App {
    pub fn new(model: Model, addresses: Addresses) -> Self {
        let selected = model.items().first().map(|i| i.name.clone()).unwrap_or_default();
        Self {
            model,
            address: addresses.last.clone(),
            addresses,
            spots: Vec::new(),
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
            Msg::Click(column, row) => return self.click(column, row),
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

    fn click(&mut self, column: u16, row: u16) -> Option<Action> {
        let spots = std::mem::take(&mut self.spots);
        // Later ones are drawn on top.
        let (_, hit) = spots.into_iter().rev().find(|(area, _)| area.contains((column, row).into()))?;
        match hit {
            Hit::Key(code) => self.key(code.into()),
            Hit::Select(name) => {
                self.note = None;
                self.selected = name;
                None
            }
            Hit::Switch(name) => {
                self.selected = name;
                self.key(KeyCode::Char(' ').into())
            }
        }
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
        self.spots.clear();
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
            Mode::Bookmark { name } => {
                match key.code {
                    KeyCode::Enter => {
                        let (name, address) = (name.trim().to_owned(), self.address.clone());
                        return self.save(StoreChange::SaveAddress { name, address });
                    }
                    KeyCode::Esc => self.mode = Mode::List,
                    code => edit(name, code),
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
            KeyCode::Char('g') => self.address = self.addresses.after(&self.address).into(),
            KeyCode::Char('b') => return self.bookmark(),
            KeyCode::Char('c') => return self.next_adapter(),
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

    /// Saves the address under a name, or removes it if it is saved.
    fn bookmark(&mut self) -> Option<Action> {
        match self.addresses.name_of(&self.address).map(str::to_owned) {
            Some(name) if self.addresses.is_saved(&self.address) => {
                return self.save(StoreChange::RemoveAddress(name));
            }
            Some(name) => self.say(format!("This is already in the list as {name}"), false),
            None => match parse_target(&self.address) {
                Ok(_) => self.mode = Mode::Bookmark { name: String::new() },
                Err(e) => self.say(e.to_string(), true),
            },
        }
        None
    }

    fn next_adapter(&mut self) -> Option<Action> {
        if self.busy.is_some() {
            return None;
        }
        if let Some(network) = &self.model.network {
            let at = network.adapters.iter().position(|a| a.id == network.adapter.id);
            let next = network.adapters.iter().cycle().nth(at.map_or(0, |i| i + 1));
            match next.filter(|a| a.id != network.adapter.id) {
                Some(next) => self.model.chosen = Some(next.id.clone()),
                None => self.say("No other adapter is connected", false),
            }
        }
        // Also when there is no other one: that may have changed.
        Some(Action::ReadNetwork)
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
        if self.address.is_empty() && matches!(self.mode, Mode::List) {
            self.mode = Mode::Address { before: String::new() };
            return None;
        }
        if !self.model.servers.iter().any(|s| s.enabled) {
            self.say("Turn on at least one DNS first", true);
            return None;
        }
        match self.addresses.target(&self.address) {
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

    fn saved(&mut self, result: Result<(Vec<DnsServer>, Addresses), String>) {
        let change = self.saving.take();
        match result {
            Ok((servers, addresses)) => (self.model.servers, self.addresses) = (servers, addresses),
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
            Some(StoreChange::SaveAddress { name, .. }) => self.say(format!("{name} is saved"), false),
            Some(StoreChange::RemoveAddress(name)) => self.say(format!("{name} is removed"), false),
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
