# Crafty Controller 4 API — project reference (verified)

Scope of this document: every Crafty API surface the Front Door needs or
touches, plus a complete route catalogue. **Scope of the project is Minecraft
Java + Bedrock only** — other game types (Hytale, SteamCMD) are out of scope and
their endpoints are listed only for completeness.

## How this was verified (2026-12-13; D-025 rows updated 2026-12-14; baseline note 2026-12-21)
Three-way check, no endpoint is documented from memory alone:
1. **Official OpenAPI spec** —
   <https://docs.craftycontrol.com/pages/developer-guide/api-reference/v2/>
   (browser-verified, HTTP 200; raw `openapi-spec.yml`, 65,553 bytes, API
   version 2.0.1 / OpenAPI 3.0.4; at check time the docs site was tied to Crafty
   v4.11.1), saved during the check to a temp file (not vendored).
2. **Crafty source** — Crafty v4.11.1 (commit `c5c08eff…`), routes extracted
   from `app/classes/web/routes/api/api_handlers.py` + metrics handlers at its
   `HEAD` (upstream only; our trial patch route is flagged separately in the
   appendix). v4.11.1 is the historical extraction version; the **current pinned
   baseline is v4.11.2** (since 2026-12-21; trusted set 4.11.1 + 4.11.2,
   `crafty-patch/version-manifest.json`). Per the porting KB
   ([crafty/porting/FORWARD-PORTING.md](crafty/porting/FORWARD-PORTING.md)), the
   4.11.1→4.11.2 diff touched only `base_api_handler.py`/`base_handler.py`, not
   `api_handlers.py` or the templates, so the route catalogue below is expected
   to be unchanged on 4.11.2 — but it was not re-extracted in this refresh.
3. **Live isolated instance** — read-only checks with admin session, dedicated
   `frontdoor` scoped key, and unauthenticated requests; mutating calls only
   where G-C1 already proved them (login, create server/role/user/key,
   start/stop actions — see [docs/ARCHITECTURE.md](ARCHITECTURE.md) G-C1).

This document is a record of that three-way check (plus the dated updates
noted); it has not been re-verified end-to-end in the 2026-12-21 refresh. Where
a claim is not backed by a live call or the source extraction, it is labelled
SRC (source only) or marked unknown.

Counts (from the 2026-12-13 extraction): **88 upstream route registrations → 77
normalized paths; spec documents 31 paths; 30 paths in both; 47 source-only
paths; 1 spec-only path** (a spec typo, below). Verification labels: **LIVE** =
exercised against the running instance · **SRC** = verified in Crafty source,
not called live · **SPEC** = also in official OpenAPI spec.

> Trust hierarchy: **live behaviour + Crafty source > official spec** (spec has
> material gaps — see Discrepancy register).

## Authentication & permission model (read this first)
- **Two credential kinds, one header:** `Authorization: Bearer <token>` (prefix
  stripped, case-insensitive), also accepted via `?token=` query or `token`
  cookie (in that priority order) — `base_handler.py:_auth_get_api_token`.
  **SRC/LIVE**
- **Session tokens:** `POST /api/v2/auth/login/` `{username,password}`
  (unauthenticated, `security: []` in spec) →
  `200 {status:"ok", data:{token,user_id,page}}`. Login enforces rate
  limits/cooldown (default 3 attempts → 5 min). Sessions carry the user's full
  role permissions. **LIVE**
- **API keys:** per-user scoped credentials (`server_permissions` 8-char mask,
  `crafty_permissions` 3-char mask, `full_access` bool). A key is an
  AND-narrowing of its owner's rights: effective permissions = user permissions
  **AND** key mask (`get_lowest_api_perm_mask`). **SRC/LIVE**
- **Effective superuser quirk (critical, LIVE):** a non-`full_access` key
  belonging to a superuser account is *not* effectively superuser, and its
  authorized-server list comes from role assignments — the stock `admin` has
  `roles: []`, so an admin-owned scoped key sees **zero servers** and every
  server action 403s. ✅ Correct pattern (built in G-C1): dedicated non-superuser
  user + role granting the server(s) + scoped key (`full_access:false`). Never
  automate as admin.
- **Server permissions** (`EnumPermissionsServer`, 8 bits, order matters):
  `COMMANDS=0, TERMINAL=1, LOGS=2, SCHEDULE=3, BACKUP=4, FILES=5, CONFIG=6, PLAYERS=7`.
  Masks are 8-char `0/1` strings; **do not add a 9th bit** (hardcoded 8-char
  masks exist). **SRC**
