#!/usr/bin/env python3
"""Live M5 admin-API drill against the real GC1 backend (isolated Crafty).

Run on the Wyse from the repo root after `cargo build`:
    python3 tests/e2e_admin_drill.py

What it proves, in one Front Door process lifetime sequence:
  start (journal applies desired props) -> sleeping status -> admin disable
  (listener stops, props restored, journal gone) -> admin re-enable ->
  kill -9 crash (props+journal survive) -> restart reconciles -> real fake-
  client wake/transfer/idle-stop cycle -> simulated crash-mid-disable state
  (registry disabled + journal present) -> restart restores props ->
  admin re-enable. GC1 server.properties is restored byte-for-byte at the end.
Env: FRONTDOOR_BIN, M5_ADMIN_PORT (default 26566).
"""
import json
import os
import secrets
import signal
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = os.environ.get("FRONTDOOR_BIN", str(ROOT / "target/debug/frontdoor"))
GC1_ID = "d4e897b0-5207-4fd5-b70c-547333fce609"
SERVER_DIR = Path(f"/home/bobcat/dev/crafty4-isolated/data/servers/{GC1_ID}")
PROPS = SERVER_DIR / "server.properties"
PUBLIC_PORT = 25567
LOCAL_PORT = 25566
ADMIN_PORT = int(os.environ.get("M5_ADMIN_PORT", "26566"))
CFG = Path("/tmp/frontdoor-m5.toml")
STATE = Path("/tmp/frontdoor-m5-state.json")
JOURNAL = Path("/tmp/gc1-properties-journal.json")
TOKEN_FILE = Path("/tmp/frontdoor-admin-token.txt")
LOG = Path("/tmp/frontdoor-m5.log")
TOKEN = secrets.token_hex(32)

sys.path.insert(0, str(ROOT / "tests"))
os.environ["FRONTDOOR_PUBLIC_PORT"] = str(PUBLIC_PORT)
from e2e_fake_client import Conn, packet, parse_str  # noqa: E402


def check(cond, label):
    print(("PASS " if cond else "FAIL ") + label, flush=True)
    if not cond:
        raise AssertionError(label)


def props_dict():
    out = {}
    for line in PROPS.read_text().splitlines():
        if "=" in line and not line.lstrip().startswith("#"):
            k, v = line.split("=", 1)
            out[k.strip()] = v.strip()
    return out


def admin(method, path, body=None, token=TOKEN):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        f"http://127.0.0.1:{ADMIN_PORT}{path}", data=data, method=method
    )
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    if data:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status, json.loads(r.read().decode() or "{}")
    except urllib.error.HTTPError as e:
        raw = e.read().decode(errors="replace")
        try:
            return e.code, json.loads(raw or "{}")
        except Exception:
            return e.code, {"raw": raw[:200]}


def start_frontdoor():
    log = open(LOG, "ab")
    proc = subprocess.Popen([BIN, "--config", str(CFG)], stdout=log, stderr=log)
    deadline = time.time() + 15
    while time.time() < deadline:
        if proc.poll() is not None:
            raise AssertionError(f"frontdoor exited early rc={proc.returncode}; see {LOG}")
        try:
            status, _ = admin("GET", "/health")
            if status == 200:
                return proc
        except Exception:
            pass
        time.sleep(0.5)
    raise AssertionError("admin health never came up")


def stop_frontdoor(proc, sig=signal.SIGTERM):
    if proc.poll() is not None:
        return
    proc.send_signal(sig)
    try:
        proc.wait(timeout=15)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=10)


def status_sleeping():
    # Sleeping status is backend-faithful now (same MOTD live/asleep), so
    # asleep-ness comes from Front Door's own admin lifecycle view.
    c = Conn(PUBLIC_PORT)
    c.send_handshake(PUBLIC_PORT, 1)
    c.s.sendall(packet(0, b""))
    _pid, data = c.read_packet()
    text, _ = parse_str(data, 0)
    c.close()
    try:
        status, body = admin("GET", f"/backends/{GC1_ID}")
        return status == 200 and body.get("lifecycle") == "stopped", text
    except Exception:
        return False, text


def tcp_ok():
    try:
        with socket.create_connection(("127.0.0.1", PUBLIC_PORT), timeout=2):
            return True
    except OSError:
        return False


def wait_sleeping(timeout=45):
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            ok, _ = status_sleeping()
            if ok:
                return True
        except Exception:
            pass
        time.sleep(3)
    return False


