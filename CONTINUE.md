# CONTINUE.md — project handoff

**Objective:** Front Door — a Rust/Tokio Minecraft front door for Crafty Controller 4 (sleeping status,
wake-on-join, hold + Transfer, idle-stop, Java + Bedrock, dynamic per-version profiles, Crafty Config-page
switch + auto-enroll).

**Status (2026-12-21):** Working delivery. The Rust suite has 73 unit tests (73/73 + clippy clean on the Wyse)
and the core product is live-verified. M9 load testing and M10 packaging/audits/rollback drill are done; the
GitHub release workflow is parked until a token with `workflow` scope is available, and a few
Bedrock/online-mode items stay evidence-gated.

Full resume point: [docs/CONTINUATION.md](docs/CONTINUATION.md). Install guide:
[docs/INSTALL.md](docs/INSTALL.md). Crafty compatibility entry: [docs/crafty/INDEX.md](docs/crafty/INDEX.md).

## Completed and working
- Java: 51 release-protocol rows in `profiles.json`, all live-verified with the in-world bot through real
  Crafty (`CRAFTY_BOT_PASS`, 2026-12-15); 21/21 representative matrix cycles.
- Bedrock RakNet era: terminate+originate relay, `BEDROCK_RAKNET_PASS` against BDS 1.21.44.01.
- Bedrock NetherNet era: SDP proxy + ICE rewrite + UDP media relays. A real signed-in Bedrock 26.71 client
  joined through Front Door to BDS 1.26.71.1 on 2026-12-21 (BDS `Player Spawned`, Front Door
  `SDP relay established relays=2`). The fake-client session remains gated (BDS answers `37`), so that table
  row stays PARTIAL.
- BDS 26.71 empty-body `GET /v1/join` tolerated as capability-only (commit `aa8394f`).
- Crafty patch (Config-page switch + credits card + handler-served `script.js`): 590 added lines (2026-12-21);
  `version-manifest.json` pinned baseline **4.11.2** (trusted: 4.11.1, 4.11.2).
- Crafty compatibility: 74 v4 tags swept, apply+verify passes on all 70 supported tags (the 4 pre-release
  4.0.0 alphas lack `BaseApiHandler`). Families A 4.10.0–4.11.2, B 4.4.0–4.9.x, C 4.1.x–4.3.x, D
  4.0.0-beta–4.0.22. Evidence per family: `crafty-patch/BACKPORT.md` (compatibility branches) and
  [docs/crafty/compatibility/FEATURE-PARITY.md](docs/crafty/compatibility/FEATURE-PARITY.md).

## Remaining
1. **Publish the GitHub release workflow** (`.github/workflows/release.yml` is written but parked): pushing it
   needs a token with `workflow` scope (`gh auth refresh -h github.com -s workflow`), then
   `gh workflow run release.yml` verifies it.
2. **Bedrock NIC tail fields** UNVERIFIED: BDS never emits a NewIncomingConnection packet, so its
   timestamp/GUID tails were never byte-compared; sizes match and interop passes. Needs a capture.
3. **Fake-client NetherNet session** gated: BDS answers every unauthenticated SDP offer with `200` + body `37`
   (identity/service-registration gate). Real signed-in clients work (verified 2026-12-21); no automated PASS
   token.
4. **Online-mode Java login** BLOCKED: needs a real Mojang account, which is not available, so `hasJoined` is
   unit-tested only. 778 online takeover is unsupported by design.

## Tests performed
- Rust: 73 unit tests in the suite; latest recorded `cargo test` run 73/73 plus `cargo clippy --all-targets`
  clean (2026-12-21). Not runnable on this Windows box without the MSVC linker (`link.exe`).
- Python: `uv run python tests/test_bot_chat_encode.py` → PASS (protocols 759–778; plain `python` works when
  uv is absent).
- Live: Bedrock RakNet relay, real Bedrock NetherNet client join, Java fake-client E2E, bot sweep over all 51
  Java protocols, and Crafty patch flip cycles recorded for family A (v4.11.2), B (v4.9.0, trailing-newline
  restore caveat) and C (v4.3.2) — see FEATURE-PARITY.md for the evidence levels.

