//! Finds, downloads and installs a newer release. Everything here blocks.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{env, fs, io, thread};

use windows::Win32::Foundation::{E_ABORT, E_NOTIMPL};
use windows::Win32::Networking::WinInet::DeleteUrlCacheEntryW;
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::Win32::System::Com::{
    BINDINFO, FORMATETC, IBindStatusCallback, IBindStatusCallback_Impl, IBinding, STGMEDIUM,
};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, Ref, Result as WinResult, implement};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Tells the new copy that the old one may need a moment to close.
pub const UPDATED: &str = "--updated";
const RELEASES: &str = "https://github.com/YofaGh/dns-derby/releases";
const WINDOW: &str = "dns-derby-gui.exe";
const WORK: &str = "dns-derby-update";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How this copy can be updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Msi,
    /// All programs in the folder are swapped: a one-command or portable install.
    Folder,
    /// Built by someone else than our release workflow, so it isn't ours to replace.
    OwnBuild,
}

pub fn kind() -> Kind {
    let official = option_env!("DNS_DERBY_OFFICIAL").is_some();
    match (env::current_exe(), env::var_os("ProgramFiles")) {
        (Ok(exe), Some(programs)) => kind_of(official, &exe, Path::new(&programs)),
        _ => Kind::OwnBuild,
    }
}

fn kind_of(official: bool, exe: &Path, programs: &Path) -> Kind {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    match official {
        false => Kind::OwnBuild,
        true if lower(exe).starts_with(lower(programs)) => Kind::Msi,
        true => Kind::Folder,
    }
}

/// The version of the newest release, if it is newer than this one.
pub fn check() -> Result<Option<String>, String> {
    let file = env::temp_dir().join(format!("{WORK}-{}.txt", std::process::id()));
    let text = download(&format!("{}/latest/download/version.txt", releases()), &file, |_| true)
        .and_then(|()| fs::read_to_string(&file).map_err(|e| e.to_string()));
    let _ = fs::remove_file(&file);
    let newest = text?.trim().to_owned();
    // Also keeps anything else than a version out of the addresses and paths made from it.
    if parse(&newest).is_none() {
        return Err("GitHub sent an unexpected answer".into());
    }
    Ok(is_newer(&newest, VERSION).then_some(newest))
}

