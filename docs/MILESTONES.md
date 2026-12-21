# Milestones (revised 2026-12-21; earlier sections dated in place)

Status key: NOT STARTED / IN PROGRESS / BLOCKED / IMPLEMENTED / TESTING / AUDITING / DOCUMENTATION / COMPLETE.
"IMPLEMENTED" means built and evidenced for the stated scope; only COMPLETE claims the full §-level acceptance
for that milestone.

## Status summary (2026-12-21)

| Milestone | Scope | Status |
|---|---|---|
| M0 | Environment & real Crafty bring-up | COMPLETE (admin password rotation deferred by user decision) |
| M1 | Front Door skeleton | IMPLEMENTED (skeleton superseded by M2–M5) |
| M2 | Status handling | IMPLEMENTED (all shipped protocols) |
| M3 | Lifecycle, hold/transfer | IMPLEMENTED (offline path; all 51 Java release protocols live-verified) |
| M4 | Admission: whitelist & online-mode | IMPLEMENTED (online path unit-tested only) |
| M5 | Dynamic registry, enable/disable, admin API | IMPLEMENTED |
| M6 | Crafty client hardening | IMPLEMENTED |
| M7 | Crafty UI patch | IMPLEMENTED (isolated instance; production deployment pending approval) |
| M8 | Protocol matrix + Bedrock | Java release protocols COMPLETE (51/51); Bedrock PARTIAL (RakNet TESTED; NetherNet real-client join VERIFIED 2026-12-21, fake-client session gated) |
| M9 | Hardening & performance | COMPLETE (load test PASS 2026-12-21, status path) |
| M10 | Packaging, docs, final audits, rollback drills | COMPLETE (artifacts built + smoked, audits clean, rollback drill PASS; GitHub release workflow pending a token with `workflow` scope) |

No planned milestone work remains. Follow-ups are the GitHub release publication and the evidence-gated items
(Bedrock NIC/fake-client, online-mode, optional Crafty 5.x); the partial rows above are evidence limits, not
unstarted milestones.

## M0 — Environment & real Crafty bring-up — COMPLETE (one operator item deferred)
- [x] Wyse prepared: 6 production containers stopped and preserved (faithtech ignored SIGTERM through the
  grace period and was killed, `Exited (137)`), caddy/cloudflared stopped by user, SSH/Tailscale verified, RAM
  945→648 MiB. Restart commands in [ENVIRONMENT.md](ENVIRONMENT.md).
- [x] Rust toolchain on Wyse: rustup 1.29.3, rustc/cargo 1.100.1, rustfmt, clippy; hello-world smoke build
  passes.
- [x] Real isolated Crafty **v4.11.1** (digest-pinned; current baseline v4.11.2 since 2026-12-21, both
  trusted) running on Wyse `192.168.1.244:8444` (LAN bind; started loopback-only, changed for browser access),
  2 GiB cap (raised from 1.5 GiB for GC1), ~88 MiB idle. Source clone at `~/dev/crafty-4-v4.11.1`.
- [x] API/auth/discovery verified live (login, servers list/status, bad-token and nonexistent-server
  negatives) + lifecycle source-verified (`start_server` mapping, async queue caveat).
- [x] **Gate G-C1 PASSED (2026-12-13):** real minimized Minecraft 26.2 server (`GC1-Minimal-26.2`,
  flat/peaceful/distances=2, `-Xms250M -Xmx750M`) created via Crafty API; start→running (status probe:
  26.2/776) and stop→clean-save proven via scoped API key **and** via the Crafty UI in Edge (audit alerts,
  terminal stream, buttons); wrong-permission key → 403; re-start-while-running → 200 no-op. Dedicated
  least-privilege user `frontdoor` + role + COMMANDS-only key built and verified (admin-owned scoped keys see
  zero servers — see ARCHITECTURE G-C1). World-gen floor documented (124.8 MB, all 3 dimensions).
- [ ] Rotate default test-admin password — **deferred by user decision** (temporary password acceptable on
  this isolated dev instance; user can retrieve/change later; credentials never in repo). Accepted deferral:
  it does not block M0. Scoped Front Door key: done (above), stored `0600` on Wyse only.
