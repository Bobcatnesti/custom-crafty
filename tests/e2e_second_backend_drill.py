#!/usr/bin/env python3
"""Live second-backend drill (M5): register `test_by_user` dynamically in a
Front Door process that already serves GC1, run a real wake cycle on it,
then unregister it — all without restarting the Front Door.

Prerequisites (isolated Crafty, done once by hand/setup — see docs/ENVIRONMENT.md):
  - test_by_user merged into the `frontdoor` role (tools/provision-frontdoor-user.py)
  - its container port published on host loopback (25570 -> 25565)
  - its jar temporarily the pinned vanilla 26.2 (the UI wizard had fetched 26.4);
    this script swaps the 26.4 jar back at the end if the .bak is present.
Run on the Wyse from repo root after `cargo build`:
    python3 tests/e2e_second_backend_drill.py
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
TEST_ID = "0fe14167-5f7e-44a8-ac38-aa8ce14705b4"
GC1_DIR = Path(f"/home/bobcat/dev/crafty4-isolated/data/servers/{GC1_ID}")
TEST_DIR = Path(f"/home/bobcat/dev/crafty4-isolated/data/servers/{TEST_ID}")
GC1_PROPS = GC1_DIR / "server.properties"
TEST_PROPS = TEST_DIR / "server.properties"
GC1_PUBLIC, GC1_LOCAL = 25567, 25566
TEST_PUBLIC, TEST_LOCAL, TEST_BIND = 25571, 25570, 25565
ADMIN_PORT = int(os.environ.get("M5_ADMIN_PORT", "26566"))
CFG = Path("/tmp/frontdoor-second.toml")
STATE = Path("/tmp/frontdoor-second-state.json")
TOKEN_FILE = Path("/tmp/frontdoor-second-token.txt")
LOG = Path("/tmp/frontdoor-second.log")
TOKEN = secrets.token_hex(32)
PINNED_26_2_SHA1 = "823e2250d24b3ddac457a60c92a6a941943fcd6a"

sys.path.insert(0, str(ROOT / "tests"))
from e2e_fake_client import Conn, packet, parse_str  # noqa: E402


def check(cond, label):
    print(("PASS " if cond else "FAIL ") + label, flush=True)
    if not cond:
        raise AssertionError(label)


def props_dict(path):
    out = {}
    for line in path.read_text().splitlines():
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
            if admin("GET", "/health")[0] == 200:
                return proc
        except Exception:
            pass
        time.sleep(0.5)
    raise AssertionError("admin health never came up")


def stop_frontdoor(proc, sig=signal.SIGTERM):
    if proc and proc.poll() is None:
        proc.send_signal(sig)
        try:
            proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=10)


def status_sleeping(port):
    # Sleeping status is backend-faithful now (same MOTD live/asleep), so
    # asleep-ness comes from Front Door's own admin lifecycle view.
    c = Conn(port)
    c.send_handshake(port, 1)
    c.s.sendall(packet(0, b""))
    _pid, data = c.read_packet()
    _text, _ = parse_str(data, 0)
    c.close()
    sid = {GC1_PUBLIC: GC1_ID, TEST_PUBLIC: TEST_ID}.get(port)
    if sid is None:
        return False
    try:
        status, body = admin("GET", f"/backends/{sid}")
        return status == 200 and body.get("lifecycle") == "stopped"
    except Exception:
        return False


def wait_sleeping(port, timeout=60):
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            if status_sleeping(port):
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
    import hashlib

    gc1_original = GC1_PROPS.read_bytes()
    pristine_backup = Path("/tmp/testbyuser-server.properties.pre-m5")
    test_original = pristine_backup.read_bytes() if pristine_backup.is_file() else TEST_PROPS.read_bytes()
    eula_original = None
    proc = None
    try:
        jar = TEST_DIR / "vanilla.jar"
        sha1 = hashlib.sha1(jar.read_bytes()).hexdigest()
        check(sha1 == PINNED_26_2_SHA1, f"test_by_user jar is pinned 26.2 (sha1 {sha1[:12]}...)")

        # Test setup (idempotent): offline mode + minimized world for a fast,
        # small first boot. Restored byte-for-byte in `finally`.
        additions = {
            "online-mode": "false", "white-list": "false",
            "enforce-whitelist": "false", "level-type": "minecraft:flat",
            "generate-structures": "false", "difficulty": "peaceful",
            "gamemode": "survival", "spawn-protection": "0",
            "view-distance": "2", "simulation-distance": "2",
            "max-players": "5", "network-compression-threshold": "-1",
        }
        lines = TEST_PROPS.read_text().splitlines()
        keys = {l.split("=", 1)[0].strip() for l in lines if "=" in l and not l.startswith("#")}
        for k, v in additions.items():
            if k not in keys:
                lines.append(f"{k}={v}")
        TEST_PROPS.write_text("\n".join(lines) + "\n")
        eula = TEST_DIR / "eula.txt"
        eula_original = eula.read_bytes() if eula.is_file() else None
        # Crafty checks the eula first line by exact match without stripping
        # the newline ("eula=true\n" fails) and then silently refuses to
        # start — so write it with NO trailing newline, like Crafty itself.
        if eula_original != b"eula=true":
            eula.write_text("eula=true")
            assert eula.read_bytes() == b"eula=true"

        for p in (STATE, Path("/tmp/gc1-properties-journal.json"),
                  Path("/tmp/testbyuser-properties-journal.json")):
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
public_port = {GC1_PUBLIC}
local_port = {GC1_LOCAL}
transfer_host = "127.0.0.1"
server_dir = "{GC1_DIR}"
loopback_bind = false
protocol_version = 776
server_version_name = "26.2"
max_players = 5
wake_timeout_secs = 300
idle_timeout_secs = 15
auto_shutdown = true
''')
        proc = start_frontdoor()
        status, body = admin("GET", "/backends")
        ids = [b["id"] for b in body["backends"]]
        check(status == 200 and ids == ["gc1"], f"initial backends = {ids} (GC1 only, from TOML)")

        test_cfg = {
            "id": "testbyuser", "name": "test_by_user",
            "crafty_server_id": TEST_ID,
            "public_port": TEST_PUBLIC, "local_port": TEST_LOCAL,
            "transfer_host": "127.0.0.1", "server_dir": str(TEST_DIR),
            "loopback_bind": False, "bind_port": TEST_BIND,
            "protocol_version": 776, "server_version_name": "26.2",
            "max_players": 5, "motd": None,
            "wake_timeout_secs": 300, "idle_timeout_secs": 15,
            "auto_shutdown": True,
        }
        status, body = admin("POST", "/backends/register",
                             {"config": test_cfg, "enabled": True})
        check(status == 201 and body["listening"] is True and body["registered_via_admin"] is True,
              "dynamic register+enable test_by_user (no restart)")
        check(body["bind_port"] == TEST_BIND, "status reports effective bind_port 25565")
        p = props_dict(TEST_PROPS)
        check(p.get("server-port") == "25565" and p.get("server-ip") == ""
              and p.get("accepts-transfers") == "true",
              "journal applied Docker shape (blank ip, bind port, accepts-transfers)")
        check(wait_sleeping(TEST_PUBLIC, 15), "test_by_user sleeping status on 25571")
        check(wait_sleeping(GC1_PUBLIC, 15), "GC1 still sleeping on 25567 (same process)")

        status, _ = admin("POST", "/backends/register",
                          {"config": test_cfg, "enabled": True})
        check(status == 409, "duplicate register -> 409")

        env = dict(os.environ, FRONTDOOR_PUBLIC_PORT=str(TEST_PUBLIC))
        r = subprocess.run([sys.executable, str(ROOT / "tests/e2e_fake_client.py")],
                           env=env, timeout=360, capture_output=True, text=True)
        print(r.stdout[-1500:])
        check(r.returncode == 0, "fake-client wake/transfer cycle on test_by_user")
        check(wait_sleeping(TEST_PUBLIC, 60), "test_by_user idle-stopped (sleeping again)")

        status, body = admin("GET", "/backends/gc1")
        check(status == 200 and body["listening"] is True,
              "GC1 still listening after test_by_user cycle (same process)")

        status, body = admin("POST", f"/backends/{TEST_ID}/unregister")
        check(status == 200 and body["id"] == "testbyuser", "unregister test_by_user by crafty UUID")
        check(admin("GET", "/backends/testbyuser")[0] == 404, "unregistered backend -> 404")
        p = props_dict(TEST_PROPS)
        check("accepts-transfers" not in p and "server-ip" not in p,
              "unregister restored journaled properties")
        status, body = admin("GET", "/backends/gc1")
        check(body["listening"] is True, "GC1 unaffected by unregister")
        print("SECOND_BACKEND_PASS")
    finally:
        if proc is not None and proc.poll() is None:
            try:
                admin("POST", "/backends/testbyuser/enable", {"enabled": False})
            except Exception:
                pass
            stop_frontdoor(proc)
        # Restore files byte-for-byte and swap the 26.4 jar back.
        try:
            eula = TEST_DIR / "eula.txt"
            if eula_original is None:
                eula.unlink(missing_ok=True)
            else:
                eula.write_bytes(eula_original)
        except Exception as e:
            print(f"WARNING eula restore failed: {e}")
        try:
            TEST_PROPS.write_bytes(test_original)
            GC1_PROPS.write_bytes(gc1_original)
        except Exception as e:
            print(f"WARNING props restore failed: {e}")
        bak = TEST_DIR / "vanilla.jar.26.4.bak"
        jar = TEST_DIR / "vanilla.jar"
        if bak.is_file() and jar.is_file():
            try:
                jar.unlink()
                bak.rename(jar)
                print(f"restored 26.4 jar (size {jar.stat().st_size})")
            except Exception as e:
                print(f"WARNING jar swap-back failed: {e}")
        for name in ("gc1", "testbyuser"):
            try:
                Path(f"/tmp/{name}-properties-journal.json").unlink(missing_ok=True)
            except Exception:
                pass
        for p in (STATE, TOKEN_FILE, CFG, LOG):
            try:
                p.unlink(missing_ok=True)
            except Exception:
                pass


if __name__ == "__main__":
    main()