fn parse(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// A test version like 0.2.0-rc.1 is older than 0.2.0.
fn is_newer(newest: &str, current: &str) -> bool {
    let (number, test_version) = match current.split_once('-') {
        Some((number, _)) => (number, true),
        None => (current, false),
    };
    match (parse(newest), parse(number)) {
        (Some(new), Some(now)) => new > now || (test_version && new == now),
        _ => false,
    }
}

/// Downloads and checks `version`. `progress` gets 0 to 1 and returns false to stop.
pub fn fetch(version: &str, progress: impl Fn(f32) -> bool + Sync) -> Result<(), String> {
    let say = |e: io::Error| e.to_string();
    let work = work_folder().map_err(say)?;
    let asset = if kind() == Kind::Msi { "dns-derby-x64.msi" } else { "dns-derby-portable-x64.zip" };
    remove(&work).and_then(|()| fs::create_dir(&work)).map_err(say)?;
    let (file, sum) = (work.join(asset), work.join("sum"));
    let from = format!("{}/download/v{version}/{asset}", releases());
    download(&format!("{from}.sha256"), &sum, |_| true)?;
    download(&from, &file, progress)?;
    let sum = fs::read_to_string(&sum).map_err(say)?;
    if !matches(&fs::read(&file).map_err(say)?, &sum) {
        let _ = remove(&work);
        return Err("the download is damaged".into());
    }
    if kind() == Kind::Folder {
        let new = work.join("new");
        fs::create_dir(&new).map_err(say)?;
        // Windows' own tar reads zip files.
        let tar = system("tar.exe").arg("-xf").arg(&file).arg("-C").arg(&new).status().map_err(say)?;
        if !tar.success() || !new.join(WINDOW).is_file() {
            return Err("the download can't be unpacked".into());
        }
    }
    Ok(())
}

/// Installs what `fetch` left and starts the new version. The caller closes the program on `Ok`.
pub fn install() -> io::Result<()> {
    let (exe, work) = (env::current_exe()?, work_folder()?);
    if kind() == Kind::Msi {
        return run_msi(&work.join("dns-derby-x64.msi"), &exe);
    }
    let folder = exe.parent().ok_or(io::ErrorKind::NotFound)?;
    let (new, old) = (work.join("new"), work.join("old"));
    fs::create_dir_all(&old)?;
    let moved = swap(folder, &new, &old)?;
    if let Err(e) = Command::new(folder.join(WINDOW)).arg(UPDATED).spawn() {
        undo(folder, &old, &moved);
        return Err(e);
    }
    Ok(())
}

/// Installs, then opens the program: the new one, or this one if the user declined.
pub fn run_msi(msi: &Path, exe: &Path) -> io::Result<()> {
    system("cmd.exe").raw_arg(msi_command(msi, exe)).spawn().map(|_| ())
}

fn msi_command(msi: &Path, exe: &Path) -> String {
    let (msi, exe) = (msi.display(), exe.display());
    format!(r#"/d /c start "" /wait msiexec /i "{msi}" /passive /norestart & start "" "{exe}" {UPDATED}"#)
}

/// Moves every file in `new` into `folder` and what it replaces into `old`. A running program can be
/// moved, only not overwritten. If anything fails, everything is put back.
fn swap(folder: &Path, new: &Path, old: &Path) -> io::Result<Vec<PathBuf>> {
    let mut moved = Vec::new();
    for entry in fs::read_dir(new)? {
        let result = entry.and_then(|entry| {
            let name = PathBuf::from(entry.file_name());
            let place = folder.join(&name);
            if place.exists() {
                fs::rename(&place, old.join(&name))?;
            }
            moved.push(name);
            fs::rename(entry.path(), place)
        });
        if let Err(e) = result {
            undo(folder, old, &moved);
            return Err(e);
        }
    }
    Ok(moved)
}

fn undo(folder: &Path, old: &Path, moved: &[PathBuf]) {
    for name in moved {
        let _ = fs::remove_file(folder.join(name));
        let _ = fs::rename(old.join(name), folder.join(name));
    }
}

/// Removes what the last update left behind. The old copy may still be closing, so try for a while.
pub fn tidy() {
    let Ok(work) = work_folder() else { return };
    if kind() != Kind::OwnBuild {
        for _ in 0..20 {
            if remove(&work).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
}

fn remove(folder: &Path) -> io::Result<()> {
    if folder.exists() { fs::remove_dir_all(folder) } else { Ok(()) }
}

/// Next to the programs, so that the files can be moved in one step, or the temp folder for the MSI.
fn work_folder() -> io::Result<PathBuf> {
    if kind() == Kind::Msi {
        return Ok(env::temp_dir().join(WORK));
    }
    Ok(env::current_exe()?.with_file_name(WORK))
}

/// Opens the page of the newest release in the browser.
pub fn open_page() {
    let _ = system("cmd.exe").raw_arg(format!(r#"/d /c start "" "{RELEASES}/latest""#)).spawn();
}

/// A program from the Windows folder, without a console window.
fn system(name: &str) -> Command {
    let windows = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut command = Command::new(Path::new(&windows).join("System32").join(name));
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Debug builds can be pointed at a local copy, to try an update.
fn releases() -> String {
    let other = if cfg!(debug_assertions) { env::var("DNS_DERBY_RELEASES").ok() } else { None };
    other.unwrap_or_else(|| RELEASES.into())
}

/// Compares with the first word of a `.sha256` file.
fn matches(bytes: &[u8], sum: &str) -> bool {
    let hash = ring::digest::digest(&ring::digest::SHA256, bytes);
    let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    sum.split_whitespace().next().is_some_and(|want| want.eq_ignore_ascii_case(&hex))
}

/// Through Windows, so the system's proxy settings apply.
fn download(url: &str, to: &Path, progress: impl Fn(f32) -> bool + Sync) -> Result<(), String> {
    let stopped = AtomicBool::new(false);
    let watch = |done: f32| {
        let go_on = progress(done);
        stopped.fetch_or(!go_on, Ordering::Relaxed);
        go_on
    };
    let watch: &(dyn Fn(f32) -> bool + Sync) = &watch;
    // SAFETY: only the lifetime changes. Windows calls back during the download below, and lets go of
    // the callback before that returns.
    let watch: &'static (dyn Fn(f32) -> bool + Sync) = unsafe { std::mem::transmute(watch) };
    let callback: IBindStatusCallback = Watcher(watch).into();
    let (url, to) = (HSTRING::from(url), HSTRING::from(to.as_os_str()));
    // SAFETY: both strings and the callback outlive the calls.
    let result = unsafe {
        // Windows would hand out an earlier download again, even a damaged or outdated one.
        let _ = DeleteUrlCacheEntryW(&url);
        URLDownloadToFileW(None, &url, &to, 0, &callback)
    };
    match result {
        Ok(()) => Ok(()),
        Err(_) if stopped.load(Ordering::Relaxed) => Err("stopped".into()),
        Err(_) => Err("can't reach GitHub".into()),
    }
}

#[implement(IBindStatusCallback)]
struct Watcher(&'static (dyn Fn(f32) -> bool + Sync));

impl IBindStatusCallback_Impl for Watcher_Impl {
    fn OnProgress(&self, done: u32, all: u32, _: u32, _: &PCWSTR) -> WinResult<()> {
        let part = if all == 0 { 0.0 } else { done as f32 / all as f32 };
        if (self.0)(part) { Ok(()) } else { Err(E_ABORT.into()) }
    }
    fn GetBindInfo(&self, _: *mut u32, _: *mut BINDINFO) -> WinResult<()> {
        Ok(())
    }
    fn OnStartBinding(&self, _: u32, _: Ref<IBinding>) -> WinResult<()> {
        Ok(())
    }
    fn GetPriority(&self) -> WinResult<i32> {
        Err(E_NOTIMPL.into())
    }
    fn OnLowResource(&self, _: u32) -> WinResult<()> {
        Ok(())
    }
    fn OnStopBinding(&self, _: HRESULT, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn OnDataAvailable(&self, _: u32, _: u32, _: *const FORMATETC, _: *const STGMEDIUM) -> WinResult<()> {
        Ok(())
    }
    fn OnObjectAvailable(&self, _: *const GUID, _: Ref<IUnknown>) -> WinResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_releases_count() {
        assert!(is_newer("0.2.0", "0.1.0") && is_newer("0.10.0", "0.9.9") && is_newer("1.0.0", "0.9.0"));
        assert!(!is_newer("0.1.0", "0.1.0") && !is_newer("0.1.0", "0.2.0"));
        assert!(is_newer("0.1.0", "0.1.0-rc.1") && !is_newer("0.1.0", "0.2.0-rc.1"));
        for odd in ["", "latest", "0.2", "0.2.0-rc.1", "0.2.0.1", "../../0", "9.9.9/x"] {
            assert!(!is_newer(odd, "0.1.0"), "{odd}");
        }
    }

    #[test]
    fn knows_how_it_was_installed() {
        let programs = Path::new(r"C:\Program Files");
        let kind = |exe: &str| kind_of(true, Path::new(exe), programs);
        assert_eq!(kind(r"c:\program files\DNS Derby\dns-derby-gui.exe"), Kind::Msi);
        assert_eq!(kind(r"C:\Program Files (x86)\DNS Derby\dns-derby-gui.exe"), Kind::Folder);
        assert_eq!(kind(r"C:\Users\a\AppData\Local\Programs\DNS Derby\dns-derby-gui.exe"), Kind::Folder);
        assert_eq!(kind_of(false, Path::new(r"C:\Program Files\a.exe"), programs), Kind::OwnBuild);
    }

    #[test]
    fn a_damaged_download_does_not_match() {
        let sum = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  a.zip\r\n";
        assert!(matches(b"abc", sum));
        assert!(!matches(b"abd", sum) && !matches(b"abc", ""));
    }

    fn folders(root: &Path) -> [PathBuf; 3] {
        let all = ["app", "new", "old"].map(|name| root.join(name));
        for folder in &all {
            fs::create_dir(folder).unwrap();
        }
        fs::write(all[0].join("a"), "1").unwrap();
        fs::write(all[1].join("a"), "2").unwrap();
        fs::write(all[1].join("b"), "2").unwrap();
        all
    }

    #[test]
    fn swaps_and_can_go_back() {
        let root = tempfile::tempdir().unwrap();
        let [app, new, old] = folders(root.path());
        fs::write(app.join("mine"), "stays").unwrap();
        let moved = swap(&app, &new, &old).unwrap();
        assert_eq!(fs::read_to_string(app.join("a")).unwrap(), "2");
        assert!(app.join("b").exists() && app.join("mine").exists());
        undo(&app, &old, &moved);
        assert_eq!(fs::read_to_string(app.join("a")).unwrap(), "1");
        assert!(!app.join("b").exists() && app.join("mine").exists());
    }

    #[test]
    fn a_failed_swap_changes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let [app, new, old] = folders(root.path());
        // A folder with something in it can't be replaced by the old file, so moving "b" away fails.
        fs::write(app.join("b"), "1").unwrap();
        fs::create_dir(old.join("b")).unwrap();
        fs::write(old.join("b").join("x"), "").unwrap();
        assert!(swap(&app, &new, &old).is_err());
        assert_eq!(fs::read_to_string(app.join("a")).unwrap(), "1");
        assert_eq!(fs::read_to_string(app.join("b")).unwrap(), "1");
    }

    #[test]
    fn msi_runs_first_then_the_program() {
        assert_eq!(
            msi_command(Path::new(r"C:\t\a.msi"), Path::new(r"C:\p f\b.exe")),
            r#"/d /c start "" /wait msiexec /i "C:\t\a.msi" /passive /norestart & start "" "C:\p f\b.exe" --updated"#
        );
    }

    #[test]
    #[ignore = "downloads from GitHub"]
    fn follows_github_to_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("sum");
        let from = |rest: &str| format!("{RELEASES}/{rest}");
        let url = from("download/v0.1.0-rc.1/dns-derby-x64.msi.sha256");
        download(&url, &file, |_| true).unwrap();
        assert!(fs::read_to_string(&file).unwrap().ends_with("  dns-derby-x64.msi\n"));
        assert!(download(&from("download/v0.1.0-rc.1/missing"), &file, |_| true).is_err());
    }

    /// Run by tools/test-installers.ps1, which then looks at what is installed.
    #[test]
    #[ignore = "installs an MSI"]
    fn installs_an_msi() {
        let path = |name| PathBuf::from(env::var_os(name).unwrap());
        run_msi(&path("TEST_MSI"), &path("TEST_EXE")).unwrap();
    }
}
