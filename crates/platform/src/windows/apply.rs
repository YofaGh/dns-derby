//! Changes DNS settings. Only this needs admin, so it runs in a relaunched copy of the same program.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramData, IsUserAnAdmin, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

use super::dns::write_dns;
use super::{adapters, configured_dns};
use crate::backup::{Backups, decode, encode, plan};
use crate::change::{Change, ChangeError, from_exit_code, to_exit_code};
use crate::{APP_NAME, DnsState};

/// First argument of the elevated copy. Not shown in any help text.
const ELEVATED: &str = "--elevated-dns-change";
const BAD_REQUEST: i32 = 2;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Changes the DNS, asking for admin rights when needed. Blocks until it is done or declined.
pub fn apply(change: &Change) -> Result<(), ChangeError> {
    if is_admin() { perform(change) } else { relaunch(change) }
}

/// Every program calls this first. `Some` means this is the elevated copy: exit with that code.
pub fn run_elevated_if_requested(args: &[String]) -> Option<i32> {
    let (first, rest) = args.split_first()?;
    (first == ELEVATED).then(|| match Change::decode(rest) {
        Some(change) => to_exit_code(perform(&change)),
        None => BAD_REQUEST,
    })
}

/// IDs of the adapters whose previous DNS can be restored.
pub fn backups() -> io::Result<Vec<String>> {
    Ok(load(&system_folder()?)?.into_keys().collect())
}

fn is_admin() -> bool {
    // SAFETY: takes no arguments.
    unsafe { IsUserAnAdmin().as_bool() }
}

fn relaunch(change: &Change) -> Result<(), ChangeError> {
    let other = |e: windows::core::Error| match e.code() {
        code if code == ERROR_CANCELLED.to_hresult() => ChangeError::Declined,
        code => ChangeError::Other(code.0),
    };
    let program = env::current_exe().map_err(|e| ChangeError::Other(e.raw_os_error().unwrap_or(-1)))?;
    let program = HSTRING::from(program.as_os_str());
    // Every argument is a fixed word, a GUID or addresses, so none needs quoting.
    let arguments = HSTRING::from(format!("{ELEVATED} {}", change.encode().join(" ")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call, and the process handle is closed once after its last use.
    let code = unsafe {
        ShellExecuteExW(&mut info).map_err(other)?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        let result = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        result.map_err(other)?;
        code
    };
    from_exit_code(code as i32)
}

fn perform(change: &Change) -> Result<(), ChangeError> {
    let id = change.adapter();
    let failed = |e: io::Error| ChangeError::Other(e.raw_os_error().unwrap_or(-1));
    if !adapters().map_err(failed)?.iter().any(|a| a.id.eq_ignore_ascii_case(id)) {
        return Err(ChangeError::AdapterGone);
    }
    let now = configured_dns(id).map_err(failed)?;

    let folder = secure_folder().map_err(|_| ChangeError::BackupFailed)?;
    let before = load(&folder).map_err(|_| ChangeError::BackupFailed)?;
    let key = id.to_uppercase();
    let (target, entry) = plan(change, before.get(&key), &now).ok_or(ChangeError::NoBackup)?;
    let mut after = before.clone();
    after.insert(key.clone(), entry);
    save(&folder, &after).map_err(|_| ChangeError::BackupFailed)?;

    if switch(id, &now, &target).is_err() {
        let undone = configured_dns(id).and_then(|half_done| switch(id, &half_done, &now));
        // Otherwise the next change would take the wrong settings for the original ones.
        return match undone.and_then(|()| save(&folder, &before)) {
            Ok(()) => Err(ChangeError::RolledBack),
            Err(_) => Err(ChangeError::RollbackFailed),
        };
    }
    if matches!(change, Change::Restore { .. }) {
        after.remove(&key);
    } else if let Some(entry) = after.get_mut(&key) {
        entry.pending = false;
    }
    // The DNS is already changed. If this fails, the way back to the original DNS is still there.
    let _ = save(&folder, &after);
    Ok(())
}

/// Applies `target` and checks that Windows took it.
fn switch(id: &str, now: &DnsState, target: &DnsState) -> io::Result<()> {
    write_dns(id, now, target)?;
    // Old answers stay in the cache if this fails, but the new DNS is set.
    let _ = flush_cache();
    if configured_dns(id)? == *target { Ok(()) } else { Err(io::Error::other("the settings did not change")) }
}

fn flush_cache() -> io::Result<()> {
    let mut buffer = [0; 260];
    // SAFETY: Windows writes at most the buffer's length and returns how much it wrote.
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    let system = PathBuf::from(OsString::from_wide(buffer.get(..length).unwrap_or_default()));
    std::process::Command::new(system.join("ipconfig.exe"))
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(drop)
}

fn system_folder() -> io::Result<PathBuf> {
    // Asked from Windows, because a user can change the environment variable.
    // SAFETY: the returned string is copied before it is freed, once.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramData, KF_FLAG_DEFAULT, None)?;
        let folder = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.as_ptr().cast()));
        Ok(folder.join(APP_NAME))
    }
}

