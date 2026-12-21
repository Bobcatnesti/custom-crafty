# AGENTS.md — start here (any agent, including small local models)

You maintain **Front Door**: a Rust program that sits in front of Minecraft
servers managed by Crafty Controller. Players connect to Front Door. If the real
server is asleep, Front Door wakes it via Crafty, holds the player, transfers
them in, and relays the connection. If asleep, it answers server-list pings with
the backend's own last-known status at 0 players (invisible in the list — no
added "sleeping" text).

## Read this first, in this order
0. `docs/CONTINUATION.md` — current resume point: what's done, what's in flight,
   exact next steps (the shorter handoff is `CONTINUE.md`). Read this first
   after any context loss.
1. This file (whole thing — it is short on purpose).
2. `docs/SMALL-MODEL-GUIDE.md` — recipes with exact commands. Read only the
   recipe for your current task.
3. `docs/ARCHITECTURE.md` — what is verified. Trust its compatibility table.
4. `docs/DECISIONS.md` — why things are the way they are (D-001…D-026).
5. `docs/crafty/INDEX.md` — only when the task touches the Crafty patch or
   version compatibility: branch matrix, families A–D, per-family mappings.

## Hardware assumption
The maintainer may be a **small local model (~4B) on a computer with a 6 GB VRAM
card — and that one computer may be all there is.** No second machine is
required. (This project's original test box, a Wyse mini-PC, is optional; treat
it as one example, not a requirement.)
- Editing code uses almost no RAM. Fine anywhere.
- Unit tests (`cargo test`) are light pure-logic tests: run them **on this
  computer**. Missing Rust? Install it user-local with rustup (no admin rights
  needed; exact steps in the guide). Docker is **not** needed. Windows note:
  rustup's default MSVC toolchain needs the Visual Studio C++ build tools (the
  `link.exe` linker); without them the build stops at link time. Ask the human
  to install that workload, or run the suite on a Linux host (the supported
  deploy target) — never report a run that did not happen.
- Live Minecraft tests also work on this one computer if **sequenced**:
  pause/stop the model, close heavy apps, run ONE test server at a time (test
  heap is 512M–1G), then restart the model. GPU VRAM (model) and system RAM
  (Minecraft) are separate pools, but running both heavy jobs at once causes
  CPU/memory contention and flaky timeouts — don't.
- Optional second machine: if one exists (e.g. this project's Wyse via
  `ssh wyse-muse`), live tests may run there instead. Same commands.

## File map (one line each)
- `src/main.rs` — program entry, config load, startup.
- `src/listener.rs` — player connections: status, login, hold, transfer, relay.
- `src/backend.rs` — per-server state: wake (single-flight), status cache,
  idle-stop.
- `src/proto.rs` — wire primitives + profile table loading/auto-provisioning.
- `src/status.rs` — server-list ping to backends; sleeping-status synthesis.
- `src/config.rs` — TOML config structs + validation.
- `src/crafty.rs` — Crafty HTTP API client (start/stop actions + status feed for
  the D-025 guardrail).
- `src/supervisor.rs`, `src/registry.rs`, `src/admin.rs`, `src/properties.rs` —
  dynamic server registry, admin HTTP API, journaled `server.properties` edits.
- `src/auth.rs` — online-mode (Mojang) login takeover.
- `src/admission.rs` — whitelist/ops checks before waking.
- `src/bedrock.rs` — dual-transport Bedrock listeners: RakNet UDP demux +
  NetherNet HTTP signaling proxy/relays.
- `src/raknet.rs` — RakNet fork-format codec + terminate/originate session relay
  (D-026).
- `profiles.json` — **packet IDs + era flags per Minecraft protocol** (data, not
  code). Edit this to add/fix a version; never hardcode numbers in Rust.
- `tools/extract_profile.py` — generates one profile row from a jar report or
  minecraft-data; `--append-to profiles.json` writes it.
- `tools/gen_all_profiles.py` — batch-generates candidate rows for all release
  protocols.
- `tools/matrix_run.py` — live-tests ONE version end-to-end (stub Crafty + real
  jar). Deletes its own test server afterwards.
- `tools/matrix_batch.py` — runs many versions sequentially; prefetches next jar
  during current test.
- `tools/crafty_bot_run.py` — bot-player sweep through REAL Crafty
  (stop-and-reuse worlds; `--parallel` RAM-gated slots).
  `tests/e2e_bot_client.py` is the in-world bot.
