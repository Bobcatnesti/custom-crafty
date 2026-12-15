#!/usr/bin/env python3
"""Live RakNet-era Bedrock session test through Front Door (phase 4 proof).

Fake RakNet client (SL3 reliability implemented here) against the
Crafty-managed OLD BDS fixture (RakNet era, <=26.59; see
/tmp/bds-old-server.json written when the fixture was created):

  OCR1 -> Reply1 (Front Door) -> OCR2 -> Reply2 (Front Door, session
  spawned) -> NewIncomingConnection -> framed Bedrock batch carrying
  RequestNetworkSettings (0xC1) -> NetworkSettings (0x8F) batch relayed
  back through Front Door's terminate+originate RakNet proxy.

Front Door wakes the backend via Crafty on OCR1; the backend protocol
number is discovered dynamically from Front Door's RakNet pong MOTD
once the backend answers. Prints BEDROCK_RAKNET_PASS on success.
Cleans up: Front Door stopped, BDS stopped via Crafty.
"""
import json
import shutil
import signal
import socket
import ssl
import struct
import subprocess
import sys
import time
import urllib.request
import zlib
from pathlib import Path

HOME = Path.home()
INFO = json.loads(Path("/tmp/bds-old-server.json").read_text())
SID = INFO["server_id"]
SDIR = Path(INFO["server_dir"])
BIN = HOME / "dev" / "custom-crafty" / "target" / "debug" / "frontdoor"
PROFILES = HOME / "dev" / "custom-crafty" / "profiles.json"
TOKEN = HOME / "dev" / "crafty4-isolated" / "frontdoor-key.txt"
RUN = Path("/tmp/bds-raknet-run")
PUBLIC_UDP = 19134
LOCAL_UDP = 19132
MAGIC = bytes([0x00, 0xFF, 0xFF, 0x00, 0xFE, 0xFE, 0xFE, 0xFE,
               0xFD, 0xFD, 0xFD, 0xFD, 0x12, 0x34, 0x56, 0x78])


def varint(v):
    out = b""
    v &= 0xFFFFFFFF
    while True:
        b = v & 0x7F
        v >>= 7
        out += bytes([b | 0x80]) if v else bytes([b])
        if not v:
            return out


def read_varint(data, pos):
    n = 0
    shift = 0
    while True:
        b = data[pos]
        pos += 1
        n |= (b & 0x7F) << shift
        shift += 7
        if not (b & 0x80):
            return n, pos


def u24le(v):
    return bytes([v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF])


def read_u24le(b):
    return b[0] | (b[1] << 8) | (b[2] << 16)


def addr_bytes(a):
    # Bedrock fork SystemAddress: family + bitwise-INVERTED ip + port BE
    # (capture-verified against BDS 1.21.44).
    host, port = a.rsplit(":", 1)
    parts = [255 - int(x) for x in host.split(".")]
    return bytes([0x04] + parts) + struct.pack(">H", int(port))


def crafty_call(method, path):
    req = urllib.request.Request(
        "https://192.168.1.244:8444" + path, method=method,
        headers={"Authorization": "Bearer " + TOKEN.read_text().strip()},
    )
    with urllib.request.urlopen(req, context=ssl._create_unverified_context(), timeout=30) as r:
        return r.status, r.read().decode()


def crafty_running():
    req = urllib.request.Request(
        "https://192.168.1.244:8444/api/v2/servers/status/",
        headers={"Authorization": "Bearer " + TOKEN.read_text().strip()},
    )
    with urllib.request.urlopen(req, context=ssl._create_unverified_context(), timeout=10) as r:
        data = json.loads(r.read().decode())
    return next((x.get("running") for x in data.get("data") or [] if x.get("id") == SID), None)


