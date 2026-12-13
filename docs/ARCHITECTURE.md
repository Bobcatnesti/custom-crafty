# Architecture Assessment (revised 2026-12-13)

Revision driver: **D-001** — real isolated Crafty 4 on the Wyse is the primary integration target from the beginning; mocks are supplementary fixtures only (D-006). Minecraft work is on hold until the user supplies the Minecraft Wiki (D-005).

## System shape (unchanged in outline)
One shared Front Door process (single Tokio runtime) owns many public TCP listeners. Public port → local backend port (`127.0.0.1:<local>`) identifies the backend; per-backend actors own lifecycle, single-flight wake, waiting queue, idle timer, status/whitelist caches, and limits. Backends bind localhost only. Transfer packets loop back through the Front Door public port (D-003), which then relays the login transparently when RUNNING. States: `DISABLED / STOPPED / STARTING / RUNNING / STOPPING / ERROR`.

## Crafty integration — verified facts
All of the following were verified against the **pinned v4.11.1 source** (`~/dev/crafty-4-v4.11.1`) and, where marked (live), against the running isolated instance:

- **Route:** `POST /api/v2/servers/{id}/action/{action}` (`api_handlers.py`). Handler requires access to the server + `COMMANDS` server permission, writes an audit-log entry, queues the command, and returns `{"status":"ok"}` **immediately** (`management_controller.py::send_command`).
- **Lifecycle semantics (source-verified):** the command consumer (`shared/tasks.py`) maps `start_server → svr.run_threaded_server(user_id)`, `stop_server → stop_threaded_server()`, `restart_server`, `kill_server`. **Consequence:** HTTP 200 ≠ server started. Front Door readiness = its own status probe of `127.0.0.1:<local port>`.
- **Auth (source + live):** `Authorization: Bearer <token>` (prefix stripped) or `token` cookie/query accepted (`base_handler.py`). Login `POST /api/v2/auth/login/` `{username,password}` → `data.token` (live: 200, user 1). Bad token → `403 ACCESS_DENIED` (live). Nonexistent server start → `403 NOT_AUTHORIZED` (live).
- **Discovery (live):** `GET /api/v2/servers/` → 200, currently `[]`; `GET /api/v2/servers/status/` → 200; unauthenticated `GET /api/v2/crafty/check/` → 200 `{"status":"ok"}`.
- **API keys (source):** per-user keys carry a `server_permissions` mask, `crafty_permissions`, and `full_access`. Retrieving a key's bearer token requires **session** auth (`require_session_auth` in `users/user/api.py`) — a key cannot mint itself. Front Door should use a dedicated scoped API key (server `COMMANDS` on its backends), created via session login, stored outside the repo.
- **Server paths:** inside the container, servers live under `/crafty/servers/<server_id>/` (bind-mounted to `data/servers/` in the isolated instance). How Front Door learns a backend's `server_dir`/`server.properties` path per server must come from Crafty record fields — **to be confirmed against a defined test server (see gate G-C1)**.
- **TLS:** Crafty serves HTTPS with a self-generated self-signed cert (default 8443). Live `curl -k` works; a verifying client needs either the cert pinned/trusted or an explicit localhost-test-only insecure mode. Recorded as a config decision for the Crafty client milestone.

