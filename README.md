# dnspick

Give it a game server, website, link or IP. It tests that address through every DNS server on your list and tells you which one is best to use, or that changing DNS won't help.

![The dnspick window](docs/screenshot.png)

For Windows 10 (version 2004 or later) and Windows 11, with three programs that share the same list and settings:

| Program | What it is |
|---|---|
| `dnspick-gui.exe` | The window |
| `dnspick-tui.exe` | The same in a terminal |
| `dnspick.exe` | Single commands, for scripts |

## What DNS can and can't do for games

DNS turns a name into an IP address. It has no part in the traffic of your match, so it can't make that connection faster by itself. It helps only when one DNS sends you to a **different, closer server** than another, or when your current DNS is broken or slow to answer.

So dnspick asks each DNS for the address, then pings the servers each one gave you, and compares ping and packet loss. If they all lead to the same place, it says so and doesn't invent a winner.

The Fortnite entries are Epic's ping servers for each region. They are close to a real match, but not the exact server you play on.

## Turn off your VPN first

A VPN or proxy (v2rayN, Clash and so on) often answers in place of the DNS servers and the game. Every number then looks great and none of them are real. dnspick checks for this and warns you instead of naming a winner.

## Commands

```powershell
dnspick test ping-eu.ds.on.epicgames.com
dnspick list
dnspick add "My DNS" 9.9.9.10 149.112.112.10
dnspick disable Google
dnspick status
dnspick set Cloudflare
dnspick restore
dnspick auto
```

`dnspick help test` explains one command. `dnspick test <address> --json` prints every measurement.

## Changing and undoing

Testing never changes your settings. Setting a DNS does, for the connected network adapter, and Windows asks for admin rights each time.

- **Restore previous** (`dnspick restore`) puts back what you had before dnspick changed it.
- **Automatic** (`dnspick auto`) goes back to the DNS your router gives you.

If neither works, open Windows Settings, Network & internet, your connection, then DNS server assignment, and choose Automatic.

## Download

The downloads aren't signed, so Windows SmartScreen may warn you. Compare the file with its `.sha256` before you run it, or build it yourself:

```powershell
Get-FileHash .\dnspick-gui-windows-x64.zip
```

To build, install [Rust](https://rustup.rs) and run `cargo build --release`. The programs are then in `target\release`.

## Privacy

dnspick has no accounts, ads or tracking. A test sends the name you typed to the DNS servers that are switched on and to your current one, and pings the servers they answer with, or connects to them when that is needed to check them. It also asks 192.0.2.1, an address that nobody owns, to notice a VPN that fakes answers. Your own DNS entries and settings stay in `%APPDATA%\dnspick`, and the backup for undoing in `%ProgramData%\dnspick`.

## License

The code is under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), your choice. The window uses [Slint](https://slint.dev) under GPL 3.0, so `dnspick-gui.exe` as a whole is under the [GPL 3.0](crates/gui/LICENSE-GPL-3.0.txt). The fonts Figtree and Unbounded are under the SIL Open Font License 1.1.

Not affiliated with Epic Games.
