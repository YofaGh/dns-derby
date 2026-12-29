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

## 6. Auto-update
- Port VKS `update.rs`: check GitHub 5 seconds after start, download, check the SHA-256, then ask Install now or Later. MSI installs update through the MSI, others swap the exe. Own builds only show a notice.
- Settings: "Check for updates automatically" and a button. The TUI and CLI are updated with the MSI and don't check by themselves.
- No update while a test or a DNS change is running.
- The privacy text in the app and README must mention the check.
- Done when: a real older release updates itself to a newer one, for the MSI and for the single exe, and a damaged download is refused.

## 7. README
Last, because it shows the final name, look and install commands. Same shape as VKS: banner, badges, one-paragraph pitch, light and dark screenshot, features, install, quick start, "How it decides" table, limits, settings and updates, build, releasing, license. Keep the part on what DNS can't do for games. The screenshots show a real test with the VPN off.

Then tag v0.1.0.
