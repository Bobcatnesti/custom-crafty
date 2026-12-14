# Decision Log

Format: ID, date, problem, options, selected option, reason, tradeoffs, revisit conditions.

(Entries are append-only; D-013…D-016 were appended after D-010 in file order, ahead of the older D-011/D-012 — read by number.)

## D-001 — Crafty is the primary integration target (real, isolated, from the start)
- **Date:** 2026-12-13
- **Status:** Accepted. **Supersedes** the initial plan proposal "Mock Crafty first, real later" (that proposal was never implemented as a primary target).
- **Problem:** Which Crafty does development/tests prove compatibility against?
- **Options:** (a) Mock Crafty API first, real Crafty later; (b) Real pinned upstream Crafty 4 in an isolated Docker environment on the Wyse from the beginning, mocks only as supplementary fixtures.
- **Selected:** (b)
- **Reason:** Mock success is not evidence of Crafty compatibility (auth shapes, permission masks, async command queue, self-signed TLS, server discovery all differ in ways mocks would invent). A real instance was feasible: measured idle RAM 88 MiB under a 1.5 GiB cap on the otherwise-quiet Wyse.
- **Tradeoffs:** Slower early iteration than a pure mock; real servers must run sequentially on 3.3 GiB RAM; concurrency/failure-sweep tests still need mocks (supplementary only, never as compatibility proof).
- **Revisit if:** the isolated instance proves unstable in a way that blocks Front Door work, or upstream changes the API in a breaking way (then re-pin and re-verify).

## D-002 — Pinned Crafty version and image
- **Date:** 2026-12-13
- **Selected:** Upstream **v4.11.1** (release 2026-11-18, commit `c5c08effa959d570075f951a364216ebd658ca22`), image `registry.gitlab.com/crafty-controller/crafty-4:4.11.1@sha256:e40accbeeb3e66dea0842c0673484e459eccf021825fb33ad1cd0ef6111ce365` (tags carry no `v` prefix; `:v4.11.1` does not exist — verified against the GitLab registry API).
- **Reason:** Latest stable release at setup time; pinned by tag **and** digest; source cloned at the same tag (`~/dev/crafty-4-v4.11.1` on the Wyse) for API/source verification and later UI patch development.
- **Revisit if:** a security fix (4.11.1 already contains CVE-2026-112367/114465/126603/126600/126602 fixes) or a breaking change forces an upgrade — then re-run the full API verification suite.

## D-003 — Transfer target loops back through the Front Door
- **Date:** 2026-12-13 (user-approved)
- **Selected:** Transfer packet sends `transfer_host:<that backend's public port>`; Front Door proxies the second login to `127.0.0.1:<local backend port>`.
- **Reason:** Backends bind to localhost only (hard project requirement); a direct-to-backend transfer (Brett-D model) would expose backend ports.
- **Tradeoffs:** Front Door relays the post-transfer login transparently (extra hop, must never re-enter hold logic); per-backend `transfer_host` config required.
- **Revisit if:** a deployment topology legitimately wants direct transfer (then backend exposure must be re-justified).

## D-004 — Toolchain: rustup user-local on Wyse + Docker release builds
- **Date:** 2026-12-13 (user-approved)
- **Selected:** rustup (stable, minimal profile + `rustfmt`/`clippy`) installed in `/home/bobcat/.cargo` (no sudo); reproducible Linux releases via Docker. Windows workspace stays source/Git-only.
- **Installed:** rustc/cargo 1.100.1 (2026-11-25), rustup 1.29.3, rustfmt 1.11.0, clippy 0.1.100. Smoke-tested with a hello-world build on the Wyse.
- **Revisit if:** Docker-only builds become the sole path (then rustup is redundant but harmless).

