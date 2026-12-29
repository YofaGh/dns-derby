# DNS Picker Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Test one address against many DNS servers, say honestly which is best for it, and set it, from a CLI, a TUI and a GUI.

**Architecture:** `core` measures and ranks, `platform` holds all Windows calls, and three thin programs draw the results. Ranking is a pure function over measured rows, so the honesty rules are tested without a network. Admin work runs in a relaunched copy of the same program that accepts only an adapter ID and IP addresses.

**Tech Stack:** Rust 1.101 (edition 2024), tokio 1.55, hickory-proto 0.26 (message encoding only), tokio-rustls 0.26 with the `ring` provider, webpki-roots 1, url 2.5, serde/serde_json 1, directories 6, windows 0.101, clap 4.6, ratatui 0.30, slint 1.19.

**Spec:** `docs/superpowers/specs/2026-12-29-dns-picker-design.md`

## Global Constraints

- Windows 10 build 19041 or later. No Linux, macOS, Android or encrypted DNS in this release.
- Testing never needs admin. Only set, restore and automatic do.
- Never name a winner when results are faked, unconfirmed or not comparable.
- No telemetry. Send test traffic only to the DNS servers under test, the target's IPs, and the `192.0.2.1` probe. Never send a URL's path or query.
- Our code is `MIT OR Apache-2.0`. Slint is used under GPLv3 and only `crates/gui` may depend on it.
- `cli`, `tui` and `gui` contain no measuring, ranking or Windows networking code.
- Working name `dnspick`. Define it once as `dnspick_platform::APP_NAME` and use that for folders.
- Packages: `dnspick-core`, `dnspick-platform`, `dnspick-cli` (binary `dnspick`), `dnspick-tui`, `dnspick-gui`.

## Review Focus

1. A mistyped hostname: say the name doesn't exist, not that DNS servers are blocking it. (Task 3)
2. No internet: finish within seconds with "couldn't reach any DNS server". (Tasks 3 and 6)
3. A damaged server list file: report it and leave the file untouched. (Task 2)
4. Pasted input with spaces, capitals, a trailing dot or non-English letters: works. (Task 1)
5. Starting a second test while one is running: the old one is cancelled and its late results are ignored. (Tasks 9 and 10)

## Files

```
Cargo.toml  LICENSE-MIT  LICENSE-APACHE  README.md  .gitignore
crates/core/src/      lib.rs target.rs servers.rs rank.rs lookup.rs verify.rs run.rs
crates/platform/src/  lib.rs types.rs backup.rs elevate.rs windows/{mod,ping,adapter,dns}.rs
crates/cli/src/       main.rs output.rs
crates/tui/src/       main.rs app.rs ui.rs
crates/gui/           build.rs ui/main.slint src/main.rs
.github/workflows/    ci.yml release.yml
```

---

### Task 1: Workspace and address input

**Files:** Create the workspace files, `crates/core/src/{lib,target}.rs`, `crates/platform/src/lib.rs`

**Interfaces — Produces:**
```rust
pub enum Host { Name(String), Ip(IpAddr) }
pub enum Scheme { Https, Http, None }
pub struct Target { pub host: Host, pub scheme: Scheme, pub port: Option<u16> }
pub enum TargetError { Empty, Invalid(String) }
pub fn parse_target(input: &str) -> Result<Target, TargetError>
```

- [ ] **Step 1:** `git init` if the folder is not a repository. Create the workspace with `crates/core` and a `crates/platform` that holds only `APP_NAME`, and make `core` depend on it (add the programs in their own tasks), both license files, and `.gitignore` with `/target`.
- [ ] **Step 2: Failing tests** in `target.rs`:

| Test | Input | Expected |
|---|---|---|
| `plain_host` | `ping-eu.ds.on.epicgames.com` | that name, `None`, no port |
| `url_drops_path_and_query` | `https://Example.com:8443/a?token=x` | `example.com`, `Https`, `8443` |
| `host_with_port` | `example.com:8080` | `example.com`, `None`, `8080` |
| `explicit_default_port_kept` | `example.com:80`, `https://example.com:443` | `80`, `443` |
| `ip_v4`, `ip_v6` | `1.2.3.4`, `[::1]:443`, `::1` | `Ip`, port only for the second |
| `messy_paste` | `"  EXAMPLE.com. \n"` | `example.com` |
| `international` | `münchen.de` | `xn--mnchen-3ya.de` |
| `rejects` | `""`, `"a b"`, `"https://"`, `"ftp://x.com"` | `Empty` for the first, else `Invalid` |

- [ ] **Step 3:** Run `cargo test -p dnspick-core target`. Expected: fails to compile.
- [ ] **Step 4:** Implement with `url::Url`, adding a temporary `http://` when there is no scheme. Try a bare `IpAddr` parse first. `Url::port()` hides a scheme's default port, so read an explicit port from the input text.
- [ ] **Step 5:** Run again. Expected: all pass. Commit `feat: parse target addresses`.

### Task 2: DNS server list

**Files:** Create `crates/core/src/servers.rs`

**Interfaces — Produces:**
```rust
pub struct DnsServer { pub name: String, pub v4: Vec<Ipv4Addr>, pub v6: Vec<Ipv6Addr>, pub builtin: bool, pub enabled: bool }
pub fn builtin() -> Vec<DnsServer>
pub fn presets() -> Vec<(&'static str, &'static str)>      // label, hostname
pub struct ServerStore { /* path */ }
impl ServerStore {
    pub fn open_default() -> Result<Self, StoreError>;     // <user config dir>/dnspick/servers.json
    pub fn at(path: PathBuf) -> Self;
    pub fn all(&self) -> Result<Vec<DnsServer>, StoreError>;   // built-in, then user entries
    pub fn add(&self, s: DnsServer) -> Result<(), StoreError>;
    pub fn update(&self, name: &str, s: DnsServer) -> Result<(), StoreError>;     // rename allowed
    pub fn remove(&self, name: &str) -> Result<(), StoreError>;
    pub fn set_enabled(&self, name: &str, on: bool) -> Result<(), StoreError>;    // built-ins too
}
pub enum StoreError { Damaged(PathBuf), Duplicate, NotFound, Builtin, BadEntry(String), Io(io::Error) }
```

Built-in addresses, read from each provider's own page on 2026-12-29:

| Name | IPv4 | IPv6 |
|---|---|---|
| Cloudflare | 1.1.1.1, 1.0.0.1 | 2606:4700:4700::1111, 2606:4700:4700::1001 |
| Google | 8.8.8.8, 8.8.4.4 | 2001:4860:4860::8888, 2001:4860:4860::8844 |
| Quad9 | 9.9.9.9, 149.112.112.112 | 2620:fe::fe, 2620:fe::9 |
| OpenDNS | 208.67.222.222, 208.67.220.220 | not confirmed: find on an official Cisco/OpenDNS page, otherwise leave empty |
| AdGuard | 94.140.14.14, 94.140.15.15 | 2a10:50c0::ad1:ff, 2a10:50c0::ad2:ff |

- [ ] **Step 1: Failing tests** using a temporary folder: `missing_file_gives_builtins`; `add_then_remove_roundtrip`; `duplicate_name_ignores_case` (`cloudflare` → `Duplicate`); `cannot_change_or_remove_builtin`; `switch_is_remembered` (for a built-in and an own entry); `rename_keeps_switch`; `new_entry_is_enabled`; `needs_one_or_two_v4_and_at_most_two_v6` (`BadEntry`); `damaged_file_is_reported_and_unchanged` (write `{oops`, then `all` and `add` both return `Damaged` and the bytes are identical).
- [ ] **Step 2:** Run `cargo test -p dnspick-core servers`. Expected: fails to compile.
- [ ] **Step 3:** Implement. Write to a temporary file in the same folder, then rename. The file holds `{ "servers": [...], "disabled": [names] }`: only user entries and the names switched off.
- [ ] **Step 4:** Presets: `Fortnite EU`, `Fortnite NA East`, `Fortnite Middle East`, `Fortnite Asia` → `ping-eu`, `ping-nae`, `ping-me`, `ping-asia` + `.ds.on.epicgames.com`. Try `ping-naw`, `ping-nac`, `ping-oce` and `ping-br` with `Resolve-DnsName`; add only those that resolve.
- [ ] **Step 5:** Tests pass. Commit `feat: DNS server list`.

