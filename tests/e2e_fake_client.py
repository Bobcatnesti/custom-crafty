#!/usr/bin/env python3
"""Minimal fake Minecraft 26.2 client for Front Door live E2E (offline-mode path).

Flow: status ping (expect sleeping, no wake) -> login (expect Login Success
from front door, ack, config keep-alives, Transfer) -> reconnect intent=3 ->
expect backend Login Success via relay -> disconnect.
Env: FRONTDOOR_PUBLIC_PORT (default 25567).
"""
import hashlib
import os
import socket
import struct
import time

HOST = "127.0.0.1"
PUBLIC_PORT = int(os.environ.get("FRONTDOOR_PUBLIC_PORT", "25567"))
PROTO = int(os.environ.get("FRONTDOOR_PROTOCOL", "776"))
NAME = "TestPlayer"

# Per-protocol template (mirrors src/proto.rs PROFILES): packet IDs and
# era layout flags per supported protocol. Add a row + Rust row together.
PROFILES = {
    776: dict(login_success=2, login_ack=3, config_keepalive=4, config_transfer=11,
             config_disconnect=2, login_start_has_uuid=True),
    777: dict(login_success=2, login_ack=3, config_keepalive=4, config_transfer=12,
             config_disconnect=2, login_start_has_uuid=True),
    778: dict(login_success=2, login_ack=3, config_keepalive=4, config_transfer=12,
             config_disconnect=2, login_start_has_uuid=True),
}
assert PROTO in PROFILES, f"unsupported FRONTDOOR_PROTOCOL={PROTO}; profiles: {sorted(PROFILES)}"
IDS = PROFILES[PROTO]


def varint(v):
    out = b""
    v &= 0xFFFFFFFF
    while True:
        b = v & 0x7F
        v >>= 7
        if v:
            out += bytes([b | 0x80])
        else:
            out += bytes([b])
            break
    return out


def mcstr(s):
    e = s.encode()
    return varint(len(e)) + e


def packet(pid, payload):
    body = varint(pid) + payload
    return varint(len(body)) + body


class Conn:
    def __init__(self, port):
        self.s = socket.create_connection((HOST, port), timeout=15)
        self.buf = b""

    def read_exact(self, n):
        while len(self.buf) < n:
            chunk = self.s.recv(65536)
            if not chunk:
                raise EOFError(f"closed with {len(self.buf)}/{n} bytes")
            self.buf += chunk
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def read_varint(self):
        n = 0
        shift = 0
        for _ in range(5):
            b = self.read_exact(1)[0]
            n |= (b & 0x7F) << shift
            shift += 7
            if not (b & 0x80):
                return n
        raise ValueError("varint too long")

    def read_packet(self):
        ln = self.read_varint()
        if ln < 1 or ln > 4_000_000:
            raise ValueError(f"implausible packet length {ln}")
        body = self.read_exact(ln)
        pos = 0
        shift = 0
        pid = 0
        while True:
            b = body[pos]
            pos += 1
            pid |= (b & 0x7F) << shift
            shift += 7
            if not (b & 0x80):
                break
        return pid, body[pos:]

    def send_handshake(self, public_port, intent):
        payload = varint(PROTO) + mcstr(HOST) + struct.pack(">H", public_port) + varint(intent)
        self.s.sendall(packet(0, payload))

    def close(self):
        try:
            self.s.close()
        except OSError:
            pass


def parse_str(data, pos):
    ln = 0
    shift = 0
    while True:
        b = data[pos]
        pos += 1
        ln |= (b & 0x7F) << shift
        shift += 7
        if not (b & 0x80):
            break
    return data[pos : pos + ln].decode(), pos + ln


def offline_uuid_bytes(name):
    d = bytearray(hashlib.md5(f"OfflinePlayer:{name}".encode()).digest())
    d[6] = (d[6] & 0x0F) | 0x30
    d[8] = (d[8] & 0x3F) | 0x80
    return bytes(d)


