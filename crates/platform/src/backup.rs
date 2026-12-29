//! Remembers the DNS settings from before this tool changed them. Pure: files are handled per system.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::change::is_adapter_id;
use crate::{Change, DnsState, FamilyDns};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub original: DnsState,
    pub last_applied: DnsState,
    /// Saved before a change and not cleared since, so the settings may be half changed.
    #[serde(default)]
    pub pending: bool,
}

/// One entry per adapter ID.
pub(crate) type Backups = BTreeMap<String, Entry>;

/// If the settings aren't what the tool last applied, someone changed them since, so those are kept instead.
fn original_to_keep(existing: Option<&Entry>, now: &DnsState) -> DnsState {
    match existing {
        Some(entry) if entry.pending || entry.last_applied == *now => entry.original.clone(),
        _ => now.clone(),
    }
}

/// The settings to apply and the backup to save before that. `None` when there is nothing to restore.
pub(crate) fn plan(change: &Change, existing: Option<&Entry>, now: &DnsState) -> Option<(DnsState, Entry)> {
    let target = match change {
        Change::Set { v4, v6, .. } => DnsState {
            v4: FamilyDns { servers: v4.iter().map(|ip| (*ip).into()).collect(), profile: Vec::new() },
            v6: FamilyDns { servers: v6.iter().map(|ip| (*ip).into()).collect(), profile: Vec::new() },
        },
        Change::Automatic { .. } => DnsState::default(),
        Change::Restore { .. } => {
            let entry = existing?;
            return Some((entry.original.clone(), Entry { pending: true, ..entry.clone() }));
        }
    };
    let entry =
        Entry { original: original_to_keep(existing, now), last_applied: target.clone(), pending: true };
    Some((target, entry))
}

pub(crate) fn encode(backups: &Backups) -> Vec<u8> {
    serde_json::to_vec_pretty(backups).expect("plain data always serializes")
}

/// `None` if the file is damaged or holds something this tool would not have written.
pub(crate) fn decode(bytes: &[u8]) -> Option<Backups> {
    let backups: Backups = serde_json::from_slice(bytes).ok()?;
    let right_family = |dns: &DnsState| {
        let all = |f: &FamilyDns, v4: bool| f.servers.iter().chain(&f.profile).all(|ip| ip.is_ipv4() == v4);
        all(&dns.v4, true) && all(&dns.v6, false)
    };
    backups
        .iter()
        .all(|(id, e)| is_adapter_id(id) && right_family(&e.original) && right_family(&e.last_applied))
        .then_some(backups)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "{0A1B2C3D-0001-0203-0405-060708090A0B}";

    fn dns(ip: &str) -> DnsState {
        DnsState {
            v4: FamilyDns { servers: vec![ip.parse().unwrap()], profile: vec![] },
            ..Default::default()
        }
    }
    fn set(ip: [u8; 4]) -> Change {
        Change::Set { adapter: ID.into(), v4: vec![ip.into()], v6: vec![] }
    }
    fn entry(original: &str, last_applied: &str) -> Entry {
        Entry { original: dns(original), last_applied: dns(last_applied), pending: false }
    }
    fn pending(original: &str, last_applied: &str) -> Entry {
        Entry { pending: true, ..entry(original, last_applied) }
    }

    #[test]
    fn keeps_the_original_until_someone_else_changes_it() {
        assert_eq!(original_to_keep(None, &dns("9.9.9.9")), dns("9.9.9.9"));
        let entry = entry("9.9.9.9", "1.1.1.1");
        assert_eq!(original_to_keep(Some(&entry), &dns("1.1.1.1")), dns("9.9.9.9"));
        assert_eq!(original_to_keep(Some(&entry), &dns("5.5.5.5")), dns("5.5.5.5"));
    }

    #[test]
    fn a_change_that_broke_off_keeps_the_original() {
        let unfinished = pending("9.9.9.9", "1.1.1.1");
        assert_eq!(original_to_keep(Some(&unfinished), &DnsState::default()), dns("9.9.9.9"));
    }

    #[test]
    fn plans_each_change() {
        let old = entry("9.9.9.9", "1.1.1.1");
        let now = dns("1.1.1.1");
        assert_eq!(
            plan(&set([8, 8, 8, 8]), Some(&old), &now),
            Some((dns("8.8.8.8"), pending("9.9.9.9", "8.8.8.8")))
        );
        let automatic = Change::Automatic { adapter: ID.into() };
        let kept = Entry { original: dns("9.9.9.9"), last_applied: DnsState::default(), pending: true };
        assert_eq!(plan(&automatic, Some(&old), &now), Some((DnsState::default(), kept)));
        let restore = Change::Restore { adapter: ID.into() };
        assert_eq!(plan(&restore, None, &now), None);
        assert_eq!(plan(&restore, Some(&old), &now).map(|(target, _)| target), Some(dns("9.9.9.9")));
    }

    #[test]
    fn set_clears_a_per_network_dns() {
        let mut now = dns("9.9.9.9");
        now.v4.profile = vec!["7.7.7.7".parse().unwrap()];
        let (target, entry) = plan(&set([1, 1, 1, 1]), None, &now).unwrap();
        assert!(target.v4.profile.is_empty());
        assert_eq!(entry.original, now);
    }

    #[test]
    fn damaged_or_tampered_backups_are_refused() {
        let good = encode(&Backups::from([(ID.to_owned(), entry("9.9.9.9", "1.1.1.1"))]));
        assert_eq!(decode(&good).unwrap().len(), 1);
        assert_eq!(decode(b"{oops"), None);
        let text = String::from_utf8(good).unwrap();
        assert_eq!(decode(text.replace("9.9.9.9", "::1").as_bytes()), None);
        assert_eq!(decode(text.replace(ID, "Wi-Fi").as_bytes()), None);
    }
}