### Task 3: Ranking and verdicts

**Files:** Create `crates/core/src/rank.rs`

**Interfaces — Produces:**
```rust
pub enum Answer { Ok, Unconfirmed, Blocked, NotFound, NoReply, Unreachable }
pub struct Link { pub loss_pct: f64, pub latency_ms: f64 }
pub struct Row {
    pub name: String, pub is_current: bool, pub answer: Answer, pub ips: Vec<IpAddr>,
    pub reply_ms: Option<f64>, pub lookup_fail_pct: f64,
    pub ping: Option<Link>, pub tcp: Option<Link>, pub different_servers: bool,
    pub samples: Vec<Option<f64>>,      // each ping in ms for the chart, None = lost
}
pub enum Metric { Ping, Tcp, ReplyOnly }
pub enum NoVerdict { Intercepted, IpAddress, NameNotFound, NoDnsReachable, NothingUsable }
pub enum Verdict { None(NoVerdict), ReplyOnly { quickest: usize }, KeepCurrent, NoRealDifference { quickest: usize }, Best(usize) }
pub struct Ranking { pub order: Vec<usize>, pub top: usize, pub metric: Metric, pub verdict: Verdict }
pub fn rank(rows: &[Row], intercepted: bool) -> Ranking
pub fn combine_ips(ips: &[Link]) -> Option<Link>          // mean loss, median latency
pub fn mark_overlap(rows: &mut [Row])                     // sets different_servers when no IP is shared
pub fn needs_confirming(rows: &[Row]) -> Vec<usize>       // Ok rows sharing no IP, while two other Ok rows share one
```

`order` holds every row index: ranked rows first, then the rest in input order. `top` is the size of the top group. Indexes in `Verdict` point into `rows`. With `intercepted`, or when nothing is ranked, `order` is the input order, `top` is 0 and `metric` is `ReplyOnly`.

Metric choice, over rows whose answer is `Ok`: `Ping` if all have `ping`; otherwise `Tcp` if all have `tcp`; otherwise `ReplyOnly`.

- [ ] **Step 1: Failing tests.** Use a helper `row(name, reply_ms, ping_ms, loss_pct)` that builds an `Ok`, non-current row.

| Test | Rows | Expected verdict |
|---|---|---|
| `lower_ping_wins` | A 30/60/0, B 10/80/0, current C 10/80/0 | `Best(A)` |
| `loss_beats_ping` | A 10/40/10, B 10/60/0, current C 10/40/10 | `Best(B)` |
| `loss_within_5_points_is_equal` | A 10/40/5, B 10/60/0, current C 10/60/0 | `Best(A)` |
| `ping_within_3ms_or_5pct_is_equal` | 100 vs 105 → same group; 100 vs 106 → not; 10 vs 13 → same; 10 vs 14 → not | check `top` |
| `current_ties_keeps` | A 10/50/0, current B 14/50/0 | `KeepCurrent` |
| `current_slower_reply_only` | A 10/50/0, current B 15/50/0 | `NoRealDifference { A }` |
| `current_unusable_others_tie` | A 10/50/0, B 12/50/0, current C `Blocked` | `Best(A)` |
| `tiny_reply_lead_loses_to_better_link` | A 27/66/0.8, B 29/63/0, current C 24/79/2.5 | `Best(B)` |
| `failures_order_before_reply` | same ping, A reply 5 with 20% failures, B reply 9 with 0% | B before A |
| `unconfirmed_never_wins` | A 5/1/0 `Unconfirmed`, B 10/50/0, current C 10/90/0 | `Best(B)` |
| `mixed_methods_not_compared` | A only `ping`, B only `tcp` | `ReplyOnly` |
| `intercepted` | any rows, `intercepted = true` | `None(Intercepted)` |
| `typo` | no `Ok` rows, at least one `NotFound`, no `Unconfirmed` or `Blocked` | `None(NameNotFound)` |
| `offline` | all `NoReply` | `None(NoDnsReachable)` |
| `all_blocked` | all `Blocked` | `None(NothingUsable)` |

  Also `combine_ips` of (0%, 10 ms), (10%, 20 ms), (20%, 90 ms) → 10%, 20 ms, and empty → `None`. For `mark_overlap`, two rows sharing one IP are `false` and a third sharing none is `true`. For `needs_confirming`: two agree and one differs → only the odd one; all three differ → none; a single `Ok` row → none.
