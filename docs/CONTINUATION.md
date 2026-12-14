# CONTINUATION — resume point (read this first after any compaction)

Last updated: 2026-12-14 (during Bedrock slice 2). If this file and the
chat disagree, this file + `docs/ARCHITECTURE.md` compatibility table win.

## Objective (unchanged)
Finish Front Door: shared Rust/Tokio process fronting many Minecraft
servers in Crafty — sleeping status, wake-on-join via real Crafty, hold +
Transfer, idle auto-shutdown, Config-page switch/auto-enroll. Java first
(26.2→26.4 up, then 26.1→1.8 down), then Bedrock. Always use **real Crafty**
as the manager (user directive) — host/stub runs only where CraftyInfo
physically cannot (old Java eras on Crafty's JDK 25; matrix stub there).

## Done and committed (do not redo)
- Java 21/21 era representatives live-verified (776–778 + 775→47); all 51
  release-protocol rows in `profiles.json` (776–778 + 19 reps verified
  `auto_generated:false`, other 27 candidates stay `true`).
- Dynamic profiles (D-020): external `profiles.json`, protocol discovered
  by status ping, missing rows auto-created+persisted (`auto_generated`).
- Backend-faithful sleeping status: last-known backend JSON verbatim
  (MOTD/favicon/version/cap), only `online` forced true 0. No Front Door
  pitch text anywhere.
- `public_bind` (D-022): bind listeners to one specific IP so public port
  can equal backend port (`<device IP>:P → localhost:P`).
- Enroll `port_mode="crafty"` (D-023): Crafty record port is authoritative;
  journal writes back same value; panel monitoring stays correct.
- `PORT_IN_USE` warning (D-024): bind AddrInUse → Rust 409 + `start_error`
  in admin status + ERROR log; Crafty handler maps to
  `FRONTDOOR_PORT_IN_USE` alert (`error_data` shown by existing template JS)
  + audit-log entry; GET detail persists the warning. Live-verified on
  occupied 8444 (Rust 409 → handler 409 → audit line → GET detail).
- Downloads pipelined in matrix batch (next jar prefetches during test);
  matrix runner self-cleans run dirs (shared jar cache `~/dev/mc-matrix/jars/`).
- Small-model docs: `AGENTS.md`, `docs/SMALL-MODEL-GUIDE.md`,
  `docs/PORTABLE-PROMPT.md` (generic reusable pack). Single-computer-first:
  Wyse is OPTIONAL; local rustup + sequenced tests are the documented path.
- Crafty patch (4 files incl. credits card: BOBCATNESTI + Muse Ember 1.1
  at bottom of `/panel/credits`) deployed in isolated instance + repo patch
  regenerated. Credits verified in Edge.

## Bedrock state (current work)
Slice 1 DONE + live-verified (commit `514e2bf`): dual transport status/
wake/discovery — RakNet UDP pong (≤26.59) + NetherNet HTTP `GET /v1/join`
(26.50+), auto-detected per backend (HTTP probe first, UDP fallback).
Slice 2 plumbing DONE (commit `cef892c`): SDP POST proxy + ICE candidate
rewrite to per-session UDP relays (`spawn_udp_relay`, DTLS/identity
end-to-end) + unit tests (rewrite, relay echo, chunked decode).
59–60 unit tests pass, clippy clean.

### Live test fixture (isolated Crafty on Wyse, `ssh wyse-muse`)
- `BDS-Minimal` Crafty server id `a16a5e9b-88f6-4629-8b24-5866e96d04e3`,
  BDS 1.26.66.1 (protocol 2225), dir
  `~/dev/crafty4-isolated/data/servers/a16a5e9b-.../`, command
  `./bedrock_server` (NOT `LD_LIBRARY_PATH=. …` — Crafty execs argv lists,
  that breaks; verified). Zip staged at `data/import/upload/` (Crafty
  *consumes* the upload archive on import — re-copy before recreating).
- Compose publishes: `127.0.0.1:19132:19132/udp` + `/tcp`,
  `127.0.0.1:25575:25575/tcp`, GC1 `25566`, test_by_user `25570->25565`,
  M8-era `25568/25569`, range `25600-25699/tcp`. Recreate loses the patch:
  re-copy 4 files from clone `~/dev/crafty-4-v4.11.1` + restart.
- Front Door dev instance: pid varies; config `/tmp/frontdoor-real.toml`,
  state `/tmp/frontdoor-real-state.json`, log `/tmp/frontdoor-real.log`,
  admin `172.17.0.1:26565` token `/tmp/frontdoor-admin-token.txt`
  (same value as Crafty `data/config/frontdoor-admin-token.txt`).
  Enroll: enabled, `public_bind="192.168.1.244"`, loopback_bind=false.
- `test2-user` backend (Crafty `c541be46…`, Java 1.16.4/754): record port
  **25575** = file `server-port=25575` = Front Door public
  `192.168.1.244:25575` → `localhost:25575`. User joins there.
- GC1 backend in dev instance is **disabled** (freed 25565 during test2
  migration). `real-test` entry (458c…) is stale-broken: its server dir no
  longer exists on disk → startup ERROR log each restart, harmless; clean
  up by unregistering it via admin API when convenient.
- aiortc 1.17.2 installed user-local on Wyse (`python3 -m pip --user
  --break-system-packages`; pip bootstrapped via get-pip.py). Removal:
  `python3 -m pip uninstall --user aiortc` (+deps) or delete
  `~/.local/lib/python3.14/site-packages/{aiortc*,aioice*,av*,pylibsrtp*}`.

### Bedrock gotchas (all learned live — do not rediscover)
- BDS 1.26.66 binds **TCP signaling only** (no UDP game socket): RakNet
  deprecated in 26.60 (wiki). UDP ping to it will always time out — use
  HTTP `GET /v1/join`. `server-portv6=0` is fine (binds `[::]` dual-stack).
- Journal + BDS: `loopback_bind=true` writes `server-ip=127.0.0.1` → BDS
  binds container loopback only → published port unreachable. Container
  BDS needs `loopback_bind=false`. (Our test cleanup strips `server-ip=`.)
- BDS startup under Crafty pipes is **flaky**: sometimes binds signaling
  in ~10s, sometimes stalls pre-bind for minutes (threads asleep, log
  file 0 bytes — note BDS file logger is block-buffered, empty log ≠ dead).
  Manual `docker exec` launches worked reliably. Test scripts retry
  start/stop cycles; keep retries, don't debug-loop forever.
- Mojang `networkId` = decimal u64 string (guide §9). Dashed UUID → BDS
  `400 Expected /v1/join/{networkId}`.
- BDS SDP answers use **chunked** HTTP encoding; `http_exchange` decodes
  it (unit-tested). Still-open anomaly: one live run returned a 4-byte
  body `37` through Front Door (relays=0) — diagnose before claiming
  session proof: raw-probe direct vs via-Front-Door byte dumps.
- Wyse egress to minecraft.net/PyPI stalls intermittently (curl HTTP/2
  INTERNAL_ERROR, 0-byte hangs). Workarounds that worked: laptop download
  + scp; `curl --http1.1`; pip retries. HEAD requests often succeed while
  GET bodies stall.

## Remaining plan (in order, acceptance criteria)
1. **SDP diagnosis finish:** raw byte dumps direct vs via Front Door;
   fix any proxy mangling (chunked, headers, body framing).
   Done when: valid aiortc offer → BDS 200 SDP answer relayed intact.
2. **WebRTC session proof:** `tests/e2e_bedrock_webrtc.py` → channels
   open through relays → framed `RequestNetworkSettings (0xC1, BE i32
   protocol)` → `NetworkSettings (0x8F)` received → `BEDROCK_WEBRTC_PASS`.
   If BDS demands `a=identity`: implement offline-acceptable assertion
   path for `online-mode=false` per Mojang guide §5 (missing assertion
   is a server-policy decision) or document rejection with evidence.
3. **Wrong-server guardrail:** before wake-ready/relay, verify Crafty
   says *this* UUID is running (cache 5s, fail-open on unknown/stub).
   If local port answers but Crafty says stopped → refuse relay/wake,
   player disconnect with PORT_IN_USE reason, admin warning. Prevents
   joining the wrong same-port server (scenarios analyzed 2026-12-14).
4. **RakNet-era relay (≤26.59):** terminate+originate RakNet proxy;
   old BDS in Crafty + fake RakNet client live cycle.
5. **Cleanup:** unregister stale `real-test` Front Door entry; handler
   auto-enroll (allocate mode) PATCHes Crafty record port to allocated
   bind so panel monitoring never goes stale again.
6. **Optional:** live-run the 27 non-representative candidate protocols.
7. **Then:** Crafty patch backport to older 4.x (per-version live-tested),
   M9 hardening/load, M10 packaging/release.

## Final audit sequence (mandatory before final commit/push)
1. **Dynamic search:** functional/integration/error/boundary/perf/security/
   regression tests; fix confirmed bugs; repeat until clean.
2. **Static search:** line-by-line + file-by-file review of owned code;
   references/deps/interfaces/config/control-flow/security; fix; repeat.
3. **Cross-validation:** dynamic search again after static fixes; repeat
   cycle if needed; straight-line dynamic path checked separately.
4. **Git:** only when all clean — review diff, commit, push.

## Key commands
- Unit tests (Wyse): `export PATH="$HOME/.cargo/bin:$PATH"; cd ~/dev/custom-crafty && cargo test && cargo clippy --all-targets && cargo build`
  (Windows laptop has no cargo by default — rustup user-local per guide.)
- One Java version live: `python3 tools/matrix_run.py --version X --protocol N --java ~/dev/mc-matrix/jdks/jdk<N>/bin/java`
- Bedrock slice-1 live test: `/tmp/bds-crafty-test.py` on Wyse (temp script;
  recreate from repo history/docs if gone — flow documented in ENVIRONMENT.md)
- Bedrock WebRTC: `python3 tests/e2e_bedrock_webrtc.py` (needs aiortc + `/tmp/bds-server.json`)
- Docs link check: harness script prints `problems: 0` (keep it that way)
