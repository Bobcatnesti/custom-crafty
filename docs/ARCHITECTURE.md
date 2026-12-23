# Architecture Assessment (revised 2026-12-21 — Crafty baseline v4.11.2; compatibility table updated through 2026-12-21: 51-version Java bot sweep 2026-12-15, Bedrock real-client join 2026-12-21; earlier dated sections are historical records)

Revision driver: **D-001** — real isolated Crafty 4 on the Wyse is the primary integration target from the
beginning; mocks are supplementary fixtures only (D-006). The earlier D-005 hold (“no Minecraft work until the
wiki arrives”) was lifted by D-007 when the wiki archive was supplied and set up; M2–M8 protocol work has
since been implemented and live-tested: all 51 Java release-protocol rows through real Crafty, the Bedrock
RakNet relay, and (2026-12-21) a real-client NetherNet join.

**At a glance (2026-12-21):**
- Rust Front Door service: implemented and unit-tested in `src/` (73 tests; latest recorded run 73/73 + clippy
  clean on Linux, not re-run in this doc refresh): status/hold/Transfer/relay, admission, dynamic admin API,
  journaled properties, Bedrock dual transport.
- Minecraft Java: **51/51** release-protocol rows in `profiles.json` live-verified with the in-world bot
  through real Crafty (`CRAFTY_BOT_PASS`, 2026-12-15); 21/21 representative matrix cycles (2026-12-14).
- Minecraft Bedrock: RakNet-era relay **TESTED** (BDS 1.21.44.01, `BEDROCK_RAKNET_PASS`); NetherNet
  real-client join **VERIFIED** 2026-12-21 (BDS 1.26.71.1). The fake-client NetherNet session remains gated →
  the row stays **PARTIAL**.
- Crafty patch: applies+verifies on every supported tag of families A–D; v4.11.2 boot smoke PASSED; per-family
  live evidence levels (A live INSTALL §14.6 checklist; B/C flip cycles; D apply+verify/boot smoke only) in
  [crafty/compatibility/FEATURE-PARITY.md](crafty/compatibility/FEATURE-PARITY.md).
- Online-mode (Mojang) Java login: unit-tested only (no real account); protocol 778 online takeover is
  unsupported by design.
- Remaining work: none planned. Evidence-gated follow-ups (Bedrock NIC tails, fake-client NetherNet,
  online-mode live login) are tracked in [MILESTONES.md](MILESTONES.md).

## System shape (unchanged in outline)
One shared Front Door process (single Tokio runtime) owns many public TCP listeners. Public port → local
backend port (`127.0.0.1:<local>`) identifies the backend; per-backend actors own lifecycle, single-flight
wake, waiting queue, idle timer, status/whitelist caches, and limits. Host backends bind localhost only;
Docker backends bind inside the container namespace (blank `server-ip`) and are reached only via loopback
publishes. Transfer packets loop back through the Front Door public port (D-003), which then relays the login
transparently when RUNNING. Lifecycle states (`LifecycleState` in `src/backend.rs`):
`STOPPED / STARTING / RUNNING / STOPPING / ERROR`; on top of that a backend can be admin-disabled (registry
`enabled=false`, not listening).

## Crafty integration — verified facts
Full endpoint-by-endpoint reference (three-way verified 2026-12-13: official OpenAPI spec vs Crafty source vs
live instance, incl. discrepancy register): **[docs/CRAFTY-API.md](CRAFTY-API.md)**. All of the following were
verified against the **v4.11.1 source** (`~/dev/crafty-4-v4.11.1`, the historical dev baseline) and, where
marked (live), against the running isolated instance. The current pinned baseline is **v4.11.2** (since
2026-12-21; `main` tracks the latest release, trusted set 4.11.1 + 4.11.2 per
`crafty-patch/version-manifest.json`). The endpoint facts below are the 4.11.1 verification record and were
not re-extracted from 4.11.2; the version delta is tracked in
[crafty/porting/FORWARD-PORTING.md](crafty/porting/FORWARD-PORTING.md):

- **Route:** `POST /api/v2/servers/{id}/action/{action}` (`api_handlers.py`). Handler requires access to the
  server + `COMMANDS` server permission, writes an audit-log entry, queues the command, and returns
  `{"status":"ok"}` **immediately** (`management_controller.py::send_command`).
- **Lifecycle semantics (source-verified):** the command consumer (`shared/tasks.py`) maps
  `start_server → svr.run_threaded_server(user_id)`, `stop_server → stop_threaded_server()`, `restart_server`,
  `kill_server`. **Consequence:** HTTP 200 ≠ server started. Front Door readiness = its own status probe of
  `127.0.0.1:<local port>`.
