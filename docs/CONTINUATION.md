# CONTINUATION — resume log (read this first after any compaction)

Last updated: 2026-12-23.

**Resume point (current):**
- Rust suite: **73 unit tests**; latest recorded run 73/73 + `cargo clippy --all-targets` clean (2026-12-21).
  It cannot run on a Windows box without the MSVC linker (`link.exe`).
- Java: all **51** release-protocol rows in `profiles.json` bot-verified through real Crafty
  (`CRAFTY_BOT_PASS`); 21/21 representative matrix cycles.
- Bedrock: RakNet-era relay TESTED (BDS 1.21.44.01); a real signed-in NetherNet-era client joined on
  2026-12-21 (BDS 1.26.71.1); the fake-client session is still gated at BDS's `37` response, so that table row
  is PARTIAL.
- Crafty: `main` tracks **v4.11.2** (latest upstream release; 4.11.1 also trusted). Families A–D are indexed
  in [crafty/INDEX.md](crafty/INDEX.md) with the branch matrix in
  [crafty/BRANCH-STRATEGY.md](crafty/BRANCH-STRATEGY.md). All `compat/**` branches are frozen read-only
  references since 2026-12-23 ([LEGACY_BRANCHES.md](../LEGACY_BRANCHES.md)).
- Remaining: Bedrock NIC tails (UNVERIFIED), fake-client NetherNet (BDS-gated), online-mode live login
  (needs a real account), optional Crafty 5.x port. M9/M10 are complete and `v0.1.0` is released. Short
  handoff: [CONTINUE.md](../CONTINUE.md).

Dated entries below are a chronological log: later entries supersede earlier "in flight/uncommitted" notes,
and test counts inside a dated entry are as of that entry. If this file and the chat disagree, this file +
`docs/ARCHITECTURE.md` compatibility table win.

## Objective (unchanged)
Finish Front Door: shared Rust/Tokio process fronting many Minecraft servers in Crafty — sleeping status,
wake-on-join via real Crafty, hold + Transfer, idle auto-shutdown, Config-page switch/auto-enroll. Java first
(26.2→26.4 up, then 26.1→1.8 down), then Bedrock. Always use **real Crafty** as the manager (user directive) —
host/stub runs only where Crafty itself physically cannot (historical: pre-bot-sweep, before per-server JDK
selection in Crafty was used; the bot sweep now runs all eras through real Crafty via `java_selection`).

## Done and committed (do not redo)
- Java 21/21 era representatives live-verified (776–778 + 775→47); all 51 release-protocol rows in
  `profiles.json` verified (no `auto_generated:true` rows; 776–778 omit the key, serde-defaulted false)
  (776–778 + 21 matrix reps + 760 + 26 bot-sweep flips = 51; the 2026-12-15 sweep flipped the last candidates
  — see dated record below).
- Dynamic profiles (D-020): external `profiles.json`, protocol discovered by status ping, missing rows
  auto-created+persisted (`auto_generated`).
- Backend-faithful sleeping status: last-known backend JSON verbatim (MOTD/favicon/version/cap), only
  `players.online` forced to 0 (plus config `motd` override / filled `players.max` when absent). No Front Door
  pitch text anywhere.
- `public_bind` (D-022): bind listeners to one specific IP so public port can equal backend port
  (`<device IP>:P → localhost:P`).
- Enroll `port_mode="crafty"` (D-023): Crafty record port is authoritative for bind/local (and for public when
  `public_bind` is set); journal writes back same value; panel monitoring stays correct.
- `PORT_IN_USE` warning (D-024): bind AddrInUse → Rust 409 + `start_error` in admin status + ERROR log; Crafty
  handler maps to `FRONTDOOR_PORT_IN_USE` alert (`error_data` shown by existing template JS)
  + audit-log entry; GET detail persists the warning. Live-verified on occupied 8444 (Rust 409 → handler 409 →
    audit line → GET detail).
- Downloads pipelined in matrix batch (next jar prefetches during test); matrix runner self-cleans run dirs
  (shared jar cache `~/dev/mc-matrix/jars/`).
- Small-model docs: `AGENTS.md`, `docs/SMALL-MODEL-GUIDE.md`, `docs/PORTABLE-PROMPT.md` (generic reusable
  pack). Single-computer-first: Wyse is OPTIONAL; local rustup + sequenced tests are the documented path.
- Crafty patch (4 files incl. credits card: BOBCATNESTI + Muse Ember 1.1 at bottom of `/panel/credits`)
  deployed in isolated instance + repo patch regenerated. Credits verified in Edge.

## Bedrock state as of 2026-12-14 (HISTORICAL SNAPSHOT — current Bedrock status is in ARCHITECTURE.md, Bedrock track)
Slice 1 DONE + live-verified (commit `514e2bf`): dual transport status/ wake/discovery — RakNet UDP pong
(≤26.59) + NetherNet HTTP `GET /v1/join` (26.50+), auto-detected per backend (HTTP probe first, UDP fallback).
Slice 2 plumbing DONE (commit `cef892c`): SDP POST proxy + ICE candidate rewrite to per-session UDP relays
(`spawn_udp_relay`, DTLS/identity end-to-end) + unit tests (rewrite, relay echo, chunked decode). 59–60 unit
tests pass, clippy clean.

## Live test fixture (isolated Crafty on Wyse, `ssh wyse-muse`) — HISTORICAL 2026-12-14 snapshot

> Superseded by the 2026-12-16 from-scratch reinstall entry below. The IDs/ports here are the pre-reinstall
> fixture; verify before use.
- `BDS-Minimal` Crafty server id `787ec382-61c0-43e1-bdd5-14df752d7441` (recreated 2026-12-14; old `a16a5e9b…`
  deleted), BDS 1.26.66.1 (protocol 2225), dir `~/dev/crafty4-isolated/data/servers/787ec382-…/`, command
  currently `timeout 999999 ./bedrock_server` (wrapper did NOT cure startup flakiness; plain
  `./bedrock_server` also worked after Crafty restart. NOT `LD_LIBRARY_PATH=. …` — Crafty execs argv lists,
  that breaks; verified). Zip staged at `data/import/upload/` (Crafty *consumes* the upload archive on import
  — re-copy before recreating; `~/dev/crafty4-isolated/data/import/bedrock-server-1.26.66.1.zip` is the
  durable copy). Current `/tmp/bds-server.json` on Wyse holds the new id. `server.properties` has
  `online-mode=false` (verified as-shipped in this fixture; see SDP diagnosis below).
