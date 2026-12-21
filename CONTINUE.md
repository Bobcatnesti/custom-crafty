# CONTINUE.md — project handoff (deadline mode)

**Objective:** Front Door — a Rust/Tokio Minecraft front door for Crafty Controller 4
(sleeping status, wake-on-join, hold + Transfer, idle-stop, Java + Bedrock, dynamic
per-version profiles, Crafty Config-page switch + auto-enroll).

**Status:** Working delivery. `main` builds, tests pass, and the core product is
live-verified. Remaining items are optional/capture-blocked, not blockers.

Full resume point: [docs/CONTINUATION.md](docs/CONTINUATION.md). Install guide:
[docs/INSTALL.md](docs/INSTALL.md).

## Completed and working
- Java: 51 protocol rows in `profiles.json`, all 51 live-verified with a bot player
  through real Crafty (`CRAFTY_BOT_PASS`); 21/21 representative matrix cycles.
- Bedrock RakNet era: terminate+originate relay, `BEDROCK_RAKNET_PASS` vs BDS 1.21.44.
- Bedrock NetherNet era: SDP proxy + ICE rewrite + UDP media relays.
  **Real Bedrock 26.71 client joined through Front Door to BDS 1.26.71.1** on
  2026-12-21 (BDS `Player Spawned`, FD `SDP relay established relays=2`).
- BDS 26.71 empty-body `GET /v1/join` tolerated as capability-only (commit `aa8394f`).
- Crafty patch (Config switch + credits card + script.js handler) pinned on v4.11.1,
  minimized to 571 patch lines (65 volatile / 506 update-proof).
- Backport branch `backport/crafty-older-4x` (`32d4e73`): applies+verifies on
  **70/74 Crafty v4 tags** (v4.0.0-beta…v4.11.1; the 4 pre-release 4.0.0 alphas
  lack `BaseApiHandler` and are unsupported). Details: `crafty-patch/BACKPORT.md`.
- Forward-port: patch applies+verifies cleanly on **Crafty v4.11.2** and on
  upstream `dev` (4.11.3). v4.11.2 image boot smoke was running at handoff time.

## Remaining (optional / non-blocking)
1. ~~v4.11.2 boot smoke~~ **PASS 2026-12-21**: patched v4.11.2 image built, container healthy, `/api/v2/crafty/check/` → `{"status":"ok"}`, unauthenticated front-door route → 403 `ACCESS_DENIED` (handler loaded, auth path executed), no errors in the container log.
2. ~~Independent verification audit~~ **DONE 2026-12-21**: verified fixes applied
   and pushed (`fe38a93`) — Login Start cap, dead Bedrock worker detection,
   bounded Crafty check, players.sample, UTF-8 pong, reapply credits policy;
   72/72 tests + clippy clean afterwards. See docs/CONTINUATION.md.
3. Capture-blocked: native IPv6 RakNet `Address` 29-byte layout, RakNet M1
   sequenced-reliability framing, M2 Accepted/NIC tails (need wire captures).
4. Online-mode (Mojang) Java live test needs a real account; 778 online takeover
   is unsupported by design.
5. Optional: Crafty 5.x port when it exists.

## Tests performed
- On the Wyse (`ssh wyse-muse`): `cargo test` → **72 passed**, `cargo clippy
  --all-targets` clean, `cargo build` OK (verified 2026-12-21, repeated 4×).
- Python: `python tests/test_bot_chat_encode.py` → PASS (protocols 759–778).
- Live Bedrock join (real client), Live Java fake-client E2E, ping-only status.

## Exact commands
```bash
# unit tests + lints (Wyse)
export PATH="$HOME/.cargo/bin:$PATH"; cd ~/dev/custom-crafty
cargo test && cargo clippy --all-targets && cargo build

# Crafty patch
python3 crafty-patch/reapply.py /path/to/crafty-checkout          # pinned 4.11.1
python3 crafty-patch/reapply.py /path/to/crafty-checkout --allow-untested  # other 4.x (backport branch)
```
Install/deploy instructions: `docs/INSTALL.md` (§3 patch-first flow).

## Important decisions
- Crafty is the management plane; the Rust service owns Front Door state (D-001…).
- Packet IDs live in `profiles.json` (D-020), never hardcoded.
- Transfer loops back through the public port (D-003); backends stay localhost/container.
- Patch is GPL-3.0 (modifies Crafty); Rust service is MIT (D-014).

## Git
- `main` = latest commit on origin (CONTINUE.md + forward-port gate for v4.11.2).
- `backport/crafty-older-4x` = `32d4e73`, pushed.
- Branch strategy + compatibility matrix: [docs/crafty/BRANCH-STRATEGY.md](docs/crafty/BRANCH-STRATEGY.md).
- Remote: https://github.com/Bobcatnesti/custom-crafty

## Recommended next actions
1. Record the v4.11.2 boot result, then update the pin/matrix docs.
2. Reconcile the pending audit reports (see docs/crafty knowledge base once built).
3. Pursue the capture-blocked Bedrock items when hardware/captures are available.
