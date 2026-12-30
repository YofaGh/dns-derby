//! Addresses to test: the last one, the user's saved ones and the built-in games.

use std::path::PathBuf;

use dns_derby_platform::APP_NAME;
use serde::{Deserialize, Serialize};

use crate::servers::{StoreError, config_folder, read_json, same, write_json};
use crate::target::{Target, TargetError, parse_target};

pub struct Game {
    pub name: &'static str,
    pub address: &'static str,
}

/// Names that players of these games connect to. Each answered pings or connections on 2026-12-30. Two only stand in
/// for the server you play on: Fortnite has Epic's ping servers for a region, and Final Fantasy XIV its login servers.
///
/// Leave out names that lead to different servers per region without HTTPS, such as play.cubecraft.net: a DNS that
/// answers differently from the others could never be confirmed.
pub const GAMES: [Game; 15] = [
    Game { name: "Fortnite EU", address: "ping-eu.ds.on.epicgames.com" },
    Game { name: "Fortnite NA East", address: "ping-nae.ds.on.epicgames.com" },
    Game { name: "Fortnite NA Central", address: "ping-nac.ds.on.epicgames.com" },
    Game { name: "Fortnite NA West", address: "ping-naw.ds.on.epicgames.com" },
    Game { name: "Fortnite Middle East", address: "ping-me.ds.on.epicgames.com" },
    Game { name: "Fortnite Asia", address: "ping-asia.ds.on.epicgames.com" },
    Game { name: "Fortnite Oceania", address: "ping-oce.ds.on.epicgames.com" },
    Game { name: "Fortnite Brazil", address: "ping-br.ds.on.epicgames.com" },
    Game { name: "Minecraft Hypixel", address: "mc.hypixel.net:25565" },
    Game { name: "EVE Online", address: "tranquility.servers.eveonline.com:26000" },
    Game { name: "Final Fantasy XIV Europe", address: "neolobby06.ffxiv.com" },
    Game { name: "Final Fantasy XIV NA", address: "neolobby02.ffxiv.com" },
    Game { name: "Final Fantasy XIV Japan", address: "neolobby01.ffxiv.com" },
    Game { name: "Old School RuneScape 301", address: "oldschool1.runescape.com:43594" },
    Game { name: "Old School RuneScape 302", address: "oldschool2.runescape.com:43594" },
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Addresses {
    /// The last tested address, empty before the first test.
    pub last: String,
    pub saved: Vec<Saved>,
}

impl Addresses {
    /// Names and addresses of the saved ones, then the games.
    pub fn shortcuts(&self) -> impl Iterator<Item = (&str, &str)> {
        let saved = self.saved.iter().map(|s| (s.name.as_str(), s.address.as_str()));
        saved.chain(GAMES.iter().map(|g| (g.name, g.address)))
    }

    pub fn name_of(&self, address: &str) -> Option<&str> {
        self.shortcuts().nth(self.place_of(address)?).map(|(name, _)| name)
    }

    /// Whether this address is one of the saved ones.
    pub fn is_saved(&self, address: &str) -> bool {
        self.place_of(address).is_some_and(|i| i < self.saved.len())
    }

    fn place_of(&self, address: &str) -> Option<usize> {
        let address = parse_target(address).ok()?.to_string();
        self.shortcuts().position(|(_, a)| same(a, &address))
    }

    /// What to test for this text: an address, or the name of a shortcut.
    pub fn target(&self, text: &str) -> Result<Target, TargetError> {
        parse_target(self.address_of(text).unwrap_or(text))
    }

    pub fn address_of(&self, name: &str) -> Option<&str> {
        let name = name.trim();
        self.shortcuts().find(|(n, _)| same(n, name)).map(|(_, address)| address)
    }

    /// The shortcut after this address, starting over at the end.
    pub fn after(&self, address: &str) -> &str {
        let at = self.place_of(address).map_or(0, |i| i + 1);
        let all = self.shortcuts().count();
        self.shortcuts().nth(at % all).map_or("", |(_, address)| address)
    }

    /// The file may have been edited by hand. A later version may add a game with a name that is saved already,
    /// so those are not compared here.
    fn valid(&self) -> bool {
        let names = |i: usize| self.saved[..i].iter().map(|s| s.name.as_str());
        self.saved.iter().enumerate().all(|(i, s)| check(&s.name, &s.address, names(i)).is_ok())
    }
}

pub struct AddressBook {
    path: PathBuf,
}

impl AddressBook {
    pub fn open_default() -> Result<Self, StoreError> {
        Ok(Self::at(config_folder()?.join(APP_NAME).join("addresses.json")))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn all(&self) -> Result<Addresses, StoreError> {
        read_json(&self.path, Addresses::valid)
    }

    pub fn set_last(&self, target: &Target) -> Result<(), StoreError> {
        let mut all = self.all()?;
        all.last = target.to_string();
        write_json(&self.path, &all)
    }

    /// Saves an address, or replaces the one called `old`.
    pub fn put(&self, old: Option<&str>, name: &str, address: &str) -> Result<(), StoreError> {
        let mut all = self.all()?;
        let at = old.map(|old| index(&all, old)).transpose()?;
        let others =
            all.saved.iter().enumerate().filter(|(i, _)| Some(*i) != at).map(|(_, s)| s.name.as_str());
        let others = others.chain(GAMES.iter().map(|g| g.name));
        let target = check(name, address, others)?;
        let saved = Saved { name: name.trim().into(), address: target.to_string() };
        match at {
            Some(at) => all.saved[at] = saved,
            None => all.saved.push(saved),
        }
        write_json(&self.path, &all)
    }

    pub fn remove(&self, name: &str) -> Result<(), StoreError> {
        let mut all = self.all()?;
        let at = index(&all, name)?;
        all.saved.remove(at);
        write_json(&self.path, &all)
    }
}

fn index(all: &Addresses, name: &str) -> Result<usize, StoreError> {
    let at = all.saved.iter().position(|s| same(&s.name, name));
    at.ok_or_else(|| StoreError::BadEntry("There is no saved address with this name".into()))
}

fn check<'a>(
    name: &str,
    address: &str,
    mut taken: impl Iterator<Item = &'a str>,
) -> Result<Target, StoreError> {
    let bad = |why: &str| Err(StoreError::BadEntry(why.into()));
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return bad("Give the address a name");
    }
    if taken.any(|n| same(n, name)) {
        return bad("An address with this name already exists");
    }
    parse_target(address).map_err(|e| StoreError::BadEntry(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> (tempfile::TempDir, AddressBook) {
        let folder = tempfile::tempdir().unwrap();
        let book = AddressBook::at(folder.path().join("app").join("addresses.json"));
        (folder, book)
    }

    #[test]
    fn remembers_the_last_address_without_its_path() {
        let (_folder, book) = book();
        assert_eq!(book.all().unwrap(), Addresses::default());
        book.set_last(&parse_target("https://Example.com/private?token=1").unwrap()).unwrap();
        assert_eq!(book.all().unwrap().last, "https://example.com");
    }

    #[test]
    fn saves_changes_and_removes() {
        let (_folder, book) = book();
        book.put(None, " Home ", "https://home.example.com/secret").unwrap();
        book.put(None, "Work", "work.example.com:8080").unwrap();
        book.put(Some("home"), "HOME", "10.0.0.1").unwrap();
        let all = book.all().unwrap();
        assert_eq!(all.address_of("home"), Some("10.0.0.1"));
        assert_eq!(all.name_of("Work.example.com:8080"), Some("Work"));
        book.remove("home").unwrap();
        assert_eq!(book.all().unwrap().address_of("home"), None);
        assert!(book.remove("home").is_err());
    }

    #[test]
    fn names_can_be_tested() {
        let (_folder, book) = book();
        book.put(None, "My server", "play.example.com:25565").unwrap();
        let all = book.all().unwrap();
        assert_eq!(all.target("my server").unwrap().to_string(), "play.example.com:25565");
        assert_eq!(all.target("fortnite eu").unwrap().to_string(), GAMES[0].address);
        assert_eq!(all.target("example.com").unwrap().to_string(), "example.com");
        assert_eq!(all.target(""), Err(TargetError::Empty));
        assert!(
            all.is_saved("Play.example.com:25565") && !all.is_saved(GAMES[0].address) && !all.is_saved("")
        );
    }

    #[test]
    fn a_link_counts_as_its_saved_address() {
        let (_folder, book) = book();
        book.put(None, "Home", "https://example.com/a").unwrap();
        assert_eq!(book.all().unwrap().name_of("https://example.com/b?c=1"), Some("Home"));
    }

    #[test]
    fn names_are_unique_and_addresses_real() {
        let (_folder, book) = book();
        book.put(None, "Home", "example.com").unwrap();
        for (old, name, address) in [
            (None, "home", "a.com"),
            (None, "fortnite eu", "a.com"),
            (None, " ", "a.com"),
            (None, "Bad", "two words"),
            (Some("Nobody"), "New", "a.com"),
        ] {
            assert!(book.put(old, name, address).is_err(), "{name}");
        }
        assert_eq!(book.all().unwrap().saved.len(), 1);
    }

    #[test]
    fn a_damaged_file_is_left_alone() {
        let (_folder, book) = book();
        book.put(None, "Home", "example.com").unwrap();
        for bad in ["{oops", r#"{"saved":[{"name":"","address":"a.com"}]}"#] {
            std::fs::write(&book.path, bad).unwrap();
            assert!(matches!(book.all(), Err(StoreError::Damaged(_))));
            assert!(book.put(None, "Other", "a.com").is_err());
            assert!(book.set_last(&parse_target("a.com").unwrap()).is_err());
            assert_eq!(std::fs::read_to_string(&book.path).unwrap(), bad);
        }
    }

    #[test]
    fn games_are_real_addresses_and_come_last() {
        for game in &GAMES {
            assert_eq!(parse_target(game.address).unwrap().to_string(), game.address);
        }
        let mut all = Addresses::default();
        assert_eq!(all.after(""), GAMES[0].address);
        assert_eq!(all.after(GAMES[GAMES.len() - 1].address), GAMES[0].address);
        all.saved.push(Saved { name: "Home".into(), address: "example.com".into() });
        assert_eq!(all.after(GAMES[GAMES.len() - 1].address), "example.com");
        assert_eq!(all.after("example.com"), GAMES[0].address);
    }
}
