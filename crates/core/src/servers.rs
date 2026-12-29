//! The DNS list: built-in servers, the user's own, and which ones are switched on.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::{fmt, fs, io};

use dns_derby_platform::APP_NAME;
use serde::{Deserialize, Serialize};

/// Name of the row for a current DNS that isn't in the list, so no entry may use it.
pub const CURRENT: &str = "Current";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DnsServer {
    pub name: String,
    pub v4: Vec<Ipv4Addr>,
    pub v6: Vec<Ipv6Addr>,
    pub builtin: bool,
    pub enabled: bool,
}

impl DnsServer {
    /// An entry of the user's own. The store checks it when it is saved.
    pub fn own(name: impl Into<String>, ips: Vec<IpAddr>) -> Self {
        let mut server =
            Self { name: name.into(), v4: Vec::new(), v6: Vec::new(), builtin: false, enabled: true };
        for ip in ips {
            match ip {
                IpAddr::V4(ip) => server.v4.push(ip),
                IpAddr::V6(ip) => server.v6.push(ip),
            }
        }
        server
    }

    /// The same from typed text.
    pub fn typed<'a>(name: &str, ips: impl IntoIterator<Item = &'a str>) -> Result<Self, StoreError> {
        let parse = |ip: &str| {
            ip.parse().map_err(|_| StoreError::BadEntry(format!("\"{ip}\" isn't an IP address like 1.1.1.1")))
        };
        let ips = ips.into_iter().map(|ip| ip.trim().trim_end_matches(',')).filter(|ip| !ip.is_empty());
        Ok(Self::own(name, ips.map(parse).collect::<Result<_, _>>()?))
    }

    pub fn ips(&self) -> Vec<String> {
        self.v4.iter().map(ToString::to_string).chain(self.v6.iter().map(ToString::to_string)).collect()
    }
}

// Addresses from each provider's own page, 2026-12-29. OpenDNS's IPv6 ones could not be confirmed there.
const BUILTIN: [(&str, [&str; 2], &[&str]); 5] = [
    ("Cloudflare", ["1.1.1.1", "1.0.0.1"], &["2606:4700:4700::1111", "2606:4700:4700::1001"]),
    ("Google", ["8.8.8.8", "8.8.4.4"], &["2001:4860:4860::8888", "2001:4860:4860::8844"]),
    ("Quad9", ["9.9.9.9", "149.112.112.112"], &["2620:fe::fe", "2620:fe::9"]),
    ("OpenDNS", ["208.67.222.222", "208.67.220.220"], &[]),
    ("AdGuard", ["94.140.14.14", "94.140.15.15"], &["2a10:50c0::ad1:ff", "2a10:50c0::ad2:ff"]),
];

pub fn builtin() -> Vec<DnsServer> {
    let server = |(name, v4, v6): &(&str, [&str; 2], &[&str])| DnsServer {
        name: (*name).into(),
        v4: v4.iter().map(|ip| ip.parse().expect("built-in IPv4")).collect(),
        v6: v6.iter().map(|ip| ip.parse().expect("built-in IPv6")).collect(),
        builtin: true,
        enabled: true,
    };
    BUILTIN.iter().map(server).collect()
}

/// Epic's ping hosts: they stand in for a region and are not the exact match server.
pub fn presets() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Fortnite EU", "ping-eu.ds.on.epicgames.com"),
        ("Fortnite NA East", "ping-nae.ds.on.epicgames.com"),
        ("Fortnite NA Central", "ping-nac.ds.on.epicgames.com"),
        ("Fortnite NA West", "ping-naw.ds.on.epicgames.com"),
        ("Fortnite Middle East", "ping-me.ds.on.epicgames.com"),
        ("Fortnite Asia", "ping-asia.ds.on.epicgames.com"),
        ("Fortnite Oceania", "ping-oce.ds.on.epicgames.com"),
        ("Fortnite Brazil", "ping-br.ds.on.epicgames.com"),
    ]
}

