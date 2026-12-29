# DNS picker: design

Working name: `dnspick` (the real name is still open).
Items marked **(my call)** were not decided by the owner and are open to change.

## Why

The owner plays Fortnite and swaps DNS servers by hand, guessing which one helped. This tool answers
the question with measurements: give it an address, it tests every DNS server it knows against that
address, says which is best for it, and sets it.

It will be published for other people as open source.

**Honesty rule.** DNS only finds a server's IP. It is not in the path during a match, so another DNS
changes ping or loss only if it returns a different IP. The tool must never invent a winner.
"No real difference" is a normal, useful result.

## Goals

- Test one address against all known DNS servers without changing any setting and without admin.
- Rank by packet loss, then ping, then DNS response time.
- Set the chosen DNS, go back to the previous settings, or go back to automatic.
- Three programs over the same engine: CLI, TUI (ratatui), GUI (Slint).

## Non-goals for the first release

- Linux, macOS and Android. Linux and macOS come later through the `platform` crate. Android is its
  own project: normal apps cannot change system DNS there, so it would need a local VPN.
- Encrypted DNS (DoH/DoT), background monitoring, automatic switching, choosing VPN servers.

## Failure even if it "works"

- Naming a winner from faked or noisy measurements.
- Leaving someone without working DNS and no way back.
- Needing admin just to test, or sending any telemetry.

## Constraints