- **Crafty permissions** (`EnumPermissionsCrafty`, 3 bits):
  `SERVER_CREATION=0, USER_CONFIG=1, ROLES_CONFIG=2`. API-key schema validates
  `crafty_permissions_mask` as `^[01]{3}$`. **SRC/LIVE**
- **Roles** link users → servers with a per-server permission mask
  (`POST /roles {name, servers:[{server_id,permissions}], manager, mfa_required}`;
  role names are lowercased by Crafty). A user needs a role containing a server
  before any key of theirs can act on it. **LIVE**
- **Provisioning script:** `tools/provision-frontdoor-user.py` (repo) performs
  role+user+key creation idempotently via the APIs below (admin-creds file or
  env; `--check` verifies role coverage, user/key existence and scoped-key shape
  — not a live action; an existing token file is validated against the API (a
  re-fetched bearer differs byte-wise each mint, so the provisioner checks it
  lists the intended servers rather than comparing strings) unless
  `--overwrite-token`; tested live against both Docker and host instances
  2026-12-13). Keys cannot exist account-less — every key needs an owning user,
  which is why a dedicated least-privilege user (not admin) is the pattern.
- **API-key lifecycle:** create `PATCH /users/{id}/key/` (session auth required;
  admin may mint for another user — the fd user's own session minting once
  returned an auth 403, admin minting works), list `GET /users/{id}/key/`,
  retrieve bearer `GET /users/{id}/key/{key_id}/` (session required — this is
  how a minted key's token is read once), delete `DELETE …/key/{key_id}/`. **Key
  `name` is globally unique** across users (duplicate → HTTP 500 traceback,
  LIVE). **None of this is in the official spec.**
- **CSRF:** all `/api/v2/` routes are XSRF-exempt server-side
  (`check_xsrf_cookie` overridden to pass), for session and key callers alike;
  browser JS still sends `_xsrf` headers by convention. **SRC**
- **TLS:** Crafty serves HTTPS with a self-generated cert (SANs: container id,
  `localhost`, `127.0.0.1`). Front Door client must either trust/pin that cert
  (dev instance) or use an explicit insecure opt-in (allowed only for
  loopback/private hosts); never silently disable verification for a
  non-loopback base URL. **LIVE**

## Required by the Front Door

### Health / discovery
- `GET /api/v2/crafty/check/` — unauthenticated, `200 {status:"ok"}`.
  **LIVE/SPEC/SRC**
- `GET /api/v2/` — unauthenticated index `{message, version}`. **LIVE/SRC** (not
  in spec)
- `GET /api/v2/servers/` — all servers the caller is authorized for (scoped fd
  key sees exactly its role's servers). **LIVE/SPEC**
- `GET /api/v2/servers/status/` — per-server `running`, `version`, `online`,
  `max`, `desc`, `icon` (supplementary diagnostics; wake readiness uses the
  Minecraft status probe — see client contract below; note stopped servers
  report `version:"False"`/`max:0` string artefacts, and values lag the process
  by one stats cycle). **LIVE/SRC — missing from spec**
- `GET /api/v2/servers/{id}/` — full record: `path` (in-container server dir,
  e.g. `/crafty/servers/<id>`), `execution_command`, `server_ip`, `server_port`,
  `type` (`minecraft-java`/`minecraft-bedrock`), `ping_mode`, `count_players`.
  **LIVE/SPEC** (spec's example schema is wrong, see register). The Rust client
  implements this as `CraftyClient::server_detail`, but no Rust flow consumes it
  yet (`#[allow(dead_code)]` in `src/crafty.rs`).
- `GET /api/v2/servers/{id}/stats/` — latest stats record (`running`, `mem`
  bytes, `cpu`, `world_size`, `online/max`, `started`, `crashed`). **LIVE/SPEC**
- `GET /api/v2/servers/{id}/history/` — stats history list (5 records after
  G-C1). **LIVE/SRC** (not in spec)

### Lifecycle (the core wake/stop path)
- `POST /api/v2/servers/{id}/action/start_server` — requires server `COMMANDS`
  (after mask AND-ing) + authorized server. Response `200 {status:"ok"}` means
  **queued**, not started: handler audits + enqueues; `tasks.py` maps it to
  `run_threaded_server`. Re-start while running also returns 200 (observed
  no-op, no duplicate process). **LIVE/SPEC/SRC**
- `POST …/action/stop_server` — same gate; maps to `stop_threaded_server()`
  (console `stop` by default). Front Door marks its backend stopped immediately
  on a successful stop call and clears its status cache — no `/servers/status/`
  poll (Crafty stats lag ≈5 s incl. world save regardless). **LIVE/SPEC/SRC**
- `POST …/action/restart_server` — exists (spec enum); **not used by Front Door
  design** (stop+start keeps states explicit). **SRC/SPEC**
- ⚠️ Do **not** invent new action strings: unknown actions fall through
  `send_command` to the **server console** (`tasks.py` default case, verified).
  Other enum values (`kill_server`, `backup_server`, `update_executable`,
  `clone_server`) are not Front Door operations. **SRC**

### Provisioning (enrollment of a backend — operator/admin session, not per-join)
- `POST /api/v2/servers/` — create server (requires Crafty `SERVER_CREATION`).
  Java body per source schema:
  `{name, monitoring_type:"minecraft_java", minecraft_java_monitoring_data:{host,port}, create_type:"minecraft_java", minecraft_java_create_data:{create_type:"download_jar", download_jar_create_data:{type,version,mem_min,mem_max, server_properties_port,category,agree_to_eula}}}`;
  memory floats are GiB (×1000 → `Xms…M`). **Returns 201**, jar download happens
  async. **LIVE/SRC** (spec says 200 — wrong)
- `PATCH /api/v2/servers/{id}/update/config/` — updates version/update-watcher
  fields; checks only authorized-server (no specific permission bit!) then
  audits. **Not required** by Front Door; flagged because a leaked fd key could
  abuse it. **SRC** (not in spec)
- `POST /api/v2/roles/` — create role with per-server masks (superuser or
  `ROLES_CONFIG`). **LIVE/SRC/SPEC**
- `GET /api/v2/roles/`, `GET /api/v2/roles/{id}`,
  `GET /api/v2/roles/{id}/servers`, `GET /api/v2/roles/{id}/users` —
  **LIVE/SPEC/SRC**
- `PATCH /api/v2/roles/{id}` — modify role (incl. server list/masks) — the
  enrollment path when a *new* backend must become visible/controllable to the
  existing fd user: add `{server_id, permissions}` rather than minting new
  users. **SRC/SPEC**
- `POST /api/v2/users/` — create dedicated automation user (requires
  `USER_CONFIG`; body via source schema:
  `username,password,email?,enabled?,roles?: number[]` — role ids must be
  **numbers**). **LIVE/SRC/SPEC**
- `GET /api/v2/users/{id}/`, `GET /api/v2/users/` — user records (no secrets in
  responses). **LIVE/SPEC**
- API-key endpoints — see Authentication above (`GET/…/key/`, `PATCH …/key/`,
  `GET …/key/{id}/`, `DELETE …/key/{id}/`). **LIVE/SRC — absent from spec**
- `GET /api/v2/crafty/config/servers_dir/` — ⚠️ upstream bug: GET returns the
  **roles list** (copy-pasted handler); `PATCH` (change dir) raises
  `NotImplementedError` in Docker. **Do not build discovery on this** — use the
  server record's `path` field instead. **LIVE/SRC** (not in spec)

### Front Door's own trial endpoint (OUR patch — not upstream)
- `GET/POST /api/v2/servers/{id}/front-door/` — `CONFIG` permission, Minecraft
  Java/Bedrock types only; POST body requires all of
  `{enabled, auto_shutdown, idle_timeout_secs}`. `GET …/front-door/script.js`
  (same gate; registered before the generic tuple) serves the switch JavaScript
  from the handler itself. Currently returns `available:false` (GET envelope
  `{status:"ok", data:{enabled, auto_shutdown, idle_timeout_secs, available, detail}}`)
  / `503 FRONTDOOR_UNAVAILABLE` (POST) when the Rust admin API is
  unreachable/unconfigured (proxy implemented since M7 on top of the M5 Rust
  admin API). POST also requires `Content-Type: application/json` (415
  `UNSUPPORTED_MEDIA_TYPE`) and, when an `Origin` header is present, refuses
  cross-origin requests with 403 `BAD_ORIGIN` (defense in depth: the platform's
  `/api/v2/` XSRF check is a no-op). **LIVE** (isolated instance only)

### Supporting / optional
- `GET /api/v2/servers/{id}/logs/` + `…/logs/files/` — server console logs;
  require `LOGS` permission (COMMANDS-only fd key correctly got **403**). Front
  Door does not need console scraping. **LIVE(403)/SRC/SPEC(logs)**
- `GET /api/v2/crafty/logs/audit/` — audit log JSON lines (superuser-only
  handler); useful for support, not runtime. **LIVE/SRC**
- `GET /api/v2/crafty/stats/` — host stats. **LIVE/SRC** (not in spec)
- `GET /api/v2/jsonschema/` — schema name list (admin). Discovery aid only.
  **LIVE/SRC**
- `GET /metrics/servers/{id}` — Prometheus text (admin 200 / unauth 403).
  Optional monitoring; Front Door will poll status itself. **LIVE/SPEC/SRC**
- `POST /api/v2/servers/{id}/stdin` — raw console input. **Deliberately unused**
  by Front Door (stop must go through the audited action path). **SRC/SPEC**
- Files API (`/servers/{id}/files…`) — alternative for reading
  `server.properties`/`whitelist.json` if the Front Door ever runs without
  shared filesystem access; current design uses the server `path` on the same
  host. **SRC** (mostly not in spec)

## Discrepancy register (official spec vs. Crafty source/live)
| # | Spec says | Source/live truth |
|---|---|---|
| A1 | API keys: nothing | Full key lifecycle exists and is required (`/users/{id}/key…`); names globally unique |
| A2 | No `/servers/status/` | Exists live/source (diagnostics in G-C1; since D-025 also gates wake-ready/refusals on an explicit not-running verdict — readiness itself remains the MC probe) |
| A3 | Create server → 200 | **201** (live + source) |
| A4 | GET-server example = role schema (spec itself: “Likely incorrect”) | Real fields: `path`, `execution_command`, `server_ip/port`, `type`, … |
| A5 | `/api/v2/server/{id}/webhook/{id}` (singular “server”) | Source route is `/api/v2/servers/{id}/webhook/{id}` — spec path is a typo (404 in practice) |
| A6 | `customize`: GET/PATCH; `tasks`: POST only; task: PATCH/DELETE | Source also has DELETE customize, GET tasks, GET task |
| A7 | Action enum as listed | Source also special-cases `eula` (undocumented); unknown actions go to the console |

## Front Door client contract (implemented M1/M3/M6; checked against `src/crafty.rs` 2026-12-21)
- Base URL + bearer token from TOML `[crafty] base_url` + `token_file` (never
  logged; token file `0600` outside the repo — enforced on Unix at startup: a
  group/world-accessible file is refused, as is a token shorter than 8 chars
  after trim or containing whitespace/control/non-ASCII bytes; the Rust client
  has no env-var config support).
- HTTP client hardening (`src/crafty.rs`): 30 s total request timeout, 5 s
  connect timeout, redirects disabled (the bearer token never follows a
  redirect), response bodies capped at 1 MiB and parsed from bytes. TLS
  verification is on unless `allow_insecure_tls` is set; config validation
  refuses that flag for non-loopback/non-private hosts. **Minting runbook:**
  admin session → create role (server mask `10000000…` COMMANDS-only, or as
  needed) → create dedicated user → admin-session `PATCH …/key/` → retrieve
  bearer once → store `0600` → delete any admin-owned test keys.
- Treat every action `200` as *queued*: probe the backend's own Minecraft status
  endpoint on `127.0.0.1:<local port>` (2 s cadence, per-backend wake timeout) —
  only that probe proves readiness (G-C1 measured Crafty stats lagging the
  process; since D-025 `GET /servers/status/` also gates wake-ready/refusals on
  an explicit not-running verdict, but readiness is never taken from it). Stop
  likewise: on a successful stop call Front Door marks the backend stopped
  immediately and clears its status cache (no port-probe poll of either kind).
- Idempotency observed: start-while-running → 200, no duplicate. Retry policy
  (implemented, M6): typed HTTP errors distinguish permanent from transient —
  403/404 (and other 4xx) fail the wake fast with a provisioning-actionable
  message and are never retried; transient failures (network/timeout/5xx) retry
  `start_server` up to 3 attempts with 1s/2s backoff, then readiness polling
  continues to the per-backend wake timeout (the start may have queued
  server-side despite the response error).
- Enrollment of an additional backend = add it to the fd user's role
  (`PATCH /roles/{id}`) — no new key needed.
-
  `PATCH /api/v2/servers/{id}/ {"java_selection": "<container JDK binary path>"}`
  — used by the **test tooling only** (`tools/crafty_bot_run.py`) to select the
  era JDK inside the Crafty container
  (`/usr/lib/jvm/java-{8,11,17,21,25}-openjdk-amd64/bin/java` on the pinned
  image; 8 via `jre/bin/java`), verified by re-GETting `execution_command`.
  Front Door itself never calls this. **LIVE/SRC**

## Appendix — complete upstream route catalogue (extracted from v4.11.1; current baseline v4.11.2)
Generated 2026-12-13 from the Crafty v4.11.1 source (`api_handlers.py` + metrics
handlers at its `HEAD`) cross-checked against the official OpenAPI spec. Paths
are normalized (`{}` = path parameter). “Spec” = present in the official OpenAPI
spec at all (methods may still differ — see mismatches in Discrepancy register).
`—` means no method/entry was recorded for that column in the extraction.

Counting note: the table lists **80 rows** = 77 upstream source paths + 1
spec-only upstream row (the singular-`server` typo) + our 2 patch rows
(flagged). Four upstream source rows carry no methods in the extraction
(`/api/v2/{}` not-found catch-all and the three `crafty/admin/upload/*` paths),
so 73 rows show source methods; 30 of the 77 are also in the spec. The
2026-12-13 counts above (30 in both, 47 source-only, 1 spec-only) are the
extraction's own totals reproduced unchanged; they were not re-verified against
a fresh source tree in this refresh.

| Path | Source methods | Spec methods | Handler | Handler file |
|---|---|---|---|---|
| `/api/v2` | get | — | ApiIndexHandler | `api/index_handler.py` |
| `/api/v2/auth/invalidate_tokens` | post | post | ApiAuthInvalidateTokensHandler | `api/auth/invalidate_tokens.py` |
| `/api/v2/auth/login` | post | post | ApiAuthLoginHandler | `api/auth/login.py` |
| `/api/v2/auth/passkey/login/options` | post | — | ApiAuthPasskeyLoginOptionsHandler | `api/auth/passkey.py` |
| `/api/v2/auth/passkey/login/verify` | post | — | ApiAuthPasskeyLoginVerifyHandler | `api/auth/passkey.py` |
| `/api/v2/crafty/JarCache` | get | — | ApiCraftyJarCacheIndexHandler | `api/crafty/exe_cache.py` |
| `/api/v2/crafty/SteamCache` | get | — | ApiCraftySteamCacheIndexHandler | `api/crafty/exe_cache.py` |
| `/api/v2/crafty/admin/upload` | post | — | APICraftyCustomizeUpload | `api/crafty/config/upload.py` |
| `/api/v2/crafty/admin/upload/embed` | — | — | APICraftyEmbedUpload | `api/crafty/config/upload.py` |
| `/api/v2/crafty/admin/upload/logo_full` | — | — | APICraftyLogoFullUpload | `api/crafty/config/upload.py` |
| `/api/v2/crafty/admin/upload/logo_square` | — | — | APICraftyLogoSquareUpload | `api/crafty/config/upload.py` |
| `/api/v2/crafty/announcements` | get,post | get,post | ApiAnnounceIndexHandler | `api/crafty/announcements/index.py` |
| `/api/v2/crafty/check` | get | get | ApiCraftyCheck | `api/crafty/check.py` |
| `/api/v2/crafty/config` | get,patch | get,patch | ApiCraftyConfigIndexHandler | `api/crafty/config/index.py` |
| `/api/v2/crafty/config/customize` | delete,get,patch | get,patch | ApiCraftyCustomizeIndexHandler | `api/crafty/config/index.py` |
| `/api/v2/crafty/config/embed` | delete,patch | — | ApiCraftyEmbedIndexHandler | `api/crafty/config/index.py` |
| `/api/v2/crafty/config/logos` | delete,patch | — | ApiCraftyLogosIndexHandler | `api/crafty/config/index.py` |
| `/api/v2/crafty/config/servers_dir` | get,patch | — | ApiCraftyConfigServerDirHandler | `api/crafty/config/server_dir.py` |
| `/api/v2/crafty/logs/{}` | get | — | ApiCraftyLogIndexHandler | `api/crafty/clogs/index.py` |
| `/api/v2/crafty/resetPass` | get | get | ApiCraftyLockoutHandler | `api/crafty/antilockout/index.py` |
| `/api/v2/crafty/stats` | get | — | ApiCraftyHostStatsHandler | `api/crafty/stats/stats.py` |
| `/api/v2/crafty/support_logs` | get | — | ApiCraftySupportIndexHandler | `api/crafty/clogs/support.py` |
| `/api/v2/import/archive/select` | post | — | ApiImportFilesIndexHandler | `api/crafty/imports/index.py` |
| `/api/v2/jsonschema` | get | — | ApiJsonSchemaListHandler | `api/jsonschema.py` |
| `/api/v2/jsonschema/{}` | get | — | ApiJsonSchemaHandler | `api/jsonschema.py` |
| `/api/v2/roles` | get,post | get,post | ApiRolesIndexHandler | `api/roles/index.py` |
| `/api/v2/roles/{}` | delete,get,patch | delete,get,patch | ApiRolesRoleIndexHandler | `api/roles/role/index.py` |
| `/api/v2/roles/{}/servers` | get | get | ApiRolesRoleServersHandler | `api/roles/role/servers.py` |
| `/api/v2/roles/{}/users` | get | get | ApiRolesRoleUsersHandler | `api/roles/role/users.py` |
| `/api/v2/server/{}/webhook/{}` | — | delete,get,patch | — | `` |
| `/api/v2/servers` | get,post | get,post | ApiServersIndexHandler | `api/servers/index.py` |
| `/api/v2/servers/import/upload` | post | — | APIServerImportUpload | `api/crafty/imports/upload.py` |
| `/api/v2/servers/status` | get | — | ApiServersServerStatusHandler | `api/servers/server/status.py` |
| `/api/v2/servers/stop_all` | post | — | ApiServersServerStopAllHandler | `api/servers/server/stop_all.py` |
| `/api/v2/servers/{}` | delete,get,patch | delete,get,patch | ApiServersServerIndexHandler | `api/servers/server/index.py` |
| `/api/v2/servers/{}/action/{}` | post | post | ApiServersServerActionHandler | `api/servers/server/action.py` |
| `/api/v2/servers/{}/backups` | get,post | — | ApiServersServerBackupsIndexHandler | `api/servers/server/backups/index.py` |
| `/api/v2/servers/{}/backups/backup/{}` | delete,get,patch,post | — | ApiServersServerBackupsBackupIndexHandler | `api/servers/server/backups/backup/index.py` |
| `/api/v2/servers/{}/backups/backup/{}/download/{}` | get | — | ApiServersServerBackupsBackupDownloadHandler | `api/servers/server/backups/backup/download.py` |
| `/api/v2/servers/{}/backups/backup/{}/files` | delete,get | — | ApiServersServerBackupsBackupFilesIndexHandler | `api/servers/server/backups/backup/index.py` |
| `/api/v2/servers/{}/files` | delete,patch,post | — | ApiServersServerFilesIndexHandler | `api/servers/server/files.py` |
| `/api/v2/servers/{}/files/create` | patch,put | — | ApiServersServerFilesCreateHandler | `api/servers/server/files.py` |
| `/api/v2/servers/{}/files/upload` | post | — | ApiServerFilesUpload | `api/servers/server/upload.py` |
| `/api/v2/servers/{}/files/zip` | post | — | ApiServersServerFilesZipHandler | `api/servers/server/files.py` |
| `/api/v2/servers/{}/files/{}` | post | — | ApiServersServerFilesOperationHandler | `api/servers/server/files.py` |
| `/api/v2/servers/{}/files/{}/download` | get | — | ApiServersServerFileDownload | `api/servers/server/files.py` |
| `/api/v2/servers/{}/history` | get | — | ApiServersServerHistoryHandler | `api/servers/server/history.py` |
| `/api/v2/servers/{}/logs` | get | get | ApiServersServerLogsHandler | `api/servers/server/logs.py` |
| `/api/v2/servers/{}/logs/files` | get | — | ApiServersServerLogFilesHandler | `api/servers/server/logs.py` |
| `/api/v2/servers/{}/public` | get | get | ApiServersServerPublicHandler | `api/servers/server/public.py` |
| `/api/v2/servers/{}/stats` | get | get | ApiServersServerStatsHandler | `api/servers/server/stats.py` |
| `/api/v2/servers/{}/stdin` | post | post | ApiServersServerStdinHandler | `api/servers/server/stdin.py` |
| `/api/v2/servers/{}/tasks` | get,post | post | ApiServersServerTasksIndexHandler | `api/servers/server/tasks/index.py` |
| `/api/v2/servers/{}/tasks/{}` | delete,get,patch | delete,patch | ApiServersServerTasksTaskIndexHandler | `api/servers/server/tasks/task/index.py` |
| `/api/v2/servers/{}/tasks/{}/children` | get | — | ApiServersServerTasksTaskChildrenHandler | `api/servers/server/tasks/task/children.py` |
| `/api/v2/servers/{}/tasks/{}/run` | post | — | ApiServersServerTasksTaskRunHandler | `api/servers/server/tasks/task/run.py` |
| `/api/v2/servers/{}/update/config` | patch | — | ApiServersServerUpdateConfig | `api/servers/server/index.py` |
| `/api/v2/servers/{}/users` | get | get | ApiServersServerUsersHandler | `api/servers/server/users.py` |
| `/api/v2/servers/{}/webhook` | get,post | get,post | ApiServersServerWebhooksIndexHandler | `api/servers/server/webhooks/index.py` |
| `/api/v2/servers/{}/webhook/{}` | delete,get,patch,post | — | ApiServersServerWebhooksManagementIndexHandler | `api/servers/server/webhooks/webhook/index.py` |
| `/api/v2/users` | get,post | get,post | ApiUsersIndexHandler | `api/users/index.py` |
| `/api/v2/users/{}` | delete,get,patch | delete,get,patch | ApiUsersUserIndexHandler | `api/users/user/index.py` |
| `/api/v2/users/{}/key` | delete,get,patch | — | ApiUsersUserKeyHandler | `api/users/user/api.py` |
| `/api/v2/users/{}/key/{}` | delete,get,patch | — | ApiUsersUserKeyHandler | `api/users/user/api.py` |
| `/api/v2/users/{}/passkeys` | get,post | — | ApiUsersPasskeyIndexHandler | `api/users/user/passkey.py` |
| `/api/v2/users/{}/passkeys/{}` | delete | — | ApiUsersPasskeyHandler | `api/users/user/passkey.py` |
| `/api/v2/users/{}/passkeys/{}/verify` | post | — | ApiUsersPasskeyVerifyHandler | `api/users/user/passkey.py` |
| `/api/v2/users/{}/permissions` | get | get | ApiUsersUserPermissionsHandler | `api/users/user/permissions.py` |
| `/api/v2/users/{}/pfp` | get | get | ApiUsersUserPfpHandler | `api/users/user/pfp.py` |
| `/api/v2/users/{}/public` | get | get | ApiUsersUserPublicHandler | `api/users/user/public.py` |
| `/api/v2/users/{}/totp` | get,post | — | APIUsersTOTPIndexHandler | `api/users/user/otp.py` |
| `/api/v2/users/{}/totp/recovery/renew` | get | — | APIUsersTOTPRecovery | `api/users/user/otp.py` |
| `/api/v2/users/{}/totp/{}` | delete,get | — | APIUsersTOTPHandler | `api/users/user/otp.py` |
| `/api/v2/users/{}/totp/{}/verify` | post | — | APIUsersTOTPVerifyIndexHandler | `api/users/user/otp.py` |
| `/api/v2/{}` | — | — | ApiNotFoundHandler | `api/not_found.py` |
| `/metrics` | get | get | ApiOpenMetricsIndexHandler | `metrics/index.py` |
| `/metrics/host` | get | get | ApiOpenMetricsCraftyHandler | `metrics/host.py` |
| `/metrics/servers/{}` | get | get | ApiOpenMetricsServersHandler | `metrics/servers.py` |
| `/api/v2/servers/{}/front-door` (**our trial patch, not upstream**) | get,post | — | ApiServersServerFrontDoorHandler | `api/servers/server/front_door.py` |
| `/api/v2/servers/{}/front-door/script.js` (**our trial patch**) | get | — | ApiServersServerFrontDoorScriptHandler | `api/servers/server/front_door.py` |
