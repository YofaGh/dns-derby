# Roadmap to the first public release

Reference for all of it: `C:\Other\P\Rust\Projects\vpn-killswitch` (VKS). Each step ends in a working, tested app and its own commit, and can be done on another day. The order matters: later steps need names, files or releases from earlier ones.

**Before step 5 goes live:** the owner tries Set, Restore previous and Automatic for real, including No in the Windows prompt.

## 1. Name
Needed first: it ends up in the program files, settings folders, installer, registry, update address and repository.
- Owner picks the name and the icon idea that goes with it.
- (Done: DNS Derby, `dns-derby`.) Replace `dnspick` in the crates, programs, `APP_NAME`, window, README, tools and docs. Nobody has installed the app yet, so old settings are not moved over.
- Done when: a search for the old name finds only the old plan and spec, and all checks pass.

## 2. One window at a time (done)
- Port VKS `instance.rs` (Windows part) to `crates/gui`: a second start brings the open window to the front and exits.
- The admin copy that changes the DNS must run before this check, or Set would stop working. The CLI and TUI stay unlimited.
- Done when: starting it twice leaves one window, in front, also when it was minimized, and Set still works.

## 3. Icon (done)
- A letter D cut into three racing lanes, the middle one ahead. Drawn separately for each size in `icon.ico`.
- No tray, decided with the owner: the app is opened, used and closed, and nothing has to keep running. Closing the window quits.
- Done when: the exe, taskbar and title bar show the new icon and it is clear at every size.

## 4. Installers (done)
Same three ways as VKS:
- **MSI** (WiX v3): Program Files, Start menu entry, all three programs, folder added to PATH, upgrade in place, "Start" on the last page. License page shows GPL 3.0, because the window is under it.
- **One command** (`install.ps1`): `%LOCALAPPDATA%\Programs`, no admin rights, checksum checked, `-Uninstall`.
- **Portable:** one zip. All three ways hold the same folder, with the license texts.
- Uninstalling keeps the settings and the DNS as it is, and says how to go back to automatic first.
- Risk to state in the README: in the one-command and portable installs, other programs of the same user can replace the exe that later asks for admin rights. The MSI doesn't have this.
- Done when: install, upgrade and uninstall work on a clean Windows. CI does this on every push (`tools/test-installers.ps1`).

## 5. CI and releases (done, tried with v0.1.0-rc.1)
- CI on every push and pull request: formatting, clippy, tests, release build, MSI, and the files as downloads.
- Release on a `v*` tag: check the tag against `Cargo.toml`, test, build as an official copy, make the MSI, zips and `.sha256` files, publish. VKS publishes at once and `releases/latest` ignores drafts, so this replaces the draft step made earlier.
- Windows only: the network code has no Linux version yet. That is a project of its own.
- Needs the owner: creating the GitHub repository and the first push.
- Done when: a test tag produces a release whose files install and run.

## 6. Auto-update (done)
- When the window opens, it reads `version.txt` of the newest release (`crates/gui/src/update.rs`). Not GitHub's API, which allows 60 questions an hour per address: too few when many people share a VPN.
- It asks first and downloads after "Install now", so a download never spoils a test. The SHA-256 is checked. MSI installs update through the MSI, others swap all programs in the folder. Own builds only open the download page.
- Settings: a switch and "Check now". The TUI and CLI are updated along with the window and don't check by themselves.
- No update while a test or a DNS change is running, and no test while an update downloads.
- Checked: a real swap from a local copy of a release, a damaged download, and in CI an MSI upgrade started by the update code. Not yet: an update from GitHub itself, which needs two full releases.

## 7. README (done, v0.1.0 published 2026-12-29)
Last, because it shows the final name, look and install commands. Same shape as VKS: banner, badges, one-paragraph pitch, light and dark screenshot, features, install, quick start, "How it decides" table, limits, settings and updates, build, releasing, license. Keep the part on what DNS can't do for games. The screenshots show a real test with the VPN off.

v0.1.0 is tagged and published.

## Later
Ideas for after v0.1.0, not designed yet. Each one gets its own plan first.

- **Clickable TUI.** Use the mouse in the terminal version: click a DNS to select it, its switch, the address, the games and the keys at the bottom, and scroll the list. Every key keeps working. While the app listens to the mouse, selecting text needs Shift in most terminals, so say so in the help.
- **Interactive CLI (to decide).** Suggestion: no menus, because the TUI already does that. Only ask "Set Cloudflare now? [y/N]" after a test with a winner, and only when a person is at the terminal: never with `--json`, in a pipe or in a script.