class RakNetClient:
    RELIABLE_ORDERED = 3

    def __init__(self, dest):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind(("127.0.0.1", 0))
        self.dest = dest
        self.local = self.sock.getsockname()
        self.guid = 0x1122334455667788
        self.out_seq = 0
        self.out_reliable = 0
        self.out_ordering = 0
        self.unacked = {}  # seq -> (bytes, last_sent)
        self.ordering_next = None
        self.ordered_buf = {}
        self.delivered = []  # payloads in delivery order

    # -- transmission -------------------------------------------------
    def send_datagram_raw(self, data):
        self.sock.sendto(data, self.dest)

    def send_encapsulated(self, payload, reliability=3, channel=0):
        enc = bytes([(reliability << 5) & 0xE0]) + struct.pack(">H", len(payload) * 8)
        if reliability in (2, 3, 4, 6, 7):
            enc += u24le(self.out_reliable)
            self.out_reliable += 1
        if reliability in (1, 4, 7):
            enc += u24le(0)  # sequenced index (unused by this client)
        if reliability in (3, 7):
            enc += u24le(self.out_ordering)
            self.out_ordering += 1
        if reliability in (1, 3, 4, 7):
            enc += bytes([channel])
        enc += payload
        dg = bytes([0x84]) + u24le(self.out_seq) + enc
        self.unacked[self.out_seq] = (dg, time.time())
        self.out_seq += 1
        self.send_datagram_raw(dg)
        return dg

    def send_ack(self, seqs):
        dg = bytes([0xC0]) + struct.pack(">H", len(seqs))
        for s in seqs:
            dg += b"\x01" + u24le(s)  # fork: 0x01 = single, 0x00 = range
        self.send_datagram_raw(dg)

    def retransmit_due(self):
        now = time.time()
        for seq, (dg, t) in list(self.unacked.items()):
            if now - t >= 0.4:
                self.send_datagram_raw(dg)
                self.unacked[seq] = (dg, now)

    # -- reception ----------------------------------------------------
    def poll(self, timeout=0.25):
        """Receive one datagram; process ACK/NACK/data. Returns True if any."""
        self.sock.settimeout(timeout)
        try:
            data, _ = self.sock.recvfrom(65535)
        except (socket.timeout, BlockingIOError):
            return False
        if not data:
            return True
        first = data[0]
        if first in (0xC0, 0xA0):
            seqs = self._parse_ack_nack(data)
            if first == 0xC0:
                for s in seqs:
                    self.unacked.pop(s, None)
            else:
                for s in seqs:
                    if s in self.unacked:
                        dg, t = self.unacked[s]
                        self.send_datagram_raw(dg)
                        self.unacked[s] = (dg, time.time())
            return True
        if first & 0x80 == 0:
            return True
        seq = read_u24le(data[1:4])
        self.send_ack([seq])
        pos = 4
        while pos < len(data):
            parsed = self._parse_encapsulated(data, pos)
            if parsed is None:
                break
            pkt, used = parsed
            pos += used
            self._deliver(pkt)
        return True

    def _parse_ack_nack(self, data):
        count = struct.unpack_from(">H", data, 1)[0]
        pos = 3
        out = []
        for _ in range(count):
            kind = data[pos]
            pos += 1
            if kind == 1:  # fork: single
                out.append(read_u24le(data[pos:pos + 3]))
                pos += 3
            else:  # fork: range
                start = read_u24le(data[pos:pos + 3])
                end = read_u24le(data[pos + 3:pos + 6])
                pos += 6
                out.extend(range(start, end + 1))
        return out

    def _parse_encapsulated(self, data, pos):
        flags = data[pos]
        rel = (flags >> 5) & 7
        bitlen = struct.unpack_from(">H", data, pos + 1)[0]
        blen = (bitlen + 7) // 8
        p = pos + 3
        reliable_idx = ordering_idx = 0
        if rel in (2, 3, 4, 6, 7):
            reliable_idx = read_u24le(data[p:p + 3])
            p += 3
        if rel in (1, 4, 7):
            p += 3  # sequenced index (unused by this client)
        if rel in (3, 7):
            ordering_idx = read_u24le(data[p:p + 3])
            p += 3
        if rel in (1, 3, 4, 7):
            p += 1  # channel
        if flags & 0x10:
            return None  # split packets unsupported in fake client (small batches only)
        payload = data[p:p + blen]
        return ({"rel": rel, "reliable": reliable_idx, "ordering": ordering_idx,
                 "payload": payload}, (p - pos) + blen)

    def _deliver(self, pkt):
        # Auto-answer RakNet ConnectedPing[0x00] with ConnectedPong[0x03]
        # (BDS drops clients that ignore pings).
        if pkt["payload"][:1] == b"\x00" and len(pkt["payload"]) >= 9:
            pong = b"\x03" + pkt["payload"][1:9]
            self.send_encapsulated(pong, reliability=3)
        if pkt["rel"] in (3, 7):
            if self.ordering_next is None:
                self.ordering_next = pkt["ordering"]
            self.ordered_buf[pkt["ordering"]] = pkt["payload"]
            while self.ordering_next in self.ordered_buf:
                self.delivered.append(self.ordered_buf.pop(self.ordering_next))
                self.ordering_next += 1
        else:
            self.delivered.append(pkt["payload"])

    # -- handshake ------------------------------------------------------
    def handshake(self, deadline_s=120):
        me = f"127.0.0.1:{self.local[1]}"
        server = f"127.0.0.1:{self.dest[1]}"
        # Fork OCR1: [05][magic][11][zero padding to MTU] — no fields.
        req1 = bytes([0x05]) + MAGIC + bytes([11])
        req1 = req1 + b"\x00" * max(0, 1400 - len(req1))
        t0 = time.time()
        got1 = False
        reply1_mtu = 1400
        while time.time() - t0 < deadline_s:
            if not got1:
                self.send_datagram_raw(req1)
            self.sock.settimeout(1.0)
            try:
                data, _ = self.sock.recvfrom(65535)
            except socket.timeout:
                continue
            if data and data[0] == 0x06:
                got1 = True
                if len(data) >= 28:
                    reply1_mtu = struct.unpack_from(">H", data, 26)[0]
                print(f"OCR1 -> Reply1 received (mtu={reply1_mtu})", flush=True)
                break
        assert got1, "no Reply1"
        # Fork OCR2: [07][magic][serverAddress][mtu][guid]
        req2 = (bytes([0x07]) + MAGIC + addr_bytes(server)
                + struct.pack(">H", reply1_mtu) + struct.pack(">q", self.guid))
        got2 = False
        t0 = time.time()
        while time.time() - t0 < deadline_s:
            if not got2:
                self.send_datagram_raw(req2)
            self.sock.settimeout(1.0)
            try:
                data, _ = self.sock.recvfrom(65535)
            except socket.timeout:
                continue
            if data and data[0] == 0x08:
                got2 = True
                print("OCR2 -> Reply2 received", flush=True)
                break
        assert got2, "no Reply2"
        # ConnectionRequest (reliable), then NewIncomingConnection
        # (reliable-ordered) — fork order (capture-verified).
        cr = (bytes([0x09]) + struct.pack(">q", self.guid)
              + struct.pack(">q", int(time.time() * 1000)) + b"\x00")
        self.send_encapsulated(cr, reliability=2)
        zero = addr_bytes("0.0.0.0:0")
        nic = (bytes([0x13]) + addr_bytes(server) + addr_bytes(server)
               + addr_bytes(me) + zero * 18
               + struct.pack(">q", int(time.time() * 1000)) + struct.pack(">q", self.guid))
        self.send_encapsulated(nic, reliability=3)
        print("ConnectionRequest + NewIncomingConnection sent", flush=True)


