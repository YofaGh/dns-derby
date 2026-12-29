//! Everything that talks to the operating system. All functions here block.

mod backup;
mod change;
mod types;
#[cfg(windows)]
mod windows;

pub use change::*;
pub use types::*;
#[cfg(windows)]
pub use windows::*;

/// Working name, used for folder names. Final before the first public release.
pub const APP_NAME: &str = "dns-derby";
