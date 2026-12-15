#!/usr/bin/env python3
"""Live wrong-server guardrail test (phase 3 acceptance).

A foreign process squats on the backend's local port answering status
pings, while Crafty reports THIS backend stopped. Front Door must refuse
to relay the player into the squatter: player gets a PORT_IN_USE login
disconnect, and the squatter receives no relayed connection (only the
status probes themselves).

Requires: the built Front Door binary and the isolated Crafty fixture
(GC1-Minimal stopped; its Crafty id is used as the stopped backend).
Prints DECOY_GUARDRAIL_PASS on success. Cleans up everything it starts.
"""
import json
import shutil
import signal
import socket
import ssl
import subprocess
import sys
import threading
import time
import urllib.request
import uuid
from pathlib import Path

HOME = Path.home()
BIN = HOME / "dev" / "custom-crafty" / "target" / "debug" / "frontdoor"
PROFILES = HOME / "dev" / "custom-crafty" / "profiles.json"
TOKEN = HOME / "dev" / "crafty4-isolated" / "frontdoor-key.txt"
RUN = Path("/tmp/decoy-guardrail-run")
GC1_ID = "d4e897b0-5207-4fd5-b70c-547333fce609"  # GC1-Minimal-26.2, must be stopped
LOCAL_PORT = 26155   # fake squatter binds here; FD local_port points here
PUBLIC_PORT = 26156  # FD public listener the fake player connects to
STATUS_JSON = json.dumps({
    "version": {"name": "DecoySquat", "protocol": 776},
    "players": {"max": 20, "online": 0},
    "description": "foreign squatter",
})

squat_conns = 0
squat_extra_bytes = 0
squat_lock = threading.Lock()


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


def read_exact(conn, n):
    buf = b""
    deadline = time.monotonic() + 300  # absolute cap (audit M6)
    while len(buf) < n:
        chunk = conn.recv(n - len(buf))
        if not chunk:
            return None
        if time.monotonic() > deadline:
            raise TimeoutError(f"read_exact({n}) exceeded 300s deadline at {len(buf)} bytes")
        buf += chunk
    return buf


def read_frame(conn):
    first = read_exact(conn, 1)
    if first is None:
        return None
    data = first
    while data[-1] & 0x80:
        nxt = read_exact(conn, 1)
        if nxt is None:
            return None
        data += nxt
    length, _ = read_varint(data, 0)
    return read_exact(conn, length)


def frame(pid, body=b""):
    payload = varint(pid) + body
    return varint(len(payload)) + payload


def mc_string(s):
    b = s.encode()
    return varint(len(b)) + b


def read_string(data, pos):
    n, pos = read_varint(data, pos)
    return data[pos:pos + n].decode("utf-8", "replace"), pos + n


def squatter_thread(stop):
    global squat_conns, squat_extra_bytes
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", LOCAL_PORT))
    srv.listen(16)
    srv.settimeout(0.5)
    while not stop.is_set():
        try:
            conn, _ = srv.accept()
        except socket.timeout:
            continue
        with squat_lock:
            squat_conns += 1
        threading.Thread(target=squat_conn, args=(conn,), daemon=True).start()
    srv.close()


def squat_conn(conn):
    """Answer one SLP probe; flag any extra bytes after the exchange."""
    global squat_extra_bytes
    conn.settimeout(2)
    try:
        hs = read_frame(conn)
        req = read_frame(conn)
        if hs is None or req is None:
            return
        conn.sendall(frame(0, mc_string(STATUS_JSON)))
        # Anything more arriving means FD relayed a player into us.
        conn.settimeout(1.5)
        extra = conn.recv(4096)
        if extra:
            with squat_lock:
                squat_extra_bytes += len(extra)
    except Exception:
        pass
    finally:
        conn.close()


def crafty_status():
    req = urllib.request.Request(
        "https://192.168.1.244:8444/api/v2/servers/status/",
        headers={"Authorization": "Bearer " + TOKEN.read_text().strip()},
    )
    with urllib.request.urlopen(req, context=ssl._create_unverified_context(), timeout=10) as r:
        data = json.loads(r.read().decode())
    return next((x.get("running") for x in data.get("data") or [] if x.get("id") == GC1_ID), None)