- Compose publishes: `127.0.0.1:19132:19132/udp` + `/tcp`, `127.0.0.1:25575:25575/tcp`, GC1 `25566`,
  test_by_user `25570->25565`, M8-era `25568/25569`, range `25600-25699/tcp`. Recreate loses the patch:
  re-copy 4 files from clone `~/dev/crafty-4-v4.11.1` + restart.
- Front Door dev instance: pid varies; config `/tmp/frontdoor-real.toml`, state
  `/tmp/frontdoor-real-state.json`, log `/tmp/frontdoor-real.log`, admin `172.17.0.1:26565` token
  `/tmp/frontdoor-admin-token.txt` (same value as Crafty `data/config/frontdoor-admin-token.txt`). Enroll:
  enabled, `public_bind="192.168.1.244"`, loopback_bind=false.
- `test2-user` backend (Crafty `c541be46…`, Java 1.16.4/754): record port **25575** = file `server-port=25575`
  = Front Door public `192.168.1.244:25575` → `localhost:25575`. User joins there.
- GC1 backend in dev instance is **disabled** (freed 25565 during test2 migration). `real-test` entry (458c…)
  is stale-broken: its server dir no longer exists on disk → startup ERROR log each restart, harmless; clean
  up by unregistering it via admin API when convenient.
- aiortc 1.17.2 installed user-local on Wyse (`python3 -m pip --user --break-system-packages`; pip
  bootstrapped via get-pip.py). Removal: `python3 -m pip uninstall --user aiortc` (+deps) or delete
  `~/.local/lib/python3.14/site-packages/{aiortc*,aioice*,av*,pylibsrtp*}`.

## Bedrock gotchas (learned live on BDS 1.21.44 / 1.26.66, 2026-12-14/15 — do not rediscover)

> Version-scoped notes: the BDS versions are named where known. Current Bedrock behavior and status live in
> ARCHITECTURE.md (Bedrock track).
- BDS 1.26.66 binds **TCP signaling only** (no UDP game socket): RakNet deprecated in 26.60 (wiki). UDP ping
  to it will always time out — use HTTP `GET /v1/join`. `server-portv6=0` is fine (binds `[::]` dual-stack).
- Journal + BDS: `loopback_bind=true` writes `server-ip=127.0.0.1` → BDS binds container loopback only →
  published port unreachable. Container BDS needs `loopback_bind=false`. (Our test cleanup strips
  `server-ip=`.)
- BDS startup under Crafty pipes is **flaky**: sometimes binds signaling in ~10s, sometimes stalls pre-bind
  for minutes (threads asleep, log file 0 bytes — note BDS file logger is block-buffered, empty log ≠ dead).
  Manual `docker exec` launches worked reliably. Test scripts retry start/stop cycles; keep retries, don't
  debug-loop forever.
- Mojang `networkId` = decimal u64 string (offline-wiki Bedrock/NetherNet articles). Dashed UUID → BDS
  `400 Expected /v1/join/{networkId}`.
- BDS SDP answers use **chunked** HTTP encoding; `http_exchange` decodes it (unit-tested).
- **SDP `37` anomaly (2026-12-14, direct evidence):** direct-to-BDS POST (bypassing Front Door) returns
  `200 Content-Length: 2 body=b'37'` for EVERY non-empty body tried — valid aiortc offers (UDP/TCP candidates,
  1–3 fingerprints, rtcp-mux, loopback candidates, single-channel, Chrome-shaped handcrafted), garbage text,
  and all `a=identity` envelope variants (dummy/JWT-dummy assertions, several domains). Endpoint staging
  proven: bad nid format → `400 Expected /v1/join/{networkId}`; nid `0` → `400 Invalid networkId`; empty body
  → `400 Missing SDP offer in request body`; any non-empty body → `200`
  + `37`. Fixture was already `online-mode=false` (identity hypothesis in that form dead). Binary strings
    (`/tmp/bds-strings.txt` on Wyse, 2.6M lines): BDS uses stock libwebrtc (`SdpOfferAnswerHandler`, trickle
    ICE) + JSON-RPC signaling service (`sendJsonRpcSignal` → `Async<ESessionError>` — `37` is very likely an
    ESessionError code returned as body with HTTP 200). Identity: `a=identity:` = base64 JSON envelope
    `{"idp":{"domain","protocol"},"assertion"}` (src-deps `NetherNet/src/IdentityAssertion.cpp`), checked
    against SDP fingerprint. Last fake-client shot in flight: properly self-signed ES384/RS256 JWT assertions
    (x5c + fingerprint claim, Bedrock-shaped claims). If still `37`, gate = Mojang-chain verification and/or
    signaling-service peer registration (fake nid not registered) → fake-client session proof impossible
    without a real signed-in Bedrock client; Front Door's transparent proxy remains correct by design for real
    clients. Do NOT claim session proof until BDS returns a real SDP answer (body starting `v=0`).
- Crafty command consumer can **wedge**: after external `pkill`s of a managed BDS process, start POSTs
  returned `{"status":"ok"}` + audit-log lines but nothing launched (no "Launching Server" log, no process).
  Fix that worked: `docker restart crafty4-isolated`, re-copy the 4 patch files from the clone, restart again;
  BDS then bound within 10s.
- BDS stdin matters: held-open stdin pipe stalls BDS pre-bind (10+ min); stdin `/dev/null` (EOF) or
  delayed-EOF `(sleep 20; cat) | …` binds in ~10–20s (container A/B test). Crafty's own pipe behavior is
  inconsistent (sometimes fast, sometimes never) — retry logic in tests is load-bearing; a clean Crafty
  restart also resets it.
- Wyse egress to minecraft.net/PyPI stalls intermittently (curl HTTP/2 INTERNAL_ERROR, 0-byte hangs).
  Workarounds that worked: laptop download
  + scp; `curl --http1.1`; pip retries. HEAD requests often succeed while GET bodies stall. **2026-12-14
    update:** curl (schannel on laptop, OpenSSL on Wyse) now gets connection-reset at first body byte from the
    Azure CDN (`bedrockdedicatedserver` → blob storage) on BOTH machines, while **Python urllib with a browser
    User-Agent downloads fine** (TLS-fingerprint throttling). Use a small Python downloader with Range-resume
    for BDS zips; verify Content-Length (1.21.44.01 = 57,830,534 bytes).

## Remaining plan as of 2026-12-14/15 (HISTORICAL)

> Historical log: items 1, 3, 4, 5 and 6 were resolved in later dated entries and the 2026-12-16 round below;
> item 2 remains gated (fake-client Bedrock); item 7 is partly done (Crafty compatibility branches) and partly
> open (M9/M10). The current resume point is at the top of this file.
1. **SDP diagnosis — DONE 2026-12-14:** BDS itself returns `200` + body `37` (ESessionError numeric) to *any*
   non-empty POST /v1/join/{nid} from an unauthenticated fake client — valid/garbage/ Chrome-shaped SDP, all
   identity-envelope and self-signed-JWT variants, all nids (evidence in Bedrock gotchas below). Front Door
   relayed it faithfully (200, relays=0); no proxy mangling found (chunked decoding unit-tested). No fix
   needed/possible client-side.