- [ ] **Step 2:** Run `cargo test -p dnspick-core rank`. Expected: fails to compile.
- [ ] **Step 3:** Implement the spec's Ranking section. Verdict checks run in spec order. "Ties for first" means in the top group, same lookup failure rate as the first row, and a reply under 5 ms slower than the quickest at that rate. Those ties are ordered by loss, then ping.
- [ ] **Step 4:** Tests pass. Commit `feat: ranking and verdicts`.

### Task 4: Windows ping, adapters and reading DNS

**Files:** Create `crates/platform/src/types.rs`, `windows/{mod,ping,adapter,dns}.rs`; modify `crates/platform/src/lib.rs`

**Interfaces — Produces** (all blocking):
```rust
pub const APP_NAME: &str = "dnspick";                  // already there from Task 1
pub struct Adapter { pub id: String /* {GUID} */, pub name: String, pub index: u32, pub is_tunnel: bool }
pub struct FamilyDns { pub servers: Vec<IpAddr>, pub profile: Vec<IpAddr> }   // both empty = automatic
pub struct DnsState { pub v4: FamilyDns, pub v6: FamilyDns }                  // serde, Eq
pub fn ping(ip: IpAddr, timeout: Duration) -> io::Result<Option<Duration>>    // None = no reply
pub fn adapters() -> io::Result<Vec<Adapter>>
pub fn active_adapter() -> io::Result<Adapter>          // connected, non-tunnel, lowest-metric default route
pub fn route_uses_tunnel() -> io::Result<bool>          // route to 1.1.1.1
pub fn configured_dns(adapter_id: &str) -> io::Result<DnsState>
pub fn effective_dns(adapter_id: &str) -> io::Result<Vec<IpAddr>>   // what Windows uses, including from the router
```

- [ ] **Step 1: Failing tests:** `ping_loopback_v4` returns `Some`; `parse_server_list` accepts `"1.1.1.1 8.8.8.8"`, `"1.1.1.1,8.8.8.8"` and `""`; `is_tunnel(if_type, description)` is true for types 23, 53, 131 and any type described as `TAP-Windows Adapter V9`, and false for type 6 `Hyper-V Virtual Ethernet Adapter` and type 71.
- [ ] **Step 2:** Run `cargo test -p dnspick-platform`. Expected: fails to compile.
- [ ] **Step 3:** Implement ping with `IcmpSendEcho` / `Icmp6SendEcho2`. Timeouts and unreachable replies are `Ok(None)`. IPv4 ping and reading DNS were confirmed without admin on 2026-12-29. IPv6 ping failed on that PC, so callers must treat an `Err` as "no reply".
- [ ] **Step 4:** Implement adapters with `GetAdaptersAddresses` (including gateways and DNS servers) and `GetBestInterfaceEx`; DNS with `GetInterfaceDnsSettings`, once per family, using the `DNS_SETTING_IPV6` flag. Free results with `FreeInterfaceDnsSettings`.
- [ ] **Step 5:** Add `crates/platform/examples/show.rs`, which prints the active adapter, both DNS views and `route_uses_tunnel`. Run it from a non-admin terminal and compare with `ipconfig /all`. Expected: they match, and the tunnel value is `true` while v2rayN's TUN is on.
- [ ] **Step 6:** Commit `feat: Windows ping and network reading`.