def main():
    # SIGTERM -> KeyboardInterrupt so finally-cleanup runs (audit M13).
    def _term(signum, frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, _term)
    original_props = PROPS.read_bytes()
    proc = None
    try:
        # Test setup: remove accepts-transfers so journal apply/restore is
        # observable (desired=true applies it; restore removes it again).
        lines = [
            l for l in PROPS.read_text().splitlines()
            if not l.startswith("accepts-transfers=")
        ]
        PROPS.write_text("\n".join(lines) + "\n")
        for p in (STATE, JOURNAL):
            p.unlink(missing_ok=True)
        # 0600 from creation (audit M14): no world-readable window.
        _fd = os.open(TOKEN_FILE, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        os.fchmod(_fd, 0o600)
        with os.fdopen(_fd, "w") as _f:
            _f.write(TOKEN)
        CFG.write_text(f'''state_file = "{STATE}"

[admin]
bind = "127.0.0.1"
port = {ADMIN_PORT}
token_file = "{TOKEN_FILE}"

[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "/home/bobcat/dev/crafty4-isolated/frontdoor-key.txt"
allow_insecure_tls = true

[limits]
max_total_connections = 100
max_waiting_per_backend = 10

[[backends]]
id = "gc1"
name = "GC1-Minimal-26.2"
crafty_server_id = "{GC1_ID}"
public_port = {PUBLIC_PORT}
local_port = {LOCAL_PORT}
transfer_host = "127.0.0.1"
server_dir = "{SERVER_DIR}"
loopback_bind = false
protocol_version = 776
server_version_name = "26.2"
max_players = 5
wake_timeout_secs = 300
idle_timeout_secs = 15
auto_shutdown = true
''')

        proc = start_frontdoor()
        check(admin("GET", "/backends", token=None)[0] == 401, "no-token admin request -> 401")
        status, body = admin("GET", "/backends")
        check(status == 200 and body["backends"][0]["listening"] is True,
              "startup: gc1 listening via admin API")
        check(props_dict().get("accepts-transfers") == "true" and JOURNAL.is_file(),
              "startup: journal applied (accepts-transfers=true, journal present)")
        check(props_dict().get("server-ip") == "" and props_dict().get("server-port") == "25566",
              "startup: Docker shape preserved (server-ip blank, server-port 25566)")
        ok, _ = status_sleeping()
        check(ok, "status ping sleeping (no wake)")

        # Disable by Crafty UUID (the shape the Config-page.Save handler sends).
        status, body = admin("POST", f"/backends/{GC1_ID}/enable",
                             {"enabled": False, "auto_shutdown": True, "idle_timeout_secs": 15})
        check(status == 200 and body["enabled"] is False and body["listening"] is False,
              "admin disable by crafty UUID")
        time.sleep(0.3)
        check(not tcp_ok(), "disabled: public port closed")
        check("accepts-transfers" not in props_dict() and not JOURNAL.is_file(),
              "disabled: properties restored, journal gone")

        # Re-enable, then kill -9 (crash) and restart.
        status, body = admin("POST", "/backends/gc1/enable", {"enabled": True})
        check(status == 200 and body["listening"] is True, "admin re-enable by local id")
        stop_frontdoor(proc, signal.SIGKILL)
        proc = None
        check(props_dict().get("accepts-transfers") == "true" and JOURNAL.is_file(),
              "after kill -9: desired props + journal survive")
        proc = start_frontdoor()
        status, body = admin("GET", "/backends/gc1")
        check(status == 200 and body["listening"] is True, "after crash restart: reconciled listening")
        check(wait_sleeping(10), "after crash restart: sleeping status")

        # Real wake cycle through the dynamically managed listener.
        env = dict(os.environ, FRONTDOOR_PUBLIC_PORT=str(PUBLIC_PORT))
        r = subprocess.run([sys.executable, str(ROOT / "tests/e2e_fake_client.py")],
                           env=env, timeout=300, capture_output=True, text=True)
        print(r.stdout[-1200:])
        check(r.returncode == 0, "fake-client wake/transfer cycle after dynamic enable")
        check(wait_sleeping(45), "idle-stop after cycle (sleeping again)")

        # Simulated crash-mid-disable: graceful stop (journal stays by
        # design), registry flipped disabled, restart must restore props.
        stop_frontdoor(proc)
        proc = None
        state = json.loads(STATE.read_text())
        state["backends"]["gc1"]["enabled"] = False
        STATE.write_text(json.dumps(state))
        check(JOURNAL.is_file() and props_dict().get("accepts-transfers") == "true",
              "simulated crash-mid-disable state prepared (journal present, desired props)")
        proc = start_frontdoor()
        status, body = admin("GET", "/backends/gc1")
        check(body["enabled"] is False and body["listening"] is False,
              "restart with disabled+journal: not listening")
        check("accepts-transfers" not in props_dict() and not JOURNAL.is_file(),
              "restart reconciler restored properties and cleared journal")

        status, body = admin("POST", "/backends/gc1/enable", {"enabled": True})
        check(status == 200 and body["listening"] is True, "final admin re-enable")
        check(wait_sleeping(10), "final: sleeping status serving")
        print("M5_DRILL_PASS")
    finally:
        if proc is not None and proc.poll() is None:
            try:
                admin("POST", "/backends/gc1/enable", {"enabled": False})
            except Exception:
                pass
            stop_frontdoor(proc)
        # Restore GC1 properties byte-for-byte and clean temp state.
        try:
            PROPS.write_bytes(original_props)
        except Exception as e:
            print(f"WARNING restore GC1 props failed: {e}")
        for p in (JOURNAL, STATE, TOKEN_FILE, CFG, LOG):
            try:
                p.unlink(missing_ok=True)
            except Exception:
                pass


if __name__ == "__main__":
    main()