2. **WebRTC session proof — BLOCKED with evidence:** fake-client proof (`BEDROCK_WEBRTC_PASS`) requires a
   Mojang-signed identity assertion and/or signaling-service-registered networkId, which a fake client cannot
   mint. Front Door's transparent SDP+ICE relay is correct by design for real signed-in Bedrock clients (they
   generate their own offer/identity; FD only rewrites answer candidates to relays). Remaining proof = real
   Bedrock client/device run. Keep Bedrock table row PARTIAL with this evidence; do not claim session proof
   from mocks.
3. **Wrong-server guardrail — DONE + live-verified 2026-12-14 (uncommitted at the time; later committed as
   D-025):** `BackendHandle::crafty_running()` (5s cache, fail-open on unknown/stub) + `port_conflict_msg()`.
   Wired into: Java already-running relay refuse, pre-Transfer re-check, `run_wake` ready gating with 30s
   grace then PORT_IN_USE fail, Bedrock GET `/v1/join` live-proxy suppression, SDP POST refuse (503), RakNet
   OCR1 refuse. Bedrock wake readiness now polls Bedrock probe too. Live proof: `tests/e2e_decoy_guardrail.py`
   → `DECOY_GUARDRAIL_PASS` (fake squatter answered probes only; player got PORT_IN_USE disconnect; 0 relayed
   bytes; GC1 stopped in Crafty throughout). Docs: D-025 to write at commit time (now documented in
   `docs/DECISIONS.md`). NOTE: full-suite `auto_register_allocates...` unit test flaked once under parallel
   load (passes standalone) — pre-existing `free_port()` bind race, harden during audit if it recurs.
4. **RakNet-era relay — CODE DONE 2026-12-14, live debugging:** new `src/raknet.rs` terminate+originate proxy
   (67 unit tests pass, clippy clean). Listener in `run_bedrock_udp`. First live run: fake client ↔ FD
   handshake OK, wake+discovery OK, but FD→BDS originate stalled at OCR2. Root cause found via the PyPI
   `raknet` library (known-good client, installed user-local on Wyse; removal: `pip uninstall --user raknet`)
   + in-container AF_PACKET captures: **Bedrock's RakNet fork deviates from stock SL3** — OCR1 =
   `[05][magic][proto=11][all-zero padding to MTU]` (no addr/mtu/guid fields; BDS derives negotiated MTU from
   packet size: Reply1 mtu = min(len+28, 1400); wrong proto byte → `0x19` IncompatibleProtocolVersion
   `[19][expected=11][magic]`); OCR2 = `[07][magic16][addr][mtu BE][guid BE]` (34 bytes; magic INCLUDED,
   unlike stock SL3); SystemAddress IPv4 bytes are **bitwise-inverted** (~127.0.0.1 = `80 ff ff fe`), port BE;
   OCR2/NIC address slots carry the **server** address (as the connecting side knows it), internal slots
   mostly `04 ffffffff 0000` (=0.0.0.0:0 inverted); post-Reply2 the client sends a reliable
   **ConnectionRequest (0x09)** `[09][guid][time][00]` then NIC (0x13) reliable-ordered; datagram byte0 = 0x84
   in the lib (ours 0x80 at that point; later aligned to 0x84); ACK format confirmed
   `[C0][count u16 BE][01|00 records u24LE]`. Fixture: `BDS-Old-RakNet` `b843dc26-8007-407e-a285-a41be0c2fad2`
   in isolated Crafty, BDS 1.21.44.01 protocol **748**, properties online-mode=false, port 19132 (published
   UDP). **LIVE PASS 2026-12-14:** `BEDROCK_RAKNET_PASS` — fake fork-format client → FD → BDS, NetworkSettings
   (0x8F) relayed back. Extra fork details learned: ACK kinds swapped vs stock SL3 (0x01=single, 0x00=range);
   pre-NetworkSettings Bedrock batches are **uncompressed** (FE+varint-len+packet; compressed batch →
   DisconnectPacket reason 98); fake client must auto-Pong ConnectedPing; Reply2 =
   `[08][magic][guid][clientAddr fork][mtu] [00]`; Accepted = `[10][external][0000][internalx20][time][guid]`
   (166 B); NIC = 164 B with 20 internal slots; data datagram byte 0x84. FD builders/parsers aligned; 69 unit
   tests pass. Remaining check: lib client → FD connect-only (validates FD-as-server Reply2/Accepted against
   known-good client) — completed in the final audit sequence below (`LIBCLIENT_FD_PASS`, throwaway harness).
5. **Cleanup — DONE 2026-12-14:** stale `real-test` Front Door entry removed (admin unregister fails with 500
   when the server dir is missing — journal restore cannot run; removed via state-file edit + journal file
   deletion instead, verified clean startup; possible FD follow-up: tolerate missing dir on unregister).
   Handler auto-enroll now syncs Crafty's record port to the allocated bind port (`_sync_record_port`,
   best-effort/no-op in crafty mode) — live-verified on test3 (record 25565 → 25600, audit-logged). **Final
   audit sequence COMPLETED 2026-12-14:** dynamic sweep + cross-validation all PASS (decoy guardrail, GC1 776
   cycle, Bedrock slice-1, RakNet live, lib-client→FD; 69 unit tests, clippy clean); static audit (independent
   subagent pass) findings C1–C14/S1–S10 fixed (ACK expansion cap, session caps/reaping, client-liveness
   split, transfer-intent guardrail, OCR2 guardrail+wake, demux timeouts, split/ordering caps, unacked cap,
   chunked-overflow guard, probe identity gating, ready-streak, SDP grace window — the last from a slice-1
   false-refusal on Crafty status lag seen live).