### Task 5: Lookups and answer checks

**Files:** Create `crates/core/src/{lookup,verify}.rs`

**Interfaces — Produces:**
```rust
pub enum Reply { Ips(Vec<IpAddr>), NotFound, Failed }
pub struct Lookup { pub reply: Reply, pub median_ms: Option<f64>, pub fail_pct: f64 }
pub async fn query(server: SocketAddr, host: &str, rtype: RecordType, timeout: Duration) -> Reply
pub async fn lookup(server: SocketAddr, host: &str) -> Lookup
pub fn is_public(ip: IpAddr) -> bool
pub async fn tls_valid(ip: IpAddr, port: u16, host: &str) -> bool          // 3 s limit
pub async fn tcp_link(ip: IpAddr, port: u16) -> Option<Link>               // 5 connects, 1 s each; None if all fail
```

- [ ] **Step 1: Failing tests** against a fake DNS server on `127.0.0.1:0`: `returns_a_records_through_cname`; `falls_back_to_aaaa_when_no_a`; `nxdomain_is_not_found`; `silent_server_fails_within_timeout`; `ignores_reply_with_wrong_id_or_question`; `truncated_reply_retries_over_tcp`; `counts_failures` (1 of 5 timed queries dropped → 20%); `warm_up_not_counted` (first reply delayed 300 ms → median under 100 ms).
- [ ] **Step 2: Failing tests** for `is_public`: false for `0.0.0.0`, `127.0.0.1`, `10.0.0.1`, `172.16.0.1`, `192.168.1.1`, `169.254.1.1`, `100.64.0.1`, `192.0.2.1`, `198.18.0.1`, `224.0.0.1`, `::`, `::1`, `fc00::1`, `fe80::1`, `2001:db8::1`, `::ffff:10.0.0.1`; true for `1.1.1.1`, `3.66.90.156`, `2606:4700:4700::1111`.
- [ ] **Step 3:** Run `cargo test -p dnspick-core`. Expected: fails to compile.
- [ ] **Step 4:** Implement `query` on a fresh connected tokio UDP socket with a random ID, using hickory-proto only to encode and decode. `lookup` sends one discarded warm-up, then 5 timed queries one after another, with a 2 s timeout, and merges the IPs from all of them. If the warm-up and the first two timed queries all fail, stop early with 100% failures.
- [ ] **Step 5:** Tests pass. Commit `feat: DNS lookups and answer checks`.

### Task 6: Running a test

**Files:** Create `crates/core/src/run.rs`, `crates/core/tests/live.rs`

**Interfaces — Consumes:** everything above. **Produces:**
```rust
pub enum Interception { Vpn, Network }
pub struct Report {
    pub target: String, pub rows: Vec<Row>, pub ranking: Ranking,
    pub interception: Option<Interception>, pub through_tunnel: bool,
    pub ip_link: Option<Link>,          // set only when the target is an IP
}
pub enum Event { Started(Vec<String>), LookedUp { row: usize, reply_ms: Option<f64> }, Pinged { row: usize, ms: Option<f64> }, Finished(Report) }
pub async fn run_test(target: Target, servers: Vec<DnsServer>, tx: UnboundedSender<Event>)
```
`servers` must be only the enabled ones; `run_test` adds the current DNS. An IP shared by several rows sends `Pinged` for each of them. A row's `samples` are the pings of its first IP that answers. `pub fn rerank(report: &Report, active: &[String]) -> Ranking` gives the verdict for the rows still switched on, without testing again.
Cancel by aborting the task that runs it. `Report` and its parts implement `Serialize` for `--json`.

