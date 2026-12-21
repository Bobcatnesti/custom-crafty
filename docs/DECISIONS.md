# Decision Log

Format: ID, date, problem (context), options, selected option (decision),
reason, tradeoffs (consequences), revisit conditions. Entries are append-only in
substance: a later decision may revise an earlier one, and revisions are
recorded inside the original entry rather than rewriting it. D-013…D-026 appear
in file order ahead of D-011/D-012 at the end of the file — read by number, or
use the index below.

Each entry also carries an **Implemented at** pointer to the code, config or
tooling where the decision lives today.

## Index

| ID | Date | Topic | Status |
|---|---|---|---|
| D-001 | 2026-12-13 | Real Crafty is the primary integration target | Accepted |
| D-002 | 2026-12-13 | Pinned Crafty version and image | Accepted; baseline moved to 4.11.2 (2026-12-21) |
| D-003 | 2026-12-13 | Transfer target loops back through the Front Door | Accepted |
| D-004 | 2026-12-13 | Toolchain: user-local rustup + Docker release builds | Accepted; revised 2026-12-16 |
| D-005 | 2026-12-13 | Minecraft work on hold until the wiki arrives | Superseded by D-007 |
| D-006 | 2026-12-13 | Mocks are supplementary fixtures only | Accepted |
| D-007 | 2026-12-13 | Offline Minecraft Wiki reference tooling | Accepted |
| D-008 | 2026-12-13 | Upstream mc-frontdoor: research only, clean rewrite | Accepted |
| D-009 | 2026-12-13 | Crafty UI: dedicated Front Door route | Accepted; revised 2026-12-13 (placement/permission) and by D-013 (payload) |
| D-010 | 2026-12-13 | G-C1 tested on a real minimized 26.2 server | Accepted (G-C1 passed) |
| D-011 | 2026-12-13 | Version coverage: 26.2 first, then broad Java coverage | Accepted |
| D-012 | 2026-12-13 | Bare-minimum packet subset | Accepted |
| D-013 | 2026-12-13 | Auto-shutdown switch + idle-minutes control | Accepted |
| D-014 | 2026-12-13 | Licensing boundary: MIT service, GPL Crafty patch | Accepted |
| D-015 | 2026-12-13 | Concurrency: async tasks first | Accepted |
| D-016 | 2026-12-13 | Dynamic registry via admin API + journaled properties | Accepted |
| D-017 | 2026-12-13 | Deployment topology: host process beside Crafty | Accepted |
| D-018 | 2026-12-13 | Auto-enroll on switch-on | Accepted |
| D-019 | 2026-12-13 | Version coverage order: upward then downward | Accepted |
| D-020 | 2026-12-14 | External protocol profiles + ping discovery | Accepted |
| D-021 | 2026-12-14 | Bedrock dual transport (RakNet + NetherNet) | Accepted; real-client join 2026-12-21 |
| D-022 | 2026-12-14 | `public_bind` specific-IP listeners | Accepted |
| D-023 | 2026-12-14 | Enroll `port_mode = "crafty"` | Accepted |
| D-024 | 2026-12-14 | Port conflicts fail loudly (`PORT_IN_USE`) | Accepted |
| D-025 | 2026-12-14 | Wrong-server guardrail | Accepted |
| D-026 | 2026-12-14 | Bedrock RakNet fork wire formats | Accepted; corrected 2026-12-21 |

## D-001 — Crafty is the primary integration target (real, isolated, from the start)
- **Date:** 2026-12-13
- **Status:** Accepted. **Supersedes** the initial plan proposal "Mock Crafty
  first, real later" (that proposal was never implemented as a primary target).
- **Problem:** Which Crafty does development/tests prove compatibility against?
- **Options:** (a) Mock Crafty API first, real Crafty later; (b) Real pinned
  upstream Crafty 4 in an isolated Docker environment on the Wyse from the
  beginning, mocks only as supplementary fixtures.
- **Selected:** (b)
- **Reason:** Mock success is not evidence of Crafty compatibility (auth shapes,
  permission masks, async command queue, self-signed TLS, server discovery all
  differ in ways mocks would invent). A real instance was feasible: measured
  idle RAM 88 MiB under a 1.5 GiB cap on the otherwise-quiet Wyse.
- **Tradeoffs:** Slower early iteration than a pure mock; real servers must run
  sequentially on 3.3 GiB RAM; concurrency/failure-sweep tests still need mocks
  (supplementary only, never as compatibility proof).
- **Revisit if:** the isolated instance proves unstable in a way that blocks
  Front Door work, or upstream changes the API in a breaking way (then re-pin
  and re-verify).
- **Implemented at:** integration harnesses that drive the real instance
  (`tests/e2e-run.sh`, `tests/e2e_version_cycle.py`, `tools/crafty_bot_run.py`)
  and the one-time identity provisioner `tools/provision-frontdoor-user.py`;
  mocks stay confined to `tools/matrix_run.py` (stub Crafty) and
  `tests/e2e_fake_client.py` (fake Minecraft client).

## D-002 — Pinned Crafty version and image
- **Date:** 2026-12-13; baseline updated 2026-12-21
- **Selected (current baseline):** Upstream **v4.11.2** (released 2026-12-16,
  commit `a2005c3e`). Policy: `main` always tracks the latest Crafty release.
  The machine-readable pin is `crafty-patch/version-manifest.json`:
  `pinned_baseline: "4.11.2"`, `trusted_versions: ["4.11.1", "4.11.2"]`;
  `crafty-patch/reapply.py` accepts both (a `dev` 4.11.3 tree also applies, but
  is not a supported baseline). Deployment instances may stay on 4.11.1 until
  their own validation.
- **Initial pin (2026-12-13, historical record):** Upstream **v4.11.1** (release
  2026-11-18, commit `c5c08effa959d570075f951a364216ebd658ca22`), image
  `registry.gitlab.com/crafty-controller/crafty-4:4.11.1@sha256:e40accbeeb3e66dea0842c0673484e459eccf021825fb33ad1cd0ef6111ce365`
  (tags carry no `v` prefix; `:v4.11.1` does not exist — verified against the
  GitLab registry API). It remains a trusted, supported version and the verified
  deployment baseline of the isolated dev instance.
- **Reason:** At setup time 4.11.1 was the latest stable release; it was pinned
  by tag **and** digest, and the source was cloned at the same tag
  (`~/dev/crafty-4-v4.11.1` on the Wyse) for API/source verification and later
  UI patch development. Since 2026-12-21 the baseline is the newer 4.11.2: the
  patch applies+verifies cleanly on v4.11.2, and the v4.11.2 image boot smoke
  **PASSED** (built, healthy, `/crafty/check/` OK, front-door route 403
  auth-rejects, clean log).
- **Revisit if:** a security fix (4.11.1 already contains
  CVE-2026-112367/114465/126603/126600/126602 fixes) or a breaking change forces
  an upgrade, or a new upstream release appears — then re-run the version gate
  and the full API verification suite.
