# Wiki Research Outline (validated 2026-12-13, cross-check updated 2026-12-14, evidence notes 2026-12-21)

Source: offline Minecraft Wiki ZIM (Nov 2026 snapshot, updated 2026-11-19) via
[references/minecraft-wiki/scripts/wiki.py](../references/minecraft-wiki/scripts/wiki.py)
(archive identity/checksums:
[references/minecraft-wiki/SOURCE.md](../references/minecraft-wiki/SOURCE.md)).
Subagent-drafted, then spot-validated by the main agent by direct retrieval.

**What this document does and does not prove:**
- **Proves (as a research source):** what the wiki itself states for the one
  protocol version it documents (26.3 / 777) — login/encryption sequence,
  Configuration-state packet set and keep-alive bounds, Transfer semantics,
  `server.properties` keys/defaults, whitelist/offline-UUID behaviour, and Login
  Start formats by era.
- **Does not prove:** packet IDs or layouts for any other protocol version (the
  Packets article documents 777 only); the runtime behaviour of a particular
  server jar; or that a derived `profiles.json` row is correct. Those require
  the verification hierarchy: target jar metadata/data reports → minecraft-data
  → real client/server tests, before any protocol fact is implemented as a
  claim.
- **Snapshot limit:** the archive is a Nov 2026 snapshot (updated 2026-11-19);
  later releases (e.g. 26.4 / 778) are not documented as stable protocol in it,
  so post-snapshot protocol changes are not covered here.

## Framing fact
The Packets article documents **only the current stable protocol, 26.3 /
protocol 777** (re-checked 2026-12-21 against the local ZIM: the article lead
reads "current Java Edition protocol for 26.3, protocol 777", and its ID tables
warn they are valid only for 777). It contains no per-version packet-ID history
(no "Protocol History" article in this snapshot). Per-version IDs (e.g. our
initial target **26.2 = protocol 776**) must be derived from that version's jar
`version.json`/data reports and `minecraft-data`, cross-checked against the
wiki's 26.3 layout — never copied across versions unverified.

## Login & encryption (R1 spike inputs)
- Flow (FAQ `What's the normal login sequence for a client?`): Handshake (intent
  2) → Login Start → Encryption Request (optional) → client auth → Encryption
  Response → enable encryption → Set Compression (optional) → Login Success →
  **Login Acknowledged switches to Configuration** → config packets →
  **Acknowledge Finish Configuration switches to Play**.
- `Login Start` Player UUID is **"Unused by the vanilla server"** — trust only
  the Mojang-authenticated profile, never the client-supplied UUID (validates R1
  posture).
- Encryption (Encryption article): 1024-bit RSA at startup, DER
  SubjectPublicKeyInfo; client 16-byte shared secret, PKCS#1 v1.5; **AES/CFB8
  key=IV=secret, continuous across packets** (everything encrypted after
  enablement incl. length fields).
- Auth hash is Minecraft's **non-standard signed SHA-1** (two's-complement
  integer hex; test vectors in article, e.g. `jeb_` → negative digest). Client
  POSTs <https://sessionserver.mojang.com/session/minecraft/join>
  (`application/json`, expects 204); server verifies via `hasJoined` (username
  case-insensitive; `ip` param only with `prevent-proxy-connections=true`).
- Offline mode: vanilla sends **no** Encryption Request (clients detect offline
  by its absence); since 1.20.5 it *can* be sent with should-authenticate=false,
  but vanilla server cannot currently be configured to do so.
- Known Packs (serverbound): listed "Optional" in FAQ but packet section says
  vanilla does not continue Configuration until the response arrives — a holding
  server must either handle it or send no clientbound Known Packs (Brett-D sends
  none).

## Configuration state (26.3 IDs from Packets tables; per-state/direction numbering)
- Clientbound: 0x0 Cookie Request, 0x1 Plugin Message, **0x2 Disconnect**, 0x3
  Finish Configuration, **0x4 Keep Alive**, 0x5 Ping, 0x6 Reset Chat, 0x7
  Registry Data, 0x8/0x9 Resource Pack, 0xA Post Effects, 0xB Store Cookie,
  **0xC Transfer**, 0xD Feature Flags, 0xE Update Tags, 0xF Known Packs.
