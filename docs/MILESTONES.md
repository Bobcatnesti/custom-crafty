# Milestones (revised 2026-12-13 per D-001)

Status key: NOT STARTED / IN PROGRESS / BLOCKED / IMPLEMENTED / TESTING / AUDITING / DOCUMENTATION / COMPLETE (§21).

## M0 — Environment & real Crafty bring-up — IN PROGRESS
- [x] Wyse prepared: 6 production containers gracefully stopped (preserved), caddy/cloudflared stopped by user, SSH/Tailscale verified, RAM 945→648 MiB. Restart commands in [ENVIRONMENT.md](ENVIRONMENT.md).
- [x] Rust toolchain on Wyse: rustup 1.29.3, rustc/cargo 1.100.1, rustfmt, clippy; hello-world smoke build passes.
- [x] Real isolated Crafty **v4.11.1** (digest-pinned) running on Wyse `127.0.0.1:8444`, 1.5 GiB cap, ~88 MiB idle. Pinned source cloned to `~/dev/crafty-4-v4.11.1`.
- [x] API/auth/discovery verified live (login, servers list/status, bad-token and nonexistent-server negatives) + lifecycle source-verified (`start_server` mapping, async queue caveat).
- [x] **Gate G-C1 PASSED (2026-12-13):** real minimized Minecraft 26.2 server (`GC1-Minimal-26.2`, flat/peaceful/distances=2, `-Xms250M -Xmx750M`) created via Crafty API; start→running (status probe: 26.2/776) and stop→clean-save proven via scoped API key **and** via the Crafty UI in Edge (audit alerts, terminal stream, buttons); wrong-permission key → 403; re-start-while-running → 200 no-op. Dedicated least-privilege user `frontdoor` + role + COMMANDS-only key built and verified (admin-owned scoped keys see zero servers — see ARCHITECTURE G-C1). World-gen floor documented (124.8 MB, all 3 dimensions).
- [ ] Rotate default test-admin password — **deferred by user decision** (temporary password acceptable on this isolated dev instance; user can retrieve/change later; credentials never in repo). Scoped Front Door key: done (above), stored `0600` on Wyse only.
- [x] Trial Front Door switch added to the server **Config** page on the isolated instance (Java/Bedrock only, CONFIG-gated, returns unavailable until Rust service exists) — browser-verified; patch in [crafty-patch/](../crafty-patch/).

## M1 — Front Door skeleton (no Minecraft protocol yet) — IMPLEMENTED (skeleton only, not COMPLETE)
Delivered 2026-12-13 (clean-room per D-008; [Cargo.toml](../Cargo.toml), `src/{main,config,registry,listener}.rs`, [examples/frontdoor.toml](../examples/frontdoor.toml)):
- TOML config (`[crafty]`, `[limits]`, `state_file`, `[[backends]]` with id/name/Crafty UUID/public+local ports/transfer host) with validation: unique ids/public ports/local ports, port≠0, public≠local, UUID-shaped Crafty IDs, non-empty fields.
- Persisted registry (`frontdoor-state.json`, atomic tmp+rename, versioned) reconciled with config on startup (add/remove/refresh, `enabled` preserved).
- One Tokio listener task per enabled backend (public port identifies backend), placeholder accept-log-close behaviour, JoinSet supervision, graceful SIGTERM/Ctrl-C shutdown (exit 0 verified).
- **Verified on Wyse:** `cargo test` **8 passed** (config parse/validation ×4, registry sync/persist ×3, listener accept+shutdown ×1), `cargo clippy --all-targets` clean, `cargo fmt` applied; binary smoke run bound 25565/25567/25569, accepted+closed per-backend connections, persisted registry, SIGTERM clean. Protocol/Crafty-client behaviour is M2/M3/M6 — IMPLEMENTED here means skeleton only per §21.

## M2 — Status handling — IMPLEMENTED for 26.2 (not COMPLETE)
Delivered 2026-12-13 (`src/status.rs`, `src/backend.rs`): per-backend status probing (1s connect / 5s read), 15s cache with single-flight refresh, persisted last-seen (per-backend JSON), sleeping synthesis (config/default version+max+favicon from last-seen, zero online). Status pings **never wake** (verified in E2E step 1 and unit tests). Limitation: Crafty `/servers/status/` stats lag is not used for readiness — the MC status probe is authoritative.