## D-005 — Minecraft work on hold until the user supplies the Minecraft Wiki
- **Date:** 2026-12-13 (user instruction)
- **Selected:** No Minecraft protocol/version/server work until the wiki is provided. Applies even though Crafty supports an (unstarted) Java 25 JRE in its image.
- **Status:** Superseded 2026-12-13 by D-007 (hold lifted for research/consultation; implementation milestones have since been delivered M2–M5).
- **Consequence (at the time):** Protocol milestones stay NOT STARTED; compatibility table rows remain UNTESTED. The 26.2-first target (initial spec) is recorded but **not** acted on yet.

## D-006 — Mocks are supplementary fixtures only
- **Date:** 2026-12-13 (consequence of D-001)
- **Selected:** Mock Crafty / mock Minecraft backends may be used for failure injection, concurrency sweeps, and CI-speed tests. A green mock test is never reported as Crafty or Minecraft compatibility evidence; compatibility claims require the real pinned Crafty (and, later, real Minecraft servers run sequentially).

## D-007 — Minecraft Wiki ZIM reference: Windows-local Kiwix tools, on-demand only
- **Date:** 2026-12-13 (user supplied the archive)
- **Selected:** Official Kiwix tools 3.8.1 (Windows x86_64, MD5-verified) extracted user-locally under `references/minecraft-wiki/tools/`; stdlib-only wrapper [references/minecraft-wiki/scripts/wiki.py](../references/minecraft-wiki/scripts/wiki.py) (title/full-text search via `kiwix-search`, article retrieval via ephemeral localhost-only `kiwix-serve`). Archive stays in place at `minecraft.wiki_en_all_full_2026-11/`; **not** copied to the Wyse (2.39 GiB transfer unnecessary while local tooling works; Wyse apt candidates `kiwix-tools 3.7.0`/`zim-tools 3.5.0`/`python3-libzim 3.6.0` recorded as fallback). Archive identity verified from contents (catalog title/name/flavour/count, header UUID `2cf84539-…`, format 6.3, 219,848 entries) plus whole-file SHA-256 and internal MD5 checksum == OK — see [references/minecraft-wiki/SOURCE.md](../references/minecraft-wiki/SOURCE.md).
- **Consequence for D-005:** the "no Minecraft work until wiki supplied" hold is **lifted for research/consultation**; implementation milestones still require explicit progression per [docs/MILESTONES.md](MILESTONES.md). Wiki facts remain a research reference, never protocol proof (verification hierarchy: jar metadata/data reports → minecraft-data → real client/server tests).
- **Revisit if:** Windows tooling breaks on a future archive format, or Wyse-side offline reading becomes necessary.

## D-008 — Upstream mc-frontdoor: research reference only; clean rewrite from scratch
- **Date:** 2026-12-13 (subagent audit; key claims spot-validated by main agent — see [ARCHITECTURE.md](ARCHITECTURE.md) "Reference implementation")
- **Status:** **Accepted by user decision 2026-12-13 — option (a) clean rewrite**, overriding the main agent's initial fork-and-extend proposal.
- **Problem:** Reuse Brett-D/mc-frontdoor (MIT) how?
- **Options:** (a) Clean rewrite informed by upstream; (b) Vendor a pinned upstream snapshot (HEAD `d4fccd1` at audit), refactor aggressively to per-backend actors, fix the 3 adoption blockers (transfer loop, singleton/`panic=abort` blast radius, version fragility), defer Bedrock modules.
- **Selected:** (a) Clean rewrite.
- **Reason (user):** Priority is the best long-term architecture, maintainability, reliability, and development potential — not the fastest demo. Brett-D's implementation may be studied for protocol handling, edge cases, test harness, and implementation decisions, but its architecture/code must not become the foundation (no vendoring/forking its code into this project).
- **Tradeoffs:** Slower first working demo; protocol behaviours upstream already embodies (hold cadence, dialog NBT, transfer timing quirks) must be re-derived and re-verified against the wiki + real clients. Mitigated by the audit salvage map in [ARCHITECTURE.md](ARCHITECTURE.md) (what to study, what to avoid).
- **Revisit if:** user explicitly reopens vendoring; otherwise Brett-D stays a citation/research reference (credited in README).