- Serverbound: 0x0 Client Information, 0x1 Cookie Response, 0x2 Plugin Message,
  0x3 Acknowledge Finish Configuration, **0x4 Keep Alive**, 0x5 Pong, 0x6
  Resource Pack Response, 0x7 Known Packs.
- **Keep Alive rules (validated):** no fixed interval documented — "frequently";
  client must reply with same Long ID; **no reply within 15s ⇒ kick**; **no
  keep-alive for 20s ⇒ client "Timed out"**. Vanilla ID = system-time ms
  (article also says "random ID" — internally inconsistent; don't assume
  either). Our ~10s cadence sits inside both bounds provided we also consume
  serverbound replies.
- **Ping ≠ Keep Alive:** config Ping 0x5/Pong, "not used by the vanilla server"
  — don't confuse with liveness.
- **Transfer (validated):** Configuration 0xC / Play 0x84; Host String(32767),
  **Port VarInt**; client reconnects with Handshake intent **3** (intents 2 and
  3 both enter Login; a server may reject with Login-state Disconnect).
  Cookies/resource packs survive transfers.
- Version floor: Transfer/cookies/offline-encryption arrived **1.20.5 = protocol
  766** (24w03a packets; `/transfer` command 24w04a). Never send Transfer to
  pre-766 clients. Snapshot protocol numbers use `0x40000001+` and are distinct
  even when release numbers coincide (1.20.5 and 1.20.6 are both 766).

## Status / Server List Ping
Handshake intent 1 → Status Request 0x00 → Status Response 0x00 (JSON string) →
optional Ping Request 0x01 (Long) → Pong echoes + server closes. Quirks: invalid
handshake protocol version may cause early close (probe with -1 convention);
vanilla waits up to 30s for the Ping Request; favicon exactly 64×64 PNG, base64
`data:image/png;base64,` prefix, no newlines; malformed status JSON ⇒ client
falls back to legacy ping. Use Packets `Status` table for IDs.

## server.properties (validated against `Keys` + `Default content`; defaults re-checked 2026-12-21 against the local ZIM)
| Key | Default (26.3) | Notes |
|---|---|---|
| `online-mode` | true | Mojang verification for every connecting player; false = no verification |
| `white-list` | **true since 26.3 snap2** (History row verified) | ⚠️ Fresh 26.3 server + empty whitelist rejects everyone except ops |
| `server-ip` | blank (all interfaces) | Bind only; unrelated to Handshake server-address field |
| `server-port` | 25565 | Range 1–65534 |
| `accepts-transfers` | false | false ⇒ incoming transfers rejected/disconnected; true still leaves a server-side accept decision |
| `enforce-whitelist` | false | Only with white-list does reload-removal also kick online non-listed players |

## Whitelist & offline UUID (validated)
- JE `whitelist.json`: UUID (hyphenated hex) + name entries; checked by UUID;
  manual edits while running need `/whitelist reload`.
- ⚠️ **JE operators can always connect when whitelist is active, even if absent
  from `whitelist.json`** (differs from Bedrock). ⇒ Front Door pre-wake
  admission must ALSO accept JE ops (`ops.json`) — added to M4.
  (`ignoresPlayerLimit` is Bedrock-only; JE equivalent `bypassesPlayerLimit`
  lives in ops.)
- Offline mode: check is against the **offline UUID = UUIDv3/MD5 of
  `OfflinePlayer:<username>`** (UUID article, validated). Online-mode name-adds
  resolve to the real profile UUID.

## Prioritized reading order
1. Packets lead/`Definitions` + state tables → 2. FAQ login sequence + Offline
   mode → 3. Encryption article (Overview/Key Exchange/Symmetric/Authentication,
   incl. SHA-1 vectors) → 4. Packet detail sections in flow order → 5. Keep
   Alive/Ping/Disconnect/Transfer → 6. Server List Ping → 7. Server.properties
   Keys/Default/History → 8. Server `Whitelist` + UUID `Player UUID` → 9.
   History gating (24w03a, 1.20.5=766, 26.1=775, 26.2=776, 26.3=777 via
   data-values table).

