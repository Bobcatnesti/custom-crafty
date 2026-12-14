# AGENTS.md — start here (any agent, including small local models)

You maintain **Front Door**: a Rust program that sits in front of Minecraft
servers managed by Crafty Controller. Players connect to Front Door. If the
real server is asleep, Front Door wakes it via Crafty, holds the player,
transfers them in, and relays the connection. If asleep, it shows a
"☾ Sleeping" server-list entry.

## Read this first, in this order
1. This file (whole thing — it is short on purpose).
2. `docs/SMALL-MODEL-GUIDE.md` — recipes with exact commands. Read only the
   recipe for your current task.
3. `docs/ARCHITECTURE.md` — what is verified. Trust its compatibility table.
4. `docs/DECISIONS.md` — why things are the way they are (D-001…D-020).

## Hardware assumption
The maintainer may be a **small local model (~4B) on a 6 GB VRAM card**.
- Editing code uses almost no RAM. Fine anywhere.
- **Never run a Minecraft server and the model at the same time on that
  6 GB machine.** Live tests run on the Wyse (`ssh wyse-muse`), not locally.
- On the Windows laptop there is **no cargo and no Docker**. Do not try.
  Sync files to the Wyse and build/test there (recipes in the guide).

## File map (one line each)
- `src/main.rs` — program entry, config load, startup.
- `src/listener.rs` — player connections: status, login, hold, transfer, relay.
- `src/backend.rs` — per-server state: wake (single-flight), status cache, idle-stop.
- `src/proto.rs` — wire primitives + profile table loading/auto-provisioning.
- `src/status.rs` — server-list ping to backends; sleeping-status synthesis.
- `src/config.rs` — TOML config structs + validation.
- `src/crafty.rs` — Crafty HTTP API client (start/stop actions only).
- `src/supervisor.rs`, `src/registry.rs`, `src/admin.rs`, `src/properties.rs` — dynamic server registry, admin HTTP API, journaled `server.properties` edits.
- `src/auth.rs` — online-mode (Mojang) login takeover.
- `src/admission.rs` — whitelist/ops checks before waking.
- `profiles.json` — **packet IDs + era flags per Minecraft protocol** (data, not code). Edit this to add/fix a version; never hardcode numbers in Rust.
- `tools/extract_profile.py` — generates one profile row from a jar report or minecraft-data; `--append-to profiles.json` writes it.
- `tools/gen_all_profiles.py` — batch-generates candidate rows for all release protocols.
- `tools/matrix_run.py` — live-tests ONE version end-to-end (stub Crafty + real jar). Deletes its own test server afterwards.
- `tools/matrix_batch.py` — runs many versions sequentially; prefetches next jar during current test.
- `tests/e2e_fake_client.py` — fake Minecraft client used by live tests (reads profiles.json).
- `tests/e2e_version_cycle.py` — live cycle against real Crafty (26.x servers).
- `crafty-patch/` — GPL Crafty patch (Front Door switch + credits card). See its README before touching.
- `docs/` — ARCHITECTURE (verified facts), MILESTONES (status), DECISIONS, UPDATING (repair manual), ENVIRONMENT (machines/commands), WIKI-RESEARCH (protocol evidence).

## Hard rules (never break these)
1. **Never guess packet IDs.** IDs differ per version (Transfer is 11 in 766,
   12 in 777). Sources, in order: jar data report → minecraft-data → wiki
   (the wiki Packets page documents only 777). See `docs/UPDATING.md` §5.
2. **Never mark a version TESTED without a live PASS** in terminal output
   (`MATRIX_PASS` / `VERSION_CYCLE_PASS`). Rows in profiles.json with
   `"auto_generated": true` are unverified candidates.
3. **One Minecraft server at a time** on the Wyse (3.3 GiB RAM). Sequential only.
4. **No production changes. No sudo/apt on the Wyse.** Isolated test Crafty only.
5. **No secrets in the repo** (tokens/passwords). They live only on the Wyse.
6. **Tests clean up after themselves.** New test code must delete what it
   creates (matrix runner already does; keep it that way).
7. If a step fails in a way the guide doesn't cover: **stop, write down the
   exact error, and ask the human.** Do not improvise fixes on live systems.

## The two everyday tasks
- **Run unit tests:** sync changed files to the Wyse, then
  `cargo test` + `cargo clippy --all-targets` (exact commands in the guide).
- **Add/support a Minecraft version:** mostly automatic — Front Door learns
  the protocol from the backend's status ping and auto-creates a missing
  profile row. For an exact row ahead of time, run the extractor (guide
  recipe 2), then live-test it (recipe 3), then update the docs table.

Full recipes, JDK-per-era table, and troubleshooting: `docs/SMALL-MODEL-GUIDE.md`.