- Rust workspace, several crates, three binaries (owner's decision).
- Windows 10 build 19041 or later, because of `SetInterfaceDnsSettings`.
- License **(my call)**: our code is `MIT OR Apache-2.0`. Slint is used under its GPLv3 option, so the
  distributed GUI binary is under GPLv3 terms. The CLI and TUI are unaffected. Slint's license page says
  an app's own files can stay MIT/Apache this way.

## Approaches considered

| Approach | Trade-off |
|---|---|
| **Desktop app plus TUI and CLI, multi-crate Rust (picked)** | Most work. Fits everyday use, scripts and later ports. |
| Terminal script only | Quickest, but unpleasant before a match and hard to share. |
| Browser page | Easy to style, but needs a helper program to ping and set DNS. |

For the code layout, one shared library was rejected: it would mix Windows code into the parts to be ported.

## Structure

```
crates/
  core      targets, DNS list, lookups, measuring, ranking, user config
  platform  ping, read/set DNS, adapter choice, elevation, backup (one module per OS)
  cli  tui  gui
```

- `core` depends on `platform`. The three programs depend on both and hold no measuring or ranking logic.
- `platform` exposes the same plain functions on every OS, selected with `cfg`. No plugin system.
- Ping lives in `platform`: the `surge-ping` crate uses raw sockets on Windows, which need admin.
  Use the Windows ICMP API (`IcmpSendEcho2` / `Icmp6SendEcho2`) instead.
- A test runs as an async task that sends progress events over a channel and can be cancelled. The GUI
  runs it off the UI thread. TUI and GUI draw events live. The CLI prints the final result.

## Testing an address

1. **Read the input.** Accept a hostname, URL or IP. Reduce a URL to scheme, host and port. Never send
   its path or query anywhere. For an IP, ping it and report "DNS doesn't apply to an IP address".
2. **Check for interception.** Send a DNS query and a ping to `192.0.2.1`, a reserved address that must
   never answer. If either is answered, a VPN, proxy or the network is faking results: show a warning,
   show any numbers as unreliable, and name no winner. If the active adapter is a tunnel, the message
   says VPN; otherwise it says the network is intercepting DNS. Do not rely on process names. If a
   tunnel is active but neither probe is answered, continue with a note that results are through the VPN.
3. **Look up.** Query every DNS server that is switched on directly over UDP port 53, bypassing the system cache and hosts
   file. One discarded warm-up, then 5 timed queries, 2 s timeout. Record the median time and the failure
   rate. The system's current DNS is always one of the rows. A provider is tested on its primary IPv4
   address. Follow with TCP when a reply is truncated.
4. **Reject bad answers.** An answer containing only non-public addresses (such as `0.0.0.0`) cannot win
   and is shown as "blocked or invalid". For `https` URLs, an IP must also complete a TLS connection with
   a valid certificate for that hostname.
5. **Ping.** Use IPv4 answers, or IPv6 if there are no IPv4 ones. Ping each unique IP once per test, with
   20 pings 200 ms apart, 1 s timeout, IPs in parallel (at most 16 at a time). DNS servers returning the
   same IP share its result, so noise cannot separate them.
6. **Fallback.** If an IP never answers ping, use TCP connect time to the URL's port (443 if none is given, 80 for `http`). If that
   fails too, show "can't measure", never "100% loss". Ping and TCP times are never ranked against each
   other: if any usable server needs TCP, compare all of them by TCP, and if that is impossible, rank by
   DNS response time only and say so.
   A server whose IPs answer neither ping nor TCP is shown as "can't measure" and left out of the ranking,
   so one dead answer does not stop the others from being compared.

A DNS server's ping is the median of its IPs' medians. Its loss is the average over its IPs.

**Unconfirmed answers (my call).** If a server's IPs share nothing with any other server's, add a note:
"sends you to different servers (a nearby one, or a proxy)". CDNs do this legitimately, so confirmation
is needed only when at least two other servers agree with each other and this one differs. Then, for a bare
hostname, try a TLS connection on port 443: a valid certificate for the hostname confirms the answer.
Otherwise the server is "unconfirmed": its numbers are shown, but it cannot be named the winner. This stops
a block page or hijacked address from winning on low ping. A proxy that passes TLS through still counts
as confirmed; the note stays visible.

## Ranking (thresholds are my call)

1. Drop servers with no usable answer or an unconfirmed one.
2. Keep those within 5 percentage points of the lowest loss.
3. Of those, keep those within 3 ms or 5% (whichever is larger) of the lowest ping. This is the top group.
4. Order the top group by lookup failure rate, then median response time. Servers less than 5 ms slower
   than the quickest tie with it; order those by loss, then ping, so a 2 ms quicker reply never beats a
   better connection.
5. Everyone else follows, ordered by loss, then ping.

Verdicts, first match wins (my call):

1. **No verdict:** interception, an IP address was given, or no server is left to rank.
2. **Response time only:** neither ping nor TCP could compare them. Name the quickest responder, and say the
   connection itself was not compared. Never call it "best".
3. **Keep what you have:** the current DNS ties for first.
4. **No real difference:** the current DNS is in the top group. Offer the quickest responder as a minor
   improvement.
5. **Best:** the first in the top group. If the current DNS gave no usable answer, say that too.

## DNS list

- Built in: Cloudflare, Google, Quad9, OpenDNS, AdGuard, each with primary and secondary IPv4 and IPv6.
  Take the addresses from each provider's own page when building.
- **Manual DNS (owner's requirement).** Users can add, edit and remove their own: a name, 1 to 2 IPv4
  addresses, 0 to 2 IPv6. Stored in the user's config folder. Built-in ones can only be switched off.
- **On/off switch.** Every DNS in the list has one, and it is remembered. Tests skip the ones that are off;
  they stay in the list and can still be set. The current DNS is always tested. Testing with everything off
  asks the user to turn one on. A DNS that is in use cannot be edited or removed until another is set.
- After a change, results stay visible. A DNS that was added, edited or switched on since the last test shows
  "Not tested yet", and the verdict covers only what was tested and is on.
- Fortnite region shortcuts point at Epic's ping hosts. `ping-eu`, `ping-nae`, `ping-me` and `ping-asia`
  (`.ds.on.epicgames.com`) have been seen to resolve. Confirm the other regions before listing them. Label
  them as a stand-in for the region, not the exact match server.

## Changing DNS

- **Adapter:** the connected, non-tunnel adapter with the best default route. Always show its name. The
  CLI can override it.
- **Set:** apply the primary and secondary for IPv4 and IPv6 with `SetInterfaceDnsSettings`, flush the DNS
  cache, then read the settings back to confirm. If the entry has no IPv6 address, set IPv6 to automatic
  and warn that Windows may still use the router's IPv6 DNS.
- **With a VPN or interception active (my call):** Set still works on the non-tunnel adapter, but warns that
  it may have no effect until the VPN is off. It does not change the tunnel's own DNS.
- **Backup (my call):** one per adapter. Before changing an adapter that has none, save whether each of IPv4
  and IPv6 was automatic or manual, and its servers, including per-network profile servers. Also remember
  what the tool last applied. Later changes by the tool keep the backup. If the settings no longer match
  what the tool last applied, someone changed them elsewhere, so take a fresh backup first. If the backup
  cannot be written, do not change anything.
- **Restore previous** applies the active adapter's backup, then deletes it. The CLI can name another adapter,
  and `status` lists every adapter that has a backup. **Automatic** clears manual servers and counts as a
  change by the tool, so the backup is kept.
- **If a step fails** part way, put back the settings from just before the change and report the error.
- **Admin:** only set, restore and automatic need it. The program relaunches itself elevated with a hidden
  subcommand, which accepts only an adapter ID and parsed IP addresses, never free text or a file path. It
  reports back by exit code. Declining the Windows prompt is a normal "cancelled", not an error.
- The backup is in `%ProgramData%`, writable only by administrators, because the elevated process may run
  as another user. Its contents are validated again before use.

## The three programs

The look is defined by the approved mockup: https://claude.ai/artifact/WHG1P1a4MWMy9LENe7bzMQ.
Its numbers are examples. A gradient header holds the title bar, address and verdict, above a plain two-column
DNS list. The window is 800 x 500. Fonts are Figtree, with Unbounded for the verdict (both OFL, bundled).
The HTML mockups were removed once the window was built. They are in the Git history, up to commit 88762d4.

**Accent color (owner's requirement).** Sunset (default), Rose, Violet, Ocean or Forest. An accent recolors the
whole theme, header included, in light and dark. It is remembered and shared by the GUI and TUI. The exact
colors are in `crates/core/src/settings.rs`.

**GUI**

- No Windows title bar. Our own 40 px bar has the icon, name, theme button, settings, minimize, maximize and
  close. It can be dragged, double-clicked to maximize, and the window edges resize.
- One screen: address box with game shortcuts and Test/Cancel, the verdict with a button to set the winner,
  then the DNS list. The list is also the results: switch, name, ping, loss, reply (IPs in a tooltip),
  Edit (own entries) and Set. "Add DNS" opens a small dialog.
- While testing, a thin line along the bottom of the header shows progress. There is no ping chart in the GUI.
- Settings: theme (auto, light, dark), accent color and About with licenses.

Everything works from the keyboard, and meaning is never shown by colour alone.

**TUI:** the same screen and actions with keys, including the switches and adding, editing and removing a DNS.
Each row has a ping line: its length is the lowest ping, and dots show the other pings. The engine must
keep each ping for this, not only the average.

**CLI:** `test <address>`, `list`, `add`, `edit`, `remove`, `enable`, `disable`, `status`, `set <name>`, `restore`, `auto`. `--json`
for output. Exit codes: 0 success (including "no real difference"), 1 error, 2 bad usage, 3 no verdict
possible, 4 admin prompt declined. "Response time only" is 0.

## Build order

`core` and `platform`, then CLI, TUI, GUI. All three ship in the first release, as portable downloads from
GitHub Releases.

## How we know it works

- Automated: input parsing, ranking and verdicts, bad-answer rejection, backup rules, validation of the
  elevated command's input.
- By hand on Windows, as a normal non-admin user: test, set, restore and automatic, over Wi-Fi and
  Ethernet, with automatic and manual starting DNS, and declining the admin prompt.
- With v2rayN's TUN mode on, the tool must name no winner. With it off, results must be plausible.

## Open risks

- **The name** goes into the programs, config folder and backup path, so it must be final before the first
  public release.
- **No valid Fortnite comparison yet.** Every manual test so far ran through v2rayN, which faked the
  results. Run the first working CLI with v2rayN off. If all DNS servers give the same Epic IPs, the tool
  will usually say "no real difference" for Fortnite.
- Confirm that the Windows ping API works for a non-admin user, and how Windows 11's per-network DNS
  setting (`ProfileNameServer`) interacts with the per-adapter one. Do both before building on them.
- Downloads are unsigned, so Windows will show a warning. Code signing costs money and can come later.

## Left to the builder

Crate choices beyond Slint and ratatui, config file format, module layout, wording, visual styling, TUI keys.