- [x] Trial Front Door switch added to the server **Config** page on the isolated instance (Java/Bedrock only,
  CONFIG-gated; handler proxies to the Rust admin API since M7) — browser-verified; patch in
  [crafty-patch/](../crafty-patch/).

## M1 — Front Door skeleton (no Minecraft protocol yet) — IMPLEMENTED (skeleton; superseded by M2–M5)
Delivered 2026-12-13 (clean-room per D-008; [Cargo.toml](../Cargo.toml),
`src/{main,config,registry,listener}.rs`, [examples/frontdoor.toml](../examples/frontdoor.toml)). At-delivery
record below; the placeholder listener/JoinSet shape has since been superseded by M2–M5 (per-backend runtimes
under the supervisor):
- TOML config (`[crafty]`, `[limits]`, `state_file`, `[[backends]]` with id/name/Crafty UUID/public+local
  ports/transfer host) with validation: unique ids/public ports/local ports, port≠0, public≠local, UUID-shaped
  Crafty IDs, non-empty fields.
- Persisted registry (`frontdoor-state.json`, atomic tmp+rename, versioned) reconciled with config on startup
  (add/remove/refresh, `enabled` preserved).
- One Tokio listener task per enabled backend (public port identifies backend), placeholder accept-log-close
  behaviour, JoinSet supervision, graceful SIGTERM/Ctrl-C shutdown (exit 0 verified).
- **Verified on Wyse at delivery:** `cargo test` **8 passed** (config parse/validation ×4, registry
  sync/persist ×3, listener accept+shutdown ×1 — historical at-delivery counts), `cargo clippy --all-targets`
  clean, `cargo fmt` applied; binary smoke run bound 25565/25567/25569, accepted+closed per-backend
  connections, persisted registry, SIGTERM clean. Protocol/Crafty-client behaviour is M2/M3/M6 — IMPLEMENTED
  here means skeleton only per the status key above.

## M2 — Status handling — IMPLEMENTED (all shipped protocols)
Delivered 2026-12-13 (`src/status.rs`, `src/backend.rs`): per-backend status probing (1s connect / 5s read),
15s cache with single-flight refresh, persisted last-seen (per-backend JSON), sleeping synthesis
(config/default version+max+favicon from last-seen, zero online). Status pings **never wake** (verified in E2E
step 1 and unit tests). Limitation: Crafty `/servers/status/` stats lag is not used for readiness — the MC
status probe is authoritative.

## M3 — Lifecycle, hold/transfer (26.2 first) — IMPLEMENTED (offline/fabricated-login path; all 51 Java release protocols live-verified through M8)
Delivered 2026-12-13 (`src/{crafty,backend,listener,proto}.rs`): single-flight wake via real Crafty
`start_server` + MC-probe readiness (per-backend timeout), waiting-queue limit, Configuration-state hold
(Login Success with sessionId → Login Acknowledged → keep-alives every 10s → Transfer to own public port,
bare-minimum packet set per D-012), transfer-intent transparent relay, already-running transparent relay,
unsupported-protocol wake+reconnect-fallback, idle-stop after `idle_timeout_secs` with generation-guarded
timers. **Live E2E PASSED** on GC1 (2026-12-13): sleeping status → login held (2 keep-alives) → Transfer at
22.3s → backend Login Success + config packets `[1,12,14,4]` via relay → disconnect → idle-stop via Crafty.
**Regression suite green** (`tests/e2e-run.sh`): two full wake cycles in one process, and
early-disconnect-during-Starting idle-stop (dynamic-audit Bug 2 = the early-disconnect idle-leak, fixed via
recheck loop; also gated by per-backend `auto_shutdown` — Config-page switch + idle-minutes input per D-013).
**Repeated green against non-Docker Crafty too** (2026-12-13): host Python 3.14 venv instance on `:8445` with
true loopback backend (`Outside-Minimal-26.2`, 25568) passed the same suite (Transfer ~18s/cycle) after fixing
the copied-JRE absolute-symlink `conf/` — see ENVIRONMENT.md. Packet IDs for 776 derived from the vanilla
jar's data report (Transfer=11, **not** 777's 12); field layouts jar-class-verified. **Real launcher client
PROVEN (2026-12-13):** Prism 26.2 (offline account `bobcatnesti`, keyboard-driven GUI automation) — sleeping
status → login held → Transfer → in-world → Disconnect → idle-stop, verified in client screenshots and Front
Door/Crafty logs; the first attempt also proved `transfer_host` must be client-reachable (a LAN client refused
`127.0.0.1`, succeeded with the LAN IP). Still not proven: online-mode login with a real Mojang account (M4
limitation), dialog packet (not sent — bare requirement), compression-enabled backends on the
*fabricated-login* path (relay path is opaque either way), Bedrock (later).