- **Implemented at:** `crafty-patch/version-manifest.json` (pin, trusted set,
  family ranges), `crafty-patch/reapply.py` (version gate + family detection),
  `docs/crafty/BRANCH-STRATEGY.md` (branch matrix).

## D-003 — Transfer target loops back through the Front Door
- **Date:** 2026-12-13 (user-approved)
- **Selected:** Transfer packet sends
  `transfer_host:<that backend's public port>`; Front Door proxies the second
  login to `127.0.0.1:<local backend port>`.
- **Reason:** Backends bind to localhost only (hard project requirement); a
  direct-to-backend transfer (Brett-D model) would expose backend ports.
- **Tradeoffs:** Front Door relays the post-transfer login transparently (extra
  hop, must never re-enter hold logic); per-backend `transfer_host` config
  required.
- **Revisit if:** a deployment topology legitimately wants direct transfer (then
  backend exposure must be re-justified).
- **Implemented at:** `src/listener.rs` (the Transfer packet sends the backend's
  `transfer_host` + public port; the post-transfer login is relayed to the local
  backend port and never re-enters hold logic), `transfer_host` in
  `src/config.rs`.

## D-004 — Toolchain: rustup user-local on Wyse + Docker release builds
- **Date:** 2026-12-13 (user-approved)
- **Selected:** rustup (stable, minimal profile + `rustfmt`/`clippy`) installed
  in `/home/bobcat/.cargo` (no sudo); reproducible Linux releases via Docker.
  Windows workspace stays source/Git-only. **Status update 2026-12-16:**
  single-computer guidance supersedes the Windows source-only practice — Windows
  may install rustup user-local and run unit tests / sequenced live tests
  (AGENTS.md; SMALL-MODEL-GUIDE Recipe 1).
- **Installed:** rustc/cargo 1.100.1 (2026-11-25), rustup 1.29.3, rustfmt
  1.11.0, clippy 0.1.100. Smoke-tested with a hello-world build on the Wyse.
- **Revisit if:** Docker-only builds become the sole path (then rustup is
  redundant but harmless).
- **Implemented at:** toolchain instructions in `docs/SMALL-MODEL-GUIDE.md`
  Recipe 1 and `docs/ENVIRONMENT.md`; `Cargo.toml` (`rust-version = "1.85"`).

## D-005 — Minecraft work on hold until the user supplies the Minecraft Wiki
- **Date:** 2026-12-13 (user instruction)
- **Selected:** No Minecraft protocol/version/server work until the wiki is
  provided. Applies even though Crafty supports an (unstarted) Java 25 JRE in
  its image.
- **Status:** Superseded 2026-12-13 by D-007 (hold lifted for
  research/consultation; implementation milestones have since been delivered
  M2–M5).
- **Consequence (at the time):** Protocol milestones stay NOT STARTED;
  compatibility table rows remain UNTESTED. The 26.2-first target (initial spec)
  is recorded but **not** acted on yet.
- **Implemented at:** (superseded by D-007) wiki tooling
  `references/minecraft-wiki/scripts/wiki.py`; research record
  `docs/WIKI-RESEARCH.md`.

## D-006 — Mocks are supplementary fixtures only
- **Date:** 2026-12-13 (consequence of D-001)
- **Selected:** Mock Crafty / mock Minecraft backends may be used for failure
  injection, concurrency sweeps, and CI-speed tests. A green mock test is never
  reported as Crafty or Minecraft compatibility evidence; compatibility claims
  require the real pinned Crafty (and, later, real Minecraft servers run
  sequentially).
- **Implemented at:** mock fixtures `tools/matrix_run.py` (stub Crafty shim) and
  `tests/e2e_fake_client.py` (fake Minecraft client); every live claim elsewhere
  names its real-instance evidence.

## D-007 — Minecraft Wiki ZIM reference: Windows-local Kiwix tools, on-demand only
- **Date:** 2026-12-13 (user supplied the archive)
- **Selected:** Official Kiwix tools 3.8.1 (Windows x86_64, MD5-verified)
  extracted user-locally under `references/minecraft-wiki/tools/`; stdlib-only
  wrapper
  [references/minecraft-wiki/scripts/wiki.py](../references/minecraft-wiki/scripts/wiki.py)
  (title/full-text search via `kiwix-search`, article retrieval via ephemeral
  localhost-only `kiwix-serve`). Archive stays in place at
  `minecraft.wiki_en_all_full_2026-11/`; **not** copied to the Wyse (2.39 GiB
  transfer unnecessary while local tooling works; Wyse apt candidates
  `kiwix-tools 3.7.0`/`zim-tools 3.5.0`/`python3-libzim 3.6.0` recorded as
  fallback). Archive identity verified from contents (catalog
  title/name/flavour/count, header UUID `2cf84539-…`, format 6.3, 219,848
  entries) plus whole-file SHA-256 and internal MD5 checksum == OK — see
  [references/minecraft-wiki/SOURCE.md](../references/minecraft-wiki/SOURCE.md).
- **Consequence for D-005:** the "no Minecraft work until wiki supplied" hold is
  **lifted for research/consultation**; implementation milestones still require
  explicit progression per [docs/MILESTONES.md](MILESTONES.md). Wiki facts
  remain a research reference, never protocol proof (verification hierarchy: jar
  metadata/data reports → minecraft-data → real client/server tests).
- **Revisit if:** Windows tooling breaks on a future archive format, or
  Wyse-side offline reading becomes necessary.
- **Implemented at:** `references/minecraft-wiki/scripts/wiki.py`, archive
  identity in `references/minecraft-wiki/SOURCE.md`.

## D-008 — Upstream mc-frontdoor: research reference only; clean rewrite from scratch
- **Date:** 2026-12-13 (subagent audit; key claims spot-validated by main agent
  — see [ARCHITECTURE.md](ARCHITECTURE.md) "Reference implementation")
- **Status:** **Accepted by user decision 2026-12-13 — option (a) clean
  rewrite**, overriding the main agent's initial fork-and-extend proposal.
- **Problem:** Reuse Brett-D/mc-frontdoor (MIT) how?
- **Options:** (a) Clean rewrite informed by upstream; (b) Vendor a pinned
  upstream snapshot (HEAD `d4fccd1` at audit), refactor aggressively to
  per-backend actors, fix the 3 adoption blockers (transfer loop,
  singleton/`panic=abort` blast radius, version fragility), defer Bedrock
  modules.
- **Selected:** (a) Clean rewrite.
- **Reason (user):** Priority is the best long-term architecture,
  maintainability, reliability, and development potential — not the fastest
  demo. Brett-D's implementation may be studied for protocol handling, edge
  cases, test harness, and implementation decisions, but its architecture/code
  must not become the foundation (no vendoring/forking its code into this
  project).