def raknet_ping_motd(sock, dest, guid=12345):
    ts = int(time.time() * 1000)
    pkt = bytes([0x01]) + struct.pack(">q", ts) + MAGIC + struct.pack(">q", guid)
    sock.sendto(pkt, dest)
    sock.settimeout(2.0)
    try:
        data, _ = sock.recvfrom(65535)
    except (socket.timeout, BlockingIOError):
        return None
    if not data or data[0] != 0x1C:
        return None
    # pong: [id][ts8][guid8][magic16][motd string]
    off = 1 + 8 + 8 + 16
    ln = struct.unpack_from(">H", data, off)[0]
    return data[off + 2:off + 2 + ln].decode("utf-8", "replace")


def batch_packets(payload):
    if not payload or payload[0] != 0xFE:
        return []
    # Pre-NetworkSettings batches are uncompressed (capture-verified);
    # fall back to raw-deflate / zlib for later negotiated batches.
    raw = payload[1:]
    ok = False
    try:
        ln, p2 = read_varint(raw, 0)
        ok = 0 < ln <= len(raw) - p2 and p2 + ln <= len(raw)
    except Exception:
        ok = False
    if not ok:
        try:
            raw = zlib.decompress(payload[1:], -15)
        except Exception:
            try:
                raw = zlib.decompress(payload[1:], 15)
            except Exception:
                return []
    out = []
    pos = 0
    while pos < len(raw):
        ln, pos2 = read_varint(raw, pos)
        out.append(raw[pos2:pos2 + ln])
        pos = pos2 + ln
    return out