## Exact commands
```bash
# unit tests + lints (Linux host; on Windows install the VS C++ build tools first)
cargo test && cargo clippy --all-targets && cargo build

# Crafty patch
python3 crafty-patch/reapply.py /path/to/crafty-checkout                    # baseline 4.11.x
python3 crafty-patch/reapply.py /path/to/crafty-checkout --check            # gates only, writes nothing
python3 crafty-patch/reapply.py /path/to/crafty-checkout --allow-untested   # other 4.x families
```
Install/deploy instructions: [docs/INSTALL.md](docs/INSTALL.md) (§3 patch-first flow).

## Important decisions
- Crafty is the management plane; the Rust service owns Front Door state (D-001…).
- Packet IDs live in `profiles.json` (D-020), never hardcoded.
- Transfer loops back through the public port (D-003); backends stay localhost/container.
- Patch is GPL-3.0 (modifies Crafty); Rust service is MIT (D-014).

## Git
- `main` = latest commit on `origin/main`; it tracks Crafty v4.11.2 + the latest Front Door work. Tips move,
  so read them from git, not from a doc.
- Compatibility branches (renamed 2026-12-21 from `backport/crafty-older-4x` and `compat/family-*`):
  `compat/crafty-4.x` (umbrella), `compat/crafty-4.10-4.11`, `compat/crafty-4.4-4.9`, `compat/crafty-4.1-4.3`,
  `compat/crafty-4.0`. They are **frozen read-only references** since 2026-12-23 (active GitHub ruleset: no
  updates, deletions or force pushes) — forward-port from them, never backport into them; see
  [LEGACY_BRANCHES.md](LEGACY_BRANCHES.md). The `docs/crafty-kb` documentation branch was retired on
  2026-12-21 (knowledge base consolidated into `main`).
- Branch strategy + compatibility matrix: [docs/crafty/BRANCH-STRATEGY.md](docs/crafty/BRANCH-STRATEGY.md).
- Remote: https://github.com/Bobcatnesti/custom-crafty

## Recommended next actions
1. Forward-port improvements from the frozen `compat/**` branches into `main`; never update a legacy branch
   (see [LEGACY_BRANCHES.md](LEGACY_BRANCHES.md)).
2. Pursue M9 load testing and M10 packaging.
3. Bedrock NIC tails and the fake-client NetherNet gate: only with new evidence.

## Documentation refresh (2026-12-21)

- **Status: complete.** Every tracked Markdown file on `main` (35) was read, updated and verified, plus the
  two Markdown dependents (`crafty-patch/version-manifest.json` note,
  `docs/crafty/releases/gen_release_inventory.py` branch text). Relative links: 0 broken. No PDF/TeX/MDX
  papers exist; the architecture/API/research/compatibility documents are this project's technical papers and
  are included.
- **Propagated** to every compatibility branch with docs-only commits (implementation untouched; `src/`
  verified identical to `main` at sync time). Each branch kept its own `crafty-patch/BACKPORT.md` evidence and
  its `FEATURE-PARITY.md` role-shim footnote.
- **Branches retired:** `docs/crafty-kb` (knowledge base consolidated here) and
  `docs/complete-documentation-refresh` (fully contained in `main`). See the Git section.
- **Small-model simulation** (persona, not a measured model run): a literal 4B-class reader walked the
  version-bump, forward-port and protocol-row recipes. The traps it hit (copied example tags, hardcoded old
  base tag, undefined porting branch, Windows `/tmp`+`python3`, current-vs-history confusion, branchless
  `git push`) were fixed in [docs/SMALL-MODEL-GUIDE.md](docs/SMALL-MODEL-GUIDE.md) and
  [docs/crafty/porting/FORWARD-PORTING.md](docs/crafty/porting/FORWARD-PORTING.md); the re-run completes or
  stops safely.
- **Blocked:** none. `cargo test` cannot run in the Windows workspace (no MSVC linker); the static count is
  73, matching the recorded 73/73 run.
