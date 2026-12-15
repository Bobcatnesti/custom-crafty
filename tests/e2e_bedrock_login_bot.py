#!/usr/bin/env python3
"""Full-login Bedrock bot through Front Door (RakNet era, offline mode).

STATUS (2026-12-15): PARKED at BDS chain validation. Transport,
batch compression (Bedrock algo 0=zlib + type byte), md42 Login
framing ([i32BE protocol][varint tokens]) and >MTU split forwarding
through FD are all LIVE-PROVEN (23KB Login dispatched by BDS). BDS
1.21.44 rejects every self-signed offline chain variant tried
(claim sets x3, skin minimal/full/image, SPKI vs raw-point pubkey,
SPKI vs X.509 x5c) with disconnectionScreen.notAuthenticated —
likely BDS-side chain policy (Xbox-signed chain expected even
offline) rather than a Front Door defect: FD relays transparently
and real clients present Mojang/Xbox chains. Resume point if
revisited: BOT_CHAIN_VARIANT/BOT_SKIN_VARIANT/BOT_PUBKEY_FMT/BOT_X5C
env switches select the tried constructions; see CONTINUATION.md.

Extends the proven fake RakNet client (e2e_bedrock_raknet) past
NetworkSettings into a complete login against the Crafty-managed OLD
BDS fixture (online-mode=false):
  RequestNetworkSettings -> NetworkSettings (compression negotiated)
  -> Login (offline ES384 JWT chain) -> PlayStatus LOGIN_SUCCESS
  -> ResourcePacksInfo/Stack answered -> StartGame observed
  -> RequestChunkRadius (best-effort ChunkRadiusUpdated).
Prints BEDROCK_LOGIN_PASS on success. Cleans up: Front Door stopped,
BDS stopped via Crafty (world kept in its server dir for reuse).
"""
import json
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import time
import uuid
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from e2e_bedrock_raknet import (  # noqa: E402
    BIN, PROFILES, TOKEN, RakNetClient, SID, SDIR, crafty_call,
    crafty_running, raknet_ping_motd, read_varint, varint,
)

RUN = Path("/tmp/bds-login-run")
PUBLIC_UDP = 19134
LOCAL_UDP = 19132

# ResourcePackClientResponse response_status (u8 mapper, minecraft-data
# bedrock 1.21.42): 0 none, 1 refused, 2 send_packs, 3 have_all_packs,
# 4 completed. Packet id 8 in this era (stack=7, info=6, start_game=11).
RP_HAVE_ALL = 3
RP_COMPLETE = 4


def _snappy_decompress(data):
    try:
        import cramjam
        return bytes(cramjam.snappy.decompress_raw(data))
    except ImportError:
        pass
    import snappy  # python-snappy
    return snappy.uncompress(data)


def _snappy_compress(data):
    try:
        import cramjam
        return bytes(cramjam.snappy.compress_raw(data))
    except ImportError:
        pass
    import snappy
    return snappy.compress(data)