## D-009 — Crafty UI: dedicated Front Door route + Terminal-page control (no new permission, no action string)
- **Date:** 2026-12-13 (subagent-mapped; critical claims spot-validated by main agent on the Wyse clone)
- **Status:** Accepted as M7 design direction. Trial patch implemented at G-C1 (see Revision below); handler→Rust proxy wiring remains M7.
- **Problem:** How to add per-server Front Door Enable/Disable to Crafty with minimal, safe surface?
- **Options:** (a) New lifecycle action string (`front_door_enable`) via existing action endpoint; (b) Dedicated `front_door.py` API handler + button on the Terminal subpage (`server_term.html`); (c) New subpage/tab.
- **Selected:** (b), with (a)-intercepted-in-`action.py` as fallback.
- **Reason:** (a) unintercepted would fall through `send_command` to the server console (`tasks.py` default case — verified); (c) needs `SUBPAGE_PERMS` + template + tab edits in two control lists for no benefit. (b) follows the established `stdin.py` dedicated-handler pattern, allows idempotent `{"enabled": bool}` + state `GET`, and reuses an existing permission bit (`COMMANDS` default) — adding a 9th enum member would break hardcoded 8-char masks (verified). No plugin mechanism exists, so this is a documented isolated fork patch on pinned v4.11.1.
- **Tradeoffs:** Carrying a small fork patch across upstream updates; button lives on the Terminal page (viewers need `TERMINAL` + `COMMANDS`); `/api/v2/` XSRF exemption inherited from platform behavior.
- **Revisit if:** upstream adds a real plugin/extension API, or the audience for the control turns out to be CONFIG-only dashboard operators (then move the button to the config page, handler unchanged).
- **Revision 2026-12-13 (user decision, G-C1; placement/payload further revised by D-013):** placement moved from Terminal page to the **Config page** (inside the form above Save per D-013), permission gate changed `COMMANDS` → **`CONFIG`** (matches the page's own `SUBPAGE_PERMS` gate), types widened to **Minecraft Java + Bedrock only** (no Hytale/other game types anywhere in this project), POST payload is the D-013 three-field schema `{enabled, auto_shutdown, idle_timeout_secs}` (not `{"enabled": bool}` alone). Trial patch implemented and browser-verified on the isolated instance ([crafty-patch/](../crafty-patch/)); handler returns `FRONTDOOR_UNAVAILABLE` until it proxies to the Rust admin API (M7; the Rust admin API itself exists since M5/D-016). Everything else in D-009 stands.

## D-010 — G-C1 tested with a real minimized Minecraft 26.2 server (passed)
- **Date:** 2026-12-13
- **Selected:** Real vanilla **26.2** server (Java 25, jar SHA-1 `823e2250…` from piston-meta) created through Crafty's own API on the isolated instance, minimized via `server.properties`: `level-type=minecraft:flat`, `generate-structures=false`, `view-distance=2`, `simulation-distance=2`, `difficulty=peaceful`, `online-mode=false`, `white-list=false`, `accepts-transfers=true`, `max-players=5`, `spawn-protection=0`, seed 1. JVM via Crafty: `-Xms250M -Xmx750M`. Settings are isolated to this test server (`GC1-Minimal-26.2`, port 25566) and are not a production template.
- **Measured:** launch→"Done" ≈21 s (spawn prep 1,088 ms); Java RSS ≈494 MiB, container ≈613 MiB while running; world 124.8 MB (vanilla still creates/saves all three dimensions on first boot — world generation cannot be fully disabled by configuration; flat+peaceful is the practical floor found). Full results in [ARCHITECTURE.md](ARCHITECTURE.md)/[ENVIRONMENT.md](ENVIRONMENT.md).
- **Credential model proven:** dedicated user `frontdoor` + role (COMMANDS on this server only) + scoped API key (`frontdoor-gc1`, `full_access=false`). Admin-owned keys cannot authorize servers (admin `roles: []` ⇒ scoped key sees zero servers — verified). Key names are globally unique in Crafty (verified). Temporary dev admin password rotation deferred by user decision (isolated instance only; credentials never in repo).
- **Revisit if:** 26.2→target version changes JRE/property minima, or RAM pressure forces a smaller JVM (try `-Xmx512M` next; untested).

## D-013 — Auto-shutdown switch + idle-minutes control (Config page + Rust gate)
- **Date:** 2026-12-13 (user direction)
- **Selected:** Front Door block on the Crafty Config page gains an **Auto shutdown when idle** switch and a **Minutes with no players before auto shutdown** number input (minutes in UI, seconds in Rust config `idle_timeout_secs`, default 300s/5min). Both are saved by the existing Save button via the dedicated front-door POST (separate from the config PATCH body). Rust side: per-backend `auto_shutdown` (default true) gates every idle-stop path (guard-drop timer, startup sweep, and idle_stop itself); when false the backend is never idle-stopped by the Front Door.
- **Reason:** Operators need explicit control over whether/when empty servers stop — auto-shutdown must be opt-out-able per backend without disabling the Front Door itself.
- **Tradeoffs:** UI shows minutes (human scale) while config stores seconds (conversion in handler/JS, documented); until the M7 handler proxy lands (the Rust admin API itself exists since M5/D-016) both controls honestly report unavailable on Save.
- **Revisit if:** per-backend idle values need different units, or a global default policy emerges from operations.

## D-014 — Licensing boundary: MIT front door, GPL-3.0 Crafty patch
- **Date:** 2026-12-13 (user chose MIT for this project; Crafty is GPL-3.0 verified from its LICENSE file)
- **Selected:** This repository's original code/docs are **MIT** (`LICENSE`). The `crafty-patch/` patch (a modification of GPL-3.0 Crafty code) is **GPL-3.0** — distributing a patched Crafty obliges GPL compliance for that combined work (license text + source + marked changes, from upstream's LICENSE). The Rust Front Door is a separate clean-room process that only interoperates with Crafty over its HTTP API (no Crafty code copied/linked), so it remains an independent MIT work; distributing both together is a mere aggregate of independent works. Private/unpublished use triggers no obligations either way. Not legal advice.
- **Revisit if:** the Front Door ever needs to embed/link Crafty code (it must not without re-deciding), or Counsel/review advises otherwise.