## Snapshot gaps / honesty notes
- No 26.2/26.3 transfer-or-config protocol change documented (searched); only
  26.x holding-relevant change found is the 26.3 `white-list` default flip.
  **(Later section below supersedes the first clause: the 777-vs-776 cross-check
  found Configuration Transfer moving 11→12.)**
- "Development version" page says no packet changes vs 26.3 but its lead
  references an older snapshot than the data-values table lists (26.4) —
  re-check before ever targeting 26.4 snapshots.
- Upcoming-only keys (`allowed-connection-ids`, `enable-legacy-status`, JE 26.4)
  must not be implemented as stable behavior.
- The wiki's Bedrock RakNet tables are not authoritative for Minecraft's RakNet
  fork: 2026-12-21 crafted-frame probes contradicted the documented receipt
  mapping for reliability header classes 6/7 (D-026 records the wire-verified
  header lengths). Treat RakNet details as hypotheses until confirmed against
  BDS.

## 26.2 / protocol 776 — jar-derived IDs (derived/documented, 2026-12-13)
Derived from the vanilla 26.2 server jar's **own data-generation report**
(`net.minecraft.data.Main --reports` → `reports/packets.json`, generated in the
Crafty container from the exact GC1 server jar, SHA-1 `823e2250…`),
cross-checked against field layouts parsed from the jar's packet classes.
minecraft-data has no 26.2 folder yet (checked 2026-12-13). Key IDs (776 vs 777
wiki): handshake intention 0; status req/resp 0, ping/pong 1; login clientbound
disconnect 0, **hello (Encryption Request) 1**, **login_finished 2**,
compression 3; login serverbound hello 0, key 1, **login_acknowledged 3**;
configuration clientbound disconnect **2**, finish 3, keep-alive **4**, ping 5,
**transfer 11** (777: 12), clear_dialog 17, show_dialog 18 (777: 19),
code_of_conduct 19; configuration serverbound client_information 0,
finish-configuration ack **3**, keep-alive 4, pong 5. Implemented subset (packet
IDs live in `profiles.json` rows since D-020 — no `src/proto.rs` constants;
values below are the 776-era row, sent/parsed by the listener): login disconnect
0, encryption request 1, login success 2, login acknowledged 3, config
disconnect 2, config keep-alive 4, transfer 11 (show_dialog would be 18 but no
dialog packet is sent yet, per D-012; clear_dialog 17 / code_of_conduct 19 /
config ping 5 are documented only). Field layouts jar-verified: LoginFinished =
GameProfile + **sessionId UUID** (present in 776); EncryptionRequest = serverId
String + publicKey/challenge prefixed bytes + shouldAuthenticate bool; Transfer
= host String + port **VarInt**; KeepAlive = Long id. Live E2E (fake client +
real GC1 backend) passed on this table (see MILESTONES M3); a real launcher
client test (Prism 26.2, offline account) later passed the same fabricated-login
flow end-to-end (see ENVIRONMENT.md).

## 26.3 / protocol 777 + 26.4 / protocol 778 — jar-derived (2026-12-13)
Derived with `tools/extract_profile.py` from each jar's own data report (26.3
jar SHA-1 `33680f5f…`, 26.4 jar SHA-1 `61082a6d…`, both generated on the Wyse
via `net.minecraft.data.Main --reports`), field layouts spot-checked by parsing
packet class field descriptors in the extracted server jars:
- **777 vs 776:** only Configuration Transfer moves (11→12; one packet inserted
  before it, dialogs shift +1: clear 18 / show 19 / conduct 20). LoginFinished
  still GameProfile + sessionId; Transfer still host String + port VarInt;
  KeepAlive still Long.