- **Tradeoffs:** Slower first working demo; protocol behaviours upstream already
  embodies (hold cadence, dialog NBT, transfer timing quirks) must be re-derived
  and re-verified against the wiki + real clients. Mitigated by the audit
  salvage map in [ARCHITECTURE.md](ARCHITECTURE.md) (what to study, what to
  avoid).
- **Revisit if:** user explicitly reopens vendoring; otherwise Brett-D stays a
  citation/research reference (credited in README).
- **Implemented at:** the clean-room modules under `src/` (`proto.rs`,
  `listener.rs`, `backend.rs`, `status.rs`, `crafty.rs`, `admission.rs`,
  `auth.rs`, `supervisor.rs`, `registry.rs`, `admin.rs`, `properties.rs`,
  `bedrock.rs`, `raknet.rs`).

## D-009 — Crafty UI: dedicated Front Door route + control (originally Terminal page, later Config page) (no new permission, no action string)
- **Date:** 2026-12-13 (subagent-mapped; critical claims spot-validated by main
  agent on the Wyse clone)
- **Status:** Accepted as M7 design direction. Trial patch implemented at G-C1
  (see Revision below); handler→Rust proxy wiring was M7 at that point (landed
  2026-12-13, see the update below and D-017). **Status update 2026-12-16:** the
  proxy wiring landed 2026-12-13 (see D-017); `available:false`/`503` now mean
  the Rust service is unreachable/unconfigured, never "not yet built".
- **Problem:** How to add per-server Front Door Enable/Disable to Crafty with
  minimal, safe surface?
- **Options:** (a) New lifecycle action string (`front_door_enable`) via
  existing action endpoint; (b) Dedicated `front_door.py` API handler + button
  on the Terminal subpage (`server_term.html`); (c) New subpage/tab.
- **Selected:** (b), with (a)-intercepted-in-`action.py` as fallback.
- **Reason:** (a) unintercepted would fall through `send_command` to the server
  console (`tasks.py` default case — verified); (c) needs `SUBPAGE_PERMS` +
  template + tab edits in two control lists for no benefit. (b) follows the
  established `stdin.py` dedicated-handler pattern, allows idempotent
  `{"enabled": bool}` + state `GET`, and reuses an existing permission bit
  (`COMMANDS` default) — adding a 9th enum member would break hardcoded 8-char
  masks (verified). No plugin mechanism exists, so this is a documented isolated
  fork patch on the Crafty 4.x line (baseline v4.11.2 since 2026-12-21;
  live-verified on v4.11.1 and family A v4.11.2).
- **Tradeoffs:** Carrying a small fork patch across upstream updates; the
  control ended up on the Config page (`CONFIG` permission; originally planned
  for the Terminal page, which would have needed `TERMINAL` + `COMMANDS`);
  `/api/v2/` XSRF exemption inherited from platform behavior.
- **Revisit if:** upstream adds a real plugin/extension API, or the audience for
  the control turns out to be CONFIG-only dashboard operators (then move the
  button to the config page, handler unchanged).
