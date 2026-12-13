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

## Reference implementation (Brett-D/mc-frontdoor)
Source-audited: single-backend only, HTTP/Azure/portal wake (no Crafty), name-based wake admission (not Mojang-verified), hold support built-in for protocol 777/26.3 only. Concepts (config-state hold, keep-alive, transfer, raw relay, status caching) are reusable after per-module audit; the per-backend/Crafty/whitelist/auth design is new. **No Minecraft protocol work proceeds until the wiki arrives (D-005).**

## Risks (updated)
| # | Risk | Severity | Mitigation now |
|---|---|---|---|
| R1 | Online-mode pre-wake Mojang authentication may be infeasible/fragile | High | Gated spike later (post-wiki); fail-closed fallback; never silent name-trust |
| R2 | Minecraft 26.2 specifics unverified; wiki pending | High | D-005 hold; no claims until sourced |
| R3 | Wyse 3.3 GiB RAM: Crafty + real MC servers concurrently | Medium | Crafty idle is only ~88 MiB; run real MC servers **sequentially**; mocks for concurrency sweeps (D-006) |
| R4 | Crafty self-signed TLS + API-key permission mask surprises | Medium | Real instance from day one (D-001); verify mask at G-C1 with a scoped key, incl. negative tests (wrong-permission key → 403) |
| R5 | HTTP 200 on start endpoint is asynchronous (queue) | Medium | Readiness probe is authoritative; timeouts per backend |
| R6 | Default test-admin credentials generated on the Wyse | Low | File is `0600` on-host only, never in repo; rotate + scoped API key (ENVIRONMENT.md follow-up) |
| R7 | Transfer-back loop / properties-file races | Medium | Per-backend actor serialization; journaled enable/disable (later milestones) |

## What "compatibility" means now
Crafty compatibility may only be claimed from tests against the pinned real instance (v4.11.1, digest in D-002). Mock greens are labelled as mock-only. Source modifications (UI patch) are developed against the cloned pinned source and tested on this instance before any other deployment.