- **Auth (source + live):** `Authorization: Bearer <token>` (prefix stripped) or `token` cookie/query accepted
  (`base_handler.py`). Login `POST /api/v2/auth/login/` `{username,password}` → `data.token` (live: 200, user
  1). Bad token → `403 ACCESS_DENIED` (live). Nonexistent server start → `403 NOT_AUTHORIZED` (live).
- **Discovery (live, at first verification 2026-12-13):** `GET /api/v2/servers/` → 200, `[]` before any server
  was created and the authorized servers thereafter (see G-C1 below); `GET /api/v2/servers/status/` → 200;
  unauthenticated `GET /api/v2/crafty/check/` → 200 `{"status":"ok"}`.
- **API keys (source):** per-user keys carry a `server_permissions` mask, `crafty_permissions`, and
  `full_access`. Retrieving a key's bearer token requires **session** auth (`require_session_auth` in
  `users/user/api.py`) — a key cannot mint itself. Front Door should use a dedicated scoped API key (server
  `COMMANDS` on its backends), created via session login, stored outside the repo.
- **Server paths:** inside the container, servers live under `/crafty/servers/<server_id>/` (bind-mounted to
  `data/servers/` in the isolated instance). Implemented rule (M1/M5): the operator supplies the host-side
  `server_dir` per backend in TOML or admin-register config — Rust never reads the Crafty record `path` itself
  (the `server_detail` client helper exists but no Rust flow consumes it); the handler derives the
  auto-register hint as `<prefix>/<uuid>` from env/config-dir prefix file, falling back to the record `path`
  (in-container) when no prefix is set — set the prefix file (INSTALL §5) so host Front Door gets the host
  path.
- **TLS:** Crafty serves HTTPS with a self-generated self-signed cert (default **8443 inside the container**;
  the isolated instance publishes host **8444**). Live `curl -k` works; a verifying client needs either the
  cert pinned/trusted or an explicit localhost-test-only insecure mode. Recorded as a config decision for the
  Crafty client milestone.