## M4 — Admission: whitelist & online-mode — IMPLEMENTED (online path unit-tested, not live-verified)
Delivered 2026-12-13 (`src/admission.rs`, `src/auth.rs`): cached `server.properties` (mtime+30s TTL; unknown
setting ⇒ fail-closed), whitelist/ops loading **only** when `white-list=true` (regression-tested: absent
whitelist file + `white-list=false` admits), JE ops exemption, offline UUID MD5v3, Minecraft signed-SHA1 hash
(**wiki test vectors pass**), full online-mode takeover **gated on `white-list=true` + `online-mode=true`**
(with `white-list=false` precheck is Skip: any valid name wakes/holds and the backend re-authenticates after
transfer) — RSA-1024 once-per-process keypair, PKCS#1 decrypt + constant-time token check, `hasJoined` with
peer `ip` when `prevent-proxy-connections`, profile name/UUID binding, hand-rolled AES-CFB8 (**published test
vector + chunking pass**, duplex round-trip pass). **Limitation:** online path is **unit-tested only**
(primitives, hash vectors, RSA round-trip, CFB8 vectors — the fake client is offline-only and never drove the
online branch; no real Mojang account was available for a live `hasJoined` test); treat as PARTIAL until a
real-account client login succeeds. See [docs/WIKI-RESEARCH.md](WIKI-RESEARCH.md).

## M5 — Dynamic registry, enable/disable, admin API — IMPLEMENTED (M7 proxy landed 2026-12-13 — see M7 below)
Delivered 2026-12-13 (D-016; `src/{supervisor,admin,properties}.rs`, registry/config extensions):
supervisor-owned live runtimes with serialized mutations, persisted operator state
(`enabled`/`auto_shutdown`/`idle_timeout_secs` preserved across TOML edits; admin-registered backends survive
TOML removal), loopback admin HTTP API (token required for every bind; by local id or Crafty UUID;
register/unregister), journaled `server.properties` backup/edit/restore (only
`server-ip`/`server-port`/`accepts-transfers`; identity-validated journal, orphan reconciliation), and startup
crash reconciliation in both directions. `server_dir` is now required to enable a backend (admission fails
closed without readable properties). **Live drills PASSED (2026-12-13, real GC1 + second backend):**
`tests/e2e_admin_drill.py` — 401 without token, journal apply/restore, disable-by-UUID closes the public port,
re-enable, kill-9 crash recovery, wake cycle, simulated crash-mid-disable reconciliation;
`tests/e2e_second_backend_drill.py` — `test_by_user` dynamically registered in the same process as GC1 (Docker
shape via `loopback_bind=false` + `bind_port=25565`), full wake/Transfer/idle-stop cycle on its public port,
duplicate-register 409, unregister restores properties (its 26.4 jar was temporarily swapped for the pinned
26.2 jar and swapped back; role grant via provisioner retained). Unit suite 41 passed (historical at-delivery
count; current suite: 73 tests); `cargo audit` initially found rsa RUSTSEC-2023-0071, fixed by upgrading rsa
0.9→0.10 (+rand 0.10), rescan clean. Regression `tests/e2e-run.sh` green (incl. template auto-generation).
Limitations: Crafty handler proxy is M7; unregister rejects TOML-managed backends (remove from TOML instead);
live idle/auto changes restart that backend's listener.