- [ ] **Step 1: Failing tests** for the pure helpers: `with_current(servers, effective: &[IpAddr])` uses the first effective IPv4 address, or IPv6 if there is none, skipping `fec0::/10` and link-local addresses; marks an existing row current when it lists that address, otherwise adds a row named `Current`; `row_status` gives `Blocked` when all IPs are non-public, and keeps only the public ones otherwise; `interception(dns_answered, ping_answered, tunnel)` gives `None` for (false, false, any), `Vpn` for (true, false, true) and `Network` for (false, true, false).
- [ ] **Step 2:** Implement `run_test` in this order:
  1. IP target: ping it 20 times, finish with `None(IpAddress)`.
  2. Probe `192.0.2.1` with one DNS query and one ping, 1 s each, in parallel.
  3. Look up through all servers in parallel, on port 53 of each server's first IPv4 address (or IPv6 if it has none).
  4. For `https`, drop IPs that fail `tls_valid`; none left → `Blocked`. Otherwise call `mark_overlap`, and for the rows in `needs_confirming` require one IP that passes `tls_valid` on 443, or the row is `Unconfirmed`.
  5. Ping each unique IP 20 times, 200 ms apart, 1 s timeout, at most 16 IPs at once, in `spawn_blocking`. An IP with no replies at all has no ping result. If any `Ok` row has no ping result, run `tcp_link` on all unique IPs, on the given port, or 80 for `http`, or 443.
  6. An `Ok` row with neither result becomes `Unreachable`. Combine, rank, send `Finished`.
- [ ] **Step 3:** Add `#[ignore]` live tests: `example.com` with the built-ins finishes under 30 s with a verdict or an interception; a server list of only `192.0.2.1` finishes under 15 s.
- [ ] **Step 4:** Run `cargo test -p dnspick-core` and `cargo test -p dnspick-core -- --ignored`. Expected: pass. Commit `feat: run a full test`.

### Task 7: CLI for testing, and the Fortnite check

**Files:** Create `crates/cli/src/{main,output}.rs`

**Interfaces — Produces:** `pub fn verdict_text(report: &Report) -> String` in `dnspick-core` (`run.rs`), shared by all three programs.

- [ ] **Step 1: Failing tests** for `verdict_text`:

| Verdict | Text contains |
|---|---|
| `Best` | `Best for <target>: <name>`, plus `Your current DNS gave no usable answer` when its row isn't `Ok` |
| `KeepCurrent` | `Keep your current DNS` |
| `NoRealDifference` | `No real difference` and the quickest name |
| `ReplyOnly` | `couldn't compare the connection`, never `best` in any case |
| `Intercepted` | `VPN` or `your network`, matching the kind |
| `IpAddress` | `DNS doesn't apply to an IP address` |
| `NameNotFound` | `doesn't exist` |
| `NoDnsReachable` | `couldn't reach any DNS server` |

- [ ] **Step 2: Failing tests** for exit codes: a report with any `None(..)` verdict → 3, otherwise 0; clap usage errors → 2; other errors → 1.
- [ ] **Step 3:** Implement `test <address> [--json]`, `list`, `add <name> <ip>...`, `edit <name> [--name <new>] <ip>...`, `remove <name>`, `enable <name>`, `disable <name>` and `status`. Table columns: DNS, Reply, Ping (or Connect), Loss, Note. Missing values print `can't measure`. Results go to stdout; progress and warnings go to stderr.
- [ ] **Step 4:** Tests pass. With v2rayN's TUN on, run `cargo run -p dnspick-cli -- test ping-eu.ds.on.epicgames.com`. Expected: the VPN warning, no winner, exit code 3. Commit `feat: CLI testing commands`.
- [ ] **Step 5: CHECKPOINT with the owner.** First have them `add` the DNS servers they actually swap between. Then ask them to turn v2rayN off, run the same command for their own region, and save it with `--json > result.json`, in case this session loses its connection meanwhile. Record in the README whether the DNS servers returned different Epic IPs. Do not start Task 8 until they have seen the result and want to go on.

### Task 8: Changing and restoring DNS