## D-015 — Concurrency: async tasks first, extra threads only as measured worst-case
- **Date:** 2026-12-13 (user direction)
- **Selected:** One multi-threaded Tokio runtime (workers = CPUs by default). Concurrency is handled with lightweight async tasks (per-backend listeners/wakes, per-connection handlers, reader tasks) plus the blocking pool only for RSA decrypt. A `runtime.worker_threads` config (0 = auto) exists purely as a worst-case escape hatch to raise **only if measured saturation under full concurrency demands it** — threads are not added speculatively.
- **Reason:** Async tasks scale to the waiting-queue limits (global 1000 / per-backend 50) at far lower memory than OS threads; CPU-bound spots are few and identified (RSA once per process now, decrypt per online login). Worst case (full queues + many simultaneous wakes) is buffered by single-flight wake and status-probe single-flight per backend.
- **Tradeoffs:** Status probes serialize per backend by design (single-flight); a hung backend listener can delay other probes for that backend up to the probe timeout (bounded 1s+5s, negative-cached 2s).
- **Revisit if:** load testing (M9) shows CPU saturation or blocking-pool starvation — then raise `worker_threads`/blocking limits based on measurements, recorded here.

## D-016 — Dynamic registry via admin API + journaled properties (M5)
- **Date:** 2026-12-13
- **Selected:** A `Supervisor` owns live runtimes (one listener task per listening backend, each with its own shutdown watch) and the persisted registry; the TOML config only *seeds* the registry at startup. Operator fields (`enabled`, `auto_shutdown`, `idle_timeout_secs`) persist in the registry and are never overwritten by TOML edits; admin-registered backends (stored full-config snapshot, `registered_via_admin`) survive TOML removal, TOML-seeded ones are dropped when removed from the TOML. A small hand-rolled HTTP admin API is **disabled unless `[admin] bind` is set**, and a bearer token (`token_file`, 0600, validated at startup) is required for *every* bind including loopback (config validation rejects a bind without a token; POSTs also require JSON content-type when a body is present and are refused with an `Origin` header). It exposes `GET /health|/backends[/{id-or-crafty-uuid}]`, `POST .../enable {enabled,auto_shutdown?,idle_timeout_secs?}` (the exact payload the Crafty Config-page Save handler sends), `POST /backends/register {config:{...full BackendConfig}, enabled?}`, and `POST .../unregister` (admin-registered backends only — TOML-managed ones are removed via the TOML). All mutations are serialized through one async lock and persist via save-before-commit. Enable/disable journal `server.properties` (`server-ip`, `server-port`, `accepts-transfers` only): originals are written to `<state_dir>/<id>-properties-journal.json` *before* the first edit, re-apply is idempotent, disable restores originals and deletes the journal, and startup reconciliation restores disabled-with-journal state (crash mid-disable) or re-applies for enabled backends (crash while enabled). Desired `server-ip` follows new per-backend `loopback_bind` (default true = `127.0.0.1` same-host; false = blank for Docker-published backends, whose published port must still reach the process); desired `server-port` follows new `bind_port` (0 = `local_port`; set to the container port when host publish port differs). Disabling stops the public listener and restores properties — it deliberately does **not** stop a running Minecraft backend.
- **Reason:** The Crafty switch (D-009/D-013) needs a real backend to proxy to; a static TOML-only process can't be toggled per-server from Crafty, and hand-edited properties without a journal are unrecoverable after a crash (R7). Keying routes by local id *or* Crafty UUID matches both operator CLI use (local id) and the Crafty handler (UUID it knows).
- **Tradeoffs:** No web framework (bounded hand-rolled HTTP, connection-per-request) keeps dependencies and audit surface small; one listener dying no longer exits the whole process (logged + pruned, other backends keep serving — restart to retry). Properties are rewritten (synced tmp+rename) on every enable — trivial for password-sized files. `server_dir` is required to enable (admission is fail-closed without readable properties; the journal layer itself waives an empty dir with a warning for direct callers). Changing `auto_shutdown`/`idle_timeout_secs` on a listening backend restarts its listener so the new handle carries the values.
- **Revisit if:** the Crafty handler proxy (M7) needs streaming/keep-alive semantics, or operations want TLS on the admin bind (currently loopback/token only).