6. **Bot-player sweep (checkpoint written 2026-12-15; completion is recorded later in this same item):** Full
   in-world bot (`tests/e2e_bot_client.py` + `tools/bot_profiles.json` from `tools/gen_bot_profiles.py`;
   `tools/crafty_bot_run.py` = per-version Crafty create/import → java_selection patch → provision → FD+bot →
   idle-stop assert → DELETE server+dir; restart-retry on Crafty wedge). User directive: sweep through REAL
   Crafty (no stub). Era fixes applied
   + smoke-verified via Crafty: settings-after-join (LOGIN-state race), signed chat 759–765 (generic md-layout
     encoder; chat_command ≥766), particleStatus field ≥768, teleport accept position echo ≥777 + id-first
     teleport parse ≥777 + movement gated on confirm, status-only (fly) movement default ≥777, keepalive echo
     with SERVERBOUND id (config+play — was the 755/756 "packet 33" killer), generator borrowing bug fixed
     (`max(lower)`; appends unsorted), jar reports for ≥1.20.5 (packets.json provider absent pre-1.20; md
     exact/sibling for older; 753/754 borrow 751). Smoke PASS via Crafty: 753, 754, 755, 756, 757, 758, 759,
     761, 764, 766, 767, 768, 774, 775, 776, 777 (fly), 47. **Full 51-version Crafty batch COMPLETE
     2026-12-15: 51/51 PASS** (only initial failure 760, bot-side; fixed + live-rerun PASS). All 51
     `profiles.json` rows now with no `auto_generated:true` rows (26 flipped on bot PASS). Runner reworked per
     directives below: stop-and-reuse SAME world + parallel slots (heap-budget gated, per-slot ports, 20s
     start stagger — Crafty consumer wedges on simultaneous starts; parallel workers never restart the
     container). Parallel proof: 760+47 concurrently PASS in 86s wall (vs 697s sequential), RAM flat.
     Optimization pass DONE + built/tested (70 unit tests pass, clippy clean after mut fix): TCP_NODELAY
     (accept/relay/probe/Bedrock TCP), BufReader preamble+probe reads, Crafty connect_timeout 5s + zero-copy
     JSON parse; 776 live smoke PASS (wall delta noise-level — wins are structural). Patch minimization DONE +
     live-deployed: templates 107→22 added lines (JS served at `GET .../front-door/script.js` from new-file
     handler), credits 57→29, pristine apply+compile OK, panel/enroll-path verified; `crafty-patch/reapply.py`
     anchor+git reapply verified byte-identical & idempotent. Unregister missing-dir tolerance fixed
     (`restore_allowing_missing`, strict elsewhere) + regression test. **Audit sequence checkpoint 2026-12-15
     (pre-reboot; completed later in this item):** Static subagent DONE (no criticals; 3 High/3 Med/ ~16 Low —
     full report in chat history; fixes applied locally for H1 stale-Ready-wake, H2 demux inline probes, H3
     split/ordering byte caps, M1 signaling deadline, M2 discovery commit gating, M3 fresh- fetch coalescing,
     L1/L6/L8/L9/L14/L15 + tooling). Wiki subagent DONE (ZIM offline file): confirmed fixes applied locally —
     RakNet split header ZIM order (count u32be, id u16be, index u32be; was silently dropped by BDS),
     disconnect 0x15 + accept 0x19, ConnectedPong 17B, OCR1 protocol-byte validation + MTU=len+28, 764
     config-disconnect JSON (NBT only ≥765), hold keep-alive payload-echo validation + 20s silence kick,
     transfer-intent asleep pre-check (wake + Login Disconnect), probe_protocol −1, sleeping Bedrock
     level/gamemode/UID fidelity, bot 777 teleport velocity offset fix. **Audit COMPLETE 2026-12-15:** all
     fixes scp'd + built (70 unit tests pass, clippy clean), dynamic regressions PASS (RakNet e2e, parallel
     bot spots 776/47/764/777 incl. reuse paths, decoy guardrail), cross-validation clean. Deferred lesser
     findings (documented, no live impact): L2 stopping-wait accounting, L3 task-await on restart, L4
     admin-port recheck on register, L5 admin deadline vs mutation time, L7 registry key/id validation, L10
     chunked raw-probe parsing, L11 UDP media relay client pinning, L12 trusted-endpoint read caps, L13 RSA
     gen spawn_blocking + Mojang throttle, L16 lock-poison recovery. **INSTALL.md DONE** (incl. §14
     patch-repair manual) → detailed INSTALL guide **including a super-detailed patch repair/port guide**
     (user directive 2026-12-15: keeping FUTURE ports easy is the priority agenda; finish line = through
     INSTALL.md). Crafty backport to older 4.x is OPTIONAL after that. **Bedrock RakNet full-login bot**
     (`tests/e2e_bedrock_login_bot.py`): codec SOLVED (Bedrock algo byte 0=zlib; batch = type byte + zlib;
     robust receive) and JWT per BDS packet-statistics). **PARKED 2026-12-15 (post-reboot conclusion):** md42
     Login framing ([i32BE protocol][varint tokens: identity+client LittleStrings], NO trailing fields —
     minecraft-data bedrock 1.21.42) LIVE-PROVEN to dispatch (incl. 23KB image-skin Login reassembled by BDS
     through FD splits — ZIM split fix validated under load both directions). RequestNetworkSettings
     ClientNetworkVersion is i32 BE (=748 = BDS protocol; BE747 → outdatedClient). Remaining blocker: BDS
     1.21.44 rejects EVERY self-signed offline chain variant with `disconnectionScreen.notAuthenticated`
     (claim sets ×3, skin minimal/full/image, pubkey SPKI/raw-point, x5c SPKI/X.509-cert — all dispatched
     cleanly, all rejected at chain validation; no PlayStatus success ever observed — earlier "LOGIN_SUCCESS"
     reads were varint-misreads of BE i32 status 1/2). Likely BDS chain policy requiring Xbox-signed chain
     even offline — NOT an FD defect (transparent relay; real clients unaffected). Bot defaults = md42 layout;
     variants behind BOT_CHAIN_VARIANT / BOT_SKIN_VARIANT / BOT_PUBKEY_FMT / BOT_X5C / BOT_LOGIN_PROTO_MODE
     envs. Resume only with a new hypothesis (e.g. 3-token chain, ServerToClientHandshake encryption
     expectation). Scan scripts: /tmp/login-scan*.sh + /tmp/scan*.out on Wyse; md 1.21.42 cached at
     /tmp/bedrock-1.21.42-protocol.json. NetherNet bot blocked (37 gate). Waker rule: every long task gets
     hard timeouts + line-buffered progress/heartbeat logs (user directive after a silent 3h44m hang). Runner
     directive (user, 2026-12-15): stop-and-reuse test servers — change `crafty_bot_run.py` to create once per
     version, STOP after tests, reuse on reruns with the SAME world/server dir (no re-import, no world
     regeneration, no delete/download/recreate cycle; user directive: no time for import+generate every run).
     Parallel directive (user): runner must support multiple concurrent test servers gated by RAM overhead —
     Wyse measured ~3.3–3.4 GiB total / ~2.4 GiB available; heap-budget scheduler (sum of mem_max ≤ ~1.5 GiB,
     never two 1G-heap together; tool bound `--parallel` 1–8, concurrency limited by the RAM budget not a
     fixed slot cap) + free-RAM gate before each start; per-slot ports (local inside 25600-25699 publish
     range, public ≥26057 stepping) since one Crafty container = one netns. Applies from the 760 rerun onward,
     current batch finishes as-is. All 51 jars pre-downloaded to `~/dev/mc-matrix/jars/` (51/51 sha1 OK). 760
     encoder fix done locally (`previousMessages`/`lastRejectedMessage` fields) + regression test
     `tests/test_bot_chat_encode.py`; live rerun PASS (parallel proof).
