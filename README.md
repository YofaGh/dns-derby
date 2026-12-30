<p align="center">
  <img src="docs/banner.png" alt="DNS Derby: find the best DNS for any address" width="100%">
</p>

<p align="center">
  <a href="https://github.com/YofaGh/dns-derby/actions/workflows/ci.yml"><img src="https://github.com/YofaGh/dns-derby/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/YofaGh/dns-derby/releases/latest"><img src="https://img.shields.io/github/v/release/YofaGh/dns-derby?color=c2322c" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d4" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/made%20with-Rust%20%2B%20Slint-dea584" alt="Rust and Slint">
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20or%20Apache%202.0-blue" alt="MIT or Apache 2.0 license"></a>
</p>

Give it a website, link, game server or IP. DNS Derby tests **that address** through every DNS server on your list and tells you which one to use, or that changing your DNS won't help.

It doesn't only time how fast each DNS answers. It also pings the servers each DNS sends you to, because that's the connection you actually use.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshot-light.png">
    <img src="docs/screenshot-dark.png" alt="The DNS Derby window after a test of github.com. It found no real difference: the connection is as good with every DNS that replied, and AdGuard only answers lookups quicker" width="760">
  </picture>
</p>

## Features

- **Tests your address**, not a random one: a website, a link, a game server or an IP.
- **Shortcuts.** Save the addresses you test often under a name. Servers of Fortnite, Minecraft, EVE Online, Final Fantasy XIV and Old School RuneScape are already there.
- **Honest results.** Differences too small to matter count as equal. If your current DNS is already as good as the rest, it tells you to keep it.
- **Notices VPNs and proxies** that answer in place of the real servers, and warns you instead of naming a winner.
- **Doubts odd answers.** A DNS that sends you somewhere else than the others can't win until that place proves it belongs to your address.
- **Sets the DNS for you**, and can put back what you had before or go back to automatic.
- **Your choice of adapter.** Set the DNS of your Wi-Fi, your Ethernet or a VPN.
- **Your own list.** Cloudflare, Google, Quad9, OpenDNS and AdGuard are built in. Add your own, with IPv4 and IPv6, and switch any of them off for tests.
- **Three programs, one list.** A window, a terminal version and a command line share the same DNS servers and saved addresses.
- **Light, dark or auto theme** and five accent colors.
- **No accounts, ads or tracking.** See [Privacy](#privacy).

## Install

For Windows 10 (version 2004 or later) and Windows 11, 64-bit. All three ways contain the window, the terminal version and the command line. Pick one:

- **Installer:** download and run `dns-derby-x64.msi` from the [latest release](https://github.com/YofaGh/dns-derby/releases/latest). It installs to Program Files and asks for admin rights once.
- **One command, no admin rights:** in PowerShell, run

  ```powershell
  irm https://github.com/YofaGh/dns-derby/releases/latest/download/install.ps1 | iex
  ```

  It puts the programs in `%LOCALAPPDATA%\Programs\DNS Derby` and checks the download's checksum. Run it again to update.
- **Portable:** unpack `dns-derby-portable-x64.zip` from the same page anywhere and start `dns-derby-gui.exe`.

The installer and the one command also add a Start menu entry, and make `dns-derby` and `dns-derby-tui` work in every new terminal.

**SmartScreen** may warn you, because the programs aren't signed. Choose **More info → Run anyway**, or [build it yourself](#build-from-source). The installer and the zip each have a `.sha256` file next to them, to compare with `Get-FileHash`.

**Which one is safest?** The installer. Setting a DNS asks for admin rights for these programs, and Program Files is protected. With the one command and the portable version, they are in a folder that other programs you run can change.

### Uninstall

Uninstalling leaves your DNS as it is. If you want the one from your router back, choose **Automatic** in DNS Derby first. Your list and settings also stay, in `%APPDATA%\dns-derby`.

Then remove DNS Derby in **Windows Settings → Apps**, or, if you used the one command:

```powershell
& ([scriptblock]::Create((irm https://github.com/YofaGh/dns-derby/releases/latest/download/install.ps1))) -Uninstall
```

## Quick start

1. Turn off your VPN or proxy.
2. Open DNS Derby and type an address such as `github.com`, or pick one from **Shortcuts**.
3. Click **Test** and wait about 10 seconds. Your DNS doesn't change during a test.
4. If there's a winner, click **Set** next to its name. Windows asks for admin rights.

Changed your mind? **Restore previous** puts back what you had before DNS Derby changed it, and **Automatic** goes back to the DNS your router gives you.

To keep an address, open **Shortcuts** and choose **Save this address**. To change the DNS of another network adapter, click the adapter's name at the bottom left.

## How it decides

It times five lookups with each DNS, then sends 20 pings to every server they answer with. If some servers ignore pings, it times connections instead.

| What it finds | What it says |
|---|---|
| Another DNS gives you a clearly better connection | That DNS wins, and what it improves |
| Your DNS is already among the best | Keep your DNS |
| The connection is as good, but another DNS answers lookups quicker | No real difference |
| The servers can't all be measured the same way | Can't compare, and which DNS answers quickest |
| A VPN or your network answers in place of the DNS servers | A warning and no winner |
| You typed an IP address | DNS not needed, with its ping and loss |

Packet loss counts before ping. Loss within 5 percentage points of the lowest counts as equal, and so does ping within 3 ms or 5%.

## What DNS can't do for games

DNS turns a name into an IP address. It has no part in the traffic of your match, so it can't make that connection faster by itself. It helps only when one DNS sends you to a **different, closer server** than another, or when your current DNS is broken or slow to answer. If they all lead to the same place, DNS Derby says so.

**Limits worth knowing:**

- The Fortnite entries are Epic's ping servers for each region, and the Final Fantasy XIV ones are login servers. They are close to the server you play on, but not exactly it.
- The two Old School RuneScape entries are only worlds 301 and 302. For another world, type its address.
- A test shows one moment. If the result matters to you, test again at the time you usually play.
- With a VPN on, results are faked or only true for the connection through it. DNS Derby warns you when it notices one.
- It changes the DNS of one network adapter: the one that connects you to the internet, unless you choose another. The others keep their own. Tests always use the connection Windows picks.

## In the terminal

`dns-derby-tui` does the same in a terminal. It shows its keys at the bottom, and you can click them, the DNS servers and their switches too. To select text with the mouse, hold Shift.

`dns-derby` runs single commands:

```powershell
dns-derby test github.com
dns-derby test "Fortnite EU"
dns-derby list
dns-derby add "My DNS" 9.9.9.10 149.112.112.10
dns-derby disable Google
dns-derby status
dns-derby set Cloudflare
dns-derby restore
dns-derby auto
```

If a test finds a winner, `dns-derby` offers to set it. It doesn't ask with `--json`, or when its input or output is redirected. `dns-derby test <address> --json` prints every measurement, and `dns-derby help test` explains one command.

## Updates

When the window opens, it looks for a newer release on GitHub. If there is one, it asks **Install now** or **Later**. It downloads nothing before you choose **Install now**, and checks the download against its `.sha256`. An update replaces all three programs. You can turn the check off in the settings.

Copies you built yourself only open the download page. They never replace themselves.

## Privacy

DNS Derby has no accounts, ads or tracking. This is what it sends:

- **A test** sends the name you typed to the DNS servers that are switched on and to your current one. It then pings the servers they answer with, or connects to them when that is needed to check them.
- **To notice a VPN** that fakes answers, a test also asks 192.0.2.1, an address that nobody owns.
- **To find updates**, the window asks GitHub for the number of the newest version.

Your own DNS entries, settings, saved addresses and the last address you tested stay in `%APPDATA%\dns-derby`. Of a link, only the website is kept, never the page. The backup for undoing is in `%ProgramData%\dns-derby`.

## If your internet stops working

Choose **Automatic** in DNS Derby, or run `dns-derby auto`. If neither works, open **Windows Settings → Network & internet**, your connection, then **DNS server assignment**, and choose **Automatic (DHCP)**.

## Build from source

Needs [Rust](https://rustup.rs) (stable):

```powershell
git clone https://github.com/YofaGh/dns-derby
cd dns-derby
cargo test
cargo build --release
```

The programs are then in `target\release`. To make the installer and the zip too, install [WiX Toolset 3.14](https://github.com/wixtoolset/wix3/releases) and run `tools\package.ps1 target\release dist`.

## Releasing

1. Set the new `version` in `Cargo.toml`, run `cargo build` so that `Cargo.lock` follows, and commit both.
2. Push a tag `v` plus that version:

   ```powershell
   git tag v0.2.0
   git push origin v0.2.0
   ```

GitHub Actions checks that the tag matches `Cargo.toml`, runs the tests, and tries the installers on a clean Windows. Then it publishes the release. A tag with a dash, like `v0.2.0-rc.1`, becomes a pre-release that nobody is offered as an update.

## License

The code is under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), your choice. The window uses [Slint](https://slint.dev) under GPL 3.0, so `dns-derby-gui.exe` as a whole is under the [GPL 3.0](crates/gui/LICENSE-GPL-3.0.txt). The fonts Figtree and Unbounded are under the SIL Open Font License 1.1.

Not affiliated with the makers of the games it lists.