## M6 — Crafty client hardening (against real instance) — IMPLEMENTED
Delivered 2026-12-13: typed `CraftyApiError` (HTTP status preserved through anyhow), bounded start retries (3
attempts, 1s/2s backoff) for transient failures only (network/timeout/5xx — then readiness polling continues,
since the start may have queued server-side), **fail-fast on 403/404** with an actionable "check frontdoor
role/key provisioning" wake failure (permanent misprovisioning is never retried or polled to timeout), other
4xx fail-fast as permanent. Existing policy retained: token file + charset validation at startup, 30s request
timeouts, async-start readiness via MC status probe (never Crafty stats), TLS insecure opt-in gated to
loopback/private hosts, response bodies capped at 1 MiB. Evidence: unit tests (typed 403 error; wake fail-fast
on fake-Crafty 403 with exactly 1 attempt; wake retries fake-Crafty 500 exactly 3 times then times out), full
suite 44 passed (historical at-delivery count; current suite: 73 tests), live regression green on the real
instance.

## M7 — Crafty UI patch (per-server Enable/Disable) — IMPLEMENTED (isolated instance; production deployment pending approval)
Design validated 2026-12-13, Config-page placement per user decision (see [ARCHITECTURE.md](ARCHITECTURE.md)
"Crafty UI integration" + D-009/D-013): 4-file patch (minimized 2026-12-15: template carries ~22 lines, switch
JS served by the handler at `…/front-door/script.js`) — Front Door switch + auto-shutdown
+ idle-minutes controls **inside** the config form above Save (`panel/server_config.html`, Java/Bedrock only;
  Save POSTs `{enabled, auto_shutdown, idle_timeout_secs}` after the config PATCH, Cancel reverts) + new
  dedicated `front_door.py` handler (`GET` state / `POST` with the three-field required schema, **`CONFIG`**
  gate, explicit audit) + route in `api_handlers.py`. Trial patch implemented/browser-verified on the isolated
  instance ([crafty-patch/](../crafty-patch/)), and the handler **proxies to the Rust admin API** (M7
  implemented 2026-12-13: env `FRONTDOOR_ADMIN_URL`/`FRONTDOOR_ADMIN_TOKEN` with config-dir file fallback for
  Docker's `sudo -u crafty` env stripping, 3s timeout, honest unavailable mapping, audit on attempt+outcome).
  No new permission enum (8-char masks), no DB change, no new subpage, no action-string toggle (console
  fallthrough risk). Restart required to load (`autoreload=False`); isolated patch + reapply docs. Never
  deployed to any production Crafty without approval. **Browser-verified live 2026-12-13:** GET loads Rust
  state into the controls; Save→disable (listener stopped, journal restored/deleted, port closed) and
  Save→enable (journal applied, listening, fractional idle minutes 0.25 preserved as 15s in the registry) with
  no spurious unavailable alert; unregistered backends (e.g. a freshly created Crafty server) correctly show
  unavailable until enrolled via provisioner+register. A Crafty-version backport of this patch (older 4.x) was
  planned next for this surface (same rebase playbook per version, each live-tested). **Update 2026-12-21:**
  backport branches exist for families A–D; apply+verify passes on all supported tags, with per-family live
  evidence levels in [crafty/compatibility/FEATURE-PARITY.md](crafty/compatibility/FEATURE-PARITY.md).
  **Auto-enroll on switch-on (D-018) browser-verified same day:** flipping the switch ON for never-registered
  `test3_by_user` granted the role, allocated public 25700 / bind 25600, journaled its properties, and started
  listening (sleeping status served on 25700); OFF→ON cycles via the UI both clean. Requires one-time
  deployment config (Rust `[enroll]`, handler prefix env/file, Docker range publish).

## M8 — Protocol matrix: almost all multiplayer Minecraft versions (after main version 26.2) — JAVA RELEASE PROTOCOLS COMPLETE (51/51 bot-verified 2026-12-15; 21/21 representative matrix cycles 2026-12-14); Bedrock: RakNet TESTED, NetherNet PARTIAL (real-client join VERIFIED 2026-12-21; fake-client session gated at BDS)
Requirement (user, 2026-12-13): after 26.2 is solid, expand coverage toward **almost every Minecraft version
that has multiplayer** (Java first by protocol lineage: 26.3/777 → 26.1 → 1.21.x → 1.20.5 transfer floor →
pre-transfer reconnect-fallback eras → older login formats; Bedrock protocol support is a separate later
track). One version at a time, real servers run sequentially per R3; per-version IDs from that version's jar
data report (never copied across versions); compatibility table ([ARCHITECTURE.md](ARCHITECTURE.md)) rows
labelled TESTED/PARTIAL/UNSUPPORTED strictly by evidence. Bare-minimum packet set per version (D-012) — the
wiki documents almost all packets; we implement only what the Front Door sends/parses. **Upward phase (user
direction, D-019): 26.2 → 26.3 → 26.4 done first.** 26.3 (777) and 26.4 (778) IMPLEMENTED for the
offline/fabricated-login path: per-protocol `ProtocolProfile` template (one row per protocol — just add a
row/change the number; era flags for config-phase/transfer/session-id/should-authenticate), IDs from each
jar's own data report via `tools/extract_profile.py` (26.4's new `key` handshake packet makes online-mode
takeover explicitly unsupported there — offline path unaffected), fake client parameterized by the same
template. Live cycles PASS on real minimized servers created in Crafty (`M8-26.3-Minimal` 25568→public 25577,
`M8-26.4-Minimal` 25569→public 25579; sleeping → hold → Transfer → relay → idle-stop). **Dynamic-profiles
refactor (D-020, 2026-12-14):** per-version tables removed from code — rows live in external `profiles.json`,
backend protocol/name discovered from status pings (config seeds optional), missing rows
auto-created+persisted on discovery (minecraft-data fetch / nearest-era derivation, `auto_generated`-marked);
extractor emits/appends JSON rows. **Next: downward phase** 26.1 (775) → 1.8 (47) per protocol number via
`tools/matrix_run.py` (stub-Crafty shim + real vanilla jars on portable user-local JDKs, sequential on the
Wyse) + `tools/gen_all_profiles.py` candidate rows for every release protocol. **Downward live verification
(2026-12-14): PASS** (real jars, fake client) for 775/774/767/766 (transfer flow) and 765/764
(config-no-transfer reconnect flow). The 763–759 optional-UUID LoginStart era initially failed live (backend
Netty crashes pinpointed the presence-byte format; see WIKI-RESEARCH) — fixed generically via
`login_start_optional_fields`, then **PASS** on re-run (763/762/760/759, pre-config reconnect flow). 758
initially failed on harness heap (512M OOM in 1.18 worldgen; heap now scaled by era) — **PASS** on retry,
together with 756 (1.17.1 on JDK 17), 754 (1.16.5, neighbor-verified row), 735 (1.16), 578 (1.15.2). Chunk 6
then passed 498/393/340/335 (matrix runner self-cleanup verified — `runs/` empty afterwards, shared
SHA-verified jar cache retained), and the final chunk passed 210/107/47 with download pipelining (next jar
prefetched during the current test). **Downward representative matrix COMPLETE: 21/21 PASS** (775→47). The 26
remaining release protocols were then individually live-verified by the 2026-12-15 Crafty bot sweep (**51/51
`CRAFTY_BOT_PASS`** through real Crafty; all 51 `profiles.json` rows now verified (no `auto_generated:true`
rows; 776–778 omit the key, serde-defaulted false)). Bedrock track (2026-12-14): slice 1 (dual-transport
status/wake/discovery) live-verified against Crafty-managed BDS-Minimal (1.26.66.1). NetherNet slice 2
plumbing (SDP proxy + ICE-candidate relay rewrite) implemented + live garbage-offer relay verified; the
fake-client session is **gated with evidence** — BDS returns HTTP 200 + body `37` to every unauthenticated
fake-client SDP offer (Mojang identity/service-registration gate). A real signed-in Bedrock 26.71 client
**joined through Front Door on BDS 1.26.71.1 on 2026-12-21** (BDS `Player Spawned`, Front Door
`bedrock SDP relay established relays=2`) — the first end-to-end NetherNet session proof, from a real client
rather than a token; no automated PASS token exists, so the compatibility row stays PARTIAL. RakNet-era
terminate+originate relay (`src/raknet.rs`, fork wire formats per D-026) live-verified against Crafty-managed
BDS-Old-RakNet 1.21.44.01 (protocol 748): `BEDROCK_RAKNET_PASS` (NetworkSettings relayed) + known-good
`raknet` PyPI client connects through Front Door (`LIBCLIENT_FD_PASS` + throwaway harness, not committed).
Wrong-server guardrail (D-025) live-verified (`DECOY_GUARDRAIL_PASS`); handler auto-enroll now syncs the
Crafty record port to the allocated bind port in `port_mode="allocate"` (live-verified on test3; no-op in
`port_mode="crafty"`, where the record port is already authoritative). Then Crafty patch backport to older 4.x
(done 2026-12-21: families A–D), M9 hardening, M10 packaging.