class BatchCodec:
    """Bedrock batch framing + post-NetworkSettings compression."""

    def __init__(self):
        self.negotiated = False
        self.threshold = 0
        self.algorithm = 0  # 0 none, 1 zlib, 2 snappy

    def negotiate(self, payload_after_id):
        self.threshold = struct.unpack_from("<H", payload_after_id, 0)[0]
        self.algorithm = payload_after_id[2] if len(payload_after_id) > 2 else 0
        self.negotiated = True
        print(f"NetworkSettings: threshold={self.threshold} algorithm={self.algorithm}",
              flush=True)

    # Bedrock algorithm numbering (experiment-verified vs BDS 1.21.44:
    # BDS sends algorithm=0 and expects zlib batches): 0=zlib,
    # 1=snappy, 2=none. The per-batch type byte uses the same values.
    _ALGO_MAP = {0: "zlib", 1: "snappy", 2: "none"}

    def _compress(self, inner):
        kind = self._ALGO_MAP.get(self.algorithm, "none")
        if kind == "zlib" and len(inner) >= self.threshold:
            c = zlib.compressobj(wbits=-15)
            return bytes([0]) + c.compress(inner) + c.flush()
        if kind == "snappy" and len(inner) >= self.threshold:
            return bytes([1]) + _snappy_compress(inner)
        return bytes([2]) + inner

    def pack(self, packets):
        inner = b"".join(varint(len(p)) + p for p in packets)
        if not self.negotiated:
            return b"\xfe" + inner
        if os.environ.get("BOT_NO_TYPEBYTE"):
            # Diagnostic variant: legacy framing, no type byte.
            body = self._compress(inner)
            return b"\xfe" + body[1:]
        return b"\xfe" + self._compress(inner)

    @staticmethod
    def _try_parse(body):
        out = []
        pos = 0
        while pos < len(body):
            try:
                ln, pos2 = read_varint(body, pos)
            except Exception:
                return None
            if ln <= 0 or pos2 + ln > len(body):
                return None
            out.append(body[pos2:pos2 + ln])
            pos = pos2 + ln
        return out

    def unpack(self, payload):
        if not payload or payload[0] != 0xFE:
            return []
        body = payload[1:]
        if not self.negotiated:
            return self._try_parse(body) or []
        # Robust receive: BDS framing details (type byte present?)
        # vary; try interpretations in order, first fully-consistent
        # packet parse wins.
        def _zlib(data):
            for w in (-15, 15):
                try:
                    return zlib.decompress(data, w)
                except zlib.error:
                    continue
            return None

        candidates = []
        if body:
            rest = body[1:]
            kind = self._ALGO_MAP.get(body[0])
            if kind == "zlib":
                d = _zlib(rest)
                if d is not None:
                    candidates.append(d)
            elif kind == "snappy":
                try:
                    candidates.append(_snappy_decompress(rest))
                except Exception:
                    pass
            else:
                candidates.append(rest)
        # No-type-byte interpretations (zlib stream directly).
        d = _zlib(body)
        if d is not None:
            candidates.append(d)
        candidates.append(body)
        for cand in candidates:
            parsed = self._try_parse(cand)
            if parsed is not None:
                return parsed
        print(f"unpack: no framing interpretation parsed ({len(body)}B)", flush=True)
        return []


def _b64url(b):
    import base64
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


def make_login_chain(display_name):
    """Offline-mode ES384 JWT chain (self-consistent; BDS verifies the
    chain signatures + identityPublicKey match when online-mode=false)."""
    import base64
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature

    key = ec.generate_private_key(ec.SECP384R1())
    if os.environ.get("BOT_PUBKEY_FMT") == "point":
        # Variant: raw uncompressed point (0x04|X|Y) instead of SPKI DER.
        nums = key.public_key().public_numbers()
        point = b"\x04" + nums.x.to_bytes(48, "big") + nums.y.to_bytes(48, "big")
        spki_b64 = base64.b64encode(point).decode()
    else:
        spki = key.public_key().public_bytes(
            serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)
        spki_b64 = base64.b64encode(spki).decode()
    uid = str(uuid.uuid4())
    extra = {"displayName": display_name, "identity": uid, "uuid": uid, "XUID": ""}

    def sign(header, payload):
        h = _b64url(json.dumps(header, separators=(",", ":")).encode())
        p = _b64url(json.dumps(payload, separators=(",", ":")).encode())
        der = key.sign(f"{h}.{p}".encode(), ec.ECDSA(hashes.SHA384()))
        r, s = decode_dss_signature(der)
        sig = r.to_bytes(48, "big") + s.to_bytes(48, "big")
        return f"{h}.{p}.{_b64url(sig)}"

    x5c_val = spki_b64
    if os.environ.get("BOT_X5C") == "cert":
        # Variant: x5c as a real self-signed X.509 cert (BDS may parse
        # x5c via OpenSSL d2i_X509 and reject bare SPKI).
        import datetime as _dt
        from cryptography import x509
        from cryptography.x509.oid import NameOID
        name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "BotBedrock")])
        now = _dt.datetime.now(_dt.timezone.utc)
        cert = (x509.CertificateBuilder()
                .subject_name(name).issuer_name(name)
                .public_key(key.public_key())
                .serial_number(x509.random_serial_number())
                .not_valid_before(now - _dt.timedelta(days=1))
                .not_valid_after(now + _dt.timedelta(days=365))
                .sign(key, hashes.SHA384()))
        x5c_val = base64.b64encode(
            cert.public_bytes(serialization.Encoding.DER)).decode()
    jwt0 = sign(
        {"alg": "ES384", "typ": "JWT", "x5c": [x5c_val]},
        {"certificateAuthority": True, "extraData": extra,
         "identityPublicKey": spki_b64})
    variant = os.environ.get("BOT_CHAIN_VARIANT", "full")
    if variant.startswith("minimal"):
        # PocketMine-style offline token: no iss/iat/nbf/exp claims.
        payload1 = {"certificateAuthority": True, "extraData": extra,
                    "identityPublicKey": spki_b64}
        if variant == "minimal2":
            payload1.pop("certificateAuthority", None)
    else:
        now = int(time.time())
        payload1 = {"certificateAuthority": True, "extraData": extra,
                    "identityPublicKey": spki_b64, "iss": "self",
                    "iat": now, "nbf": now - 60, "exp": now + 3600}
    jwt1 = sign({"alg": "ES384", "typ": "JWT"}, payload1)
    return json.dumps({"chain": [jwt0, jwt1]}, separators=(",", ":")), uid