def fake_player_login():
    """Handshake (login, 776) + LoginStart; read frames until disconnect/timeout."""
    s = socket.create_connection(("127.0.0.1", PUBLIC_PORT), timeout=10)
    hs_body = varint(776) + mc_string("127.0.0.1") + PUBLIC_PORT.to_bytes(2, "big") + varint(2)
    s.sendall(frame(0, hs_body))
    ls_body = mc_string("DecoyProbe") + uuid.uuid4().bytes  # 776: name + mandatory UUID
    s.sendall(frame(0, ls_body))  # login_hello id 0 for 776
    s.settimeout(15)
    texts = []
    try:
        while len(texts) < 4:
            payload = read_frame(s)
            if payload is None:
                break
            pid, pos = read_varint(payload, 0)
            if pid == 0:  # login_disconnect (776): JSON string component
                txt, _ = read_string(payload, pos)
                texts.append(txt)
                break
            texts.append(f"<packet {pid}>")
    except (socket.timeout, ConnectionResetError):
        pass
    finally:
        s.close()
    return texts


def main():
    # SIGTERM -> KeyboardInterrupt so finally-cleanup runs (audit M13).
    def _term(signum, frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, _term)
    running = crafty_status()
    assert running is False, f"GC1 must be stopped for this test, crafty_running={running}"
    print("PASS GC1 confirmed stopped in Crafty", flush=True)

    RUN.mkdir(parents=True, exist_ok=True)
    # Scratch server_dir: Front Door requires one for an enabled backend
    # and journals server.properties writes into it — keep it off GC1's
    # real directory so the fixture's properties are never touched.
    sdir = RUN / "server-dir"
    sdir.mkdir(parents=True, exist_ok=True)
    (sdir / "server.properties").write_text(
        "server-port=25565\nserver-ip=\naccepts-transfers=false\nonline-mode=false\n")
    cfg = RUN / "frontdoor.toml"
    cfg.write_text(f'''state_file = "{RUN}/state.json"
profiles_file = "{PROFILES}"

[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "{TOKEN}"
allow_insecure_tls = true

[[backends]]
id = "decoy-backend"
name = "DecoyBackend"
crafty_server_id = "{GC1_ID}"
public_port = {PUBLIC_PORT}
local_port = {LOCAL_PORT}
transfer_host = "127.0.0.1"
server_dir = "{sdir}"
wake_timeout_secs = 60
idle_timeout_secs = 15
''')
    stop = threading.Event()
    t = threading.Thread(target=squatter_thread, args=(stop,), daemon=True)
    t.start()
    time.sleep(0.5)

    fd_log = open(RUN / "frontdoor.log", "ab")
    proc = subprocess.Popen([str(BIN), "--config", str(cfg)], stdout=fd_log, stderr=fd_log)
    try:
        time.sleep(3)
        assert proc.poll() is None, "frontdoor died at startup"
        texts = fake_player_login()
        print("player received:", texts, flush=True)
        joined = " ".join(texts)
        assert "PORT_IN_USE" in joined, f"expected PORT_IN_USE disconnect, got {texts!r}"
        print("PASS player refused with PORT_IN_USE disconnect", flush=True)
        time.sleep(2)  # let any (buggy) relay bytes land on the squatter
        with squat_lock:
            conns, extra = squat_conns, squat_extra_bytes
        print(f"squatter connections={conns} extra_bytes_after_probe={extra}", flush=True)
        assert extra == 0, f"Front Door relayed {extra} bytes into the squatter!"
        assert conns >= 1, "squatter never saw even a status probe (test vacuous)"
        print("PASS squatter got probes only, no relayed player connection", flush=True)
        print("DECOY_GUARDRAIL_PASS", flush=True)
        return 0
    except Exception as e:
        import traceback
        traceback.print_exc()
        print(f"DECOY_GUARDRAIL_FAIL: {e}", flush=True)
        try:
            print(open(RUN / "frontdoor.log").read()[-3000:], flush=True)
        except Exception:
            pass
        return 1
    finally:
        stop.set()
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
        fd_log.close()
        shutil.rmtree(RUN, ignore_errors=True)
        print("cleaned up", flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