- **Revision 2026-12-13 (user decision, G-C1; placement/payload further revised
  by D-013):** placement moved from Terminal page to the **Config page** (inside
  the form above Save per D-013), permission gate changed `COMMANDS` →
  **`CONFIG`** (matches the page's own `SUBPAGE_PERMS` gate), types widened to
  **Minecraft Java + Bedrock only** (no Hytale/other game types anywhere in this
  project), POST payload is the D-013 three-field schema
  `{enabled, auto_shutdown, idle_timeout_secs}` (not `{"enabled": bool}` alone).
  Trial patch implemented and browser-verified on the isolated instance
  ([crafty-patch/](../crafty-patch/)); handler returns `FRONTDOOR_UNAVAILABLE`
  until it proxies to the Rust admin API (M7; the Rust admin API itself exists
  since M5/D-016) — **superseded 2026-12-13: the proxy landed that day;
  unavailable now means Rust unreachable/unconfigured**. Everything else in
  D-009 stands.
- **Implemented at:** `crafty-patch/front_door_config_switch.patch` — handler
  `app/classes/web/routes/api/servers/server/front_door.py`, route in
  `api_handlers.py`, Config-page template control, switch JavaScript served at
  `GET …/front-door/script.js`; reapplied via `crafty-patch/reapply.py`.

## D-010 — G-C1 tested with a real minimized Minecraft 26.2 server (passed)
- **Date:** 2026-12-13
- **Selected:** Real vanilla **26.2** server (Java 25, jar SHA-1 `823e2250…`
  from piston-meta) created through Crafty's own API on the isolated instance,
  minimized via `server.properties`: `level-type=minecraft:flat`,
  `generate-structures=false`, `view-distance=2`, `simulation-distance=2`,
  `difficulty=peaceful`, `online-mode=false`, `white-list=false`,
  `accepts-transfers=true`, `max-players=5`, `spawn-protection=0`, seed 1. JVM
  via Crafty: `-Xms250M -Xmx750M`. Settings are isolated to this test server
  (`GC1-Minimal-26.2`, port 25566) and are not a production template.
- **Measured:** launch→"Done" ≈21 s (spawn prep 1,088 ms); Java RSS ≈494 MiB,
  container ≈613 MiB while running; world 124.8 MB (vanilla still creates/saves
  all three dimensions on first boot — world generation cannot be fully disabled
  by configuration; flat+peaceful is the practical floor found). Full results in
  [ARCHITECTURE.md](ARCHITECTURE.md)/[ENVIRONMENT.md](ENVIRONMENT.md).
- **Credential model proven:** dedicated user `frontdoor` + role (COMMANDS on
  this server only) + scoped API key (`frontdoor-gc1`, `full_access=false`).
  Admin-owned keys cannot authorize servers (admin `roles: []` ⇒ scoped key sees
  zero servers — verified). Key names are globally unique in Crafty (verified).
  Temporary dev admin password rotation deferred by user decision (isolated
  instance only; credentials never in repo).
- **Revisit if:** 26.2→target version changes JRE/property minima, or RAM
  pressure forces a smaller JVM (try `-Xmx512M` next; untested).
- **Implemented at:** the live E2E harness `tests/e2e-run.sh` +
  `tests/frontdoor-e2e.toml`; full G-C1 record in `docs/ARCHITECTURE.md` ("G-C1
  verification results") and `docs/ENVIRONMENT.md`.

## D-013 — Auto-shutdown switch + idle-minutes control (Config page + Rust gate)
- **Date:** 2026-12-13 (user direction)
- **Selected:** Front Door block on the Crafty Config page gains an **Auto
  shutdown when idle** switch and a **Minutes with no players before auto
  shutdown** number input (minutes in UI, seconds in Rust config
  `idle_timeout_secs`, default 300s/5min). Both are saved by the existing Save
  button via the dedicated front-door POST (separate from the config PATCH
  body). Rust side: per-backend `auto_shutdown` (default true) gates every
  idle-stop path (guard-drop timer, startup sweep, and idle_stop itself); when
  false the backend is never idle-stopped by the Front Door.
- **Reason:** Operators need explicit control over whether/when empty servers
  stop — auto-shutdown must be opt-out-able per backend without disabling the
  Front Door itself.
- **Tradeoffs:** UI shows minutes (human scale) while config stores seconds
  (conversion in handler/JS, documented); until the M7 handler proxy lands (the
  Rust admin API itself exists since M5/D-016) both controls honestly report
  unavailable on Save. **Update 2026-12-16:** proxy landed 2026-12-13 —
  unavailable is now reported only when Rust is unreachable/unconfigured.
- **Revisit if:** per-backend idle values need different units, or a global
  default policy emerges from operations.
- **Implemented at:** `src/backend.rs` (`auto_shutdown` gates the guard-drop
  timer, startup idle check and `idle_stop_if_still_idle`; default
  `idle_timeout_secs` = 300 s in `src/config.rs`), Config-page controls + JS in
  `crafty-patch/front_door_config_switch.patch`.

## D-014 — Licensing boundary: MIT front door, GPL-3.0 Crafty patch
- **Date:** 2026-12-13 (user chose MIT for this project; Crafty is GPL-3.0
  verified from its LICENSE file)
- **Selected:** This repository's original code/docs are **MIT** (`LICENSE`).
  The `crafty-patch/` patch (a modification of GPL-3.0 Crafty code) is
  **GPL-3.0** — distributing a patched Crafty obliges GPL compliance for that
  combined work (license text + source + marked changes, from upstream's
  LICENSE). The Rust Front Door is a separate clean-room process that only
  interoperates with Crafty over its HTTP API (no Crafty code copied/linked), so
  it remains an independent MIT work; distributing both together is a mere
  aggregate of independent works. Private/unpublished use triggers no
  obligations either way. Not legal advice.
- **Revisit if:** the Front Door ever needs to embed/link Crafty code (it must
  not without re-deciding), or Counsel/review advises otherwise.
- **Implemented at:** `LICENSE` (MIT) for this repository;
  `crafty-patch/README.md` and its GPL-3.0 notice for the patch.

## D-015 — Concurrency: async tasks first, extra threads only as measured worst-case
- **Date:** 2026-12-13 (user direction)
- **Selected:** One multi-threaded Tokio runtime (workers = CPUs by default).
  Concurrency is handled with lightweight async tasks (per-backend
  listeners/wakes, per-connection handlers, reader tasks) plus the blocking pool
  only for RSA decrypt. A `runtime.worker_threads` config (0 = auto) exists
  purely as a worst-case escape hatch to raise **only if measured saturation
  under full concurrency demands it** — threads are not added speculatively.
- **Reason:** Async tasks scale to the waiting-queue limits (global 1000 /
  per-backend 50) at far lower memory than OS threads; CPU-bound spots are few
  and identified (RSA once per process now, decrypt per online login). Worst
  case (full queues + many simultaneous wakes) is buffered by single-flight wake
  and status-probe single-flight per backend.
- **Tradeoffs:** Status probes serialize per backend by design (single-flight);
  a hung backend listener can delay other probes for that backend up to the
  probe timeout (bounded 1s+5s, negative-cached 2s).
- **Revisit if:** load testing (M9) shows CPU saturation or blocking-pool
  starvation — then raise `worker_threads`/blocking limits based on
  measurements, recorded here.
- **Implemented at:** `src/main.rs` (Tokio runtime builder honors
  `runtime.worker_threads`), `src/config.rs` (`[runtime] worker_threads`;
  `[limits] max_total_connections` = 1000, `max_waiting_per_backend` = 50),
  per-backend actors in `src/backend.rs` and `src/supervisor.rs`.

## D-016 — Dynamic registry via admin API + journaled properties (M5)
- **Date:** 2026-12-13
- **Selected:** A `Supervisor` owns live runtimes (one listener task per
  listening backend, each with its own shutdown watch) and the persisted
  registry; the TOML config only *seeds* the registry at startup. Operator
  fields (`enabled`, `auto_shutdown`, `idle_timeout_secs`) persist in the
  registry and are never overwritten by TOML edits; admin-registered backends
  (stored full-config snapshot, `registered_via_admin`) survive TOML removal,
  TOML-seeded ones are dropped when removed from the TOML. A small hand-rolled
  HTTP admin API is **disabled unless `[admin] bind` is set**, and a bearer
  token (`token_file`, 0600, validated at startup) is required for *every* bind
  including loopback (config validation rejects a bind without a token; POSTs
  also require JSON content-type when a body is present and are refused with an
  `Origin` header). It exposes `GET /health|/backends[/{id-or-crafty-uuid}]`,
  `POST .../enable {enabled,auto_shutdown?,idle_timeout_secs?}` (the exact
  payload the Crafty Config-page Save handler sends),
  `POST /backends/register {config:{...full BackendConfig}, enabled?}`, and
  `POST .../unregister` (admin-registered backends only — TOML-managed ones are
  removed via the TOML). All mutations are serialized through one async lock and
  persist via save-before-commit. Enable/disable journal `server.properties`
  (`server-ip`, `server-port`, `accepts-transfers` only): originals are written
  to `<state_dir>/<id>-properties-journal.json` *before* the first edit,
  re-apply is idempotent, disable restores originals and deletes the journal,
  and startup reconciliation restores disabled-with-journal state (crash
  mid-disable) or re-applies for enabled backends (crash while enabled). Desired
  `server-ip` follows new per-backend `loopback_bind` (default true =
  `127.0.0.1` same-host; false = blank for Docker-published backends, whose
  published port must still reach the process); desired `server-port` follows
  new `bind_port` (0 = `local_port`; set to the container port when host publish
  port differs). Disabling stops the public listener and restores properties —
  it deliberately does **not** stop a running Minecraft backend.
- **Reason:** The Crafty switch (D-009/D-013) needs a real backend to proxy to;
  a static TOML-only process can't be toggled per-server from Crafty, and
  hand-edited properties without a journal are unrecoverable after a crash (R7).
  Keying routes by local id *or* Crafty UUID matches both operator CLI use
  (local id) and the Crafty handler (UUID it knows).
- **Tradeoffs:** No web framework (bounded hand-rolled HTTP,
  connection-per-request) keeps dependencies and audit surface small; one
  listener dying no longer exits the whole process (logged + pruned, other
  backends keep serving — restart to retry). Properties are rewritten (synced
  tmp+rename) on every enable — trivial for password-sized files. `server_dir`
  is required to enable (admission is fail-closed without readable properties;
  the journal layer itself waives an empty dir with a warning for direct
  callers). Changing `auto_shutdown`/`idle_timeout_secs` on a listening backend
  restarts its listener so the new handle carries the values.
- **Revisit if:** the Crafty handler proxy (M7) needs streaming/keep-alive
  semantics, or operations want TLS on the admin bind (currently plain HTTP with
  a bearer token on any configured bind — no TLS).
- **Implemented at:** `src/supervisor.rs` (runtime ownership + serialized
  mutations), `src/admin.rs` (admin HTTP routes), `src/properties.rs` (journal
  apply/restore/reconcile), `src/registry.rs` (persisted registry), `[admin]` in
  `src/config.rs`.

## D-017 — Deployment topology: Front Door as host process beside Crafty
- **Date:** 2026-12-13 (user questioned Docker placement)
- **Selected:** The Front Door runs as a separate process on the same host as
  Crafty — never inside Crafty's container. Same-host Docker: the Crafty handler
  reaches it at `http://host.docker.internal:<admin-port>` (compose
  `extra_hosts: host-gateway`; Front Door admin binds the Docker gateway
  address, token required). Host (outside-image) Crafty: both on loopback. Token
  delivery survives the `sudo -u crafty` launcher (which strips `FRONTDOOR_*`
  env vars from Crafty's main process — verified live) via env vars *or*
  `frontdoor-admin-token.txt`/`frontdoor-admin-url.txt` files in Crafty's
  persisted config dir.
- **Reason:** Independent lifecycles — Crafty container recreates/upgrades never
  touch the Front Door process (only the 4-file patch reapplies inside Crafty;
  it was 3 files when this decision was written; the credits card (2026-12-14,
  owner-requested) made it 4 files, and the 2026-12-15 minimization brought it
  to 571 lines; the 2026-12-21 hardening added 19 handler lines, now 590), no
  shared 2 GiB container cap, no custom Crafty image to maintain; backend
  loopback publishes remain the only doorways players/backends need. Embedding
  in Crafty's container would invert all of that for no saving (publishes still
  required).
- **Tradeoffs:** One extra network hop (handler→host-gateway) plus token-file
  management in Docker; host deployments must keep the admin bind
  token-protected (enforced for every bind since the static audit). A future
  packaging variant may ship the Front Door as a sibling container with
  `network_mode: host` (M10) — equivalent-in-effect to the host process, not a
  topology change.
- **Revisit if:** Docker packaging (M10) makes a sibling-container delivery
  preferable, or upstream Crafty grows a plugin/extension API that changes the
  integration surface.
- **Implemented at:** `src/admin.rs` (bearer token enforced for every bind),
  `src/config.rs` `[admin] bind/port/token_file`; Crafty-handler side in
  `crafty-patch/front_door_config_switch.patch`
  (`FRONTDOOR_ADMIN_URL`/`FRONTDOOR_ADMIN_TOKEN`, file fallback
  `frontdoor-admin-url.txt`/`frontdoor-admin-token.txt`).

## D-018 — Auto-enroll on switch-on instead of manual per-server plumbing
- **Date:** 2026-12-13 (user direction: a new Crafty server should gain the
  Front Door by flipping the switch, with no manual enrollment steps)
- **Selected:** On POST enable returning 404 (server never registered), the
  Crafty handler (running under the toggling user's session, CONFIG-gated on
  that server) grants the Front Door automation role `COMMANDS` on the server —
  preserving all existing grants/masks/manager/MFA settings, audit-logged — then
  calls Rust `POST /backends/auto-register` with hints derived from the Crafty
  record (name, `server_port`, `server_dir` via `FRONTDOOR_SERVER_DIR_PREFIX`
  env or the config-dir prefix file, falling back to the record path). Rust,
  when `[enroll] enabled = true`, allocates a public port from
  `public_port_base` (disjoint from the bind/local range — the public listener
  binds the host itself and must never collide with a Docker publish) and, per
  deployment shape, either the hinted bind port (loopback/host mode) or an
  allocated bind/local port from `bind_port_base` (Docker mode: the journal
  rewrites `server-port` to it, expecting a matching pre-published loopback
  range such as `25600-25699`), then registers + enables like a manual register.
  Disabling an unregistered server is a no-op success. The automation *role*
  itself is still provisioned once per Crafty instance by
  `tools/provision-frontdoor-user.py`; per-server grants after that are
  automatic.
- **Reason:** Enrollment needs deployment-specific facts a Crafty record cannot
  supply (host directory prefix, publish ranges, client-reachable transfer host,
  protocol) — those belong in one-time deployment config (`[enroll]` + handler
  env/files), not in per-server manual steps. The grant rides the switch flip
  itself: the user toggling the switch on *is* the authorization event, already
  CONFIG-gated and audited.
- **Tradeoffs:** Auto-enrolled backends use the `[enroll]`
  `protocol_version`/`version_name` seeds only when configured (unset by default
  — sleeping status is a minimal stub until the first successful ping/discovery,
  per D-020); wake-hold then needs that version's verified profile row. Docker
  mode expects the operator to pre-publish the bind range in compose (one-time).
  Auto-enroll is opt-in on the Rust side (`[enroll] enabled`), so a Front Door
  without deployment config keeps returning honest unavailable instead of
  guessing ports.
- **Revisit if:** Crafty gains a creation-wizard hook worth using for
  enroll-at-creation, or port-pool allocation needs to become dynamic against
  the host's actual listeners.
- **Implemented at:** `src/supervisor.rs::auto_register` (port allocation +
  register/enable), admin route `POST /backends/auto-register` in
  `src/admin.rs`, `[enroll]` in `src/config.rs`, and the Crafty handler's role
  grant in `crafty-patch/front_door_config_switch.patch`.

## D-019 — Version coverage order: upward 26.2→26.4 first, then downward 26.1→1.8
- **Date:** 2026-12-13 (user direction)
- **Selected:** Finish the 26.x line upward first (26.3, then 26.4 — same era,
  profile-only delta), then descend from 26.1 down to 1.8 **per protocol
  number** (one representative release per protocol number, labeled by evidence;
  patch releases sharing a protocol inherit the representative's row). 1.8
  (protocol 47) is the floor.
- **Reason:** Upward steps are cheapest (identical layouts, ID-only deltas) and
  complete the current-version support window users actually run today; the
  downward matrix is the long tail and needs the automated runner (piston jars +
  portable per-era JDKs via `tools/matrix_run.py` + stub-Crafty) because
  Crafty's single modern JDK cannot run old eras. Per-protocol testing bounds
  the matrix to ~40 rows instead of 100+ patch releases with identical wire
  layouts.
- **Tradeoffs:** Patch releases with layout-affecting changes *within* a
  protocol number are impossible by definition (protocol number changes with any
  wire change), so per-protocol evidence is sound; snapshot versions between
  releases remain out of scope unless specifically requested.
- **Revisit if:** a specific patch release in wide use diverges (it would carry
  a new protocol number by definition, landing as its own row).
- **Implemented at:** `profiles.json` rows per protocol; matrix tooling
  `tools/matrix_run.py`, `tools/matrix_batch.py`, `tools/gen_all_profiles.py`.

## D-020 — Protocol profiles live in an external file; backend versions are discovered by status ping and auto-provisioned
- **Date:** 2026-12-14 (user direction: no hardcoded per-version tables in code,
  no hand-adding version numbers)
- **Selected:** (1) Packet IDs/era flags per protocol live in `profiles.json`
  (`profiles_file` in frontdoor.toml, default beside the config/cwd), loaded at
  startup into a runtime table — adding/removing a version is a file edit, never
  a recompile; the Rust code contains no per-version modules/constants. (2) A
  backend's protocol/version name are **discovered from its own status ping**
  (`version.protocol`/`version.name` in the status JSON; seeded from the
  persisted last-seen ping across restarts) —
  `protocol_version`/`server_version_name` in TOML/enroll/registry become
  optional pre-first-ping seeds only. (3) When a ping reports a protocol with no
  row yet, Front Door **auto-creates the row**: exact layout fetched from
  minecraft-data (keyed by the reported version name) when online,
  nearest-known-era derivation when offline; either way marked `auto_generated`,
  persisted atomically to the profiles file, and warning-logged as unverified.
  (4) Sleeping status semantics: `players.online` hardcoded `0`; `players.max` =
  backend's own limit (ping `players.max`, else its `server.properties`
  `max-players`, else config seed). (5) `tools/extract_profile.py` emits a
  profiles.json row and can append it (`--append-to`),
  `tools/gen_all_profiles.py` batch-generates candidate rows for every release
  protocol — tools emit rows; hand edits are for evidence-backed corrections
  only (UPDATING §5.2).
- **Reason:** Pinging returns 776 (or whatever the backend actually is) with
  zero operator input; the per-version manual step bottleneck and the
  hardcoded-776 fragility both disappear. A status ping cannot reveal packet
  IDs, so auto-created rows are honestly marked unverified — minecraft-data
  fetch makes them exact in the common online case, and one extractor command
  corrects a row when the nearest-era guess is wrong (IDs occasionally shift
  between adjacent releases, e.g. Transfer 11→12).
- **Tradeoffs:** Startup fails loudly on a missing/invalid explicitly-configured
  profiles file (never silently falls back to compiled-in numbers on the
  production startup path (a universal-template fallback exists only for the
  lazy/unit-test empty-table path — `universal_profile` in `src/proto.rs`)).
  Runtime auto-provisioning needs outbound HTTPS for the exact path; fully
  offline hosts get derived rows (hold may fail-safe to the reconnect fallback
  on versions whose IDs shifted). Unknown client protocols without a row take
  wake-then-reconnect, never a guessed hold.
- **Revisit if:** minecraft-data coverage/licensing for runtime fetch becomes a
  problem (rows already persisted remain usable offline), or a version family
  needs layouts minecraft-data lacks (jar-report extractor remains primary for
  hand-verified rows).
- **Implemented at:** `src/proto.rs` (profile table loading, `universal_profile`
  fallback for the lazy/unit-test path), `profiles.json`, discovery/caching in
  `src/backend.rs` + `src/status.rs`, `tools/extract_profile.py` /
  `tools/gen_all_profiles.py`.

## D-021 — Bedrock supports both transports by era (RakNet UDP + NetherNet HTTP/WebRTC), auto-detected per backend
- **Date:** 2026-12-14 (wiki + live BDS evidence)
- **Selected:** Bedrock backends are reached over whichever transport the
  backend actually speaks, detected by probing (NetherNet `GET /v1/join` over
  TCP first, RakNet UDP ping fallback) — mirroring Java's ping-discovered
  identity (D-020). One public Bedrock port serves both (UDP for RakNet, TCP for
  NetherNet signaling). Status/wake/discovery are backend-faithful in both eras
  (sleeping = last-known backend identity, players forced true 0). Join relay
  for NetherNet = SDP proxy with ICE candidate rewriting to Front Door UDP
  relays (DTLS-SRTP/identity end-to-end); for RakNet = terminate+originate
  session proxy. Both relays since implemented (**update 2026-12-16:** RakNet
  terminate+originate relay TESTED live vs BDS 1.21.44.01
  (`BEDROCK_RAKNET_PASS`); NetherNet SDP/ICE relay implemented + live-probed,
  fake-client valid-session proof blocked at BDS's identity gate — see
  ARCHITECTURE.md Bedrock track; the real-client session was proven 2026-12-21,
  below); status/wake (slice 1) verified live against Crafty-managed BDS
  1.26.66.1. **Update 2026-12-21:** a real signed-in Bedrock 26.71 client joined
  through Front Door on BDS 1.26.71.1 (BDS logged `Player Spawned`, Front Door
  logged `SDP relay established relays=2`); the fake-client session remains
  gated by BDS's `200`+`37` identity/service-registration answer, so no
  automated PASS token exists for NetherNet.
- **Reason:** Mojang replaced RakNet with NetherNet as BDS default in 26.50 and
  deprecated RakNet in 26.60 (wiki "Bedrock Edition protocol"/"NetherNet"); BDS
  1.26.66.1 binds no UDP game socket at all (verified: TCP signaling listener
  only). A RakNet-only Front Door would be dead for current BDS, and a
  NetherNet-only one would orphan older servers people still run —
  auto-detection per backend is the D-020 pattern applied to transports.
- **Tradeoffs:** Two relay implementations to maintain; NetherNet media relaying
  needs candidate rewriting (identity assertions are fingerprint-bound, so
  transparent DTLS passthrough via rewritten candidates — not termination — is
  required). Crafty-container BDS requires `loopback_bind=false` (blank
  `server-ip`) plus published TCP+UDP ports.
- **Revisit if:** Mojang removes RakNet compatibility from clients entirely
  (then drop the UDP path) or ships a signaling change (treat like a Java
  protocol bump: probe + template update).
- **Implemented at:** `src/bedrock.rs` (dual-transport probe, status/wake,
  NetherNet SDP proxy + UDP media relays) and `src/raknet.rs` (RakNet
  terminate+originate session proxy).

## D-022 — Public listeners can bind one specific IP (`public_bind`); public port defaults to the server's own port
- **Date:** 2026-12-14 (user direction: `<device IP>:25600 -> localhost:25600`,
  players must type the server's own port)
- **Selected:** Optional per-backend `public_bind` (single IP; unset = 0.0.0.0).
  When set to a specific non-loopback address (e.g. the LAN IP), public and
  local ports may be numerically equal — the specific-IP bind cannot collide
  with loopback-only Docker publishes on the same number, giving the literal
  mapping `<device IP>:P -> 127.0.0.1:P -> container:P`. Validation allows
  public==local only in that shape (same for Bedrock UDP). Auto-enroll gains
  `[enroll] public_bind`: when set, the allocated bind port is also the public
  port (instead of the disjoint 25700+ pool); unset keeps the legacy
  disjoint-pool behavior (D-018) for compat.
- **Reason:** The disjoint pools existed only to avoid host bind collisions with
  loopback publishes. Binding the LAN IP specifically removes the collision
  while preserving the player-facing port the user chose when creating the
  server in Crafty — no invented 25700-style numbers in the player experience.
- **Tradeoffs:** Two backends can no longer be distinguished by port alone if
  they share bind IP + number (validation still rejects real socket collisions).
  Operators must know their LAN IP; DHCP changes require updating the
  config/registration.
- **Revisit if:** multi-homed hosts need per-backend interface selection beyond
  one IP (field already per-backend).
- **Implemented at:** `src/config.rs` (`public_bind`, `effective_public_bind`,
  `public_bind_specific`, validation allowing public == local only for a
  specific non-loopback bind); listeners bind it in `src/supervisor.rs` and
  `src/bedrock.rs`; `[enroll] public_bind` in the same file.

## D-023 — Enroll `port_mode = "crafty"`: Crafty owns the port, Front Door only wakes/stops
- **Date:** 2026-12-14 (user direction: use Crafty's port instead of Front Door
  reallocating; Front Door is just wake-on-join + idle-stop around Crafty)
- **Selected:** `[enroll] port_mode = "crafty"` (default remains `"allocate"`
  for compat): bind/local ports follow the Crafty record port
  (`bind_port_hint`), and public also equals it when `[enroll] public_bind` is
  set (otherwise public is allocated from `public_port_base`); the journal
  writes back that same `server-port` value (no effective change), so Crafty's
  panel monitoring (which pings the record port inside the container) stays
  correct with no record patching. The local target is the same number, reached
  via the operator's host loopback publish for that port (identity publish, or
  an offset publish with `local_port` set accordingly on manual registrations).
  Paired with `public_bind` (D-022), players type `<device IP>:<crafty port>`
  and Front Door forwards to `localhost:<same port>`.
- **Reason:** Auto-enroll's allocated bind ports (D-018) silently diverged from
  Crafty records, breaking panel monitoring ("Unable To Connect" while the
  server was healthy) and surprising operators who chose the port in Crafty.
  When Crafty is the management plane (always, per user directive), its port
  should be authoritative; Front Door's added value is wake/hold/idle-stop, not
  renumbering.
- **Tradeoffs:** Two enrolled backends in one Front Door cannot share the same
  public (bind-IP, port) pair — sequential servers that reuse a Crafty port must
  be enabled one at a time in Front Door. Host loopback publishes for record
  ports are the operator's compose responsibility (documented range/offset
  publishes).
- **Revisit if:** Crafty gains dynamic published-port management from the API
  (then local targets could be allocated without compose ranges).
- **Implemented at:** `[enroll] port_mode` in `src/config.rs` (validated
  `"allocate"`/`"crafty"`), allocation in
  `src/supervisor.rs::auto_register_inner`; the Crafty handler passes
  `bind_port_hint` from the server record.

## D-024 — Port conflicts fail loudly and politely (PORT_IN_USE warning everywhere)
- **Date:** 2026-12-14 (user direction: warn both the player/admin user and
  Crafty admin when Front Door is turned on but the port is already taken; Front
  Door must not start that backend instead)
- **Selected:** Listener bind failures classified as `AddrInUse` (io::Error
  chain preserved through ready channels) produce a distinct
  `PORT_IN_USE: backend <id> <public|Bedrock> port <ip:port> is already in use by another process; Front Door will not start this backend — free that port … or choose another public port`
  message: ERROR-logged, returned as HTTP 409 Conflict from the Rust admin API,
  recorded as the backend's `start_error` (surfaced in admin status), mapped by
  the Crafty handler to `409 FRONTDOOR_PORT_IN_USE` with the warning as
  `error_data` (shown in the Config-page save alert) plus an audit-log entry,
  and shown persistently as the switch detail on later Config-page loads. The
  backend stays unstarted (runtime torn down); no other backend is affected.
- **Reason:** Silent or generic failures ("service unavailable") send operators
  hunting; a port collision is the most common enrollment failure (Docker
  publishes, other Front Doors, same-host servers) and the fix is always at the
  human's feet (free the port or pick another).
- **Tradeoffs:** Classification relies on io::ErrorKind::AddrInUse (+ message
  fallback); some exotic bind failures (permission, missing address) remain
  generic Internal errors with the underlying OS message attached.
- **Revisit if:** Crafty gains a port-registry (then pre-flight checks could
  warn before bind attempts).
- **Implemented at:** `src/supervisor.rs` (AddrInUse classification →
  `PORT_IN_USE` message, 409 + `start_error`), `src/backend.rs`
  (`port_conflict_msg`), Crafty handler mapping `FRONTDOOR_PORT_IN_USE` + audit
  in `crafty-patch/front_door_config_switch.patch`.

## D-025 — Wrong-server guardrail: relay only when Crafty says THIS backend is running
- **Date:** 2026-12-14 (user scenario: two Crafty servers both configured for
  port 5000 in one container, Front Door on/off × powered on/off in all
  combinations)
- **Selected:** Before trusting a live local-port answer, Front Door checks
  Crafty's own status for the backend UUID (value cache: true 5s / false 1s /
  unknown 2s, 400 ms fresh-fetch coalescing; fail-open only when Crafty status
  is unknown/unreachable, so stub-Crafty matrix tests keep working). Gates: Java
  already-running relay, pre-Transfer re-check during hold, wake-ready marking
  (30s grace for status lag after start, then `PORT_IN_USE` failure), Bedrock
  NetherNet live-status proxy suppression + SDP POST refusal (503), RakNet OCR1
  refusal (no Reply1). Refusals disconnect the player with
  `PORT_IN_USE: another server is using this backend's port (localhost:<local>); Front Door will not relay into a foreign server — tell the admin to free that port`
  and ERROR-log it. `BackendHandle::crafty_running()` + `port_conflict_msg()`
  centralize the check.
