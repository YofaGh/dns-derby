//! What the elevated copy of a program may be asked to do, and how it answers.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Set { adapter: String, v4: Vec<Ipv4Addr>, v6: Vec<Ipv6Addr> },
    Restore { adapter: String },
    Automatic { adapter: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeError {
    Declined,
    NoBackup,
    BackupFailed,
    AdapterGone,
    RolledBack,
    RollbackFailed,
    /// A Windows error code.
    Other(i32),
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let text = match self {
            Self::Declined => "Cancelled. Nothing was changed",
            Self::NoBackup => "There is no previous DNS to go back to",
            Self::BackupFailed => "Nothing was changed, because the previous DNS couldn't be saved first",
            Self::AdapterGone => "Nothing was changed, because this network adapter isn't connected any more",
            Self::RolledBack => "Windows didn't accept the change, so the DNS was put back as it was",
            Self::RollbackFailed => {
                "The change failed and the DNS couldn't be put back. Try restoring the previous DNS"
            }
            Self::Other(code) => return write!(f, "Windows reported error {code}. Nothing was changed"),
        };
        f.write_str(text)
    }
}

impl std::error::Error for ChangeError {}

const ERRORS: [ChangeError; 6] = [
    ChangeError::Declined,
    ChangeError::NoBackup,
    ChangeError::BackupFailed,
    ChangeError::AdapterGone,
    ChangeError::RolledBack,
    ChangeError::RollbackFailed,
];
const FIRST_ERROR: i32 = 10;
const OTHER_ERRORS: i32 = 1000;

pub(crate) fn to_exit_code(result: Result<(), ChangeError>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(ChangeError::Other(code)) => OTHER_ERRORS.wrapping_add(code),
        Err(error) => FIRST_ERROR + ERRORS.iter().position(|e| *e == error).unwrap_or_default() as i32,
    }
}

pub(crate) fn from_exit_code(code: i32) -> Result<(), ChangeError> {
    if code == 0 {
        return Ok(());
    }
    let index = code.checked_sub(FIRST_ERROR).and_then(|i| usize::try_from(i).ok());
    let known = index.and_then(|i| ERRORS.get(i)).copied();
    Err(known.unwrap_or(ChangeError::Other(code.wrapping_sub(OTHER_ERRORS))))
}

/// Whether this is a GUID with braces, the only form of adapter ID that is ever accepted.
pub(crate) fn is_adapter_id(id: &str) -> bool {
    id.len() == 38
        && id.bytes().enumerate().all(|(i, b)| match i {
            0 => b == b'{',
            37 => b == b'}',
            9 | 14 | 19 | 24 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

const EMPTY: &str = "-";

impl Change {
    pub fn adapter(&self) -> &str {
        match self {
            Self::Set { adapter, .. } | Self::Restore { adapter } | Self::Automatic { adapter } => adapter,
        }
    }

    pub(crate) fn encode(&self) -> Vec<String> {
        fn list<T: ToString>(ips: &[T]) -> String {
            if ips.is_empty() {
                return EMPTY.into();
            }
            ips.iter().map(T::to_string).collect::<Vec<_>>().join(",")
        }
        match self {
            Self::Set { adapter, v4, v6 } => vec!["set".into(), adapter.clone(), list(v4), list(v6)],
            Self::Restore { adapter } => vec!["restore".into(), adapter.clone()],
            Self::Automatic { adapter } => vec!["automatic".into(), adapter.clone()],
        }
    }

    /// This runs with admin rights on whatever the command line holds, so it accepts nothing but an adapter
    /// ID and addresses.
    pub(crate) fn decode(args: &[String]) -> Option<Self> {
        fn list<T: std::str::FromStr>(text: &str) -> Option<Vec<T>> {
            if text == EMPTY {
                return Some(Vec::new());
            }
            let ips: Vec<T> = text.split(',').map(|ip| ip.parse().ok()).collect::<Option<_>>()?;
            (ips.len() <= 2).then_some(ips)
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let (&action, rest) = args.split_first()?;
        let adapter = (*rest.first()?).to_owned();
        if !is_adapter_id(&adapter) {
            return None;
        }
        match (action, &rest[1..]) {
            ("set", [v4, v6]) => {
                let (v4, v6) = (list(v4)?, list(v6)?);
                (!v4.is_empty()).then_some(Self::Set { adapter, v4, v6 })
            }
            ("restore", []) => Some(Self::Restore { adapter }),
            ("automatic", []) => Some(Self::Automatic { adapter }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "{0A1B2C3D-0001-0203-0405-060708090A0B}";

    fn set(v4: &[[u8; 4]], v6: &[&str]) -> Change {
        Change::Set {
            adapter: ID.into(),
            v4: v4.iter().map(|ip| (*ip).into()).collect(),
            v6: v6.iter().map(|ip| ip.parse().unwrap()).collect(),
        }
    }
    fn decode(args: &[&str]) -> Option<Change> {
        Change::decode(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn changes_survive_the_command_line() {
        for change in [
            set(&[[1, 1, 1, 1]], &[]),
            set(&[[1, 1, 1, 1], [1, 0, 0, 1]], &["2606:4700::1", "2606:4700::2"]),
            Change::Restore { adapter: ID.into() },
            Change::Automatic { adapter: ID.into() },
        ] {
            let args = change.encode();
            assert!(args.iter().all(|a| !a.contains([' ', '"'])), "{args:?} needs no quoting");
            assert_eq!(Change::decode(&args), Some(change));
        }
    }

    #[test]
    fn rejects_anything_else() {
        assert!(decode(&["set", ID, "1.1.1.1", "-"]).is_some());
        for bad in [
            &[][..],
            &["set", ID],
            &["set", "Wi-Fi", "1.1.1.1", "-"],
            &["set", ID, "one.one.one.one", "-"],
            &["set", ID, "-", "-"],
            &["set", ID, "1.1.1.1,1.1.1.2,1.1.1.3", "-"],
            &["set", ID, "1.1.1.1", "1.0.0.1"],
            &["set", ID, "1.1.1.1", "::1,::2,::3"],
            &["set", ID, "1.1.1.1", "-", "extra"],
            &["set", ID, r"C:\file.txt", "-"],
            &["restore", ID, r"C:\file.txt"],
            &["restore", "x"],
            &["delete", ID],
        ] {
            assert_eq!(decode(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn results_survive_the_exit_code() {
        use ChangeError::*;
        for error in
            [Declined, NoBackup, BackupFailed, AdapterGone, RolledBack, RollbackFailed, Other(5), Other(-7)]
        {
            assert_eq!(from_exit_code(to_exit_code(Err(error))), Err(error));
        }
        assert_eq!(from_exit_code(to_exit_code(Ok(()))), Ok(()));
    }
}
