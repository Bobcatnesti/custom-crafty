# UPDATING — for the next agent: when Crafty (or Minecraft) changes and this breaks

**Audience:** a future AI agent or developer picking this project up cold, possibly after an upstream Crafty
update. Read [README.md](../README.md) → [docs/ARCHITECTURE.md](ARCHITECTURE.md) →
[docs/CRAFTY-API.md](CRAFTY-API.md) → [docs/SMALL-MODEL-GUIDE.md](SMALL-MODEL-GUIDE.md) →
[docs/INSTALL.md](INSTALL.md) first. This file is the repair manual. Worked examples and exact procedures, not
theory. Section ownership (to stop drift): day-to-day recipes + era/JDK table + PASS tokens live in
[SMALL-MODEL-GUIDE.md](SMALL-MODEL-GUIDE.md); Crafty patch repair/port lives in [INSTALL.md](INSTALL.md) §14;
machine/box facts live in [ENVIRONMENT.md](ENVIRONMENT.md). This file owns: evidence hierarchy, profile
lifecycle, proving/un-proving a version, live-test runner differences, Bedrock change procedure, and symptom
triage.

## 0. Golden rules
1. **Never trust the official OpenAPI spec alone.** It is incomplete (no API-key endpoints, no
   `/servers/status/`, wrong create status code, a wrong GET-server schema — register in
   [docs/CRAFTY-API.md](CRAFTY-API.md)). Authority order: **live instance behaviour → pinned source → spec**.
2. **Never report compatibility from mocks or source reading.** Compatibility means tested against the real
   pinned Crafty (and, for protocol work, a real Minecraft server).
3. **Record every significant change as a new D-entry** in [DECISIONS.md](DECISIONS.md) (date, problem,
   options, chosen, why, tradeoffs, revisit trigger). Do not silently rewrite history — append.
4. **Credentials never enter the repo or chat logs.** Tokens/passwords live only on the dev machine in `0600`
   files (see [ENVIRONMENT.md](ENVIRONMENT.md)). If you must use one, use it inside a script running on that
   machine and print only statuses/lengths, never values.
5. Finish with the audit sequence: dynamic search → static search → cross-verify → only then commit/push. A
   green build alone proves nothing (see the verification hierarchy in [WIKI-RESEARCH.md](WIKI-RESEARCH.md)).

## 1. Symptom → likely cause → first check

### Front Door gets `403 NOT_AUTHORIZED` on every Crafty action

- **Likely cause:** Key/user/role provisioning drift (upstream auth change, or admin-owned key seeing zero
  servers).
- **First check:** `GET /servers/` with the fd key: empty list ⇒ authorized-servers/role problem, not the
  action. Re-verify §3.

### `start_server` returns 200 but backend never comes up

- **Likely cause:** Action enum/dispatch changed upstream, or server crash-looping.
- **First check:** Crafty server `latest.log` in its server dir; `GET /servers/status/`; compare action
  handling in new `tasks.py`.

### `start_server` POST ok + audit entry, but no Java process ever launches

- **Likely cause:** Crafty command consumer wedged (seen when two `start_server` commands land ~1s apart;
  neither launches).
- **First check:** Crafty container logs; recovery = restart the Crafty container once, then start servers
  **staggered** (the bot runner does this; parallel workers never restart the container themselves).

### Backend never spawns at all (no `logs/` dir, no Java process, Crafty logs only "Launching Server")

- **Likely cause:** `eula.txt` first line is not exactly `eula=true`: Crafty compares
  `readline().lower()` **unstripped** against `"eula=true"`, so a trailing newline/CR silently refuses the
  start (only a browser bootbox to the clicked user) — verified live 2026-12-13 on `test_by_user`.
- **First check:** `od -c eula.txt`; rewrite as exactly `eula=true` with **no trailing newline** (Crafty's
  own format, 9 bytes).

### Config-page Front Door switch missing after upgrade

