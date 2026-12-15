#!/usr/bin/env python3
"""Minimal fake Minecraft client for Front Door live E2E (offline-mode path).

Profile (packet IDs + era flags) is loaded dynamically from profiles.json
(repo root, or $FRONTDOOR_PROFILES) — no per-version code here. Flows by era:
  transfer (1.20.5+):      status -> login success (front door) -> ack ->
                           config keep-alives -> Transfer -> intent=3 relay
  config, no transfer:     ... -> config disconnect "ready" -> intent=2 relay
  pre-config (<=1.20.1):   status -> login disconnect "starting" (wake) ->
                           retry intent=2 until backend relays login success
Env: FRONTDOOR_PUBLIC_PORT (default 25567), FRONTDOOR_PROTOCOL (default 776),
     FRONTDOOR_EXPECT_MAX (optional expected sleeping players.max).
"""
import hashlib
import json
import os
import socket
import struct
import time
from pathlib import Path

HOST = "127.0.0.1"
PUBLIC_PORT = int(os.environ.get("FRONTDOOR_PUBLIC_PORT", "25567"))
PROTO = int(os.environ.get("FRONTDOOR_PROTOCOL", "776"))
EXPECT_MAX = os.environ.get("FRONTDOOR_EXPECT_MAX", "")
NAME = "TestPlayer"

PROFILES_PATH = Path(os.environ.get(
    "FRONTDOOR_PROFILES", str(Path(__file__).resolve().parents[1] / "profiles.json")))
PROFILES = {p["protocol"]: p for p in json.loads(PROFILES_PATH.read_text())["profiles"]}
assert PROTO in PROFILES, f"protocol {PROTO} not in {PROFILES_PATH}; rows: {sorted(PROFILES)}"
IDS = PROFILES[PROTO]
HAS_CONFIG = IDS.get("has_config_phase", True)
SUPPORTS_TRANSFER = IDS.get("supports_transfer", False)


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
        # Absolute per-call deadline (audit M6): socket timeouts are
        # per-recv, so a peer dripping bytes just under the timeout
        # could otherwise extend one packet read indefinitely.
        deadline = time.monotonic() + 300
        while len(self.buf) < n:
            chunk = self.s.recv(65536)
            if not chunk:
                raise EOFError(f"closed with {len(self.buf)}/{n} bytes")
            if time.monotonic() > deadline:
                raise TimeoutError(f"read_exact({n}) exceeded 300s deadline at {len(self.buf)} bytes")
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
        # Signed interpretation for completeness (ids are small positives).
        if pid >= 0x80000000:
            pid -= 0x100000000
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


def parse_varint_at(data, pos):
    ln = 0
    shift = 0
    while True:
        b = data[pos]
        pos += 1
        ln |= (b & 0x7F) << shift
        shift += 7
        if not (b & 0x80):
            break
    return ln, pos


def offline_uuid_bytes(name):
    d = bytearray(hashlib.md5(f"OfflinePlayer:{name}".encode()).digest())
    d[6] = (d[6] & 0x0F) | 0x30
    d[8] = (d[8] & 0x3F) | 0x80
    return bytes(d)


def login_start_payload(name):
    payload = mcstr(name)
    if IDS.get("login_start_has_uuid", False):
        payload += offline_uuid_bytes(name)
    else:
        # Optional-field eras (1.19-1.20.1): send a 0x00 presence byte per
        # optional field (signature and/or playerUUID) so the backend
        # parses the packet cleanly — sending nothing crashes it.
        payload += b"\x00" * int(IDS.get("login_start_optional_fields", 0))
    return payload


def status_step(t0):
    c = Conn(PUBLIC_PORT)
    c.send_handshake(PUBLIC_PORT, 1)
    c.s.sendall(packet(0, b""))
    pid, data = c.read_packet()
    assert pid == IDS.get("status_response", 0), pid
    text, _ = parse_str(data, 0)
    print("STATUS:", text[:300])
    compact = text.replace(" ", "")
    # Sleeping semantics: backend-faithful status (backend MOTD/max/version),
    # online forced to the true 0 while down.
    assert '"online":0' in compact, text
    if EXPECT_MAX:
        assert f'"max":{EXPECT_MAX}' in compact, f"max mismatch: {text}"
    c.s.sendall(packet(IDS.get("status_ping", 1), struct.pack(">q", 12345)))
    pid, data = c.read_packet()
    assert pid == IDS.get("status_pong", 1) and data == struct.pack(">q", 12345), (pid, data)
    print("STATUS ping/pong OK")
    c.close()


def relay_login_step(t0, intent, expect_own_success):
    """Connect intent, send Login Start. If expect_own_success, assert the
    first packet is a Login Success (front-door-fabricated or backend's)."""
    c = Conn(PUBLIC_PORT)
    c.send_handshake(PUBLIC_PORT, intent)
    c.s.sendall(packet(0, login_start_payload(NAME)))
    pid, data = c.read_packet()
    print(f"LOGIN intent={intent} first packet id={pid} at {time.time()-t0:.1f}s")
    if expect_own_success:
        assert pid == IDS["login_success"], \
            f"expected Login Success ({IDS['login_success']}), got {pid}: {data[:200]!r}"
        pos = 16
        nm, pos = parse_str(data, pos)
        assert nm == NAME, nm
        props, pos = parse_varint_at(data, pos)
        print("Login Success profile:", nm, "props:", props, "remaining bytes:", len(data) - pos)
    return c, pid, data