- **Reason:** D-024 guards Front Door's *public listener* collisions, but a
  different (Front-Door-off or sibling) server squatting on the *backend* port
  answers probes exactly like the real backend — without this check Front Door
  silently relays players into the wrong server (or version-rejects mismatched
  clients) and never wakes the intended one.
- **Tradeoffs:** One extra Crafty status-list call per 5s per backend on join
  paths (cached). A backend started by hand in the Crafty UI may flip status
  with a few seconds' lag — the wake path's 30s grace absorbs it; the
  already-running fast path can refuse for up to the cache TTL in the worst
  instant after a manual start (player retries and succeeds).
- **Evidence:** `tests/e2e_decoy_guardrail.py` live PASS (fake squatter answered
  probes only; player got PORT_IN_USE disconnect; zero relayed bytes; Crafty
  reported the backend stopped throughout).
- **Revisit if:** Crafty status polling becomes expensive at scale (then
  push-based status or shorter TTL tuning).
- **Implemented at:** `src/backend.rs` (`crafty_running`,
  `crafty_running_fresh`, `crafty_running_quick`, `port_conflict_msg`); gates in
  `src/listener.rs`, `src/backend.rs` (wake-ready) and `src/bedrock.rs`
  (NetherNet proxy/SDP, RakNet OCR1).