## D-017 — Deployment topology: Front Door as host process beside Crafty
- **Date:** 2026-12-13 (user questioned Docker placement)
- **Selected:** The Front Door runs as a separate process on the same host as Crafty — never inside Crafty's container. Same-host Docker: the Crafty handler reaches it at `http://host.docker.internal:<admin-port>` (compose `extra_hosts: host-gateway`; Front Door admin binds the Docker gateway address, token required). Host (outside-image) Crafty: both on loopback. Token delivery survives the `sudo -u crafty` launcher (which strips `FRONTDOOR_*` env vars from Crafty's main process — verified live) via env vars *or* `frontdoor-admin-token.txt`/`frontdoor-admin-url.txt` files in Crafty's persisted config dir.
- **Reason:** Independent lifecycles — Crafty container recreates/upgrades never touch the Front Door process (only the 3-file patch reapplies inside Crafty), no shared 2 GiB container cap, no custom Crafty image to maintain; backend loopback publishes remain the only doorways players/backends need. Embedding in Crafty's container would invert all of that for no saving (publishes still required).
- **Tradeoffs:** One extra network hop (handler→host-gateway) plus token-file management in Docker; host deployments must keep the admin bind token-protected (enforced for every bind since the static audit). A future packaging variant may ship the Front Door as a sibling container with `network_mode: host` (M10) — equivalent-in-effect to the host process, not a topology change.
- **Revisit if:** Docker packaging (M10) makes a sibling-container delivery preferable, or upstream Crafty grows a plugin/extension API that changes the integration surface.