/// The backup folder, which only administrators can write to.
fn secure_folder() -> io::Result<PathBuf> {
    let folder = system_folder()?;
    let path = HSTRING::from(folder.as_os_str());
    let mut access = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the descriptor stays valid until it is freed, after its last use.
    let created = unsafe {
        // Owner Administrators; full access for SYSTEM and Administrators, read for Users.
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)"),
            SDDL_REVISION_1,
            &mut access,
            None,
        )?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: access.0,
            bInheritHandle: false.into(),
        };
        let created = CreateDirectoryW(&path, Some(&attributes)).map_err(io::Error::from);
        LocalFree(Some(HLOCAL(access.0)));
        created
    };
    match created {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    // Any user can create folders in ProgramData, so an existing one may be a trap.
    let info = fs::symlink_metadata(&folder)?;
    let is_link = info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    if info.is_dir() && !is_link && owned_by_admins(&folder) {
        Ok(folder)
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

fn owned_by_admins(path: &Path) -> bool {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut owner, mut descriptor) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
    // SAFETY: `owner` points into `descriptor`, which is freed after the last use of both.
    unsafe {
        let result = GetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            &mut descriptor,
        );
        if result.is_err() {
            return false;
        }
        let trusted = [WinBuiltinAdministratorsSid, WinLocalSystemSid]
            .into_iter()
            .any(|kind| IsWellKnownSid(owner, kind).as_bool());
        LocalFree(Some(HLOCAL(descriptor.0)));
        trusted
    }
}

fn load(folder: &Path) -> io::Result<Backups> {
    match fs::read(folder.join("backup.json")) {
        Ok(bytes) => decode(&bytes).ok_or_else(|| io::ErrorKind::InvalidData.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Backups::new()),
        Err(e) => Err(e),
    }
}

fn save(folder: &Path, backups: &Backups) -> io::Result<()> {
    let temporary = folder.join("backup.tmp");
    fs::write(&temporary, encode(backups))?;
    fs::rename(temporary, folder.join("backup.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hidden_command_runs_elevated_work() {
        let run = |args: &[&str]| {
            run_elevated_if_requested(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(run(&[]), None);
        assert_eq!(run(&["test", "example.com"]), None);
        assert_eq!(run(&[ELEVATED, "delete", "everything"]), Some(BAD_REQUEST));
    }

    #[test]
    fn only_administrators_and_system_count_as_owners() {
        let mine = std::env::temp_dir().join(format!("dns-derby-owner-{}", std::process::id()));
        std::fs::create_dir(&mine).unwrap();
        let trusted = owned_by_admins(&mine);
        std::fs::remove_dir(&mine).unwrap();
        // An elevated shell creates folders owned by the Administrators group.
        assert_eq!(trusted, is_admin());
    }
}