**Files:** Create `crates/platform/src/{backup,elevate}.rs`; modify `windows/dns.rs`, `crates/cli/src/main.rs`

**Interfaces — Produces:**
```rust
pub enum Change { Set { adapter: String, v4: Vec<Ipv4Addr>, v6: Vec<Ipv6Addr> }, Restore { adapter: String }, Automatic { adapter: String } }
pub enum ChangeError { Declined, NoBackup, BackupFailed, AdapterGone, RolledBack, RollbackFailed, Other(i32) }
pub fn apply(change: Change) -> Result<(), ChangeError>              // blocking; asks for admin when needed
pub fn run_elevated_if_requested(args: &[String]) -> Option<i32>     // first line of every program's main
pub fn backups() -> io::Result<Vec<String>>                          // adapter IDs that have a backup
// backup.rs, pure:
pub struct Entry { pub original: DnsState, pub last_applied: DnsState }
pub fn original_to_keep(existing: Option<&Entry>, now: &DnsState) -> DnsState
```

- [ ] **Step 1: Try it first, with the owner present.** Changing DNS needs their approval of the Windows prompt. In a throwaway example, record the current settings, then on the active adapter: set a DNS in Windows Settings and note whether `NameServer` or `ProfileNameServer` changes; set the other through the API and see which one `effective_dns` reports. Put the original settings back and confirm. Write the finding as a comment in `windows/dns.rs`. If a profile value wins, Set must clear it; the backup already stores both.
- [ ] **Step 2: Failing tests:** `original_to_keep` returns `now` with no entry, the old original when `now == last_applied`, and `now` when they differ. `encode_args`/`decode_args` round-trip every `Change`; decoding rejects a non-GUID adapter, a hostname, an extra argument, a file path, three IPv4 addresses, and IPv4 in the IPv6 list. Every `ChangeError` survives a round trip through its exit code.
- [ ] **Step 3:** Implement the elevated side in this order: validate, read current settings, write the backup, apply both families, flush with `System32\ipconfig.exe /flushdns` (full path from `GetSystemDirectoryW`), read back and compare. On failure, reapply the settings just read → `RolledBack`, or `RollbackFailed`. Restore deletes its entry only after the read-back matches.
- [ ] **Step 4:** Backup file: `<ProgramData>\dnspick\backup.json`, a map from adapter ID to `Entry`. Get ProgramData from `SHGetKnownFolderPath`, not the environment. Create the folder writable by Administrators and SYSTEM and readable by Users. If it already exists as a link, or is owned by anyone else, return `BackupFailed`. Write to a temporary file, then rename.
- [ ] **Step 5:** Implement elevation with `ShellExecuteExW`, verb `runas`, hidden window; wait, then map the exit code. `ERROR_CANCELLED` → `Declined`. If already elevated, run directly.
- [ ] **Step 6:** CLI: `set <name>`, `restore`, `auto`, each with `--adapter <name>`. Print the adapter name. Warn when the entry has no IPv6 address, and when `route_uses_tunnel()` is true. `status` lists adapters with backups. `Declined` → exit code 4.
- [ ] **Step 7: By hand, with the owner:** set, set another, restore → the original is back. Set, change it in Windows Settings, set again, restore → the Windows Settings value is back. Decline the prompt → exit code 4 and nothing changed. Repeat from a manual starting DNS, and on Ethernet if available.
- [ ] **Step 8:** Commit `feat: set, restore and automatic DNS`.

### Task 9: TUI

**Files:** Create `crates/tui/src/{main,app,ui}.rs`

**Interfaces — Produces:** `App::update(&mut self, Msg) -> Option<Action>`, with `Msg::{Key(KeyEvent), Test { run: u64, event: Event }, Changed(Result<(), ChangeError>)}` and `Action::{StartTest { run: u64, target: Target }, Apply(Change), Quit}`.