## D-026 — Bedrock RakNet fork wire formats (deviations from stock SL3, capture-verified)
- **Date:** 2026-12-14 (live packet captures against BDS 1.21.44.01, protocol
  748, plus interop with the `raknet` PyPI reference client)
- **Selected:** Implement the formats BDS actually speaks, recorded here so
  future work never re-derives them:
  - OCR1 (0x05) is stateless: `[id][magic][protocol=11][zero padding to MTU]` —
    no address/MTU/guid fields. BDS derives negotiated MTU from packet size:
    Reply1 mtu = min(packet_len + 28, 1400). Wrong protocol byte → `0x19`
    IncompatibleProtocolVersion `[19][expected 11][magic]`.
  - OCR2 (0x07) includes the magic (stock SL3 omits it):
    `[id][magic][serverAddress][mtu BE][guid BE]` (34 B). The address is the
    *server* address as the connecting side knows it.
  - SystemAddress IPv4 bytes are **bitwise-inverted**
    (`~127.0.0.1 = 80 ff ff fe`), port BE. Reply2 (0x08) =
    `[id][magic][serverGuid][clientAddress as observed][mtu][00]`; Reply1 (0x06)
    = `[id][magic][serverGuid][00][mtu]`.
  - Post-Reply2 flow: ConnectionRequest (0x09, reliable, `[09][guid][time][00]`)
    → ConnectionRequestAccepted (0x10, reliable-ordered,
    `[10][external][00 00][internal×20][time][guid]`, 166 B) and
    NewIncomingConnection (0x13, reliable-ordered, same 20-slot layout without
    the 2 pad bytes, 164 B; slot0 = server addr, slot1 = client local addr, rest
    0.0.0.0:0 fork-encoded).
  - ACK/NACK record kinds per the wiki RakNet tables: 0x01 = single sequence,
    0x00 = range (count u16 BE, u24 LE sequences).
  - **Capture corrections (2026-12-21, BDS 1.21.44.01 socket capture):** native
    IPv6 `Address` is **29 bytes**, sockaddr_in6-style:
    `[06][family u16 native][port BE][flowinfo u32][16 address bytes NOT inverted][scope_id u32]`
    (the old 19-byte inverted form was wrong; IPv4 stays inverted 7-byte).
    ConnectionRequestAccepted (0x10) tails are **request-time echo + RakNet
    uptime ms**, not time+GUID (same 166-byte size, so interop was unaffected);
    code now sends request time + process uptime. NewIncomingConnection (0x13)
    tails follow the wiki (ping time + pong time) but remain UNVERIFIED: BDS
    never emits a NIC. **M1 resolved 2026-12-21 (crafted-frame probes with exact
    pong echoes):** header lengths are wire 0→0, 1→7 (`seq+ord+ch`), 2→3
    (`rel`), 3→7 (`rel+ord+ch`), 4→10 (all four), 5→0, 6→0, 7→4 (`rel u24` + a
    5-bit-channel-like byte). The earlier "wire 7 = 5 bytes" reading was an
    all-zero-header artifact (BDS consumed 4 and the 5th zero looked like the
    ping id). Codec tables updated accordingly; the wiki's 5/6/7→0/2/3 receipt
    mapping is contradicted by BDS for 6 and 7.
  - Data datagrams use first byte 0x84 (both BDS and the reference client).
  - Pre-NetworkSettings Bedrock batches are **uncompressed** (`FE` + varint-len
    + packet); a compressed batch draws a DisconnectPacket. After
    NetworkSettings, negotiated compression applies (handled transparently by
    the relay — payloads are opaque).