def bedrock_string(s):
    b = s.encode("utf-8") if isinstance(s, str) else s
    return struct.pack("<I", len(b)) + b


def skin_json(uid):
    if os.environ.get("BOT_SKIN_VARIANT") == "image":
        # Fuller real-client shape PLUS actual 64x64 RGBA pixel data
        # (BDS 1.21.44 may validate skin image presence even offline).
        import base64 as _b64
        px = bytes([139, 90, 43, 255]) * (64 * 64)  # opaque tan
        return json.dumps({
            "SkinId": uid, "CapeId": "", "CapeData": "",
            "SkinResourcePatch": "{\"geometry\":{\"default\":\"geometry.humanoid.custom\"}}",
            "SkinGeometryData": "", "SkinGeometryDataEngine": "",
            "PremiumSkin": False, "PersonaSkin": False, "CapeOnClassicSkin": False,
            "ArmSize": "wide", "SkinColor": "#8b5a2b",
            "SkinImageWidth": 64, "SkinImageHeight": 64,
            "SkinImageData": _b64.b64encode(px).decode(),
            "CapeImageWidth": 0, "CapeImageHeight": 0,
            "PlayFabId": "", "PersonaPieces": [], "PieceTintColors": {},
            "Agent": False, "SelfHealing": False,
        }, separators=(",", ":"))
    if os.environ.get("BOT_SKIN_VARIANT") == "full":
        # Fuller real-client shape; SkinId == chain identity handled by
        # caller passing the chain uid as uid.
        return json.dumps({
            "SkinId": uid, "CapeId": "", "CapeData": "",
            "SkinResourcePatch": "{\"geometry\":{\"default\":\"geometry.humanoid.custom\"}}",
            "SkinGeometryData": "", "SkinGeometryDataEngine": "",
            "PremiumSkin": False, "PersonaSkin": False, "CapeOnClassicSkin": False,
            "ArmSize": "wide", "SkinColor": "#8d5524",
            "SkinImageWidth": 64, "SkinImageHeight": 64, "SkinImageData": "",
            "CapeImageWidth": 0, "CapeImageHeight": 0,
            "PlayFabId": "", "PersonaPieces": [], "PieceTintColors": {},
            "Agent": False, "SelfHealing": False,
        }, separators=(",", ":"))
    return json.dumps({
        "SkinId": uid, "CapeId": "", "SkinResourcePatch": "{}",
        "SkinGeometryData": "", "SkinGeometryDataEngine": "",
        "PremiumSkin": False, "PersonaSkin": False, "Agent": False,
        "SelfHealing": False, "ArmSize": "wide", "SkinColor": "#8d5524",
        "PlayFabId": "", "PersonaPieces": [], "PieceTintColors": {},
    }, separators=(",", ":"))


def login_packet(claim):
    chain, chain_uid = make_login_chain("BotBedrock")
    # Full-skin variant reuses the chain identity as SkinId (some BDS
    # builds cross-check); default keeps an independent skin uuid.
    uid = chain_uid if os.environ.get("BOT_SKIN_VARIANT") in ("full", "image") else str(uuid.uuid4())
    # Packet layout (minecraft-data bedrock 1.21.42, live-verified
    # shape): [protocol_version i32 BE][tokens: varint-length blob of
    # identity LittleString (u32le len + chain JSON) + client
    # LittleString (u32le len + skin JSON)]. No trailing fields.
    # (Earlier u32le-framed tokens + 10 trailing empties made BDS
    # misread the version -> outdatedServer/outdatedClient gates;
    # i32BE prefix alone gave PacketViolationWarning because the
    # tokens blob was u32le-framed instead of varint-framed.)
    mode = os.environ.get("BOT_LOGIN_PROTO_MODE", "md42")
    claim = int(os.environ.get("BOT_LOGIN_CLAIM", claim))
    if mode == "md42":
        tokens = bedrock_string(chain) + bedrock_string(skin_json(uid))
        return varint(0x01) + struct.pack(">i", claim) + varint(len(tokens)) + tokens
    prefix = {"i32be": struct.pack(">i", claim), "le": struct.pack("<i", claim),
              "varint": varint(claim), "none": b""}[mode]
    parts = [prefix, bedrock_string(chain), bedrock_string(skin_json(uid))]
    parts += [bedrock_string("") for _ in range(10)]
    return varint(0x01) + b"".join(parts)


