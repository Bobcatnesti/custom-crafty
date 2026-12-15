#!/usr/bin/env python3
"""Per-version live cycle drill (M8): sleeping status -> fake-client
wake/hold/Transfer -> backend relay -> idle-stop, for one protocol version.

Env (required unless noted):
  M8_VERSION_NAME   e.g. 26.3 (sleeping-status name)
  M8_PROTOCOL       e.g. 777 (must match fake-client profile + backend jar)
  M8_SERVER_ID      Crafty server UUID
  M8_SERVER_DIR     host path of the Crafty server directory
  M8_LOCAL_PORT     hostpublished port reaching the backend (probe target)
  M8_PUBLIC_PORT    Front Door public port for this test
  M8_BIND_PORT      in-namespace server-port (default 0 = same as local)
  FRONTDOOR_BIN     default target/debug/frontdoor
Run on the Wyse from repo root after `cargo build`:
  M8_VERSION_NAME=26.3 M8_PROTOCOL=777 ... python3 tests/e2e_version_cycle.py
"""
import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
VERSION = os.environ["M8_VERSION_NAME"]
PROTOCOL = os.environ["M8_PROTOCOL"]
SERVER_ID = os.environ["M8_SERVER_ID"]
SERVER_DIR = os.environ["M8_SERVER_DIR"]
LOCAL_PORT = int(os.environ["M8_LOCAL_PORT"])
PUBLIC_PORT = int(os.environ["M8_PUBLIC_PORT"])
BIND_PORT = int(os.environ.get("M8_BIND_PORT", "0"))
BIN = os.environ.get("FRONTDOOR_BIN", str(ROOT / "target/debug/frontdoor"))
CFG = Path("/tmp/frontdoor-m8.toml")
STATE = Path("/tmp/frontdoor-m8-state.json")
JOURNAL = Path("/tmp/m8test-properties-journal.json")
LOG = Path("/tmp/frontdoor-m8.log")

os.environ["FRONTDOOR_PUBLIC_PORT"] = str(PUBLIC_PORT)
os.environ["FRONTDOOR_PROTOCOL"] = PROTOCOL
sys.path.insert(0, str(ROOT / "tests"))
from e2e_fake_client import Conn, packet, parse_str  # noqa: E402


def check(cond, label):
    print(("PASS " if cond else "FAIL ") + label, flush=True)
    if not cond:
        raise AssertionError(label)


def sleeping():
    # Sleeping status is now backend-faithful (same MOTD live or asleep),
    # so asleep-ness is asked from Crafty directly: running == False.
    # (The status ping is still exercised by the fake client separately.)
    import json as _json
    import ssl as _ssl
    import urllib.request as _urlreq

    token = Path("/home/bobcat/dev/crafty4-isolated/frontdoor-key.txt").read_text().strip()
    req = _urlreq.Request(
        "https://192.168.1.244:8444/api/v2/servers/status/",
        headers={"Authorization": "Bearer " + token},
    )
    with _urlreq.urlopen(req, context=_ssl._create_unverified_context(), timeout=10) as r:
        data = _json.loads(r.read().decode())
    for x in data.get("data") or []:
        if x.get("id") == SERVER_ID:
            return x.get("running") is False
    return False


def wait_sleeping(timeout=60):
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            if sleeping():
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
    proc = None
    try:
        STATE.unlink(missing_ok=True)
        JOURNAL.unlink(missing_ok=True)
        # Per-backend last-seen ping cache (state dir + "<id>-last-seen.json")
        # would otherwise seed a stale discovered identity from prior cycles.
        (STATE.parent / "m8test-last-seen.json").unlink(missing_ok=True)
        CFG.write_text(f'''state_file = "{STATE}"
profiles_file = "{ROOT}/profiles.json"

[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "/home/bobcat/dev/crafty4-isolated/frontdoor-key.txt"
allow_insecure_tls = true

[limits]
max_total_connections = 100
max_waiting_per_backend = 10

[[backends]]
id = "m8test"
name = "M8-{VERSION}"
crafty_server_id = "{SERVER_ID}"
public_port = {PUBLIC_PORT}
local_port = {LOCAL_PORT}
bind_port = {BIND_PORT}
transfer_host = "127.0.0.1"
server_dir = "{SERVER_DIR}"
loopback_bind = false
# protocol_version/server_version_name intentionally unset: the backend's
# protocol+version are discovered from its own status ping at wake time.
max_players = 5
wake_timeout_secs = 300
idle_timeout_secs = 15
auto_shutdown = true
''')
        log = open(LOG, "ab")
        proc = subprocess.Popen([BIN, "--config", str(CFG)], stdout=log, stderr=log)
        time.sleep(3)
        check(proc.poll() is None, "frontdoor started")
        check(wait_sleeping(10), f"{VERSION}: sleeping status before wake")
        env = dict(
            os.environ,
            FRONTDOOR_PUBLIC_PORT=str(PUBLIC_PORT),
            FRONTDOOR_PROTOCOL=PROTOCOL,
        )
        r = subprocess.run(
            [sys.executable, str(ROOT / "tests/e2e_fake_client.py")],
            env=env,
            timeout=360,
            capture_output=True,
            text=True,
        )
        print(r.stdout[-1500:])
        if r.returncode != 0:
            print(r.stderr[-1000:], file=sys.stderr)
        check(r.returncode == 0, f"{VERSION}: fake-client wake/transfer cycle")
        check(wait_sleeping(60), f"{VERSION}: idle-stop back to sleeping")
        print(f"VERSION_CYCLE_PASS {VERSION} protocol={PROTOCOL}")
    finally:
        if proc is not None and proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
        for p in (STATE, JOURNAL):
            try:
                p.unlink(missing_ok=True)
            except Exception:
                pass


if __name__ == "__main__":
    main()