#[derive(Debug)]
pub enum StoreError {
    Damaged(PathBuf),
    Duplicate,
    NotFound,
    Builtin,
    BadEntry(String),
    Io(io::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Damaged(path) => {
                write!(f, "The DNS list can't be read. Fix or remove this file: {}", path.display())
            }
            Self::Duplicate => write!(f, "A DNS with this name already exists"),
            Self::NotFound => write!(f, "There is no DNS with this name in the list"),
            Self::Builtin => write!(f, "Built-in DNS servers can only be switched on or off"),
            Self::BadEntry(why) => f.write_str(why),
            Self::Io(e) => write!(f, "Couldn't read or save the DNS list: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    name: String,
    v4: Vec<Ipv4Addr>,
    #[serde(default)]
    v6: Vec<Ipv6Addr>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    servers: Vec<Entry>,
    /// Names that are switched off, built-in ones included.
    disabled: Vec<String>,
}

pub struct ServerStore {
    path: PathBuf,
}

impl ServerStore {
    pub fn open_default() -> Result<Self, StoreError> {
        let dirs = directories::BaseDirs::new()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no user config folder"))?;
        Ok(Self::at(dirs.config_dir().join(APP_NAME).join("servers.json")))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// Built-in servers, then the user's own.
    pub fn all(&self) -> Result<Vec<DnsServer>, StoreError> {
        let saved = self.load()?;
        let own = saved.servers.into_iter().map(|e| DnsServer {
            name: e.name,
            v4: e.v4,
            v6: e.v6,
            builtin: false,
            enabled: true,
        });
        let mut all: Vec<DnsServer> = builtin().into_iter().chain(own).collect();
        for server in &mut all {
            server.enabled = !saved.disabled.iter().any(|n| same(n, &server.name));
        }
        Ok(all)
    }

    pub fn add(&self, server: DnsServer) -> Result<(), StoreError> {
        let mut saved = self.load()?;
        let entry = to_entry(server)?;
        if is_builtin(&entry.name) || saved.servers.iter().any(|e| same(&e.name, &entry.name)) {
            return Err(StoreError::Duplicate);
        }
        saved.servers.push(entry);
        self.save(&saved)
    }

    /// Replaces an own entry. Its on/off switch stays as it was, also when it gets a new name.
    pub fn update(&self, name: &str, server: DnsServer) -> Result<(), StoreError> {
        let mut saved = self.load()?;
        let at = own_index(&saved, name)?;
        let entry = to_entry(server)?;
        let taken = |(i, e): (usize, &Entry)| i != at && same(&e.name, &entry.name);
        if is_builtin(&entry.name) || saved.servers.iter().enumerate().any(taken) {
            return Err(StoreError::Duplicate);
        }
        for off in saved.disabled.iter_mut().filter(|n| same(n, name)) {
            *off = entry.name.clone();
        }
        saved.servers[at] = entry;
        self.save(&saved)
    }

    pub fn remove(&self, name: &str) -> Result<(), StoreError> {
        let mut saved = self.load()?;
        let at = own_index(&saved, name)?;
        saved.servers.remove(at);
        saved.disabled.retain(|n| !same(n, name));
        self.save(&saved)
    }

    pub fn set_enabled(&self, name: &str, on: bool) -> Result<(), StoreError> {
        let mut saved = self.load()?;
        if !is_builtin(name) {
            own_index(&saved, name)?;
        }
        saved.disabled.retain(|n| !same(n, name));
        if !on {
            saved.disabled.push(name.into());
        }
        self.save(&saved)
    }

    fn load(&self) -> Result<Saved, StoreError> {
        match fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .ok()
                .filter(|saved: &Saved| valid(&saved.servers))
                .ok_or_else(|| StoreError::Damaged(self.path.clone())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Saved::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, saved: &Saved) -> Result<(), StoreError> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Write aside and rename, so a crash can't leave half a list.
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(saved).map_err(io::Error::from)?)?;
        Ok(fs::rename(&temporary, &self.path)?)
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn is_builtin(name: &str) -> bool {
    BUILTIN.iter().any(|(n, ..)| same(n, name))
}

fn own_index(saved: &Saved, name: &str) -> Result<usize, StoreError> {
    if is_builtin(name) {
        return Err(StoreError::Builtin);
    }
    saved.servers.iter().position(|e| same(&e.name, name)).ok_or(StoreError::NotFound)
}

/// Whether these entries could have been saved by the store. The file may have been edited by hand.
fn valid(entries: &[Entry]) -> bool {
    entries.iter().enumerate().all(|(i, e)| {
        let taken = is_builtin(&e.name) || entries[..i].iter().any(|other| same(&other.name, &e.name));
        !taken && check(&e.name, &e.v4, &e.v6).is_ok()
    })
}

fn to_entry(server: DnsServer) -> Result<Entry, StoreError> {
    check(&server.name, &server.v4, &server.v6)?;
    Ok(Entry { name: server.name.trim().into(), v4: server.v4, v6: server.v6 })
}

fn check(name: &str, v4: &[Ipv4Addr], v6: &[Ipv6Addr]) -> Result<(), StoreError> {
    let bad = |why: &str| Err(StoreError::BadEntry(why.into()));
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return bad("Give the DNS a name");
    }
    if same(name, CURRENT) {
        return bad("\"Current\" is reserved. Choose another name");
    }
    if !(1..=2).contains(&v4.len()) {
        return bad("Enter one or two IPv4 addresses");
    }
    if v6.len() > 2 {
        return bad("Enter at most two IPv6 addresses");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ServerStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::at(dir.path().join("app").join("servers.json"));
        (dir, store)
    }
    fn entry(name: &str) -> DnsServer {
        DnsServer {
            name: name.into(),
            v4: vec![[5, 5, 5, 5].into()],
            v6: vec![],
            builtin: false,
            enabled: true,
        }
    }
    fn find(store: &ServerStore, name: &str) -> Option<DnsServer> {
        store.all().unwrap().into_iter().find(|s| s.name == name)
    }

    #[test]
    fn missing_file_gives_builtins() {
        let (_dir, store) = store();
        assert_eq!(store.all().unwrap(), builtin());
        assert_eq!(builtin().len(), 5);
        assert!(builtin().iter().all(|s| s.builtin && s.enabled && s.v4.len() == 2));
    }

    #[test]
    fn add_then_remove_roundtrip() {
        let (_dir, store) = store();
        store.add(entry("Mine")).unwrap();
        assert_eq!(find(&store, "Mine"), Some(entry("Mine")));
        store.remove("Mine").unwrap();
        assert_eq!(store.all().unwrap(), builtin());
        assert!(matches!(store.remove("Mine"), Err(StoreError::NotFound)));
    }

    #[test]
    fn duplicate_name_ignores_case() {
        let (_dir, store) = store();
        assert!(matches!(store.add(entry("cloudflare")), Err(StoreError::Duplicate)));
        store.add(entry("Mine")).unwrap();
        store.add(entry("Other")).unwrap();
        assert!(matches!(store.add(entry("MINE")), Err(StoreError::Duplicate)));
        assert!(matches!(store.update("Other", entry("mine")), Err(StoreError::Duplicate)));
        store.update("Mine", entry("MINE")).unwrap();
    }

    #[test]
    fn cannot_change_or_remove_builtin() {
        let (_dir, store) = store();
        assert!(matches!(store.remove("Google"), Err(StoreError::Builtin)));
        assert!(matches!(store.update("Google", entry("Mine")), Err(StoreError::Builtin)));
    }

    #[test]
    fn switch_is_remembered() {
        let (_dir, store) = store();
        store.add(entry("Mine")).unwrap();
        for name in ["Google", "Mine"] {
            store.set_enabled(name, false).unwrap();
            assert!(!find(&store, name).unwrap().enabled);
            store.set_enabled(name, false).unwrap();
            store.set_enabled(name, true).unwrap();
            assert!(find(&store, name).unwrap().enabled);
        }
        assert!(matches!(store.set_enabled("Nope", true), Err(StoreError::NotFound)));
    }

    #[test]
    fn rename_keeps_switch() {
        let (_dir, store) = store();
        store.add(entry("Mine")).unwrap();
        store.set_enabled("Mine", false).unwrap();
        store.update("Mine", entry("New")).unwrap();
        assert!(!find(&store, "New").unwrap().enabled);
        assert!(find(&store, "Mine").is_none());
    }

    #[test]
    fn new_entry_is_enabled() {
        let (_dir, store) = store();
        store.add(entry("Mine")).unwrap();
        store.set_enabled("Mine", false).unwrap();
        store.remove("Mine").unwrap();
        store.add(entry("Mine")).unwrap();
        assert!(find(&store, "Mine").unwrap().enabled);
    }

    #[test]
    fn needs_one_or_two_v4_and_at_most_two_v6() {
        let (_dir, store) = store();
        let v4: Ipv4Addr = [5, 5, 5, 5].into();
        let v6 = Ipv6Addr::LOCALHOST;
        let with =
            |v4s: usize, v6s: usize| DnsServer { v4: vec![v4; v4s], v6: vec![v6; v6s], ..entry("Mine") };
        for bad in [with(0, 1), with(3, 0), with(1, 3), entry(" "), entry("current"), entry("a\nb")] {
            assert!(matches!(store.add(bad.clone()), Err(StoreError::BadEntry(_))), "{bad:?}");
        }
        store.add(with(2, 2)).unwrap();
    }

    #[test]
    fn damaged_file_is_reported_and_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.json");
        std::fs::write(&path, "{oops").unwrap();
        let store = ServerStore::at(path.clone());
        assert!(matches!(store.all(), Err(StoreError::Damaged(_))));
        assert!(matches!(store.add(entry("Mine")), Err(StoreError::Damaged(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"{oops");
    }

    #[test]
    fn entries_that_could_not_be_saved_count_as_damage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.json");
        let mine = r#"{"name":"Mine","v4":["5.5.5.5"]}"#;
        for bad in [
            r#"{"name":"Mine","v4":[]}"#.to_owned(),
            r#"{"name":"Mine","v4":["1.1.1.1","1.1.1.2","1.1.1.3"]}"#.into(),
            r#"{"name":"google","v4":["5.5.5.5"]}"#.into(),
            format!("{mine},{mine}"),
        ] {
            let text = format!(r#"{{"servers":[{bad}]}}"#);
            std::fs::write(&path, &text).unwrap();
            assert!(matches!(ServerStore::at(path.clone()).all(), Err(StoreError::Damaged(_))), "{bad}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        std::fs::write(&path, format!(r#"{{"servers":[{mine}]}}"#)).unwrap();
        assert_eq!(ServerStore::at(path).all().unwrap().len(), 6);
    }

    #[test]
    fn reads_typed_entries() {
        let s = DnsServer::typed("Mine", ["1.1.1.1,", " 2606::1 ", "", "1.0.0.1"]).unwrap();
        assert_eq!(s.ips(), ["1.1.1.1", "1.0.0.1", "2606::1"]);
        assert!(DnsServer::typed("Mine", ["1.1.1"]).unwrap_err().to_string().contains("1.1.1\""));
    }
}