def read_bedrock_string(data, pos):
    ln = struct.unpack_from("<I", data, pos)[0]
    return data[pos + 4:pos + 4 + ln].decode("utf-8", "replace"), pos + 4 + ln


def main():
    # Let wrapper timeouts (SIGTERM) run finally-cleanup instead of
    # orphaning the FD child + BDS.
    def _term(signum, frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, _term)
    RUN.mkdir(parents=True, exist_ok=True)
    cfg = RUN / "frontdoor.toml"
    cfg.write_text(f'''state_file = "{RUN}/state.json"
profiles_file = "{PROFILES}"

[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "{TOKEN}"
allow_insecure_tls = true

[[backends]]
id = "bds-old-raknet"
name = "BDS-Old-RakNet"
crafty_server_id = "{SID}"
public_port = 26058
local_port = {LOCAL_UDP}
transfer_host = "127.0.0.1"
server_dir = "{SDIR}"
loopback_bind = false
public_udp_port = {PUBLIC_UDP}
local_udp_port = {LOCAL_UDP}
max_players = 5
wake_timeout_secs = 240
idle_timeout_secs = 15
auto_shutdown = true
''')
    fd_log = open(RUN / "frontdoor.log", "ab")
    proc = subprocess.Popen([str(BIN), "--config", str(cfg)], stdout=fd_log, stderr=fd_log)
    client = None
    codec = BatchCodec()
    try:
        time.sleep(3)
        assert proc.poll() is None, "frontdoor died at startup"
        print("Front Door up; OCR1 should wake BDS via Crafty", flush=True)
        client = RakNetClient(("127.0.0.1", PUBLIC_UDP))
        client.handshake()
        print("PASS RakNet handshake with Front Door", flush=True)

        protocol = None
        deadline = time.time() + 600
        ping_sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        ping_sock.bind(("127.0.0.1", 0))
        while time.time() < deadline and protocol is None:
            motd = raknet_ping_motd(ping_sock, ("127.0.0.1", PUBLIC_UDP))
            if motd:
                fields = motd.split(";")
                if len(fields) > 3:
                    try:
                        p = int(fields[2])
                    except ValueError:
                        p = 0
                    if p > 0:
                        protocol = p
                        print(f"backend discovered: protocol={p} version={fields[3]!r}", flush=True)
            if protocol is None:
                client.poll(0.2)
                client.retransmit_due()
                time.sleep(1.5)
        assert protocol, "backend protocol never discovered via pong"

        # RequestNetworkSettings (uncompressed pre-negotiation batch).
        # ClientNetworkVersion is i32 BIG-ENDIAN (ZIM Bedrock Packets +
        # live gate scans: BE 748 == BDS protocol passes both gates).
        # BOT_REQNET_MODE/BOT_PROTOCOL_CLAIM remain as scan overrides.
        claim = int(os.environ.get("BOT_PROTOCOL_CLAIM", protocol))
        mode = os.environ.get("BOT_REQNET_MODE", "be")
        enc = {"le": struct.pack("<i", claim), "be": struct.pack(">i", claim),
               "varint": varint(claim)}[mode]
        pkt = varint(0xC1) + enc
        print(f"RequestNetworkSettings: claim={claim} mode={mode}", flush=True)
        client.send_encapsulated(codec.pack([pkt]))
        print("sent RequestNetworkSettings", flush=True)

        # ResourcePackClientResponse packet id is era-dependent
        # (ZIM 26.60: 0x08; older memory: 0x07) — env-overridable,
        # inbound stack accepted under either id above.
        resp_id = int(os.environ.get("BOT_RP_RESP_ID", "8"))
        login_sent = False
        startgame_seen = False
        startgame_at = 0.0
        chunk_radius_seen = False
        seen_ids = []
        deadline = time.time() + int(os.environ.get("BOT_LOGIN_WAIT_SEC", "600"))
        while time.time() < deadline:
            client.poll(0.5)
            client.retransmit_due()
            while client.delivered:
                body = client.delivered.pop(0)
                for p in codec.unpack(body):
                    if not p:
                        continue
                    if os.environ.get("BOT_DEBUG_PACKETS"):
                        print(f"  raw packet ({len(p)}B): {p[:48].hex()}", flush=True)
                    pid, pos = read_varint(p, 0)
                    seen_ids.append(pid)
                    if pid == 0x8F and not codec.negotiated:
                        codec.negotiate(p[pos:])
                        print("PASS NetworkSettings received", flush=True)
                        login_batch = codec.pack([login_packet(claim)])
                        print(f"login batch bytes={len(login_batch)}", flush=True)
                        client.send_encapsulated(login_batch)
                        login_sent = True
                        print("sent Login (offline ES384 chain)", flush=True)
                    elif pid == 0x02:  # PlayStatus (status = i32 BE, ZIM)
                        status = struct.unpack_from(">i", p, pos)[0] if len(p) >= pos + 4 else -1
                        print(f"PlayStatus status={status}", flush=True)
                    elif pid == 0x05:  # Disconnect (reason enum + messages)
                        import re as _re
                        m = _re.search(rb"[\x20-\x7e]{8,}", p)
                        reason = m.group(0).decode() if m else repr(p[pos:pos + 120])
                        raise AssertionError(f"BDS disconnect: {reason!r}")
                    elif pid == 0x06:  # ResourcePacksInfo
                        print("ResourcePacksInfo -> have-all-packs", flush=True)
                        client.send_encapsulated(codec.pack(
                            [varint(resp_id) + varint(RP_HAVE_ALL) + varint(0)]))
                    elif pid in (0x07, 0x08):  # ResourcePackStack (era-dependent id)
                        print(f"ResourcePackStack (id={hex(pid)}) -> complete", flush=True)
                        client.send_encapsulated(codec.pack(
                            [varint(resp_id) + varint(RP_COMPLETE) + varint(0)]))
                    elif pid == 0x0B:  # StartGame
                        startgame_seen = True
                        startgame_at = time.time()
                        print("PASS StartGame received (full login)", flush=True)
                        # RequestChunkRadius: zigzag32 radius (2 -> 4) + u8 max_radius.
                        client.send_encapsulated(codec.pack(
                            [varint(0x45) + varint(4) + bytes([32])]))
                    elif pid == 0x49:  # ChunkRadiusUpdated
                        chunk_radius_seen = True
                        print("ChunkRadiusUpdated received", flush=True)
                    print(f"  packet id={hex(pid)} len={len(p)}", flush=True)
            # PASS requires StartGame; ChunkRadiusUpdated is a 20s
            # best-effort grace proof after it.
            if startgame_seen and (chunk_radius_seen or time.time() - startgame_at > 20):
                break
        assert login_sent, "Login was never sent (no NetworkSettings)"
        assert startgame_seen, (
            f"StartGame never arrived; packet ids seen: {[hex(x) for x in seen_ids]}")
        print(f"BEDROCK_LOGIN_PASS protocol={protocol} chunk_radius_updated={chunk_radius_seen}",
              flush=True)
        return 0
    except Exception as e:
        print(f"BEDROCK_LOGIN_FAIL: {e}", flush=True)
        try:
            print(open(RUN / "frontdoor.log").read()[-3000:], flush=True)
        except Exception:
            pass
        return 1
    finally:
        if client is not None:
            try:
                client.sock.close()
            except Exception:
                pass
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
        fd_log.close()
        try:
            if crafty_running():
                crafty_call("POST", f"/api/v2/servers/{SID}/action/stop_server")
                for _ in range(20):
                    time.sleep(3)
                    if crafty_running() is False:
                        break
        except Exception as e:
            print(f"crafty stop failed: {e}", flush=True)
        try:
            pp = Path(SDIR) / "server.properties"
            lines = [ln for ln in pp.read_text().splitlines() if not ln.startswith("server-ip=")]
            pp.write_text("\n".join(lines) + "\n")
        except Exception:
            pass
        if os.environ.get("BOT_KEEP_RUN"):
            print(f"kept run dir {RUN} (BOT_KEEP_RUN set)", flush=True)
        else:
            shutil.rmtree(RUN, ignore_errors=True)
        print("cleaned up (old BDS left stopped in Crafty, world kept)", flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