7. **Then (optional, after INSTALL.md finish line):** Crafty patch backport to older 4.x (per-version
   live-tested), M9 hardening/load, M10 packaging/release. The patch repair/port guide (step 6 above) is the
   required future-port insurance; backport itself is discretionary.

## Final audit sequence (process rule for any release/final commit)
1. **Dynamic search:** functional/integration/error/boundary/perf/security/ regression tests; fix confirmed
   bugs; repeat until clean.
2. **Static search:** line-by-line + file-by-file review of owned code;
   references/deps/interfaces/config/control-flow/security; fix; repeat.
3. **Cross-validation:** dynamic search again after static fixes; repeat cycle if needed; straight-line
   dynamic path checked separately.
4. **Git:** only when all clean — review diff, commit, push.

## 2026-12-16 hardening round (wiki + triple-check audits, all fixes verified)
- **Wiki-vs-code audit** (local ZIM): 0 Critical/High. All new Rust fixes re-compared against the wiki (RakNet
  OCR1 byte/disconnect 0x15, hasJoined name field, Keep Alive echo rule, `online-mode` default true — all
  align). **Two Mediums deferred — need wire captures, do not blind-fix:** (a) RakNet sequenced-reliability
  framing (rel 1/4/7 channel byte vs wiki "ordered or sequenced" grouping; wire 5/6/7→0/2/3 mapping) — capture
  a rel-1/4 frame from BDS or the go-raknet reference first; (b) ConnectionRequestAccepted/NIC tail fields
  (wiki says timestamps, code writes time+guid — sizes match, BDS/lib-client interop passes; byte-diff a
  BDS-generated Accepted/NIC against the CR to decide). **Resolution (2026-12-21):** (a) was resolved from
  crafted-frame probes (see the RakNet capture/M1 entry below); for (b), the Accepted tails were corrected
  from a BDS capture and the NIC tails remain UNVERIFIED (BDS never emits a NIC).
- **Rust triple-check:** 0 Critical/High. Fixed M1 (audit finding: supervisor port checks now IP-aware), M2
  (Bedrock TCP bind failure fails startup loudly), M3 (NetherNet dials `effective_local_udp_port`), Lows
  A/C/D/E/F/I/J/K/L/N/O/G. Deferred Lows: B (OCR cache-only answering), H (atomic-write tmp cleanup on error
  paths), P (`server_dir` normalization), Q (supervisor lock across registry IO). Deferred audit
  L2/L3/L4/L5/L7/L10/L11/L12/L13/L16 re-confirmed still present and accurately described above.
- **Python triple-check:** 0 Critical. Fixed reapply H1/H2 guard collisions (+ atomic writes, credits-file
  skip), matrix timeout process-group kill, SIGTERM cleanup handlers in all drills, lazy creds in
  crafty_bot_run (`--help` works off-box now), setup-failure cleanup, extract/profile cache validation +
  unverified-append refusal, gen_all cap removal, absolute download/read deadlines, bot/fake-client oracle
  asserts.
- **Docs triple-verified** (scripted links/counts/stale sweep + two read-through passes): 0 broken links;
  INSTALL rewritten patch-first; screenshot guide added (Edge captures, no credentials).
- **Verification (checkpoint count; the coupled-shutdown test below took it to 71):** cargo test 70/70 +
  clippy clean + build on Wyse; `BEDROCK_RAKNET_PASS`, `DECOY_GUARDRAIL_PASS`, bot spots 776/47/764/777
  `CRAFTY_BOT_PASS` on the new binary; reapply functional tests 8/8 (scratch harness, not committed) + H1/H2
  partial-heal retests PASS on pristine scratch.
- **From-scratch reinstall proven 2026-12-16:** old isolated Crafty deleted (backup tarball kept on Wyse at
  `~/dev/crafty4-isolated-backup-20261216.tar.gz`), then fresh clone → `git checkout v4.11.1` → `git apply`
  patch → docker build → compose deploy (healthy ~78s, first-boot `default-creds.txt`) → API-created 26.2
  server → provisioner → FD seed config → switch flip (`available:true`) → fake-client `E2E_PASS`
  (wake/hold/Transfer/relay) → idle-stop. INSTALL §3 gained the docker-build/compose/first-boot steps from
  this run (they were missing). Old audit clones also deleted.
- **Coupled shutdown (2026-12-16, user request):** new `[crafty] exit_when_unreachable_secs` (default 0 =
  disabled). When >0, a monitor polls `GET /api/v2/crafty/check/` every 5s and cleanly exits Front Door (code
  0, same path as SIGTERM) after continuous unreachability past the threshold — paired with
  `Restart=on-failure` it stays down with Crafty. Live-tested on the scratch stack (20s): container stop → FD
  exit with countdown logs → container start → FD restart healthy, `available:true`. Scratch FD now runs as a
  **user systemd unit** (`systemctl --user status frontdoor`, linger on; no passwordless sudo on Wyse for a
  system unit). 71 unit tests pass (new threshold test).
- **Housekeeping:** a zombie `bedrock_server` from 2026-12-15 (Crafty reported BDS-Minimal stopped while the
  process lived on) was found by the bot-runner refusal, killed, and BDS-Minimal properly stopped via the
  Crafty API. The bedrock-user-test Front Door instance was relaunched on the new binary (sleeping entry shows
  protocol 0 until BDS-Minimal is next started through Crafty/discovery commits).

## 2026-12-16 six-agent reconciliation (triple doc check + patch + wiki + quantitative)

Six parallel read-only sub-agents (3 identical doc triple-checks, patch minimization/future-proofing,
code-vs-local-wiki, quantitative claims), then one reconciled fix pass. Results: docs grade B/B/A- (no
Criticals; headline numbers all re-measured correct: 71 tests, 51 profiles/0 `auto_generated:true`, patch 571
= 65 volatile/506 immune — patch is at its design floor, do NOT shrink further); code-vs-wiki 0 Critical/High.