### Gate G-C1 (before any Front Door→Crafty lifecycle code is called "verified")
Positive-path lifecycle test against the real instance: define the smallest possible test server in Crafty (no
Minecraft work — D-005; e.g. a trivial non-Minecraft executable if Crafty's model allows), then prove
`start_server`/`stop_server` via API key end-to-end (queue → actually running → actually stopped, audit
entries present). Until G-C1 passes, lifecycle is *source-verified only*.

## Crafty UI integration (M7 implemented 2026-12-13; design subagent-mapped, main-agent validated)
Correction to any earlier assumption: the per-server management page is
**`/panel/server_detail?id=<id>&subpage=term`** served by `PanelHandler` (`panel_handler.py:563`, template
dispatch `:942`), **not** `templates/server/` (those are only the four creation wizards served by
`ServerHandler`).
- **Minimal patch (4 files, minimized 2026-12-15) — Config page (user decision; placement/payload revised by
  D-013, G-C1 trial implemented):** (1) a Front Door switch + auto-shutdown switch + idle-minutes input inside
  `app/frontend/templates/panel/server_config.html`, inside the form above the Save buttons with no `name`
  attributes (the update-config endpoint never sees `front_door` fields; the existing Save handler POSTs
  `{enabled, auto_shutdown, idle_timeout_secs}` — all three required — to the dedicated route *after* the
  config PATCH succeeds, and Cancel/reset reverts the controls), gated to `minecraft-java`/`minecraft-bedrock`
  types only; (2) **new** `app/classes/web/routes/api/servers/server/front_door.py` — `GET` state + `POST`
  with the three-field required schema, following the `stdin.py` dedicated-handler pattern (auth,
  authorized-server check, lowest-mask AND-ing, explicit audit log), permission **`CONFIG`** (matches the
  Config page's own gate; supersedes D-009's Terminal/`COMMANDS` placement); (3) one import + route
  `r"/api/v2/servers/([a-z0-9-]+)/front-door/?"` in `api_handlers.py`. Trial patch:
  [crafty-patch/front_door_config_switch.patch](../crafty-patch/front_door_config_switch.patch) (4 files: new
  handler `front_door.py` +525, `api_handlers.py` +14, `server_config.html` +22, `credits.html` +29 = 590).
  The switch JavaScript is served by the handler at `GET …/front-door/script.js` (that route tuple registered
  first), so the template carries only ~22 lines; `crafty-patch/reapply.py` re-applies via git-apply or anchor
  fallback with version/file/symbol gates (repair manual: [INSTALL.md](INSTALL.md) §14). The handler proxies
  to the Rust admin API when configured (M7, implemented 2026-12-13); unconfigured/unreachable it honestly
  returns `available:false` (GET) / `503 FRONTDOOR_UNAVAILABLE` (POST). Browser-verified end-to-end
  2026-12-13: GET state loads into the controls, Save disable/enable round-trips (journal restore/apply,
  listener stop/start, fractional idle minutes preserved), Cancel reverts, audit entries recorded.
- **Why a dedicated route, not a new action string:** the action endpoint falls through to
  `management.send_command()`, whose consumer (`tasks.py:201-203`, verified) sends **unknown strings to the
  Minecraft console**. A toggle must never reach that path. (An intercepted `front_door_enable` in `action.py`
  next to `clone_server`/`eula` is the 2-file fallback.)
- **Permissions:** reuse an existing enum bit — **`CONFIG`** for the Config-page placement (the page itself is
  `SUBPAGE_PERMS["config"]`-gated). **Do not add a 9th `EnumPermissionsServer` member** (verified: exactly 8
  members `COMMANDS..PLAYERS`; 8-char masks hardcoded, e.g. `server_permissions.py:297` `"11111111"` — a 9th
  bit would break stored masks/keys). Template gating is cosmetic; endpoint enforcement is the real gate.
- **CSRF:** all `/api/v2/` routes are XSRF-exempt (`BaseApiHandler.check_xsrf_cookie: pass`, verified earlier)
  for session and API-key callers alike; a dedicated handler inherits existing behavior. State truth lives in
  the Rust Front Door process — the Crafty handler **proxies** to it (M7 implemented 2026-12-13: env
  `FRONTDOOR_ADMIN_URL`/`FRONTDOOR_ADMIN_TOKEN`, falling back to token/url files in Crafty's config dir
  because Docker's `sudo -u crafty` launcher strips those env vars; short timeout, clean JSON errors, no
  secrets in audit entries); initial button state is JS-fetched via the new `GET`, never a synchronous call
  during page render. No DB field/migration.
- **No plugin mechanism exists** in Crafty (verified: only Hytale game-plugin installers match "plugin") —
  this ships as an isolated, documented fork patch against the Crafty 4.x line (baseline v4.11.2 since
  2026-12-21; apply+verify on 4.11.1 and 4.11.2); `autoreload=False` means Crafty must restart to pick it up.
  Scope is **Minecraft Java + Bedrock only** (no other game types anywhere in this project); hide/reject the
  control for non-Minecraft server types, server-side included.

## Dynamic registry & admin API (M5, D-016 — implemented 2026-12-13)
The Rust process is now supervised dynamically: a `Supervisor` (src/supervisor.rs) owns one listener runtime
per listening backend and the persisted registry; the TOML config seeds the registry at startup only. Operator
fields (`enabled`, `auto_shutdown`, `idle_timeout_secs`) persist in the registry and are never overwritten by
TOML edits; backends registered via the admin API carry a full-config snapshot and survive TOML removal. A
hand-rolled HTTP admin API (src/admin.rs; bounded at 16 KiB headers / 64 KiB body) is **disabled unless
`[admin] bind` is set**, and a bearer token (`token_file`, 0600, validated at startup) is required for *every*
bind, loopback included; POSTs additionally require `Content-Type: application/json` (when a body is present)
and are refused with an `Origin` header. It exposes health/list/get (by local id **or** Crafty UUID), `enable`
with the exact `{enabled, auto_shutdown, idle_timeout_secs}` payload the Crafty Config-page Save handler
sends, `register` (`{config: {...full BackendConfig, unknown fields rejected}, enabled?}`), and `unregister`
(admin-registered backends only). Enable/disable edits `server.properties` under a journal (src/properties.rs:
originals of `server-ip`/`server-port`/`accepts-transfers` saved before first edit, restored on disable,
reconciled at startup after crashes in either direction); desired values follow per-backend `loopback_bind`
(same-host `127.0.0.1` vs Docker-published blank) and `bind_port` (0 = `local_port`, else the container port).
The Crafty handler proxies to this API when configured (M7, D-017: env or config-dir token/url files; honest
`available:false`/503 when unreachable). Switch-on for a never-registered server auto-enrolls it (D-018:
handler grants the role + `POST /backends/auto-register`; Rust allocates from `[enroll]` port bases — public
disjoint from the bind/local publish range).

## Protocol profiles & ping discovery (D-020 — implemented 2026-12-14)
No per-version tables exist in Rust code. Packet IDs/layout flags per protocol live in the external
**`profiles.json`** (`profiles_file`, resolved config-dir-first then cwd; `FRONTDOOR_PROFILES` overrides),
loaded at startup — add/remove a version by editing that file. Each backend's protocol + version name are
**discovered from its status ping** (`version.protocol`/`version.name`; the probe handshake claims the known
protocol or −1 when unknown, the answer is the backend's own) and cached/persisted (`<id>-last-seen.json`);
TOML `protocol_version`/`server_version_name` are optional pre-first-ping seeds only. Holds require: client
profile row with a configuration phase + no known backend-protocol mismatch (unknown backend protocol ⇒
optimistic hold, re-checked after the wake-time probe discovers it, before Transfer). When a ping reports a
protocol with no row, Front Door auto-creates one (minecraft-data fetch by reported version name, else
nearest-era derivation), marks it `auto_generated`, persists it to the profiles file and logs a warning —
operators never hand-add numbers; `tools/extract_profile.py --append-to profiles.json` writes an exact
jar/md-derived row, `tools/gen_all_profiles.py` batch-generates candidates for all release protocols. Sleeping
status is **backend-faithful** (user direction 2026-12-14): the backend's last-known status JSON is reused
verbatim — its MOTD/description, favicon, version, and player cap — so a sleeping server looks exactly like
the same server running empty and Front Door is invisible in the server list; the only forced field is
`players.online` forced to `0` (plus a config `motd` override and a filled `players.max` when the cached
status lacks them). (Before the first ping ever, a minimal status is synthesized from seeds/backend name —
still no Front Door branding or pitch text.) Bedrock sleeping pongs follow the same rule (backend
name/protocol/version/max, online 0).

## Reference implementation (Brett-D/mc-frontdoor)
Single-backend only, HTTP/Azure/portal wake (no Crafty), name-based wake admission (not Mojang-verified), hold
support built-in for protocol 777/26.3 only.

**Subagent audit (2026-12-13, read-only; load-bearing claims spot-validated by main agent):** ~1,860 LOC, no
`unsafe`, bounded packet reads with per-callsite size caps, pervasive timeouts, single-flight wake via `watch`
channel (correct), thoughtful status caching. Verdicts: `proto.rs` reuse near as-is (per-callsite caps are the
model to keep); `relay.rs` reuse; `java.rs` hold/dialog/transfer + `wake.rs` single-flight pattern +
`backend.rs` cache logic + `tests/e2e.py` scaffolding are the valuable, hard-to-rederive parts (adapt);
`allow.rs` **reject as admission authority** (name-only, keeps stale entries indefinitely on refresh failure —
verified `allow.rs:90-93`); Bedrock modules (`bedrock.rs`/`raknet.rs`/`auth.rs`, ~28% of code) **defer** per
plan.

**Adoption blockers that must be fixed during transplant (validated):**
1. **Transfer loop:** upstream's when-up branch fabricates Login Success + Transfer (`java.rs`); with our
   D-003 loopback transfer, the second login re-enters that branch → infinite loop. Rule for us: backend
   RUNNING ⇒ opaque relay, always (also gives genuine backend-side auth).
2. **Singleton blast radius:** one global `Config`/`Door`/200-connection pool (8/IP — verified
   `door.rs:13-14`), `panic="abort"` + pervasive `lock().unwrap()` (one poisoned lock kills all backends). We
   develop with `panic="unwind"`, per-backend actors/budgets, no locks held across I/O, total deadlines in
   `enter_configuration`/`hold`.
3. **Version fragility:** protocol 777 only, `login_success_session_id` defaults **true** (verified
   `door.rs:41`), assumes Login Start UUID (1.20.2+) and 1.20.5+ transfer.

**Adoption strategy (D-008, user decision 2026-12-13):** clean rewrite from scratch. Upstream is research
material only (protocol handling, edge cases, test-harness ideas — see salvage notes above for what to
*study*); its architecture/code is not vendored or forked as our foundation. The audit's transplant fixes
(RUNNING⇒relay rule, per-backend budgets, `panic=unwind` development, total deadlines) become requirements on
our own design instead.

## G-C1 verification results (2026-12-13, isolated instance)
Gate G-C1 **passed** (real minimized Minecraft 26.2 test server, full results in
[ENVIRONMENT.md](ENVIRONMENT.md)):
- Server created via Crafty API (`download_jar`, category `mc_java_servers`, type `vanilla`, version `26.2`);
  jar SHA-1 matches piston-meta (`823e2250…`, 60,894,273 bytes); container default `java` is OpenJDK 25.0.5
  (26.2 requires 25).
- **API lifecycle proven end-to-end** with a dedicated least-privilege user/key:
  `POST .../action/start_server` → running (status endpoint `running:true, version:"26.2"`), raw status-ping
  probe returned `{version:{name:"26.2",protocol:776}, players:{max:5,online:0}}`; re-start while running →
  `200 ok` (no duplicate process observed); `stop_server` → stopped, clean world save. A TERMINAL-only key
  correctly got `403 NOT_AUTHORIZED` on stop.
- **UI lifecycle proven in Edge** (LAN bind + SSH tunnel, see [ENVIRONMENT.md](ENVIRONMENT.md)): dashboard
  showed Offline → Start button → audit alert + terminal boot stream → Stop button → alert + buttons revert;
  API state matched UI at each step. Note: `/servers/status/` and stats lag a few seconds behind the process
  (stats recorded on Crafty's polling cadence) — Front Door readiness must still probe the backend itself.
- **Key findings about Crafty's auth model (all live-verified):** scoped keys on the superuser account see
  **zero** authorized servers (admin `roles: []`; non-`full_access` keys lose effective-superuser) — Front
  Door automation needs a **dedicated user + role** (built: user `frontdoor`, role `front door automation`
  with COMMANDS-only mask on this server, key `frontdoor-gc1`). `api_keys.name` is globally unique (recreating
  a name → raw 500). Key creation under the fd user's own session returned an auth exception once;
  admin-session minting for the fd user works and is the documented path used.
- **Minimized server reality:** flat+peaceful+view/simulation-distance 2 boots in ~21 s to "Done" (spawn prep
  1,088 ms), Java RSS ≈494 MiB, container ≈613 MiB running / ≈151–162 MiB stopped, world 124.8 MB. Vanilla
  still generates+saves all three dimensions on first boot — no config disables world generation entirely;
  this is the practical floor for a *real* server. Settings stay isolated to `GC1-Minimal-26.2` (port 25566),
  not a production template.
- **Config switch trial** (see UI section above): renders on the Config page for Minecraft Java/Bedrock types,
  toggle → `FRONTDOOR_UNAVAILABLE` alert + revert
  + audit entry. No fake success before the Rust service exists.

## Official API reference cross-check (2026-12-13)
Accessible in the configured browser:
<https://docs.craftycontrol.com/pages/developer-guide/api-reference/v2/> (HTTP
200, "Crafty V2 API 2.0.1", OpenAPI 3.0.4; at check time the docs site was tied to Crafty v4.11.1). Raw spec:
`…/api-reference/openapi-spec.yml` (65,553 bytes, downloaded and parsed). Cross-checked against the v4.11.1
source **and** the live isolated instance:
- **Matches:** `POST /auth/login` (unauthenticated; `username`/`password` → `data.token`/`user_id`/`page`);
  global `bearerAuth`; `POST /servers/{serverID}/action/{action}` enum includes
  `start_server`/`stop_server`/`restart_server`/`kill_server`/`backup_server`/`update_executable`/`clone_server`
  and "Requires command permission" (matches `tasks.py` dispatch); `POST /servers` requires server-creation
  permission; roles CRUD + role-servers endpoints exist as used in G-C1.
- **Discrepancies (docs/spec are incomplete — never sole authority):**
  1. **API keys are entirely undocumented** in the spec (no `/users/{id}/key` paths, no
     `server_permissions`/`full_access`) though they are the Front Door's intended auth mechanism and work
     live (G-C1).
  2. **No `GET /servers/status/`** in the spec, though the route exists in source and live (returns
     `running`/`version`/`max`; used for status diagnostics and, since D-025, the wrong-server guardrail —
     never for wake readiness, which probes the Minecraft port).
  3. Create-server success is documented as **200**; source and live return **201**.
  4. The spec's GET-server example schema is admittedly wrong in-file ("Appears to be the response from
     getting a role. Likely incorrect.") — live/source fields (`path`, `execution_command`, `server_ip/port`,
     `type`, `ping_mode`) are authoritative.
  5. Action enum omits the source's `eula` special case.
- **Hierarchy (reaffirmed):** Crafty source + live instance behaviour > official docs/spec for orientation.
  New live check 2026-12-13: admin session `GET …/front-door/` returned `200` with body:

  ```json
  {"status":"ok","data":{"enabled":false,"auto_shutdown":false,"idle_timeout_secs":300,"available":false,"detail":"Front Door service is not installed yet"}}
  ```

  (handler not yet proxying — M7) *(superseded later on 2026-12-13: the M7 proxy landed that day —
  `available:false` now means the Rust service is unreachable/unconfigured; see 'Crafty UI integration'
  above.)*; COMMANDS-only fd key → `403 NOT_AUTHORIZED` (CONFIG gate enforced server-side, not just hidden in
  UI).

## Risks (updated)

| # | Risk | Severity |
|---|---|---|
| R1 | Online-mode pre-wake Mojang authentication may be infeasible/fragile | High |
| R2 | Packets wiki article documents 26.3/777 only; 26.2 (776) packet IDs absent | High |
| R3 | Wyse 3.3 GiB RAM: Crafty + real MC servers concurrently | Medium |
| R4 | Crafty self-signed TLS + API-key permission mask surprises | Medium |
| R5 | HTTP 200 on start endpoint is asynchronous (queue) | Medium |
| R6 | Default test-admin credentials generated on the Wyse | Low |
| R7 | Transfer-back loop / properties-file races | Medium |
| R8 | Official OpenAPI spec incomplete/stale for some endpoints | Medium |

Mitigations:

- **R1** - Implemented (M4): RSA/`hasJoined` takeover, unit-tested only (no live Mojang account yet); fail-closed;
  whitelist-gated (with `white-list=false` the backend re-authenticates post-transfer).
- **R2** - Done for all 51 shipped rows: IDs derived per-row (jar data reports / minecraft-data per
  `tools/bot_profiles.json` provenance, layouts cross-checked; never copy IDs across versions unverified
  ([WIKI-RESEARCH.md](WIKI-RESEARCH.md))).
- **R3** - Crafty idle is only ~88 MiB; run real MC servers **sequentially by default** (only exception: the
  RAM-gated bot-runner parallel slots); mocks for scale sweeps (D-006).
- **R4** - Real instance from day one (D-001); verify mask at G-C1 with a scoped key, incl. negative tests
  (wrong-permission key → 403).
- **R5** - Readiness probe is authoritative; timeouts per backend.
- **R6** - File is `0600` on-host only, never in repo; rotate + scoped API key
  ([ENVIRONMENT.md](ENVIRONMENT.md) follow-up).
- **R7** - Transfer loops back through the Front Door (D-003) with RUNNING⇒opaque-relay rule; properties edits
  journaled with identity + startup reconciliation, supervisor mutations serialized (M5/D-016).
- **R8** - Pinned source + live instance are authoritative; docs used for orientation/cross-check only (see
  cross-check section). Affected: API keys, `/servers/status/`, create status code, GET-server schema.

**Public bind shape (D-022):** per-backend optional `public_bind` binds public listeners to one specific IP
instead of 0.0.0.0. With a LAN-IP bind, `public_port` may equal the backend's own port
(`<device IP>:25600 → 127.0.0.1:25600` loopback publish → container), since a specific non-loopback-IP bind
cannot collide with loopback-only Docker publishes. `[enroll] public_bind` makes auto-enroll allocate public =
bind port; unset keeps the legacy disjoint pools.

**Enroll port modes, port conflicts & wrong-server guardrail (D-023–D-025):** `port_mode="crafty"` makes the
Crafty record port authoritative (bind = public = record when `public_bind` is set; Front Door only
wakes/stops, D-023). A public-port bind failure is loud, never silent: Rust enroll returns 409 +
`start_error`, the panel alerts `FRONTDOOR_PORT_IN_USE` with an audit entry, and GET detail persists the
warning (D-024). Before trusting a live local-port answer, Front Door verifies Crafty itself reports **this**
backend UUID running (value/TTL cache — true 5s / false 1s / unknown 2s, fresh recheck on refusals, fail-open
only on unknown/stub status) and gates Java relay, pre-Transfer rechecks, wake-ready marking, Bedrock SDP and
OCR-triggered wakes on that verdict — a foreign process squatting the backend port can never receive a relayed
player (D-025, live-verified with a decoy listener).

## Bedrock track (status/wake 2026-12-14; RakNet relay TESTED; NetherNet real-client join VERIFIED 2026-12-21, fake-client session gated at BDS — see below)
**Transport changed mid-history (wiki-verified):** ≤26.59 BDS speaks RakNet over UDP; 26.50+ defaults to
**NetherNet** (WebRTC with HTTP signaling on TCP — `GET /v1/join` → JSON server info, SDP exchange at
`POST /v1/join/{id}`); 26.60+ deprecated RakNet (BDS 1.26.66.1 binds TCP signaling only, no UDP game socket —
verified live). Front Door auto-detects per backend (HTTP probe first, UDP fallback) and serves both on the
same public port number. BDS 1.26.71.1 answers `GET /v1/join` with `200 application/json` and an **empty
body** (the wiki documents a server-info JSON object); Front Door treats 2xx + JSON content-type as
capability-ok without committing zeros to discovery (2026-12-21, live):
- **Config:** optional per-backend `public_udp_port` (Bedrock public port; UDP for RakNet + TCP for NetherNet
  signaling share the number) + `local_udp_port` (backend UDP target; 0 = public number — same-host shapes
  need an explicit distinct local port, config validation enforces it unless `public_bind` is a specific
  non-loopback IP). Supervisor spawns UDP + HTTP tasks when set. For Crafty-container BDS use
  `loopback_bind=false` (journal must leave `server-ip` blank or BDS binds container loopback, unreachable via
  the published port — verified live).
- **Status (verified):** RakNet Unconnected Ping → Pong MOTD and NetherNet `GET /v1/join` JSON, both
  backend-faithful (live values verbatim; sleeping = last-known/properties identity with `players/online = 0`,
  never wakes by itself). Discovery = Front Door's own probes (game protocol e.g. 2225 for BDS 1.26.66),
  cached in the BackendHandle.
- **Wake (verified):** RakNet Open Connection Request 1 or NetherNet capability/SDP attempts while asleep
  trigger the single-flight Crafty wake (NetherNet sleeping still answers `/v1/join` 200 with players=0 so the
  entry displays; SDP POST is proxied to BDS once live — 503 only while still waking or guardrail-refused, 502
  if the signaling exchange itself fails).
- **Join relay — RakNet era (verified live):** terminate+originate session proxy (`src/raknet.rs`): Front Door
  terminates the client's RakNet session (fork-format handshake — see D-026 for the capture-verified wire
  deviations from stock SL3) and originates an independent session to BDS; reliable/ordered payloads are
  translated between the two reliability layers (ACK/NACK + retransmit per session, split
  reassembly/re-fragmentation at each MTU, ConnectedPing/Pong + ConnectionRequest/Accepted + NIC handled
  locally, idle-stop guard held per session). Live proof: `BEDROCK_RAKNET_PASS` — fake fork-format client →
  Front Door → Crafty-managed BDS 1.21.44.01 (protocol 748): RequestNetworkSettings (0xC1) relayed,
  NetworkSettings (0x8F) returned. Also proven with the known-good `raknet` PyPI client connecting through
  Front Door (`LIBCLIENT_FD_PASS` + throwaway harness, not committed). Full-login bot
  (`tests/e2e_bedrock_login_bot.py`) additionally proves batch compression (algo 0=zlib), md-framed Login
  dispatch and >MTU split forwarding through FD (23KB Login reassembled by BDS); BDS 1.21.44 nevertheless
  rejects every self-signed offline chain variant tried (claim sets × skin variants × pubkey formats — see the
  bot docstring) with `notAuthenticated` — a BDS chain-policy limit for fake clients, not a relay defect (real
  clients present Xbox chains; relay is transparent). Bot parked with evidence in `docs/CONTINUATION.md`.
