# AGENTS.md — start here (any agent, including small local models)

You maintain **Front Door**: a Rust program that sits in front of Minecraft
servers managed by Crafty Controller. Players connect to Front Door. If the
real server is asleep, Front Door wakes it via Crafty, holds the player,
transfers them in, and relays the connection. If asleep, it answers
server-list pings with the backend's own last-known status at 0 players
(invisible in the list — no added "sleeping" text).

## Read this first, in this order
0. `docs/CONTINUATION.md` — current resume point: what's done, what's
   in flight, exact next steps. Read this first after any context loss.
1. This file (whole thing — it is short on purpose).
2. `docs/SMALL-MODEL-GUIDE.md` — recipes with exact commands. Read only the
   recipe for your current task.
3. `docs/ARCHITECTURE.md` — what is verified. Trust its compatibility table.
4. `docs/DECISIONS.md` — why things are the way they are (D-001…D-026).

## Hardware assumption
The maintainer may be a **small local model (~4B) on a computer with a
6 GB VRAM card — and that one computer may be all there is.** No second
machine is required. (This project's original test box, a Wyse mini-PC,
is optional; treat it as one example, not a requirement.)
- Editing code uses almost no RAM. Fine anywhere.
- Unit tests (`cargo test`) are light pure-logic tests: run them **on this
  computer**. Missing Rust? Install it user-local with rustup (no admin
  rights needed; exact steps in the guide). Docker is **not** needed.
- Live Minecraft tests also work on this one computer if **sequenced**:
  pause/stop the model, close heavy apps, run ONE test server at a time
  (test heap is 512M–1G), then restart the model. GPU VRAM (model) and
  system RAM (Minecraft) are separate pools, but running both heavy jobs
  at once causes CPU/memory contention and flaky timeouts — don't.
- Optional second machine: if one exists (e.g. this project's Wyse via
  `ssh wyse-muse`), live tests may run there instead. Same commands.

## File map (one line each)
- `src/main.rs` — program entry, config load, startup.
- `src/listener.rs` — player connections: status, login, hold, transfer, relay.
- `src/backend.rs` — per-server state: wake (single-flight), status cache, idle-stop.
- `src/proto.rs` — wire primitives + profile table loading/auto-provisioning.
- `src/status.rs` — server-list ping to backends; sleeping-status synthesis.
- `src/config.rs` — TOML config structs + validation.
- `src/crafty.rs` — Crafty HTTP API client (start/stop actions + status feed for the D-025 guardrail).
- `src/supervisor.rs`, `src/registry.rs`, `src/admin.rs`, `src/properties.rs` — dynamic server registry, admin HTTP API, journaled `server.properties` edits.
- `src/auth.rs` — online-mode (Mojang) login takeover.
- `src/admission.rs` — whitelist/ops checks before waking.
- `src/bedrock.rs` — dual-transport Bedrock listeners: RakNet UDP demux + NetherNet HTTP signaling proxy/relays.
- `src/raknet.rs` — RakNet fork-format codec + terminate/originate session relay (D-026).
- `profiles.json` — **packet IDs + era flags per Minecraft protocol** (data, not code). Edit this to add/fix a version; never hardcode numbers in Rust.
- `tools/extract_profile.py` — generates one profile row from a jar report or minecraft-data; `--append-to profiles.json` writes it.
- `tools/gen_all_profiles.py` — batch-generates candidate rows for all release protocols.
- `tools/matrix_run.py` — live-tests ONE version end-to-end (stub Crafty + real jar). Deletes its own test server afterwards.
- `tools/matrix_batch.py` — runs many versions sequentially; prefetches next jar during current test.
- `tools/crafty_bot_run.py` — bot-player sweep through REAL Crafty (stop-and-reuse worlds; `--parallel` RAM-gated slots). `tests/e2e_bot_client.py` is the in-world bot.
- `tools/gen_bot_profiles.py`, `tools/merge_profiles.py` — bot-profile generation + candidate merge/flip. `tools/provision-frontdoor-user.py` — scoped Crafty identity provisioner. `tools/setup_matrix_jdks.sh` — portable JDK fetcher.
- `tests/e2e_fake_client.py` — fake Minecraft client used by live tests (reads profiles.json).
- `tests/e2e_version_cycle.py` — live cycle against real Crafty (26.x servers).
- `crafty-patch/` — GPL Crafty patch (Front Door switch + credits card) + `reapply.py` (gated re-apply script). See its README before touching.
- `examples/` — sample `frontdoor.toml` + systemd unit.
- `docs/` — ARCHITECTURE (verified facts), INSTALL (install/ops + §14 patch-repair manual) + INSTALL-SCREENSHOTS (visual companion), MILESTONES (status), DECISIONS, SMALL-MODEL-GUIDE (maintenance recipes), UPDATING (repair manual), ENVIRONMENT (machines/commands), WIKI-RESEARCH (protocol evidence), CRAFTY-API (Crafty API reference), CONTINUATION (resume point), PORTABLE-PROMPT (generic small-model pack).

## Hard rules (never break these)
1. **Never guess packet IDs.** IDs differ per version (Transfer is 11 in 766,
   12 in 777). Sources, in order: jar data report → minecraft-data → wiki
   (the wiki Packets page documents only 777). See `docs/UPDATING.md` §5.
2. **Never mark a version TESTED without a live PASS** in terminal output
   (`MATRIX_PASS` / `VERSION_CYCLE_PASS` / `CRAFTY_BOT_PASS` / `BEDROCK_RAKNET_PASS`). Rows in profiles.json with
   `"auto_generated": true` are unverified candidates.
3. **One Minecraft server at a time** by default, sequential (test machines
   can be small; the original Wyse has 3.3 GiB RAM, a lone laptop is similar).
   ONLY exception: `tools/crafty_bot_run.py --parallel`, whose heap-budget +
   MemAvailable gates bound summed `mem_max` and check free RAM before each start (risk reduction, not a proof against overcommit — a failed MemAvailable read fails open) — never hand-parallelize servers.
4. **No production changes. No admin/sudo installs** — user-local tools only
   (rustup, portable JDKs). Isolated test Crafty only, if you use Crafty at all.
5. **No secrets in the repo** (tokens/passwords). Keep them outside the repo.
6. **Tests clean up after themselves.** New test code must delete what it
   creates (the matrix runner deletes its server; the Crafty bot runner stops
   and reuses its world by default, `--purge` deletes — keep it that way).
7. If a step fails in a way the guide doesn't cover: **stop, write down the
   exact error, and ask the human.** Do not improvise fixes on live systems.

## The two everyday tasks
- **Run unit tests:** on this computer, `cargo test` +
  `cargo clippy --all-targets` (install rustup first if `cargo` is missing;
  exact commands in the guide). Live tests: sequenced on this computer,
  or on a second machine if you have one.
- **Add/support a Minecraft version:** mostly automatic — Front Door learns
  the protocol from the backend's status ping and auto-creates a missing
  profile row. For an exact row ahead of time, run the extractor (guide
  recipe 2), then live-test it (recipe 3), then update the docs table.

Full recipes, JDK-per-era table, and troubleshooting: `docs/SMALL-MODEL-GUIDE.md`.