## M3 — Lifecycle, hold/transfer (26.2) — IMPLEMENTED for 26.2 offline path (not COMPLETE)
Delivered 2026-12-13 (`src/{crafty,backend,listener,proto}.rs`): single-flight wake via real Crafty `start_server` + MC-probe readiness (per-backend timeout), waiting-queue limit, Configuration-state hold (Login Success with sessionId → Login Acknowledged → keep-alives every 10s → Transfer to own public port, bare-minimum packet set per D-012), transfer-intent transparent relay, already-running transparent relay, unsupported-protocol wake+reconnect-fallback, idle-stop after `idle_timeout_secs` with generation-guarded timers.
**Live E2E PASSED** on GC1 (2026-12-13): sleeping status → login held (2 keep-alives) → Transfer at 22.3s → backend Login Success + config packets `[1,12,14,4]` via relay → disconnect → idle-stop via Crafty. **Regression suite green** (`tests/e2e-run.sh`): two full wake cycles in one process, and early-disconnect-during-Starting idle-stop (dynamic-audit Bug 2, fixed via recheck loop; also gated by per-backend `auto_shutdown` — Config-page switch + idle-minutes input per D-013). **Repeated green against non-Docker Crafty too** (2026-12-13): host Python 3.14 venv instance on `:8445` with true loopback backend (`Outside-Minimal-26.2`, 25568) passed the same suite (Transfer ~18s/cycle) after fixing the copied-JRE absolute-symlink `conf/` — see ENVIRONMENT.md. Packet IDs for 776 derived from the vanilla jar's data report (Transfer=11, **not** 777's 12); field layouts jar-class-verified. Not yet proven: a real launcher client (fake-client harness used), dialog packet (not sent — bare requirement), compression-enabled backends on the *fabricated-login* path (relay path is opaque either way), Bedrock (later).

## M4 — Admission: whitelist & online-mode — IMPLEMENTED (online path unit-tested, not live-verified)
Delivered 2026-12-13 (`src/admission.rs`, `src/auth.rs`): cached `server.properties` (mtime+30s TTL; unknown setting ⇒ fail-closed), whitelist/ops loading **only** when `white-list=true` (regression-tested: absent whitelist file + `white-list=false` admits), JE ops exemption, offline UUID MD5v3, Minecraft signed-SHA1 hash (**wiki test vectors pass**), full online-mode takeover (RSA-1024 once-per-process keypair, PKCS#1 decrypt + constant-time token check, `hasJoined` with peer `ip` when `prevent-proxy-connections`, profile name/UUID binding), hand-rolled AES-CFB8 (**published test vector + chunking pass**, duplex round-trip pass). **Limitation:** online path is unit/fake-client verified only — no real Mojang account was available for a live `hasJoined` test; treat as PARTIAL until a real-account client login succeeds (see WIKI-RESEARCH.md). See [docs/WIKI-RESEARCH.md](WIKI-RESEARCH.md).

## M5 — Dynamic registry, enable/disable, admin API
Journaled properties backup/edit/restore (only `server-ip`/`server-port`/`accepts-transfers`), reconciler, crash recovery drills.

## M6 — Crafty client hardening (against real instance)
Timeouts/retries, async-start polling, idle-stop, TLS decision, invalid-token behaviour — all evidenced on v4.11.1.

## M7 — Crafty UI patch (per-server Enable/Disable)
Design validated 2026-12-13, **revised to Config-page placement per user decision** (see [ARCHITECTURE.md](ARCHITECTURE.md) "Crafty UI integration" + D-009 revision): 3-file patch — Front Door switch in `panel/server_config.html` after `</form>` (Java/Bedrock only) + new dedicated `front_door.py` handler (`GET` state / idempotent `POST enabled`, **`CONFIG`** gate, explicit audit, proxies to the Rust service) + route in `api_handlers.py`. Trial patch already implemented/browser-verified on the isolated instance ([crafty-patch/](../crafty-patch/), returns unavailable until M1+ service exists). No new permission enum (8-char masks), no DB change, no new subpage, no action-string toggle (console fallthrough risk). Restart required to load (`autoreload=False`); isolated patch + reapply docs. Never deployed to any production Crafty without approval.

## M8 — Protocol matrix: almost all multiplayer Minecraft versions (after main version 26.2)
Requirement (user, 2026-12-13): after 26.2 is solid, expand coverage toward **almost every Minecraft version that has multiplayer** (Java first by protocol lineage: 26.3/777 → 26.1 → 1.21.x → 1.20.5 transfer floor → pre-transfer reconnect-fallback eras → older login formats; Bedrock protocol support is a separate later track). One version at a time, real servers run sequentially per R3; per-version IDs from that version's jar data report (never copied across versions, §9.3); compatibility table rows labelled TESTED/PARTIAL/UNSUPPORTED strictly by evidence. Bare-minimum packet set per version (D-012) — the wiki documents almost all packets; we implement only what the Front Door sends/parses.
## M9 — Hardening & performance (measured on Wyse; mocks only for scale sweeps, labelled as such)
## M10 — Packaging, full docs (§15), final dynamic+static audits, rollback drills

## Standing constraints
- Minecraft Wiki supplied and set up (D-007): research/consultation via [references/minecraft-wiki/scripts/wiki.py](../references/minecraft-wiki/scripts/wiki.py) is unblocked; protocol facts still require §6 cross-verification before implementation claims.
- No production service modification/deployment without approval; the isolated Crafty is the only Crafty touched.
- Every milestone: compile on Wyse → relevant tests → docs → git commit. No proceeding on red.