- **Docs (87 asserted replacements):** `bind_port_hint` rule corrected (required in crafty +
  allocate-loopback, ignored only allocate+Docker); D-023/D-018 qualified; ARCH record-`path` fallback, `[]`
  snapshot, garbled `players.online` sentence; ENVIRONMENT/CONTINUATION fixture sections bannered as
  pre-2026-12-16-reinstall snapshots; INSTALL §4 gained the missing `useradd`/`chown`/token-ownership steps,
  §6 Bedrock workaround corrected for registry-only auto-enrolls, §9 Bedrock = manual, §14.7 rollback =
  enrollments stay recorded-but-disabled; "overcommit impossible" softened in AGENTS/SMALL/UPDATING
  (MemAvailable fails open); `LIBCLIENT_FD_PASS` caveated as throwaway harness; stale dated headers
  (ENVIRONMENT/MILESTONES/CRAFTY-API/WIKI-RESEARCH) bumped; SMALL recipes 2–4 JDK/`--force` fixes; backup list
  += last-seen caches.
- **Patch hardening (`reapply.py`, zero patch-line changes except one JS comment correction):** symbol probe
  widened (base-handler `finish_json`/`get_remote_ip`, `load_and_validate`, servers/management/ server-perms
  controller methods, `EnumPermissionsServer`, 2 template keys) and `verify()` now asserts
  script-route-before-generic order. Both proven on a pristine v4.11.1 worktree: first apply OK, idempotent
  re-run OK, deliberately swapped tuples → loud FAILED verification rc=1. (Caught live: first probe draft used
  a template key that only exists in the *patched* tree; pristine uses `['server_stats']['server_type']`.)
- **Code (wiki Lows):** ping-only status clients answered (Pong echo);
  RakNet Unconnected Ping `0x02` answered like `0x01`; config-hold
  keep-alive tracks outstanding ids with send times (no false-kick on
  >10s-late echoes); IPv4-mapped IPv6 RakNet addresses encode as IPv4;
  ACK-kind comment now matches wiki. **Still open (as of this entry):**
  native-IPv6 RakNet `Address` 29-byte wiki layout (Medium — needs an IPv6
  capture before implementing; IPv4 paths unaffected), plus M1/M2 from the
  wiki audit. **Resolution (2026-12-21):** the native-IPv6 `Address` layout
  and RakNet M1 were resolved from captures/probes; the Accepted tails were
  corrected; the NIC tails remain UNVERIFIED (see the RakNet capture/M1
  entry below).
- **Verification:** `cargo test` 71/71 + clippy clean on Wyse; live on scratch stack: `PINGONLY_PASS` (normal
  + ping-only) and fake-client `E2E_PASS` (35.3s, keepalives echoed through hold, Transfer, relay
  `[1,12,14,4]`); link check 0 broken.

## 2026-12-21 Bedrock 26.71 test (real client through Front Door)

- BDS **1.26.71.1** set up directly on the Wyse (`~/bd-test`, props server-port 19136 after the journal,
  online-mode=false, flat-ish light settings), Front Door Bedrock listener public UDP+TCP **19134**
  (`public_bind` = LAN IP) → local 19136.
- **Finding:** 26.71 answers `GET /v1/join` `200 application/json` with an EMPTY body (1.26.66 returned the
  JSON object the wiki documents). Front Door's strict probe treated the backend as dead and refused the
  Bedrock SDP handshake with 503.
- **Fix (committed):** `nethernet_join_http` shared helper + `nethernet_capability_ok`;
  `probe_nethernet_raw`/`probe_bedrock` treat empty-body 2xx+JSON as alive, synthesizing status from cached
  identity. `update_bedrock_discovery` keeps only non-empty/positive fields, so trusted discovery is never
  overwritten with zeros. New unit test `empty_join_body_is_capability_only` (72 tests pass, clippy clean).
- **Real join PASS:** user's Bedrock 26.71 client → `192.168.1.244:19134` → BDS logged
  `Player Spawned: Bobcatnesti`; FD logged `bedrock SDP relay established relays=2`. First end-to-end
  NetherNet session through Front Door.
- Config gotcha for direct-BDS tests: with `loopback_bind=true`, `bind_port` must equal `local_port`, and
  `local_udp_port` must match the BDS `server-port` the journal writes (they are one port for BDS UDP game +
  TCP signaling).

## 2026-12-21 audit verification round (subagent reports reconciled)

Independent Verification Auditor re-ran the baseline (72/72, clippy `-D warnings` clean) and adjudicated the
three wave-1 reports. Fixes applied after its verdict:

- **Login Start cap 512 → 32 KiB** (`listener.rs`): real 1.19/1.19.2 clients send an RSA signature block (~600
  B); the handshake read was already 1024 B.
- **Dead Bedrock worker noticed** (`supervisor.rs prune_finished`): a finished `udp_task` now prunes the
  runtime, logs its result and records `start_error` instead of silently reporting `listening:true`.
- **Server-list ping bounded** (`backend.rs`): `crafty_running_quick()` (2 s timeout, fail open) so a hung
  Crafty cannot stall a ping for 30 s.
- **Sleeping status drops `players.sample`** (`status.rs`) when forcing online 0 (running-empty servers omit
  it; avoids leaking names).
- **Pong MOTD truncated on a UTF-8 char boundary** (`bedrock.rs`).
- **`reapply.py`**: credits card no longer gates the idempotent fast path or post-apply verification (cosmetic
  policy made consistent); docstring notes missing/unparseable version.json warns+proceeds (fixtures).
- Verified-correct refutations kept out of the code: `server-port` 65535 is legal; the foreign-squatter
  negative-cache idea would weaken the D-025 refusal; legacy-registry hardcodes need a migration, not removal.

`cargo test` 72/72 + clippy clean after the changes (Wyse, 2026-12-21; later fixes brought the suite to 73 —
see the resume point at the top).

## 2026-12-21 IPv6 join attempt (real phone client)

IPv4 join via Front Door works (Bedrock 26.71 client, BDS 1.26.71.1). IPv6 could NOT be verified: Front Door
bound the host's global IPv6 (`2001:...`) and answered TCP/UDP probes from the host itself, but the phone
client failed before reaching Front Door (`Terracotta` / InitialConnection-149) for both the LAN IPv6 and the
Tailscale IPv6 entry; the dev laptop has no global IPv6 either. Conclusion recorded in INSTALL §16: IPv6 is
implemented but UNVERIFIED with a real client; IPv4 is the tested path. Dual-stack bind (`public_bind = "::"`)
does let one listener serve both families, and the IPv4-mapped-address relay regression found during this test
was fixed (commit `801fef6`).

## 2026-12-21 Crafty compatibility round (branch scheme, porting KB, 4.11.2 baseline)