- `tools/gen_bot_profiles.py`, `tools/merge_profiles.py` — bot-profile
  generation + candidate merge/flip (`tools/bot_profiles.json` is the generated
  table the in-world bot reads). `tools/provision-frontdoor-user.py` — scoped
  Crafty identity provisioner. `tools/setup_matrix_jdks.sh` — portable JDK
  fetcher. `tools/load_test.py` — M9 mock status-load sweep (latency/RSS/fd,
  prints `LOAD_PASS`; Linux only).
- `tests/` — live harnesses and drills: `e2e_fake_client.py` (fake Java client,
  reads profiles.json), `e2e_bot_client.py` (in-world bot), `e2e-run.sh` /
  `regressions.sh` (drivers), `e2e_version_cycle.py` (cycle against real
  Crafty), `e2e_admin_drill.py` / `e2e_second_backend_drill.py` /
  `e2e_decoy_guardrail.py` / `e2e_early_disconnect.py` (admin, multi-backend,
  wrong-server guardrail, idle-stop), `e2e_bedrock_{raknet,webrtc,login_bot}.py`
  (Bedrock tracks), `test_bot_chat_encode.py` (signed-chat encoder unit test).
- `crafty-patch/` — GPL Crafty patch (Front Door switch + credits card),
  `reapply.py` (gated re-apply script), `version-manifest.json` (supported
  Crafty families A–D), `BACKPORT.md` on the compatibility branches. See its
  README before touching.
- `Dockerfile`, `packaging/` (release line `main`; not needed on compatibility
  branches) — container image, `release.sh` tarball builder,
  `rollback_drill.py`, packaging notes. `.github/workflows/release.yml` runs
  them in GitHub Actions (pushed once the token has `workflow` scope).
- `examples/` — sample `frontdoor.toml` + systemd unit.
- `README.md` / `CONTINUE.md` — user-facing intro; short handoff (full resume
  log: `docs/CONTINUATION.md`).
- `docs/` — ARCHITECTURE (verified facts), INSTALL (install/ops + §14
  patch-repair manual) + INSTALL-SCREENSHOTS (visual companion), MILESTONES
  (status), DECISIONS, SMALL-MODEL-GUIDE (maintenance recipes), UPDATING (repair
  manual), ENVIRONMENT (machines/commands), WIKI-RESEARCH (protocol evidence),
  CRAFTY-API (Crafty API reference), CONTINUATION (resume log), PORTABLE-PROMPT
  (generic small-model pack), crafty/INDEX (compatibility docs entry),
  crafty/BRANCH-STRATEGY (branches + matrix),
  crafty/compatibility/FEATURE-PARITY (evidence levels), crafty/porting/
  (forward-port knowledge base).

## Hard rules (never break these)
1. **Never guess packet IDs.** IDs differ per version (Transfer is 11 in 766, 12
   in 777). Sources, in order: jar data report → minecraft-data → wiki (the wiki
   Packets page documents only 777). See `docs/UPDATING.md` §5.
2. **Never mark a version TESTED without a live PASS** in terminal output
   (`MATRIX_PASS` / `VERSION_CYCLE_PASS` / `CRAFTY_BOT_PASS` /
   `BEDROCK_RAKNET_PASS`). Rows in profiles.json with `"auto_generated": true`
   are unverified candidates.
3. **One Minecraft server at a time** by default, sequential (test machines can
   be small; the original Wyse has 3.3 GiB RAM, a lone laptop is similar). ONLY
   exception: `tools/crafty_bot_run.py --parallel`, whose heap-budget +
   MemAvailable gates bound summed `mem_max` and check free RAM before each
   start (risk reduction, not a proof against overcommit — a failed MemAvailable
   read fails open) — never hand-parallelize servers.
4. **No production changes. No admin/sudo installs** — user-local tools only
   (rustup, portable JDKs). Isolated test Crafty only, if you use Crafty at all.
5. **No secrets in the repo** (tokens/passwords). Keep them outside the repo.
6. **Tests clean up after themselves.** New test code must delete what it
   creates (the matrix runner deletes its server; the Crafty bot runner stops
   and reuses its world by default, `--purge` deletes — keep it that way).
7. If a step fails in a way the guide doesn't cover: **stop, write down the
   exact error, and ask the human.** Do not improvise fixes on live systems.
