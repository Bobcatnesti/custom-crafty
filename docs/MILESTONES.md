# Milestones (revised 2026-12-13 per D-001)

Status key: NOT STARTED / IN PROGRESS / BLOCKED / IMPLEMENTED / TESTING / AUDITING / DOCUMENTATION / COMPLETE (§21).

## M0 — Environment & real Crafty bring-up — IN PROGRESS
- [x] Wyse prepared: 6 production containers gracefully stopped (preserved), caddy/cloudflared stopped by user, SSH/Tailscale verified, RAM 945→648 MiB. Restart commands in `ENVIRONMENT.md`.
- [x] Rust toolchain on Wyse: rustup 1.29.3, rustc/cargo 1.100.1, rustfmt, clippy; hello-world smoke build passes.
- [x] Real isolated Crafty **v4.11.1** (digest-pinned) running on Wyse `127.0.0.1:8444`, 1.5 GiB cap, ~88 MiB idle. Pinned source cloned to `~/dev/crafty-4-v4.11.1`.
- [x] API/auth/discovery verified live (login, servers list/status, bad-token and nonexistent-server negatives) + lifecycle source-verified (`start_server` mapping, async queue caveat).
- [x] **Gate G-C1 PASSED (2026-12-13):** real minimized Minecraft 26.2 server (`GC1-Minimal-26.2`, flat/peaceful/distances=2, `-Xms250M -Xmx750M`) created via Crafty API; start→running (status probe: 26.2/776) and stop→clean-save proven via scoped API key **and** via the Crafty UI in Edge (audit alerts, terminal stream, buttons); wrong-permission key → 403; re-start-while-running → 200 no-op. Dedicated least-privilege user `frontdoor` + role + COMMANDS-only key built and verified (admin-owned scoped keys see zero servers — see ARCHITECTURE G-C1). World-gen floor documented (124.8 MB, all 3 dimensions).
- [ ] Rotate default test-admin password — **deferred by user decision** (temporary password acceptable on this isolated dev instance; user can retrieve/change later; credentials never in repo). Scoped Front Door key: done (above), stored `0600` on Wyse only.
- [x] Trial Front Door switch added to the server **Config** page on the isolated instance (Java/Bedrock only, CONFIG-gated, returns unavailable until Rust service exists) — browser-verified; patch in `crafty-patch/`.

## M1 — Front Door skeleton (no Minecraft protocol yet) — IMPLEMENTED (skeleton only, not COMPLETE)
Delivered 2026-12-13 (clean-room per D-008; `Cargo.toml`, `src/{main,config,registry,listener}.rs`, `examples/frontdoor.toml`):
- TOML config (`[crafty]`, `[limits]`, `state_file`, `[[backends]]` with id/name/Crafty UUID/public+local ports/transfer host) with validation: unique ids/public ports/local ports, port≠0, public≠local, UUID-shaped Crafty IDs, non-empty fields.
- Persisted registry (`frontdoor-state.json`, atomic tmp+rename, versioned) reconciled with config on startup (add/remove/refresh, `enabled` preserved).
- One Tokio listener task per enabled backend (public port identifies backend), placeholder accept-log-close behaviour, JoinSet supervision, graceful SIGTERM/Ctrl-C shutdown (exit 0 verified).
- **Verified on Wyse:** `cargo test` **8 passed** (config parse/validation ×4, registry sync/persist ×3, listener accept+shutdown ×1), `cargo clippy --all-targets` clean, `cargo fmt` applied; binary smoke run bound 25565/25567/25569, accepted+closed per-backend connections, persisted registry, SIGTERM clean. Protocol/Crafty-client behaviour is M2/M3/M6 — IMPLEMENTED here means skeleton only per §21.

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
Design validated 2026-12-13, **revised to Config-page placement per user decision** (see ARCHITECTURE.md "Crafty UI integration" + D-009 revision): 3-file patch — Front Door switch in `panel/server_config.html` after `</form>` (Java/Bedrock only) + new dedicated `front_door.py` handler (`GET` state / idempotent `POST enabled`, **`CONFIG`** gate, explicit audit, proxies to the Rust service) + route in `api_handlers.py`. Trial patch already implemented/browser-verified on the isolated instance (`crafty-patch/`, returns unavailable until M1+ service exists). No new permission enum (8-char masks), no DB change, no new subpage, no action-string toggle (console fallthrough risk). Restart required to load (`autoreload=False`); isolated patch + reapply docs. Never deployed to any production Crafty without approval.

## M8 — Protocol matrix (post-wiki, one version at a time, real servers run sequentially per R3)
## M9 — Hardening & performance (measured on Wyse; mocks only for scale sweeps, labelled as such)
## M10 — Packaging, full docs (§15), final dynamic+static audits, rollback drills

## Standing constraints
- Minecraft Wiki supplied and set up (D-007): research/consultation via `references/minecraft-wiki/scripts/wiki.py` is unblocked; protocol facts still require §6 cross-verification before implementation claims.
- No production service modification/deployment without approval; the isolated Crafty is the only Crafty touched.
- Every milestone: compile on Wyse → relevant tests → docs → git commit. No proceeding on red.