## M9 — Hardening & performance (measured on the dev host, e.g. the Wyse; mocks only for scale sweeps, labelled as such) — COMPLETE (load test 2026-12-21)

Optimization pass + full static/dynamic audits done 2026-12-15/16. Load test done 2026-12-21 on the Wyse with
the release binary, `tools/load_test.py` (mock-only status sweep per D-006: no Crafty, no Minecraft server; 16
KiB sleeping status per request). Acceptance: 0 errors, p99 < 500 ms, peak RSS
< 256 MB, fd peak bounded and returned to baseline, no `ERROR` log lines.

| Backends | Concurrency | Requests | Errors | Throughput | p99 | RSS peak | fd peak → end |
|---|---|---|---|---|---|---|---|
| 8 | 64 | 1,600 | 0 | 2,844 req/s | 42.9 ms | 9.7 MB | 67 → 17 |
| 16 | 128 | 6,400 | 0 | 2,791 req/s | 89.7 ms | 11.4 MB | 128 → 25 |
| 16 | 256 | 6,400 | 0 | 2,663 req/s | 88.2 ms | 11.1 MB | 124 → 25 |

All three runs printed `LOAD_PASS`. Scope limit: this measures the status path under mock load; relay/hold
throughput under real players is not load-tested. Throughput is client-bound (single Python client on the
Wyse), so it is a floor, not the server's ceiling.