- **778 vs 777:** IDs identical for our subset **except the login encryption
  handshake changed**: the clientbound `hello` (Encryption Request) packet is
  gone, replaced by a `key` packet (id 1, `ClientboundKeyPacket`) plus new
  `setup_compression` (3, formerly login_compression) and `apply_options` (6)
  packets; serverbound adds `options_applied` (5). LoginFinished layout
  unchanged (GameProfile + sessionId, class-verified). Offline fabricated login
  is unaffected (no encryption round-trip); online-mode takeover for 778 is
  explicitly unsupported in code (`login_encryption_request = -1` sentinel →
  clear bail) until the new key handshake is implemented from jar class
  analysis. Live fake-client cycles passed on both (26.3 and 26.4 minimized
  servers in real Crafty; see MILESTONES M8). Online-mode paths remain
  unit-tested only.

## Cross-check against the supplied wiki ZIM (2026-12-14)
Source: `minecraft.wiki_en_all_full_2026-11.zim` (SHA-256 `108094d7…`), articles
"Java Edition protocol" + "Java Edition protocol/Packets" (retrieved via
`references/minecraft-wiki/scripts/wiki.py`). **The Packets article documents
26.3 / protocol 777 only** (its own ID tables carry the warning that IDs are
valid only for the documented version) — it cannot verify any other protocol's
row; those rest on per-row generator sources (jar-report where a cached report
exists — `tools/bot_profiles.json` records jar-report for 768–774/776–778;
minecraft-data exact/sibling or borrowed-neighbour below that) and live matrix
cycles. 777 cross-check (wiki table vs `profiles.json` row 777): **exact match
on the entire implemented subset** — handshake intention 0; Status Response 0 /
Pong 1 / Status Request 0 / Ping Request 1; login Disconnect 0 / Encryption
Request (`hello`) 1 / Login Success (`login_finished`) 2; serverbound Login
Start (`hello`) 0 / Encryption Response (`key`) 1 / Login Acknowledged 3;
Configuration Disconnect 2 / Keep Alive 4 / Transfer 12; serverbound config Keep
Alive 4 (same numeric id — our echo path). Field layouts also match: Encryption
Request = Server ID String + Public Key/Verify Token prefixed bytes + Should
Authenticate Boolean; Login Success = Game Profile + Session ID UUID; Login
Start = Name String(16) + Player UUID; Transfer = Host String
+ Port VarInt; Keep Alive = Long; login Disconnect reason = JSON String,
  Configuration Disconnect reason = Text Component (NBT). No discrepancies found
  for 777. (The wiki's per-version ID list for other versions is external —
  Burger, linked from the article; not used as evidence here, consistent with
  D-001/D-011: jar/minecraft-data + live cycles per protocol.)

## Login Start formats by era (minecraft-data + live backend crashes, 2026-12-14)
- ≤1.18.2 (≤758): Name only.
- 1.19 (759): Name + optional signature block (presence byte + Long timestamp
  + prefixed public key/signature).
- 1.19.2 (760): Name + optional signature + optional playerUUID.
- 1.19.3–1.20.1 (761–763): Name + optional playerUUID (presence byte + UUID).
- ≥1.20.2 (764+): Name + mandatory Player UUID. Live evidence: sending a bare
  UUID to 762/763 backends crashed their Netty decoder (presence byte consumed
  as UUID[0]=nonzero, then truncated UUID); sending Name only crashed them on
  the missing presence byte. Front Door therefore parses all optional eras as
  Name-only (trailing bytes ignored, identity offline-derived) and fabricated
  logins send one 0x00 presence byte per optional field
  (`login_start_optional_fields` in profiles.json: 759=1, 760=2, 761–763=1),
  with `login_start_has_uuid=true` from 764 on. Mandatory era (764+) verified
  live end-to-end.

## How this research was used (evidence trail)
- Packet-ID cross-check for 777: exact match on the whole implemented subset
  (section above) — the only version the snapshot documents.
- Wiki-vs-code audit (2026-12-16, local ZIM): 0 Critical/High findings; two
  Mediums were deferred pending wire captures (RakNet reliability framing,
  ConnectionRequestAccepted/NIC tails). The 2026-12-21 BDS socket capture
  corrected several wire details (D-026); NIC tails remain UNVERIFIED.
- Never used as sole proof for a version row: per-version rows rest on jar data
  reports / minecraft-data provenance (`tools/bot_profiles.json`) plus live
  matrix/bot cycles.