- **Join relay — NetherNet era (real-client join verified live 2026-12-21; fake-client session still gated):**
  `POST /v1/join/{id}` is proxied to BDS; the SDP answer's host ICE candidates are rewritten to per-session
  Front Door UDP relays (IPv6 host candidates dropped) and media packets forwarded client/backend, so DTLS
  fingerprints and `a=identity` assertions stay end-to-end. Direct-to-BDS probes prove BDS itself returns HTTP
  200 + body `37` (interpreted as an ESessionError code; see the CONTINUATION evidence) to *every* non-empty
  SDP POST from an unauthenticated fake client (valid/garbage/Chrome-shaped offers, all identity-envelope and
  self-signed-JWT variants) — the gate is Mojang-chain identity verification and/or signaling-service peer
  registration, which a fake client cannot mint. Front Door relays that response faithfully (no mangling
  found). A real signed-in Bedrock client (26.71) joined through Front Door on BDS 1.26.71.1: BDS logged
  `Player Spawned: Bobcatnesti` and Front Door logged `bedrock SDP relay established relays=2` (UDP media
  relays for the answer's host candidates) — the first end-to-end NetherNet session proof, from a real client
  rather than a token. The fake-client session remains gated at `37` (no automated PASS token exists for
  NetherNet), so the table row stays PARTIAL with this evidence (never claimed from mocks).

## What "compatibility" means now
Crafty compatibility may only be claimed from tests against a real Crafty instance (the live baseline is
v4.11.1, image digest in D-002; the current pinned baseline is v4.11.2 since 2026-12-21). Mock greens are
labelled as mock-only. Source modifications (UI patch) are developed against the cloned source and tested on a
real instance before any other deployment.

The table below is evidence-bound: **TESTED** means a live PASS was recorded, **PARTIAL** means some paths are
verified while others are blocked or unproven, and a label is never upgraded from a mock or a derived table.

| Surface | Version | Status |
|---|---|---|
| Crafty Controller (base platform) | 4.11.1 (live-tested); 4.11.2 current baseline | TESTED (4.11.1); 4.11.2 boot-smoked |
| Crafty UI patch (Config-page switch) | 4.11.1, 4.11.2 (A); 4.9.0 (B); 4.3.2 (C) | TESTED (trial; A/B/C live, D apply+verify/boot smoke only) |
| Rust Front Door ↔ Crafty API | 4.11.1 (live-tested) | TESTED |
| Minecraft Java | 26.2 (776) | TESTED (fake + real client) |
| Minecraft Java | 26.3 (777) | TESTED (fake client) |
| Minecraft Java | 26.4 (778) | TESTED (fake client, offline path) |
| Minecraft Java | 26.1 (775), 1.21.11 (774), 1.21.1 (767), 1.20.6 (766) | TESTED (fake client) |
| Minecraft Java | 1.20.4 (765), 1.20.2 (764) | TESTED (fake client) |
| Minecraft Java | 1.20.1 (763), 1.19.4 (762), 1.19.2 (760), 1.19 (759) | TESTED (fake client) |
| Minecraft Java | 1.18.2 (758), 1.17.1 (756), 1.16.5 (754), 1.16 (735), 1.15.2 (578) | TESTED (fake client) |
| Minecraft Java | 1.14.4 (498), 1.13 (393), 1.12.2 (340), 1.12 (335) | TESTED (fake client) |
| Minecraft Java | 1.10.2 (210), 1.9 (107), 1.8.9 (47) | TESTED (fake client) |
| Minecraft Java | other release protocols (26 between representatives) | TESTED (bot player, real Crafty) |
| Minecraft Bedrock | RakNet era (≤1.21.44 / protocol 748 tested) | TESTED (fake + library client) |
| Minecraft Bedrock | NetherNet era (BDS 1.26.66.1 / 2225 tested; 1.26.71.1 real-client join) | PARTIAL |

Per-row evidence:

- **Crafty Controller (base platform)** - Isolated live instance: API lifecycle (G-C1), UI lifecycle in Edge,
  provisioner + front-door drills. v4.11.2 (2026-12-21): patch apply+verify, image boot smoke PASS (healthy,
  `/crafty/check/` OK, front-door route 403).
- **Crafty UI patch** - Browser-verified render/Save/Cancel/audit on isolated instance; handler proxy to Rust
  implemented 2026-12-13 (M7): state/enable/auto-enroll proxied, `script.js` served by the handler, honest
  `available:false`/503 when FD unreachable. Family A v4.11.2 live flip cycle PASS 2026-12-21; B/C live flip
  cycles recorded 2026-12-21. D apply+verify/boot smoke only -
  [FEATURE-PARITY](crafty/compatibility/FEATURE-PARITY.md).
- **Rust Front Door ↔ Crafty API** - Live wake/stop via scoped key; admin API + drills green. Not re-run
  against 4.11.2 yet.
- **Minecraft Java 26.2 (776)** - Real minimized server end-to-end (hold/Transfer/relay/idle-stop), Docker +
  host Crafty; Prism real-client login proven (offline account).
- **Minecraft Java 26.3 (777)** - Jar-report-derived profile (Transfer=12); live cycle on real minimized
  server in Crafty.
- **Minecraft Java 26.4 (778)** - Jar-report-derived profile; new `key` handshake packet - online-mode
  takeover explicitly unsupported until implemented.
- **Minecraft Java (775, 774, 767, 766)** - Live matrix cycles on real jars (transfer flow), 2026-12-14.
- **Minecraft Java (765, 764)** - Live matrix cycles (config-no-transfer reconnect flow), 2026-12-14.
- **Minecraft Java (763, 762, 760, 759)** - Live matrix cycles (pre-config reconnect flow; optional-UUID
  LoginStart handled via presence bytes), 2026-12-14.
- **Minecraft Java (758, 756, 754, 735, 578)** - Live matrix cycles (pre-config reconnect flow; 754 via
  neighbor-verified row), 2026-12-14.
- **Minecraft Java (498, 393, 340, 335)** - Live matrix cycles (pre-config reconnect flow), 2026-12-14.
- **Minecraft Java (210, 107, 47)** - Live matrix cycles (pre-config reconnect flow; download pipelining),
  2026-12-14 - **downward representative matrix complete: 21/21 PASS** (the matrix representative list
  excludes 760, tested separately above).
- **Minecraft Java, other 26 release protocols** - Individually live-run 2026-12-15 in the full 51-version
  Crafty bot sweep (`CRAFTY_BOT_PASS` ×51 through real Crafty with the in-world bot; record in
  [CONTINUATION.md](CONTINUATION.md)) - all 51 `profiles.json` rows are now verified (no
  `auto_generated: true` rows; 776-778 omit the key, serde-defaulted false); runtime auto-provisioning
  remains the fallback for future protocols.
- **Minecraft Bedrock, RakNet era** - Live Crafty-managed BDS-Old-RakNet (1.21.44.01): fork-format handshake
  via Front Door terminate+originate proxy, RequestNetworkSettings → NetworkSettings relayed
  (`BEDROCK_RAKNET_PASS`); known-good `raknet` PyPI client also connects through Front Door
  (`LIBCLIENT_FD_PASS` + throwaway harness, not committed).
- **Minecraft Bedrock, NetherNet era** - Live Crafty-managed BDS-Minimal: sleeping RakNet pong + NetherNet
  `/v1/join` (backend-faithful), wake via Crafty, live JSON discovery, SDP POST proxied (backend 400
  relayed). BDS returns `200`+`37` to every fake-client SDP offer (identity/service-registration gate -
  evidence in [CONTINUATION.md](CONTINUATION.md) Bedrock track notes). **Real Bedrock 26.71 client joined
  through Front Door on BDS 1.26.71.1 (2026-12-21): `Player Spawned` in BDS, `SDP relay established
  relays=2` in Front Door**.