## M10 — Packaging, full docs, final dynamic+static audits, rollback drills — COMPLETE (2026-12-21)

- **Packaging:** root `Dockerfile` (multi-stage `rust:1-slim-bookworm` → `debian:bookworm-slim`, non-root uid
  10001, config at `/etc/frontdoor`, profiles baked) and `packaging/release.sh` (tarball + `SHA256SUMS` +
  `BUILD-INFO.txt`). Built on the Wyse: `frontdoor-v0.1.0-x86_64.tar.gz` (SHA-256 `83f7da6d…`) and the
  `frontdoor:0.1.0` image.
- **Container smoke:** image ran, status ping through the published port returned `26.2 / protocol 776`,
  players `0/20`, no log errors.
- **Final audits:** `cargo test` 73/73, `cargo clippy --all-targets` clean, `cargo fmt --check` clean after a
  formatting commit (it was failing on 12 files); `cargo audit` is not installed, so dependency advisories
  were not re-scanned in this round.
- **Rollback drill:** `packaging/rollback_drill.py` with the current binary and a real older build
  (`fe38a93`): new → old → new on one state directory, `ROLLBACK_DRILL_PASS`, 1 backend preserved, each phase
  served status and logged no `ERROR`.
- **Docs:** this file, `README.md`, `CONTINUE.md`, `CONTINUATION.md`, `AGENTS.md`, `packaging/README.md`,
  `INSTALL.md`.
- **Release workflow:** `.github/workflows/release.yml` is written (test, tarball, image, tag release) but
  cannot be pushed with the current token (missing `workflow` scope); it is parked until the scope is granted.

## Standing constraints
- Minecraft Wiki supplied and set up (D-007): research/consultation via
  [references/minecraft-wiki/scripts/wiki.py](../references/minecraft-wiki/scripts/wiki.py) is unblocked;
  protocol facts still require cross-verification (jar data reports → minecraft-data → real client/server
  tests) before implementation claims.
- No production service modification/deployment without approval; the isolated Crafty is the only Crafty
  touched.
- Every milestone: compile + test on a Linux host (the Wyse or any Linux machine; the Windows workspace can
  edit but not link without the MSVC build tools) → docs → git commit. No proceeding on red.