def login_start_payload(name):
    payload = mcstr(name)
    if IDS["login_start_has_uuid"]:
        payload += offline_uuid_bytes(name)
    return payload


def main():
    t0 = time.time()
    # 1) Status ping -> sleeping status, must NOT wake (checked by caller via server state)
    c = Conn(PUBLIC_PORT)
    c.send_handshake(PUBLIC_PORT, 1)
    c.s.sendall(packet(0, b""))
    pid, data = c.read_packet()
    assert pid == 0, pid
    text, _ = parse_str(data, 0)
    print("STATUS:", text[:300])
    assert '"online":0' in text.replace(" ", "") or '"online": 0' in text
    c.s.sendall(packet(1, struct.pack(">q", 12345)))
    pid, data = c.read_packet()
    assert pid == 1 and data == struct.pack(">q", 12345), (pid, data)
    print("STATUS ping/pong OK")
    c.close()

    # 2) Login -> front door should wake GC1 backend, hold us, then Transfer
    c = Conn(PUBLIC_PORT)
    c.send_handshake(PUBLIC_PORT, 2)
    c.s.sendall(packet(0, login_start_payload(NAME)))
    pid, data = c.read_packet()
    print(f"LOGIN first packet id={pid} at {time.time()-t0:.1f}s")
    assert pid == IDS["login_success"], f"expected Login Success ({IDS['login_success']}), got {pid}: {data[:200]!r}"
    pos = 16
    nm, pos = parse_str(data, pos)
    assert nm == NAME, nm
    shift = 0
    props = 0
    while True:
        b = data[pos]
        pos += 1
        props |= (b & 0x7F) << shift
        shift += 7
        if not (b & 0x80):
            break
    print("Login Success profile:", nm, "props:", props, "remaining bytes:", len(data) - pos)
    c.s.sendall(packet(IDS["login_ack"], b""))  # Login Acknowledged

    transferred = None
    keepalives = 0
    c.s.settimeout(240)
    while time.time() - t0 < 240:
        pid, data = c.read_packet()
        if pid == IDS["config_keepalive"]:  # config keep alive
            keepalives += 1
            c.s.sendall(packet(IDS["config_keepalive"], data))
            print(f"  keepalive #{keepalives} echoed")
            continue
        if pid == IDS["config_transfer"]:  # transfer
            host, pos2 = parse_str(data, 0)
            shift = 0
            port = 0
            while True:
                b = data[pos2]
                pos2 += 1
                port |= (b & 0x7F) << shift
                shift += 7
                if not (b & 0x80):
                    break
            transferred = (host, port)
            print(f"TRANSFER to {host}:{port} after {time.time()-t0:.1f}s keepalives={keepalives}")
            break
        if pid == IDS["config_disconnect"]:
            raise AssertionError(f"unexpected disconnect packet in config: {data[:200]!r}")
        print(f"  config packet id={pid} len={len(data)}")
    assert transferred, "no transfer received"
    c.close()

    # 3) Reconnect with Transfer intent -> relay to backend -> backend Login Success
    host, port = transferred
    assert port == PUBLIC_PORT, port
    c2 = Conn(port)
    c2.send_handshake(port, 3)
    c2.s.sendall(packet(0, login_start_payload(NAME)))
    pid, data = c2.read_packet()
    print(f"BACKEND first packet id={pid} len={len(data)} at {time.time()-t0:.1f}s")
    assert pid == IDS["login_success"], f"expected backend Login Success ({IDS['login_success']}), got {pid}: {data[:200]!r}"
    c2.s.sendall(packet(IDS["login_ack"], b""))
    c2.s.settimeout(20)
    seen = []
    try:
        for _ in range(4):
            pid, data = c2.read_packet()
            seen.append(pid)
            if pid == IDS["config_keepalive"]:
                c2.s.sendall(packet(IDS["config_keepalive"], data))
    except Exception as e:
        print("backend config read ended:", e)
    print("BACKEND config packet ids seen:", seen)
    c2.close()
    print(f"E2E_PASS total={time.time()-t0:.1f}s")


if __name__ == "__main__":
    main()