- **Reason:** Stock-SL3 implementations (our first cut) handshake OCR1 fine
  (stateless) but BDS silently drops OCR2 — every deviation above was isolated
  by direct-to-BDS probes and in-container packet captures, then confirmed by
  full interop: reference `raknet` client connects through Front Door, and the
  fake fork-format client completes RequestNetworkSettings → NetworkSettings
  through the relay (`BEDROCK_RAKNET_PASS`, BDS 1.21.44.01 in Crafty).
- **Tradeoffs:** Parsers tolerate the stock forms too where harmless (OCR2
  without magic, classic datagram byte) so generic RakNet peers still work;
  builders always emit fork format. If Mojang changes the fork again, treat like
  a protocol bump (probe + update this record).
- **Revisit if:** a future BDS changes handshake bytes (re-capture; the capture
  recipe is in `docs/ENVIRONMENT.md`).
- **Implemented at:** `src/raknet.rs` (fork-format Address/OCR/ACK codecs,
  reliability header tables, session relay) with its golden-byte unit tests.

## D-011 — Version coverage: 26.2 first, then almost all multiplayer versions
- **Date:** 2026-12-13 (user requirement)
- **Selected:** Main version first (Minecraft **26.2 / protocol 776**,
  vanilla-compatible), proven end-to-end; then expand one version at a time
  toward almost all multiplayer-capable Minecraft versions (Java lineage first,
  Bedrock protocol as a later separate track).