## D-018 — Auto-enroll on switch-on instead of manual per-server plumbing
- **Date:** 2026-12-13 (user direction: a new Crafty server should gain the Front Door by flipping the switch, with no manual enrollment steps)
- **Selected:** On POST enable returning 404 (server never registered), the Crafty handler (running under the toggling user's session, CONFIG-gated on that server) grants the Front Door automation role `COMMANDS` on the server — preserving all existing grants/masks/manager/MFA settings, audit-logged — then calls Rust `POST /backends/auto-register` with hints derived from the Crafty record (name, `server_port`, `server_dir` via `FRONTDOOR_SERVER_DIR_PREFIX` env or the config-dir prefix file, falling back to the record path). Rust, when `[enroll] enabled = true`, allocates a public port from `public_port_base` (disjoint from the bind/local range — the public listener binds the host itself and must never collide with a Docker publish) and, per deployment shape, either the hinted bind port (loopback/host mode) or an allocated bind/local port from `bind_port_base` (Docker mode: the journal rewrites `server-port` to it, expecting a matching pre-published loopback range such as `25600-25699`), then registers + enables like a manual register. Disabling an unregistered server is a no-op success. The automation *role* itself is still provisioned once per Crafty instance by `tools/provision-frontdoor-user.py`; per-server grants after that are automatic.
- **Reason:** Enrollment needs deployment-specific facts a Crafty record cannot supply (host directory prefix, publish ranges, client-reachable transfer host, protocol) — those belong in one-time deployment config (`[enroll]` + handler env/files), not in per-server manual steps. The grant rides the switch flip itself: the user toggling the switch on *is* the authorization event, already CONFIG-gated and audited.
- **Tradeoffs:** Auto-enrolled backends default to the `[enroll]` protocol (776 today) — a server running another version enrolls, listens, and shows sleeping status correctly, but wake-hold needs that version's M8 profile. Docker mode expects the operator to pre-publish the bind range in compose (one-time). Auto-enroll is opt-in on the Rust side (`[enroll] enabled`), so a Front Door without deployment config keeps returning honest unavailable instead of guessing ports.
- **Revisit if:** Crafty gains a creation-wizard hook worth using for enroll-at-creation, or port-pool allocation needs to become dynamic against the host's actual listeners.

## D-019 — Version coverage order: upward 26.2→26.4 first, then downward 26.1→1.8
- **Date:** 2026-12-13 (user direction)
- **Selected:** Finish the 26.x line upward first (26.3, then 26.4 — same era, profile-only delta), then descend from 26.1 down to 1.8 **per protocol number** (one representative release per protocol number, labeled by evidence; patch releases sharing a protocol inherit the representative's row). 1.8 (protocol 47) is the floor.
- **Reason:** Upward steps are cheapest (identical layouts, ID-only deltas) and complete the current-version support window users actually run today; the downward matrix is the long tail and needs the automated runner (itzg images + stub-Crafty) because Crafty's single modern JDK cannot run old eras. Per-protocol testing bounds the matrix to ~40 rows instead of 100+ patch releases with identical wire layouts.
- **Tradeoffs:** Patch releases with layout-affecting changes *within* a protocol number are impossible by definition (protocol number changes with any wire change), so per-protocol evidence is sound; snapshot versions between releases remain out of scope unless specifically requested.
- **Revisit if:** a specific patch release in wide use diverges (it would carry a new protocol number by definition, landing as its own row).

## D-020 — Protocol profiles live in an external file; backend versions are discovered by status ping and auto-provisioned
- **Date:** 2026-12-14 (user direction: no hardcoded per-version tables in code, no hand-adding version numbers)
- **Selected:** (1) Packet IDs/era flags per protocol live in `profiles.json` (`profiles_file` in frontdoor.toml, default beside the config/cwd), loaded at startup into a runtime table — adding/removing a version is a file edit, never a recompile; the Rust code contains no per-version modules/constants. (2) A backend's protocol/version name are **discovered from its own status ping** (`version.protocol`/`version.name` in the status JSON; seeded from the persisted last-seen ping across restarts) — `protocol_version`/`server_version_name` in TOML/enroll/registry become optional pre-first-ping seeds only. (3) When a ping reports a protocol with no row yet, Front Door **auto-creates the row**: exact layout fetched from minecraft-data (keyed by the reported version name) when online, nearest-known-era derivation when offline; either way marked `auto_generated`, persisted atomically to the profiles file, and warning-logged as unverified. (4) Sleeping status semantics: `players.online` hardcoded `0`; `players.max` = backend's own limit (ping `players.max`, else its `server.properties` `max-players`, else config seed). (5) `tools/extract_profile.py` emits a profiles.json row and can append it (`--append-to`), `tools/gen_all_profiles.py` batch-generates candidate rows for every release protocol — operators never hand-write numbers.
- **Reason:** Pinging returns 776 (or whatever the backend actually is) with zero operator input; the per-version manual step bottleneck and the hardcoded-776 fragility both disappear. A status ping cannot reveal packet IDs, so auto-created rows are honestly marked unverified — minecraft-data fetch makes them exact in the common online case, and one extractor command corrects a row when the nearest-era guess is wrong (IDs occasionally shift between adjacent releases, e.g. Transfer 11→12).
- **Tradeoffs:** Startup fails loudly on a missing/invalid explicitly-configured profiles file (never silently falls back to compiled-in numbers — there are none). Runtime auto-provisioning needs outbound HTTPS for the exact path; fully offline hosts get derived rows (hold may fail-safe to the reconnect fallback on versions whose IDs shifted). Unknown client protocols without a row take wake-then-reconnect, never a guessed hold.
- **Revisit if:** minecraft-data coverage/licensing for runtime fetch becomes a problem (rows already persisted remain usable offline), or a version family needs layouts minecraft-data lacks (jar-report extractor remains primary for hand-verified rows).

## D-011 — Version coverage: 26.2 first, then almost all multiplayer versions
- **Date:** 2026-12-13 (user requirement)
- **Selected:** Main version first (Minecraft **26.2 / protocol 776**, vanilla-compatible), proven end-to-end; then expand one version at a time toward almost all multiplayer-capable Minecraft versions (Java lineage first, Bedrock protocol as a later separate track).
- **Reason:** A working, tested transfer/hold flow on one version de-risks the architecture; broad coverage is a stated project requirement, not a stretch goal. Packet IDs/layouts are derived per version (jar data reports primary) — e.g. 776 Transfer=11 vs 777 Transfer=12 — so coverage grows by evidence rows, never by copying tables.
- **Tradeoffs:** Pre-1.20.5 clients need the reconnect-fallback path and older Login Start formats (no UUID field pre-1.20.2); each row needs its own real-server test on a RAM-limited box (sequential). Rows stay UNTESTED until proven.
- **Revisit if:** a version family proves disproportionately costly (documented PARTIAL/UNSUPPORTED with reasons is acceptable).

## D-012 — Bare-minimum packet subset for the custom server
- **Date:** 2026-12-13 (user direction)
- **Selected:** Implement only the packets the Front Door itself sends/parses: handshake, status req/resp+ping/pong, login start, encryption request/response (online mode), login success/ack, login disconnect, configuration keep-alive, transfer, configuration disconnect. The wiki documents almost all packets; everything else (play state, chunks, entities, dialogs, cookies…) is out of scope for the Front Door — clients talk to the real backend after transfer/relay.
- **Reason:** Keeps the protocol surface small, auditable, and version-portable (D-011); the backend remains the authoritative game server.
- **Tradeoffs:** No dialog/notice packet during holds yet (blank loading screen + keep-alives); compression-enabled fabricated logins are avoided by design (relay is opaque; fabricated path is offline or our own encryption).