- [ ] **Step 1: Failing tests** on `App::update`: Enter with a valid address gives `StartTest`; Enter with a bad one shows an error and gives `None`; `late_events_ignored` (start run 1, start run 2, feed an event from run 1 → state unchanged); `s` on a selected row gives `Apply(Set)`; `r` gives `Restore`; `a` gives `Automatic`; keys typed in the address box never trigger actions; `Declined` shows "Cancelled", not an error.
- [ ] **Step 2: Failing tests** for the list: Space gives `Action::Save(StoreChange::Enabled)`; `n`, `e` and `x` add, edit and remove; `e` and `x` on a built-in or in-use DNS show a message and give `None`; Enter with everything off shows "Turn on at least one DNS first". Add `Save(StoreChange)` to `Action`, with `StoreChange::{Enabled(String, bool), Add(DnsServer), Update(String, DnsServer), Remove(String)}`. Then a failing test with ratatui's `TestBackend` at 80x24: a finished report shows `<- best` on the right row, the verdict text and the current DNS.
- [ ] **Step 3:** Add `crates/core/src/settings.rs`: `Settings { theme: Theme, accent: Accent }`, `Settings::load() -> Settings` (defaults when missing or damaged) and `save()`, in `settings.json` next to the DNS list, with a round-trip test and a damaged-file test. Implement the TUI to match the mockup's Terminal view, using the saved accent. Tab moves between the address box, presets and table. Starting a test aborts the previous task. `apply` runs in `spawn_blocking`. Always restore the terminal on exit and on panic.
- [ ] **Step 4:** Tests pass. Run it, test an address, resize the window, quit. Commit `feat: TUI`.

### Task 10: GUI

**Files:** Create `crates/gui/{build.rs,ui/main.slint,src/main.rs}`

- [ ] **Step 1:** Build the window to match `mockup-b/index.html`, state by state (its "Show result" list), at 800 x 500. Bundle Figtree and Unbounded with their OFL texts. Reuse the title bar logic, resize grips and icon font, not the colours, from the owner's `C:\Other\P\Rust\Projects\vpn-killswitch` (`ui/app.slint`, `src/titlebar.rs`; Apache-2.0, same owner). The DNS list with its switches is also the results table. Add and edit share one dialog. Settings holds the theme, the accent color and About with licenses. Colours for all five accents, light and dark, come from the mockup's `:root` and `data-accent` blocks. Load and save theme and accent through `Settings` from Task 9. Set `windows_subsystem = "windows"` for release builds.
- [ ] **Step 2: Failing test** `report_to_rows(&Report) -> Vec<UiRow>`: ranked order is kept, the best row has the text `best` (not only a colour), and missing values read `can't measure`.
- [ ] **Step 3:** Run tokio on its own thread and send events back with `slint::invoke_from_event_loop`. Give each test a run number, abort the previous task, and drop events from older runs. Disable Set, Restore and Automatic while a change is in progress.
- [ ] **Step 4:** Tests pass. By hand: drag, maximize, restore and resize the window; add, edit, switch off and remove a DNS, change the accent, restart, and check both were remembered; use every control with only the keyboard; press Test twice quickly; decline the admin prompt; set and restore. Check at 100% and 200% display scaling, in light and dark mode.
- [ ] **Step 5:** Commit `feat: GUI`.

### Task 11: Release

**Files:** Create `README.md`, `.github/workflows/{ci,release}.yml`

- [ ] **Step 1:** README: what it does; what DNS can and cannot change for games; the VPN warning; how to undo; the unsigned-download warning; privacy; licenses, including that the GUI download is under GPLv3.
- [ ] **Step 2:** `ci.yml` on `windows-latest`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- [ ] **Step 3:** `release.yml` on a `v*` tag: build with `--release --locked`, then attach two zips and their SHA-256 checksums to a draft GitHub release: CLI with TUI, and GUI with the GPLv3 text. Include third-party license notices in both.
- [ ] **Step 4:** Run the three CI commands locally. Expected: clean. Commit `chore: README, CI and release`.
- [ ] **Step 5: Ask the owner** for the final name and replace the working name everywhere. Create the GitHub repository, push and tag only when they say so.