- **Likely cause:** Our patch was overwritten by a fresh Crafty image.
- **First check:** Reapply patch (§4); check `grep front_door` in the deployed Crafty tree.

### Switch visible but always "unavailable"

- **Likely cause:** Rust Front Door service down/wrong URL, or handler proxy unconfigured.
  (`available:false` now means exactly that — the M7 proxy landed 2026-12-13; it is no longer a permanent
  pre-service state.)
- **First check:** Front Door process logs; `GET …/front-door/` with admin session.

### Players connect but hang/fail in login or Configuration

- **Likely cause:** Minecraft protocol/packet-ID change in a new MC version.
- **First check:** §5 (jar data reports are authoritative per version).

### Enroll/switch-on fails; Crafty panel shows a port-in-use alert; Front Door log ERROR

- **Likely cause:** Another server (or the backend's own published port) already holds the public port
  (D-024).
- **First check:** Rust admin API returns `409` + `start_error`; fix the port collision — Front Door refuses
  that backend until it is resolved.

### Player would join "the" backend but Crafty says it is not running, yet something answers its port

- **Likely cause:** A foreign process is squatting the backend port (wrong-server decoy, D-025).
- **First check:** Crafty's own running-state for that UUID is the authority; Front Door refuses
  relay/Transfer when Crafty says not-running at the checked TTL. Never "fix" by trusting the answering port.

### Status ping to sleeping backend fails/times out

- **Likely cause:** Backend port/bind changed, or **Crafty stats lag** (status endpoint caches on its polling
  cadence — wait ~30 s and probe the MC port directly).
- **First check:** Raw status probe to `127.0.0.1:<local_port>`.

### Everything worked, then Crafty restarted and our patch vanished

- **Likely cause:** Patch lived in the container layer only.
- **First check:** §4 reapply; for durable deployment rebuild the image from patched source.

Known non-bugs that look like bugs (verified live, see [CRAFTY-API.md](CRAFTY-API.md)): admin-owned scoped
keys see zero servers; `api_keys.name` globally unique (duplicate → HTTP 500); role names lowercased;
`GET /crafty/config/` and `…/servers_dir/` return the *roles* list (upstream copy-paste bug);
`PATCH servers_dir` raises `NotImplementedError` in Docker; stopped servers report `version:"False"`/`max:0`
in `/servers/status/`; permission endpoint for the fd user returns 403 by design of its handler — server
permissions come from role masks, not that endpoint.

## 2. Re-verify after a Crafty update (checklist)
1. Note the new version/tag + commit. Update the pin **deliberately** (new D-entry): images are
   `registry.gitlab.com/crafty-controller/crafty-4:<tag-without-v>@sha256:<digest>` (tags have **no** `v`
   prefix). Clone that tag shallow next to the old source clone.
2. Diff the API surface: compare `app/classes/web/routes/api/api_handlers.py` (+ metrics handlers) route
   tuples and the handler classes' HTTP methods between old and new tags. Download the new `openapi-spec.yml`
   from the docs site and diff path lists. Anything in our required list ([docs/CRAFTY-API.md](CRAFTY-API.md)
   § “Required by the Front Door”) that moved/changed = investigate before coding.
3. Diff the specific behaviours we depend on: `action.py` authz/AUDIT + `tasks.py` action dispatch,
   `base_handler.py` token parsing + `effective_superuser`, `server_perms_controller` mask AND-ing, key
   endpoints in `users/user/api.py`, role/user creation schemas. These have all bitten us once.
4. Spin the **new** version as another isolated instance (own compose project/dir/ports — never overwrite the
   known-good one's data blindly; back up `data/config/db` first). Point a scratch Front Door config at it.
5. Re-run the G-C1 lifecycle proof on the new instance: login → list → status → start via scoped key → raw
   Minecraft status probe (version/protocol) → wrong-permission key 403 → stop → audit trail; then the same
   start/stop **from the Crafty UI in a browser**, comparing UI vs API. Also re-prove the Front Door surface
   on the new instance (patch applied per §4): `GET …/front-door/` with an admin session,
   `GET …/front-door/script.js` → 200, Config page renders the switch, enroll flip works. After any Crafty
   bump, re-run one bot spot check through real Crafty (§5.3) before trusting the new pin.
6. Update [docs/CRAFTY-API.md](CRAFTY-API.md) (verification dates/labels per endpoint),
   [docs/ENVIRONMENT.md](ENVIRONMENT.md) (image digest, ports, caps), and this file if procedures changed.
   Commit per milestone.

## 3. Rebuilding the automation identity (when auth breaks)
Shortcut: `tools/provision-frontdoor-user.py` in this repo does steps 1–4 idempotently (`--check` verifies
role coverage, user/key existence and scoped-key shape only — step 5's live-action checks remain manual; an
existing token file is validated against the API — a re-fetched bearer differs byte-wise each mint, so the
provisioner checks it lists the intended servers rather than comparing strings — unless `--overwrite-token` is
passed). Flags that bite: `--server-id` is **required** (repeatable) even for `--check`; `--token-out` is
where the minted token is written when not checking. Run `--help` on the tool for the current flag list before
scripting against it. Manual sequence below works on v4.11.1/4.11.2; re-verify after updates. In order (admin
**session** for steps 1–4; step 4 retrieval also works with an fd session):
1. `POST /api/v2/roles/`
   `{name, servers:[{server_id, permissions:"10000000"}], manager:null, mfa_required:false}` (mask bit 0 =
   `COMMANDS`; add bits per EnumPermissionsServer order in [CRAFTY-API.md](CRAFTY-API.md)).
2. `POST /api/v2/users/`
   `{username:"frontdoor", password:<generated, stored 0600 on host>, email:…, enabled:true, roles:[<role_id as number>]}`
   (role ids as **numbers**, strings are rejected).
3. Mint the key: `PATCH /api/v2/users/{fd_uid}/key/`
   `{name:<unique>, server_permissions_mask:"10000000", crafty_permissions_mask:"000", full_access:false}` —
   do this with the **admin session** (fd-session minting once 403'd; name must be globally unique or Crafty
   500s).
4. Read the bearer once: `GET /api/v2/users/{fd_uid}/key/{key_id}/` (admin or fd session), store `0600`.
5. Verify: key `GET /servers/` lists exactly the intended servers; `GET /servers/status/` works; a
   TERMINAL-only second key must 403 on `stop_server`. Delete any admin-owned test keys.
6. Enrolling another backend later = `PATCH /roles/{id}` adding `{server_id, permissions}` — no new key.

## 4. Reapplying / rebasing the Crafty Config-switch patch
**The repair manual for the patch is [INSTALL.md](INSTALL.md) §14 — follow it, don't improvise a second
procedure here.** Summary of the current shape (2026-12-15 minimization):
- Patch: [crafty-patch/front_door_config_switch.patch](../crafty-patch/front_door_config_switch.patch), 4
  files. The handler (`app/classes/web/routes/api/servers/server/front_door.py`) is a **new file** and also
  serves the switch JavaScript at `GET …/front-door/script.js` — new files are update-proof. The config
  template carries only ~22 added lines (switch HTML + save hook + one `<script src>` include);
  `api_handlers.py` gains the route + import; the credits card is a small static block.
- First try the fast path: `crafty-patch/reapply.py` (git-apply, then anchor-based fallback; idempotent;
  verifies markers + Python syntax). Fall back to the manual anchor repair in INSTALL §14 only when it
  refuses.
- Invariants to preserve in any repair: CONFIG-permission gate, authorized-server check, Minecraft-type check,
  explicit audit log, **no new permission enum bit**, no DB field. The M7 handler proxy has landed:
  `available:false` / `FRONTDOOR_UNAVAILABLE` now means the Rust service is unreachable/unconfigured — never
  fake success, never reintroduce a permanent unavailable stub.
- **Regeneration trap (bit us once):** to refresh the `.patch` file, regenerate from a clean old-base clone
  with `git add -N` for the new handler file + **`git diff HEAD`** — plain `git diff` can silently yield only
  the incremental delta if the old patch was staged. Full procedure + anchor map + rollback: INSTALL §14.

## 5. When Minecraft changes (new version support)
Order of evidence (**never copy packet IDs across versions** — e.g. Transfer is 11 in 766, 12 in 777):
1. **Data-generation packet report from that version's jar** (`net.minecraft.data.Main --reports`):
   authoritative per-state/per-direction IDs for that exact version. The extractor below runs this for you
   (bundler jar → inner server jar, `-Xmx768M`, reads the generated `reports/packets.json`).
2. **PrismarineJS `minecraft-data`** (exact protocol folder, else nearest sibling): secondary source; may lag
   new versions entirely. Pre-~1.20 eras have no jar `packets.json` provider — minecraft-data exact/sibling
   IDs are the available evidence there (borrow-nearest-lower is a hypothesis until live-tested, never a
   claim).
3. **Wiki** (offline ZIM via
   [references/minecraft-wiki/scripts/wiki.py](../references/minecraft-wiki/scripts/wiki.py)) for field
   formats/history only — its Packets article documents only the *current stable* protocol, so it ranks
   **below** minecraft-data for IDs.

Extracting/adding a row (check `--help` for the current flags):
```
uv run python tools/extract_profile.py <version-name> --protocol <N> --source auto|jar|md \
  --java <era-jdk-binary> --workdir <dir> --append-to profiles.json
```
(fall back to `python3` when uv is unavailable)
- `--protocol` must be passed explicitly (the tool does not lookup-by-version for you); `--source md` needs no
  Java, `--source jar` uses the jar report (best evidence).
- Era→JDK mapping (matching both runners): ≥775 → jdk25, 766–774 → jdk21, 755–765 → jdk17, ≤754 → jdk8.
  Portability note: `crafty_bot_run.py` hardcodes the container's system JDK paths
  (`/usr/lib/jvm/java-<N>-openjdk-amd64/...`, asserted via the `java_selection` PATCH), while
  `matrix_batch.py` uses portable JDK folders under `~/dev/mc-matrix/jdks` (`--jdk-base` overrides) — know
  which machine each runner expects before debugging a JDK failure.
- `--append-to` refuses a protocol that already has a row ("edit/remove that row by hand") — see §5.2 for the
  rollback procedure; do not hand-edit packet numbers on a hunch.
- Batch candidates: `tools/gen_all_profiles.py` (minecraft-data; floors at protocol ≥47 with no upper cap in
  code — current-release coverage depends on minecraft-data having the folder). After adding any row, re-run
  `tools/gen_bot_profiles.py` so `tools/bot_profiles.json` gains the new protocol — the bot player cannot test
  a protocol it has no row for.
- Field layouts in doubt (e.g. Login Success `sessionId` in 26.2): parse the packet classes from the jar
  report output; wiki/md field-format evidence ranks as in the order above.

### 5.1 Proving and un-proving a version
- A version is **TESTED only with a live PASS token in terminal output**: `MATRIX_PASS`
  (`tools/matrix_run.py`, stub-Crafty path), `VERSION_CYCLE_PASS` (`tests/e2e_version_cycle.py`, real Crafty
  cycle), or `CRAFTY_BOT_PASS` (`tools/crafty_bot_run.py`, real Crafty + in-world bot — the current sweep
  standard). Stub-path PASS proves Front Door↔server; real-Crafty PASS additionally proves the Crafty-managed
  lifecycle. Never mark TESTED from source reading or memory.
- Flipping a candidate: rows created by Front Door at runtime carry `"auto_generated": true`; set verified
  only on live PASS, via `tools/merge_profiles.py --candidates <file> --verified <proto,…>` — note
  `--candidates` is required and the flip only applies to protocols **present in the candidate file**. (Rows
  776/777/778 omit the key entirely; serde defaults it to `false` — tolerated, but keep new rows explicit.)
  Currently all 51 rows in `profiles.json` are verified (51/51 bot sweep).

### 5.2 Profile lifecycle, corruption, bad-row rollback (D-020)
- **Auto-provisioning:** Front Door learns the protocol from the backend status ping; a missing row is derived
  (minecraft-data by reported version name, else nearest-below/smallest-above), marked `auto_generated: true`,
  validated, and persisted atomically (unique tmp + rename). Invalid derived rows stay memory-only and are
  re-derived next time. **An existing row is never auto-corrected** — `ensure_discovered` returns it as-is.
- **Startup:** an explicitly configured profiles file that is missing/invalid is **fatal**; the lazy fallback
  path starts with an empty table + warning instead. After editing `profiles.json`, restart Front Door — there
  is no hot-reload.
- **Bad row fix:** edit or delete that protocol's row in `profiles.json` (by hand, with evidence from §5
  sources), restart Front Door, re-extract if needed (`--append-to` will then accept it), re-run the live test
  (§5.3), re-flip per §5.1.
- **Corrupted file:** restore from git (`git checkout -- profiles.json`), fix, restart. Duplicated protocol
  entries are rejected at parse — remove the duplicate.

### 5.3 Live-test runners (which to use when)
- `tools/matrix_run.py` — stub Crafty, **sequential**, downloads+caches the jar (SHA-1 checked), self-deletes
  its test server afterwards (`--keep` to debug; `--bot` for the in-world bot player instead of the fake
  client). Prints `MATRIX_PASS`. Ports 26057/26058/26059 default.
- `tools/matrix_batch.py` — same stub path, many versions sequentially (`--all`/`--protocols`, `--bot`); next
  jar prefetches during the current test.
- `tools/crafty_bot_run.py` — **real Crafty** (the mandated sweep path): creates each server once, **stops and
  reuses the same world/server dir** on reruns (`--purge` restores the old delete behavior),
  `--version/--protocol | --all | --protocols …`, prints `CRAFTY_BOT_PASS`. Has **no** `--bot` flag (bot is
  its only mode). Parallel mode `--parallel N` (default 1 = sequential) runs slots concurrently under a
  heap-budget scheduler (sum `mem_max` ≤ 1.5 GiB and `MemAvailable` ≥ 1 GiB before each start; per-slot ports
  public `26057+10·slot`, local `25658+slot` inside the compose `25600–25699` publish range) and staggers
  starts because simultaneous `start_server` commands wedge Crafty's consumer (§1). Parallel workers never
  restart the Crafty container. **Hardcoded to the Wyse isolated instance:** credentials are loaded lazily
  (`--help` works anywhere), but actual runs need `~/dev/crafty4-isolated/` on the test box — not a bare
  laptop checkout.
- **Sequencing rule, corrected:** the default everywhere is one Minecraft server at a time. The *only*
  exception is `crafty_bot_run.py --parallel`, and only because its heap-budget + `MemAvailable` gates bound
  summed `mem_max` and check free RAM before each start (risk reduction, not proof — a failed MemAvailable
  read fails open). Never start servers by hand in parallel, and never run a second server while a non-test
  server is running.

### 5.4 Bedrock (new version / fork changes)
Dual-transport, auto-detected per backend (D-021): NetherNet (`GET /v1/join` JSON over TCP) is probed first,
RakNet (UDP) as fallback; both share the public port number.
- RakNet here is the **Bedrock fork wire format, not stock SL3** (D-026): zero-padded OCR1 (Reply1 MTU =
  `min(len+28,1400)`, wrong protocol → `0x19` expecting 11), OCR2 with magic + bitwise-inverted server IP + BE
  port, swapped ACK kinds (`0x01` single / `0x00` range), datagram byte `0x84`, ConnectionRequest `0x09` →
  Accepted `0x10` + NewIncomingConnection `0x13`, pre-NetworkSettings batches uncompressed. Any fork change ⇒
  re-capture on the wire (in-container AF_PACKET `ETH_P_ALL` on `eth0` sees outgoing packets), update
  `src/raknet.rs`, re-prove with `BEDROCK_RAKNET_PASS` (`tests/e2e_bedrock_raknet.py`).
- Downloads: prefer Python `urllib` — `curl` to the Mojang CDN stalls/resets from the test box.
- Container BDS needs `loopback_bind=false` (journal must leave `server-ip` blank or BDS binds container
  loopback, unreachable via the published port — verified live).
- Known parked limits (not Front Door defects): NetherNet fake-client SDP POSTs get BDS `200 + "37"`
  (identity/service-registration gate). A real signed-in client is not gated: it joined through Front Door on
  BDS 1.26.71.1 (2026-12-21 — BDS logged `Player Spawned`, Front Door logged
  `bedrock SDP relay established relays=2`); the fake-client session has no automated PASS token yet. The
  RakNet login bot gets `notAuthenticated` for every self-signed offline chain tried (BDS chain policy). See
  [CONTINUATION.md](CONTINUATION.md) Bedrock notes before re-attempting.

## 6. Dev-environment essentials (full detail in [ENVIRONMENT.md](ENVIRONMENT.md))
- **Single-computer-first:** one machine is enough — user-local rustup + portable JDKs + sequenced live tests
  (see [SMALL-MODEL-GUIDE.md](SMALL-MODEL-GUIDE.md) ground rules). The Wyse (`ssh wyse-muse`, `bobcat`, key
  auth, **no passwordless sudo** except the reboot-only rule in `/etc/sudoers.d/muse-reboot`) is the project's
  original, *optional* second test box. Sync source with
  `scp -r src tests tools Cargo.toml Cargo.lock examples → ~/dev/custom-crafty/`, then
  `. $HOME/.cargo/env; cd ~/dev/custom-crafty && cargo test`. `/tmp` on the Wyse is wiped on reboot —
  verification scripts kept only there are gone after a reboot; regenerate them from the procedures in
  [CRAFTY-API.md](CRAFTY-API.md) (the committed `tests/` drills self-generate their configs;
  `tests/e2e-run.sh` auto-generates its default GC1 config from `tests/frontdoor-e2e.toml`).
- Isolated Crafty: `~/dev/crafty4-isolated/` (compose, LAN bind `192.168.1.244:8444`, 2 GiB cap,
  `restart:"no"` — manually `docker compose up -d` after any reboot). Trial patch lives in its container layer
  (lost on recreate; reapply per §4). Browser access: SSH tunnel `localhost:8444 → LAN bind` + the instance
  cert in the Windows *user* Root store.
- Production containers/Caddy/cloudflared: stopped-state is deliberate dev prep (see
  [ENVIRONMENT.md](ENVIRONMENT.md) restart commands). Enabled services (Caddy/cloudflared) return on reboot —
  re-stop if needed.
- Real Minecraft servers: one at a time by default on the 3.3 GiB box; the RAM-gated `--parallel` exception
  and its gates are in §5.3. Record measured RAM/CPU, never estimates.

## 7. Before you push anything
Run the audit sequence from the task spec: dynamic search (run it, break it, fix it, regression-test, repeat)
→ static line-by-line search → cross-verify dynamic after static fixes → only then review the full diff (no
secrets/binaries/unrelated files), final build+tests, commit, push (no force-push). Use read-only sub-agents
for the dynamic/static sweeps if available; validate their findings yourself before acting. “Tests pass” is
not “bug-free” — say what was and wasn't tested, honestly.