- Upstream Crafty **v4.11.2** was released 2026-12-16; `main` now tracks it and
  `crafty-patch/version-manifest.json` pins baseline **4.11.2** (trusted: 4.11.1
  + 4.11.2). The patched v4.11.2 image boot smoke PASSED (container healthy, `GET /api/v2/crafty/check/` OK,
    unauthenticated front-door route 403, clean container log).
- **74 v4 tags swept:** apply+verify passes on all 70 supported tags; the 4 pre-release 4.0.0 alphas lack
  `BaseApiHandler` and are unsupported. Families: A 4.10.0–4.11.2 (git-apply), B 4.4.0–4.9.x (anchor-legacy),
  C 4.1.x–4.3.x (anchor-legacy + shims), D 4.0.0-beta–4.0.22 (anchor-legacy + save hook).
- **Branches renamed 2026-12-21** from `backport/crafty-older-4x` and `compat/family-*` to the
  `compat/crafty-<range>` scheme: umbrella `compat/crafty-4.x`, plus `compat/crafty-4.10-4.11`, `4.4-4.9`,
  `4.1-4.3`, `4.0`; documentation KB on `docs/crafty-kb`. Matrix:
  [crafty/BRANCH-STRATEGY.md](crafty/BRANCH-STRATEGY.md).
- **Compatibility docs created:** [crafty/INDEX.md](crafty/INDEX.md), per-family `OVERVIEW.md` +
  `SOURCE-MAPPING.md` under `crafty/versions/`,
  [crafty/compatibility/FEATURE-PARITY.md](crafty/compatibility/FEATURE-PARITY.md),
  `crafty/releases/RELEASE-INVENTORY.md`, and the `crafty/porting/` knowledge base (PORTING-GUIDE,
  PORTING-CHECKLIST, PATCH-CONFLICTS, FORWARD-PORTING, PORT-RECORD template).
- **Live §14.6 evidence recorded 2026-12-21:** family A on v4.11.2 (flip on → auto-enroll → flip off →
  properties restored byte-identical → audit entries both ways), family B on v4.9.0 (restore semantically
  exact but not byte-exact: a trailing newline is added), family C on v4.3.2 (byte-identical restore;
  old-schema role/key fallbacks were needed in the provisioner). Family D: patch applies, but the 4.0.x image
  build fails on upstream-era requirements against the current base image (not a patch defect). Evidence
  levels stay as recorded in FEATURE-PARITY.md / BACKPORT.md — never upgrade one.
- **Patch size:** 590 added lines (2026-12-21; 571 after the 2026-12-15 minimization, then +19 across the
  security/hardening batches: CSRF defense-in-depth, admin-token-file permission refusal, SDP/IPv6 relay
  fixes, RakNet demux/session-inbox caps).

## 2026-12-21 RakNet capture corrections and M1 resolution

- **Capture-derived (BDS 1.21.44.01 socket capture, commit `260247f`):** native IPv6 `Address` is 29 bytes
  (sockaddr_in6 layout; the old 19-byte inverted form was wrong), now covered by a golden-byte test;
  ConnectionRequestAccepted tails are request-time echo + RakNet uptime ms (same 166-byte size, so interop was
  unaffected); NewIncomingConnection tails follow the wiki but remain UNVERIFIED (BDS never emits a NIC).
- **M1 resolved** from crafted-frame probes with exact pong echoes (commit `f7a7eca`): reliable-header lengths
  per class are 0→0, 1→7, 2→3, 3→7, 4→10, 5→0, 6→0, 7→4 bytes; the codec tables were corrected accordingly.
  Details in D-026.
- The suite was 73 tests with clippy clean at these commits.

## Key commands
- Unit tests (Linux host, e.g. Wyse):
  `export PATH="$HOME/.cargo/bin:$PATH"; cd ~/dev/custom-crafty && cargo test && cargo clippy --all-targets && cargo build`
  (73 tests in the suite. Windows: rustup user-local per the guide, plus the Visual Studio C++ build tools for
  `link.exe`; without the linker the build stops at link time.)
- One Java version live:
  `python3 tools/matrix_run.py --version X --protocol N --java ~/dev/mc-matrix/jdks/jdk<era>/bin/java` (era =
  8/17/21/25 per the SMALL-MODEL-GUIDE era table)
- Bedrock slice-1 live test: `/tmp/bds-crafty-test.py` on Wyse (temp script; recreate from repo history/docs
  if gone — flow documented in ENVIRONMENT.md)
- Bedrock WebRTC: `python3 tests/e2e_bedrock_webrtc.py` (needs aiortc + `/tmp/bds-server.json`)
- Docs link check (2026-12-21, every Markdown file in the repo): after the documentation refresh below, **0
  relative links are unresolved** on every branch. The former 8 links under `docs/crafty/*` pointed at
  `crafty-patch/BACKPORT.md`, which exists only on the compatibility branches; they are now plain-text branch
  pointers. No checker is committed in this repo.

## 2026-12-21 Repository-wide documentation refresh + small-model simulation

- **Scope:** every tracked Markdown file (35 on `main`: AGENTS, CONTINUE, README, crafty-patch README,
  references, and 31 under `docs/`). No PDF/TeX/MDX technical papers exist; the architecture, API, research
  and compatibility documents are this project's technical papers and were included. Markdown dependents were
  fixed too: `crafty-patch/version-manifest.json` (family A note: template exposes `server_type`) and
  `docs/crafty/releases/gen_release_inventory.py` (retired branch name).
- **Result:** 35/35 updated and verified; 4 logical commits on `docs/complete-documentation-refresh`,
  fast-forwarded to `main` (no history rewrite). Every relative link resolves (script check). Headline facts
  reconciled: 73-test suite (static attribute count matches the recorded 73/73 run), Crafty baseline 4.11.2
  (4.11.1 trusted), 51 protocol rows / 0 `auto_generated`, 590-line patch, 26 decisions.
- **Branch propagation (docs-only commits, implementation untouched):** `compat/crafty-4.x` 652700a,
  `compat/crafty-4.4-4.9` 4cdf1c7, `compat/crafty-4.1-4.3` 154ce97, `compat/crafty-4.0` 77dafe7,
  `compat/crafty-4.10-4.11` a749576. (`docs/crafty-kb` was synced (`bdd8294`) and then retired: its knowledge
  base is consolidated on `main`.) Each kept its own `crafty-patch/BACKPORT.md`; `src/` verified identical to
  `main`.