- **Reason:** A working, tested transfer/hold flow on one version de-risks the
  architecture; broad coverage is a stated project requirement, not a stretch
  goal. Packet IDs/layouts are derived per version (jar data reports primary) —
  e.g. 776 Transfer=11 vs 777 Transfer=12 — so coverage grows by evidence rows,
  never by copying tables.
- **Tradeoffs:** Pre-1.20.5 clients need the reconnect-fallback path and older
  Login Start formats (no UUID field pre-1.20.2); each row needs its own
  real-server test on a RAM-limited box (sequential). Rows stay UNTESTED until
  proven.
- **Revisit if:** a version family proves disproportionately costly (documented
  PARTIAL/UNSUPPORTED with reasons is acceptable).
- **Implemented at:** `profiles.json` (51 release-protocol rows), per-row
  derivation tools `tools/extract_profile.py` / `tools/gen_all_profiles.py`;
  compatibility table in `docs/ARCHITECTURE.md`.

## D-012 — Bare-minimum packet subset for the custom server
- **Date:** 2026-12-13 (user direction)
- **Selected:** Implement only the packets the Front Door itself sends/parses:
  handshake, status req/resp+ping/pong, login start, encryption request/response
  (online mode), login success/ack, login disconnect, configuration keep-alive,
  transfer, configuration disconnect. The wiki documents almost all packets;
  everything else (play state, chunks, entities, dialogs, cookies…) is out of
  scope for the Front Door — clients talk to the real backend after
  transfer/relay.
- **Reason:** Keeps the protocol surface small, auditable, and version-portable
  (D-011); the backend remains the authoritative game server.
- **Tradeoffs:** No dialog/notice packet during holds yet (blank loading screen
  + keep-alives); compression-enabled fabricated logins are avoided by design
  (relay is opaque; fabricated path is offline or our own encryption).
- **Implemented at:** packet encode/parse in `src/proto.rs` and
  `src/listener.rs`; the per-protocol IDs live in `profiles.json` rows (not
  code, per D-020).
