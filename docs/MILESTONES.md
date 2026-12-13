# Milestones (revised 2026-12-13 per D-001)

Status key: NOT STARTED / IN PROGRESS / BLOCKED / IMPLEMENTED / TESTING / AUDITING / DOCUMENTATION / COMPLETE (§21).

## M0 — Environment & real Crafty bring-up — IN PROGRESS
- [x] Wyse prepared: 6 production containers gracefully stopped (preserved), caddy/cloudflared stopped by user, SSH/Tailscale verified, RAM 945→648 MiB. Restart commands in `ENVIRONMENT.md`.
- [x] Rust toolchain on Wyse: rustup 1.29.3, rustc/cargo 1.100.1, rustfmt, clippy; hello-world smoke build passes.
- [x] Real isolated Crafty **v4.11.1** (digest-pinned) running on Wyse `127.0.0.1:8444`, 1.5 GiB cap, ~88 MiB idle. Pinned source cloned to `~/dev/crafty-4-v4.11.1`.
- [x] API/auth/discovery verified live (login, servers list/status, bad-token and nonexistent-server negatives) + lifecycle source-verified (`start_server` mapping, async queue caveat).
- [ ] **Gate G-C1:** positive-path lifecycle against the real instance (scoped API key; start/stop actually takes effect; audit entries; wrong-permission key → 403). Smallest possible defined test server; no Minecraft content (D-005). *Front Door lifecycle code is not "Crafty-verified" until this passes.*
- [ ] Rotate default test-admin password; create scoped Front Door API key (server COMMANDS only); store outside repo.

## M1 — Front Door skeleton (no Minecraft protocol yet)
Config parsing/validation (port-conflict rejection), persisted registry, multiple listeners, graceful shutdown. Tests run against real Crafty for registry↔server-id mapping where applicable.

## M2 — Status handling (gated on wiki, D-005)
Status responses while stopped/running, per-backend cache. **Wiki available (D-007); NOT STARTED pending explicit go-ahead.**

## M3 — Lifecycle, hold/transfer (gated on wiki, D-005)
Per-backend actor, single-flight wake via **real Crafty**, waiting queues/limits, transfer-back + relay. Mock Crafty allowed only for failure/concurrency sweeps (D-006). **Wiki available (D-007); NOT STARTED pending explicit go-ahead.**

## M4 — Admission: whitelist & online-mode (wiki available, D-007)
Properties cache discipline (never read whitelist when `white-list=false`), offline-UUID vectors (MD5v3 `OfflinePlayer:<name>` — wiki-validated), **JE ops exemption** (operators always connect under whitelist even if absent from `whitelist.json` ⇒ also accept `ops.json`), `white-list` default now **true** (26.3 snap2), online-mode spike gate R1 (sessionserver join/hasJoined + non-standard SHA-1 test vectors from wiki Encryption article), fail-closed cases, never-read-when-disabled tests. **NOT STARTED pending explicit go-ahead.** See `docs/WIKI-RESEARCH.md`.

## M5 — Dynamic registry, enable/disable, admin API
Journaled properties backup/edit/restore (only `server-ip`/`server-port`/`accepts-transfers`), reconciler, crash recovery drills.

## M6 — Crafty client hardening (against real instance)
Timeouts/retries, async-start polling, idle-stop, TLS decision, invalid-token behaviour — all evidenced on v4.11.1.

## M7 — Crafty UI patch (per-server Enable/Disable)
Design validated 2026-12-13 (see ARCHITECTURE.md "Crafty UI integration"): 3-file patch — control row in `panel/server_term.html` Commands block + new dedicated `front_door.py` handler (`GET` state / idempotent `POST enabled`, `COMMANDS` gate default, explicit audit) + route in `api_handlers.py`. No new permission enum (8-char masks), no DB change, no new subpage, no action-string toggle (console fallthrough risk). Developed against pinned source + isolated instance; restart required to load (`autoreload=False`); isolated patch + reapply docs. Never deployed to any production Crafty without approval.

## M8 — Protocol matrix (post-wiki, one version at a time, real servers run sequentially per R3)
## M9 — Hardening & performance (measured on Wyse; mocks only for scale sweeps, labelled as such)
## M10 — Packaging, full docs (§15), final dynamic+static audits, rollback drills

## Standing constraints
- Minecraft Wiki supplied and set up (D-007): research/consultation via `references/minecraft-wiki/scripts/wiki.py` is unblocked; protocol facts still require §6 cross-verification before implementation claims.
- No production service modification/deployment without approval; the isolated Crafty is the only Crafty touched.
- Every milestone: compile on Wyse → relevant tests → docs → git commit. No proceeding on red.