- **Small-model simulation (persona, not a measured model run):** a literal 4B-class reader walked the
  version-bump, forward-port and protocol-row recipes. Found traps: copied example tags, a hardcoded old base
  tag, undefined porting branch, `/tmp`+`python3` assumptions on Windows, "update the pin" without
  current-vs-history guidance, and `git push` with no branch. Fixed in `docs/SMALL-MODEL-GUIDE.md`
  (literal-reader rules, Recipe 6 version bump, exact port check, exact Recipe 4/5 targets) and
  `docs/crafty/porting/FORWARD-PORTING.md` (`TAG`/`BASE_TAG`, branch creation, POSIX/Windows note, push
  target). Re-run: each scenario now completes or stops safely.
- **Blocker:** `cargo test` cannot run in the Windows workspace (no MSVC `link.exe`); no run was claimed.
  Everything else verified from source, git and the local wiki archive.

## 2026-12-21 M9 load test + M10 packaging, audits and rollback drill

- **Real suite on the Wyse** (`ssh wyse-muse`, fresh clone of `main`): `cargo test` **73 passed**,
  `cargo clippy --all-targets` clean, and after the formatting commit `cargo fmt --check` clean. First actual
  run recorded in this log since the Windows workspace cannot link (no MSVC `link.exe`).
- **M9 load test** (`tools/load_test.py`, mock-only status sweep per D-006, release binary, acceptance: 0
  errors, p99 < 500 ms, RSS < 256 MB, fd bounded and returned, no ERROR log): 8 backends/64 concurrency/1,600
  requests -> `LOAD_PASS` (2,844 req/s, p99 42.9 ms, RSS peak 9.7 MB, fd 67 -> 17); 16/128/6,400 ->
  `LOAD_PASS` (2,791 req/s, p99 89.7 ms, RSS 11.4 MB, fd 128 -> 25); 16/256/6,400 -> `LOAD_PASS` (2,663 req/s,
  p99 88.2 ms, RSS 11.1 MB, fd 124 -> 25). Throughput is client-bound (single Python client), a floor not a
  ceiling. Scope limit: status path only; relay/hold under real players is not load-tested.
- **M10 packaging:** root `Dockerfile` (multi-stage, non-root uid 10001) and `packaging/release.sh` (tarball +
  `SHA256SUMS` + `BUILD-INFO.txt`). Built on the Wyse: `frontdoor-v0.1.0-x86_64.tar.gz` (SHA-256 `83f7da6d…`)
  and image `frontdoor:0.1.0`. Container smoke: service listening, status ping `26.2 / protocol 776`, players
  `0/20`, no log errors (`CONTAINER_SMOKE_PASS`).
- **M10 audits:** `cargo fmt --check` was failing on 12 files -> formatted (345 insertions / 179 deletions, no
  behavior change) and the suite re-ran 73/73 + clippy clean. `cargo audit` is not installed, so advisories
  were not re-scanned.
- **M10 rollback drill:** `packaging/rollback_drill.py` with the current binary and a real older build
  (`fe38a93`, built in a worktree): new -> old -> new on one state directory, `ROLLBACK_DRILL_PASS`, 1 backend
  preserved, every phase served status and logged no ERROR.
- **GitHub Actions:** `.github/workflows/release.yml` was written (test, tarball, image, tag release) but the
  push was rejected: the OAuth token lacks the `workflow` scope. The file is parked outside the repo until
  `gh auth refresh -h github.com -s workflow` is run. Everything above was executed on the Wyse instead.

## 2026-12-21 Master prompt: permanent Markdown formatting standards

- `docs/PORTABLE-PROMPT.md` (the master prompt pack) gained a "DOCUMENTATION FORMATTING (permanent, every
  agent AND subagent)" section inside the copy-paste master prompt, plus a formatting hard rule in its
  AGENTS.md template. It records line-length targets (100-120 prose, 150 warning, 200 table-row warning),
  heading/list/table/code/visual rules, the no-mechanical-wrap rule, the validation checklist and permanence
  across primary agents, subagents, new and existing documents.
- Root `AGENTS.md` points at those standards from its documentation maintenance rules instead of duplicating
  them.

## 2026-12-21 Master-prompt formatting standards applied repo-wide

- Prose re-wrapped to the 100-120 target (110 columns) across all 36 tracked Markdown files. Every re-wrap
  passed a non-whitespace content-identity guard; tables, code fences and inline code were left intact (0 split
  code spans).
- Oversized table rows: **103 → 0**. The four SOURCE-MAPPING tables (52 rows) became per-purpose subsections,
  independently verified cell-by-cell (0 missing). ARCHITECTURE risk/compatibility evidence moved below
  compact matrices; FORWARD-PORTING effort/volatility tables split into metrics + notes; UPDATING
  troubleshooting became symptom subsections; INSTALL requirements, config reference, ports and
  troubleshooting were restructured with every original cell's content verified present.
- Long `docker cp` commands use backslash continuations (token-identical, `shlex`-verified); the worst inline
  JSON/command strings were fenced.
- Remaining lines over 150 characters are exact inline error messages or code literals, which the standards
  explicitly allow.
- 0 broken relative links.

## 2026-12-23 Legacy Crafty compatibility branches frozen (read-only)

- All five `compat/**` branches (`4.x` umbrella, `4.10-4.11`, `4.4-4.9`, `4.1-4.3`, `4.0`) are now protected by
  the active GitHub repository ruleset **Legacy compat branches (read-only)** (id `30300486`): restrict
  updates, restrict deletions, block force pushes, no bypass actors. `main` is excluded.
- Verified through the GitHub rules API: each `compat/**` branch reports `update, deletion, non_fast_forward`;
  `main` reports no rules. No branch, commit or file on a legacy branch was changed.
- Policy, read-only procedures and verification commands: [LEGACY_BRANCHES.md](../LEGACY_BRANCHES.md).
  Direction is old → new only: forward-porting allowed, backward-porting prohibited.

## 2026-12-23 Release workflow and Releases page brought up to date

- The release workflow (`.github/workflows/release.yml`) is live on the remote; the earlier "parked" notes are
  superseded. `v0.1.0` is published with its tarball asset and the `ghcr.io/bobcatnesti/custom-crafty:v0.1.0`
  image.
- The workflow now uploads `SHA256SUMS` and renders `packaging/release-notes.md` (install, verify,
  compatibility, known limits) before GitHub's generated changelog.
- The `v0.1.0` release page was updated to the same notes with a Highlights section, its real asset checksum
  and a `SHA256SUMS` asset.- Version handling: the Crafty user agent now uses `env!("CARGO_PKG_VERSION")` instead of a hardcoded
  `0.1.0`, and the release workflow refuses a `v*` tag that does not match `Cargo.toml`, so a release can
  never silently ship as v0.1.0 again. Release steps: `packaging/README.md`.