def config_hold_step(c, t0):
    """After front-door Login Success: ack, then keep-alives until either
    Transfer (returns ('transfer', host, port)) or config Disconnect
    'ready to reconnect' (returns ('ready', None, None))."""
    c.s.sendall(packet(IDS["login_acknowledged"], b""))  # Login Acknowledged
    keepalives = 0
    c.s.settimeout(240)
    while time.time() - t0 < 240:
        pid, data = c.read_packet()
        if HAS_CONFIG and pid == IDS.get("config_keep_alive", -1):
            keepalives += 1
            c.s.sendall(packet(IDS["config_keep_alive"], data))
            print(f"  keepalive #{keepalives} echoed")
            continue
        if SUPPORTS_TRANSFER and pid == IDS.get("config_transfer", -1):
            host, pos2 = parse_str(data, 0)
            port, _ = parse_varint_at(data, pos2)
            print(f"TRANSFER to {host}:{port} after {time.time()-t0:.1f}s keepalives={keepalives}")
            return ("transfer", host, port)
        if HAS_CONFIG and pid == IDS.get("config_disconnect", -1):
            print(f"CONFIG DISCONNECT (ready) after {time.time()-t0:.1f}s keepalives={keepalives}: {data[:160]!r}")
            return ("ready", None, None)
        print(f"  config packet id={pid} len={len(data)}")
    raise AssertionError("no transfer/disconnect received during hold")


def backend_relay_finish(c, t0):
    """Backend Login Success already read. Ack when the era has a config
    phase, then sample a few backend packets (echoing config keep-alives)."""
    if HAS_CONFIG:
        c.s.sendall(packet(IDS["login_acknowledged"], b""))
    c.s.settimeout(20)
    seen = []
    try:
        for _ in range(4):
            pid, data = c.read_packet()
            seen.append(pid)
            if HAS_CONFIG and pid == IDS.get("config_keep_alive", -1):
                c.s.sendall(packet(IDS["config_keep_alive"], data))
    except Exception as e:
        print("backend packet read ended:", e)
    print("BACKEND next packet ids seen:", seen)
    # Audit M12: a relay that delivered nothing after Login Success
    # must not PASS — the backend always sends further packets
    # (config-phase or join-game era packets) within the read window.
    assert seen, "backend sent NO packets after Login Success (relay dead?)"
    c.close()


def main():
    t0 = time.time()
    status_step(t0)

    if not HAS_CONFIG:
        # Pre-config era: front door cannot hold us. First login gets a
        # login-state disconnect and a background wake; retry (intent=2)
        # until the running backend relays its Login Success.
        c = Conn(PUBLIC_PORT)
        c.send_handshake(PUBLIC_PORT, 2)
        c.s.sendall(packet(0, login_start_payload(NAME)))
        pid, data = c.read_packet()
        print(f"LOGIN first packet id={pid} at {time.time()-t0:.1f}s")
        assert pid == IDS["login_disconnect"], f"expected disconnect {IDS['login_disconnect']}, got {pid}"
        text, _ = parse_str(data, 0)
        print("LOGIN DISCONNECT:", text[:200])
        assert "starting" in text.lower(), text
        c.close()
        deadline = time.time() + 180
        while time.time() < deadline:
            time.sleep(5)
            c2 = Conn(PUBLIC_PORT)
            c2.send_handshake(PUBLIC_PORT, 2)
            c2.s.sendall(packet(0, login_start_payload(NAME)))
            try:
                c2.s.settimeout(15)
                pid, data = c2.read_packet()
            except Exception as e:
                print("retry read failed:", e)
                c2.close()
                continue
            if pid == IDS["login_disconnect"]:
                print(f"  still starting (retry at {time.time()-t0:.1f}s)")
                c2.close()
                continue
            assert pid == IDS["login_success"], f"expected backend Login Success, got {pid}: {data[:200]!r}"
            print(f"BACKEND relayed Login Success at {time.time()-t0:.1f}s")
            backend_relay_finish(c2, t0)
            print(f"E2E_PASS total={time.time()-t0:.1f}s (pre-config reconnect flow)")
            return
        raise AssertionError("backend never became ready for pre-config reconnect flow")

    # Config eras (1.20.2+): front door fabricates Login Success and holds.
    c, _pid, _data = relay_login_step(t0, intent=2, expect_own_success=True)
    kind, host, port = config_hold_step(c, t0)
    c.close()

    if kind == "transfer":
        assert SUPPORTS_TRANSFER
        assert port == PUBLIC_PORT, port
        c2, _p, _d = relay_login_step(t0, intent=3, expect_own_success=True)
        backend_relay_finish(c2, t0)
    else:
        assert kind == "ready" and HAS_CONFIG and not SUPPORTS_TRANSFER
        c2, _p, _d = relay_login_step(t0, intent=2, expect_own_success=True)
        backend_relay_finish(c2, t0)
    print(f"E2E_PASS total={time.time()-t0:.1f}s")


if __name__ == "__main__":
    main()