8. **Always check for a newer Crafty release before starting a task.** Query
   upstream (GitLab releases API:
   `https://gitlab.com/api/v4/projects/crafty-controller%2Fcrafty-4/releases?per_page=1`,
   or `git tag -l 'v4.*' | sort -V | tail -1` in a Crafty clone). If a newer 4.x
   release exists than the one `main` targets (see the current baseline in
   `docs/crafty/BRANCH-STRATEGY.md` / `crafty-patch/version-manifest.json`):
   - If the user's request is **not** about that version (e.g. "add a feature",
     "fix all the code"), **stop** and ask: "Crafty <new> is available (we
     target <current>). Should I forward-port it first? yes/no" — then wait for
     the answer; yes means run the forward-port workflow
     (`docs/crafty/porting/FORWARD-PORTING.md`) before the original task, no
     means continue.
   - If the user's request **is** to update/forward-port to that version, just
     do it. If the check cannot be done (offline), say so explicitly and
     continue.

## Permanent Markdown Documentation Maintenance Rules

Applies to **every future task** (coding, debugging, testing, research,
backporting, forward-porting, audits) and to **every primary agent and
subagent**. Documentation is as important as the implementation: treat it as
part of the deliverable, never as an afterthought. If a subagent is used, its
prompt must include these rules (or point at this section) and its work must
follow them too.

**Before starting work**
- Read this `AGENTS.md` completely first.
- Read the relevant Markdown before touching related code:
  `docs/CONTINUATION.md` (resume point), then the docs that own the topic you
  are about to change (`ARCHITECTURE`, `DECISIONS`, `INSTALL`, `UPDATING`,
  `SMALL-MODEL-GUIDE`, `crafty-patch/README.md`, `crafty-patch/BACKPORT.md` (on
  the compatibility branches), …). Do not redo documented research; build on it.

**Whenever code or data changes**
- If code is **added**: document its purpose, location, dependencies, behavior
  and tests.
- If code is **modified**: update behavior details, compatibility information,
  commands/flags, config fields and test counts.
- If code is **removed**: delete stale references and update file
  maps/dependency maps.
- If code or a dependency is **upgraded**: record the new
  protocol/library/specification version everywhere it appears.
- If a bug is **fixed**: record the root cause where it helps future
  troubleshooting.
- Update `docs/CONTINUATION.md`'s resume point after any major milestone (it is
  the file a future agent reads first).
- Verify documentation claims against the actual code/data (grep, counts, run
  the command) instead of trusting memory. Use exact paths, exact commands,
  exact versions.
- Never mark a version/protocol/feature TESTED or VERIFIED without live PASS
  evidence; write UNVERIFIED, PARTIAL or Unknown honestly (hard rule 2 applies
  to documentation too).
- Keep relative Markdown links working; when moving/renaming a document, fix
  every link to it.

**Keeping documentation consistent**
- Formatting and presentation are part of the deliverable: follow the
  mandatory Markdown standards in
  [docs/PORTABLE-PROMPT.md](docs/PORTABLE-PROMPT.md) (line-length targets,
  headings, lists, tables, code blocks, validation). Do not mechanically
  re-wrap a document.
- One topic, one owning document: extend it instead of creating a duplicate.
- Preserve dated/historical entries (`CONTINUATION` is a log); mark superseded
  snapshots clearly rather than silently deleting history, unless the entry is
  simply wrong.
- Resolve conflicting or duplicated instructions by reconciling them into one
  correct statement without losing important requirements.
- Do not create documentation just to increase file count; adapt the existing
  structure.

**Periodic audits**
- Run a repository-wide Markdown audit regularly (and before declaring a task
  finished): broken links, stale counts/versions/dates, contradictions between
  documents, commands that no longer exist, superseded snapshots presented as
  current state.
- After editing a document, read it back to verify the change is actually
  present and correct.

## The everyday tasks
- **Python tooling: prefer `uv`** (user direction 2026-12-21). Run scripts as
  `uv run python <script>` and install with `uv pip install …` on both computers
  (the Wyse's uv is in `~/.local/bin`, so add that to PATH; uv is also installed
  on the Windows laptop). Fall back to plain `python3` only when uv is
  unavailable.
- **Run unit tests:** on this computer, `cargo test` +
  `cargo clippy --all-targets` (install rustup first if `cargo` is missing;
  exact commands in the guide). Live tests: sequenced on this computer, or on a
  second machine if you have one.
- **Add/support a Minecraft version:** mostly automatic — Front Door learns the
  protocol from the backend's status ping and auto-creates a missing profile
  row. For an exact row ahead of time, run the extractor (guide recipe 2), then
  live-test it (recipe 3), then update the docs table.

Full recipes, JDK-per-era table, and troubleshooting:
`docs/SMALL-MODEL-GUIDE.md`.