### Gate G-C1 (before any Front Door→Crafty lifecycle code is called "verified")
Positive-path lifecycle test against the real instance: define the smallest possible test server in Crafty (no Minecraft work — D-005; e.g. a trivial non-Minecraft executable if Crafty's model allows), then prove `start_server`/`stop_server` via API key end-to-end (queue → actually running → actually stopped, audit entries present). Until G-C1 passes, lifecycle is *source-verified only*.

## Crafty UI integration (M7 design — subagent-mapped, main-agent validated 2026-12-13)
Correction to any earlier assumption: the per-server management page is **`/panel/server_detail?id=<id>&subpage=term`** served by `PanelHandler` (`panel_handler.py:563`, template dispatch `:942`), **not** `templates/server/` (those are only the four creation wizards served by `ServerHandler`).
- **Minimal patch (3 files):** (1) a Front Door control row in `app/frontend/templates/panel/server_term.html` inside the existing Commands-gated block (`:60`, buttons `:98-104`, `serverId` at `:131`); (2) **new** `app/classes/web/routes/api/servers/server/front_door.py` — `GET` state + idempotent `POST {"enabled": bool}`, following the `stdin.py` dedicated-handler pattern (auth, authorized-server check, lowest-mask AND-ing, explicit audit log); (3) one import + route `r"/api/v2/servers/([a-z0-9-]+)/front-door/?"` in `api_handlers.py`.
- **Why a dedicated route, not a new action string:** the action endpoint falls through to `management.send_command()`, whose consumer (`tasks.py:201-203`, verified) sends **unknown strings to the Minecraft console**. A toggle must never reach that path. (An intercepted `front_door_enable` in `action.py` next to `clone_server`/`eula` is the 2-file fallback.)
- **Permissions:** reuse an existing enum bit — default `COMMANDS` (mirror `stdin.py`), or `CONFIG` if exposure-changing is treated as admin config. **Do not add a 9th `EnumPermissionsServer` member** (verified: exactly 8 members `COMMANDS..PLAYERS`; 8-char masks hardcoded, e.g. `server_permissions.py:297` `"11111111"` — a 9th bit would break stored masks/keys). Template gating is cosmetic; endpoint enforcement is the real gate. Template viewers additionally need `TERMINAL` for the page itself (`SUBPAGE_PERMS["term"]`, verified).
- **CSRF:** all `/api/v2/` routes are XSRF-exempt (`BaseApiHandler.check_xsrf_cookie: pass`, verified earlier) for session and API-key callers alike; a dedicated handler inherits existing behavior. State truth lives in the Rust Front Door process — the Crafty handler proxies to it (short timeout, clean JSON errors, no secrets in audit entries); initial button state is JS-fetched via the new `GET`, never a synchronous call during page render. No DB field/migration.
- **No plugin mechanism exists** in Crafty (verified: only Hytale game-plugin installers match "plugin") — this ships as an isolated, documented fork patch against pinned v4.11.1; `autoreload=False` means Crafty must restart to pick it up. Hide the control for non-Java-Minecraft server types.

## Reference implementation (Brett-D/mc-frontdoor)
Single-backend only, HTTP/Azure/portal wake (no Crafty), name-based wake admission (not Mojang-verified), hold support built-in for protocol 777/26.3 only.

**Subagent audit (2026-12-13, read-only; load-bearing claims spot-validated by main agent):** ~1,860 LOC, no `unsafe`, bounded packet reads with per-callsite size caps, pervasive timeouts, single-flight wake via `watch` channel (correct), thoughtful status caching. Verdicts: `proto.rs` reuse near as-is (per-callsite caps are the model to keep); `relay.rs` reuse; `java.rs` hold/dialog/transfer + `wake.rs` single-flight pattern + `backend.rs` cache logic + `tests/e2e.py` scaffolding are the valuable, hard-to-rederive parts (adapt); `allow.rs` **reject as admission authority** (name-only, keeps stale entries indefinitely on refresh failure — verified `allow.rs:90-93`); Bedrock modules (`bedrock.rs`/`raknet.rs`/`auth.rs`, ~28% of code) **defer** per plan.

**Adoption blockers that must be fixed during transplant (validated):**
1. **Transfer loop:** upstream's when-up branch fabricates Login Success + Transfer (`java.rs`); with our D-003 loopback transfer, the second login re-enters that branch → infinite loop. Rule for us: backend RUNNING ⇒ opaque relay, always (also gives genuine backend-side auth).
2. **Singleton blast radius:** one global `Config`/`Door`/200-connection pool (8/IP — verified `door.rs:13-14`), `panic="abort"` + pervasive `lock().unwrap()` (one poisoned lock kills all backends). We develop with `panic="unwind"`, per-backend actors/budgets, no locks held across I/O, total deadlines in `enter_configuration`/`hold`.
3. **Version fragility:** protocol 777 only, `login_success_session_id` defaults **true** (verified `door.rs:41`), assumes Login Start UUID (1.20.2+) and 1.20.5+ transfer.

**Proposed adoption strategy (D-008, pending user approval):** fork-and-extend a vendored, pinned upstream snapshot (MIT attribution kept) with aggressive actor refactor — over a clean rewrite — because the hard parts (NBT dialog encoding, config-state fake login, keepalive/dialog cadence, status-cache nuances, e2e fakes) are already embodied and tested. Do not track upstream long-term; Bedrock modules cherry-picked later if needed.

## Risks (updated)
| # | Risk | Severity | Mitigation now |
|---|---|---|---|
| R1 | Online-mode pre-wake Mojang authentication may be infeasible/fragile | High | Gated spike later (post-wiki); fail-closed fallback; never silent name-trust |
| R2 | Packets wiki article documents 26.3/777 only; 26.2 (776) packet IDs absent from snapshot | High | Derive 26.2 IDs from jar data reports + minecraft-data, cross-check wiki layout; never copy 777 IDs to 776 unverified (WIKI-RESEARCH.md) |
| R3 | Wyse 3.3 GiB RAM: Crafty + real MC servers concurrently | Medium | Crafty idle is only ~88 MiB; run real MC servers **sequentially**; mocks for concurrency sweeps (D-006) |
| R4 | Crafty self-signed TLS + API-key permission mask surprises | Medium | Real instance from day one (D-001); verify mask at G-C1 with a scoped key, incl. negative tests (wrong-permission key → 403) |
| R5 | HTTP 200 on start endpoint is asynchronous (queue) | Medium | Readiness probe is authoritative; timeouts per backend |
| R6 | Default test-admin credentials generated on the Wyse | Low | File is `0600` on-host only, never in repo; rotate + scoped API key (ENVIRONMENT.md follow-up) |
| R7 | Transfer-back loop / properties-file races | Medium | Per-backend actor serialization; journaled enable/disable (later milestones) |

## What "compatibility" means now
Crafty compatibility may only be claimed from tests against the pinned real instance (v4.11.1, digest in D-002). Mock greens are labelled as mock-only. Source modifications (UI patch) are developed against the cloned pinned source and tested on this instance before any other deployment.