def main():
    # SIGTERM -> KeyboardInterrupt so finally-cleanup runs (audit M13).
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
    try:
        time.sleep(3)
        assert proc.poll() is None, "frontdoor died at startup"
        print("Front Door up; OCR1 should wake BDS via Crafty", flush=True)
        client = RakNetClient(("127.0.0.1", PUBLIC_UDP))
        client.handshake()
        print("PASS RakNet handshake with Front Door", flush=True)

        # Discover the backend protocol via Front Door's pong MOTD once
        # the woken backend answers (Front Door caches discovery).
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
                        print(f"backend discovered via pong: protocol={p} version={fields[3]!r}", flush=True)
            if protocol is None:
                # Keep client session machinery ticking (ACKs/retransmits).
                client.poll(0.2)
                client.retransmit_due()
                time.sleep(1.5)
        assert protocol, "backend protocol never discovered via pong"
        print(f"PASS backend live + discovered (protocol {protocol})", flush=True)

        # RequestNetworkSettings batch through the relay. Pre-
        # NetworkSettings batches are uncompressed (capture-verified:
        # a compressed batch gets a DisconnectPacket from BDS).
        pkt = varint(0xC1) + struct.pack(">i", protocol)
        batch_inner = varint(len(pkt)) + pkt
        payload = b"\xfe" + batch_inner
        client.send_encapsulated(payload)
        print("sent RequestNetworkSettings through relay", flush=True)

        deadline = time.time() + 300
        seen_ids = []
        while time.time() < deadline:
            got = client.poll(0.5)
            client.retransmit_due()
            while client.delivered:
                body = client.delivered.pop(0)
                for p in batch_packets(body):
                    if p:
                        pid, _ = read_varint(p, 0)
                        seen_ids.append(pid)
                        if pid == 0x8F:
                            print(f"PASS NetworkSettings (0x8F) relayed back; packet ids seen: {[hex(x) for x in seen_ids]}", flush=True)
                            print("BEDROCK_RAKNET_PASS", flush=True)
                            return 0
            _ = got
        raise AssertionError(f"NetworkSettings never arrived; packet ids seen: {[hex(x) for x in seen_ids]}")
    except Exception as e:
        print(f"BEDROCK_RAKNET_FAIL: {e}", flush=True)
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
        shutil.rmtree(RUN, ignore_errors=True)
        print("cleaned up (old BDS left stopped in Crafty)", flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
