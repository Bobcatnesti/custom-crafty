#!/usr/bin/env bash
# Live E2E for the Front Door against a real minimized MC 26.2 backend in
# isolated Crafty. Run on the Wyse from the repo root after `cargo build`:
#   FRONTDOOR_E2E_CONFIG=/tmp/frontdoor-e2e.toml bash tests/e2e-run.sh
# Env: FRONTDOOR_BIN (default target/debug/frontdoor under repo root),
#      FRONTDOOR_E2E_CONFIG (default /tmp/frontdoor-e2e.toml),
#      FRONTDOOR_E2E_STATE (default /tmp/frontdoor-e2e-state.json),
#      FRONTDOOR_LOCAL_PORT (backend port to probe for stopped-ness, default 25566),
#      FRONTDOOR_PUBLIC_PORT (default 25567)
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
BIN="${FRONTDOOR_BIN:-$ROOT/target/debug/frontdoor}"
CFG="${FRONTDOOR_E2E_CONFIG:-/tmp/frontdoor-e2e.toml}"
STATE="${FRONTDOOR_E2E_STATE:-/tmp/frontdoor-e2e-state.json}"
export FRONTDOOR_PUBLIC_PORT="${FRONTDOOR_PUBLIC_PORT:-25567}"
LOCAL_PORT="${FRONTDOOR_LOCAL_PORT:-25566}"
FAIL=0
# Auto-generate the default GC1 config from the committed template when absent
# (/tmp is wiped on reboot; custom FRONTDOOR_E2E_CONFIG paths are left alone).
if [ ! -f "$CFG" ] && [ "$CFG" = "/tmp/frontdoor-e2e.toml" ] && [ -f "$ROOT/tests/frontdoor-e2e.toml" ]; then
  cp "$ROOT/tests/frontdoor-e2e.toml" "$CFG"
  echo "generated $CFG from tests/frontdoor-e2e.toml template"
fi

check_stopped() {
    # Sleeping status is backend-faithful now (identical MOTD live/asleep),
    # so ask Crafty directly whether the backend process is stopped.
    # (Config gives base_url/token_file/crafty_server_id for the GC1 entry;
    # a raw TCP connect to the Docker-published port succeeds against
    # docker-proxy even when the server process is gone, so not that.)
    CFG_PATH="$CFG" ROOT="$ROOT" python3 - <<'PY'
import json, os, re, ssl, sys, urllib.request
cfg = open(os.environ["CFG_PATH"]).read()
def grab(key):
    m = re.search(rf'^{key}\s*=\s*"([^"]+)"', cfg, re.M)
    return m.group(1) if m else ""
base = grab("base_url").rstrip("/")
token = open(grab("token_file")).read().strip()
sid = grab("crafty_server_id")
req = urllib.request.Request(base + "/api/v2/servers/status/",
                             headers={"Authorization": "Bearer " + token})
ctx = ssl._create_unverified_context()
with urllib.request.urlopen(req, context=ctx, timeout=10) as r:
    data = json.loads(r.read().decode())
running = next((x.get("running") for x in data.get("data") or [] if x.get("id") == sid), None)
print(f"crafty running[{sid}] = {running}")
sys.exit(0 if running is False else 1)
PY
}

rm -f "$STATE" /tmp/frontdoor-e2e.log
"$BIN" --config "$CFG" > /tmp/frontdoor-e2e.log 2>&1 &
FD_PID=$!
trap 'kill -TERM "$FD_PID" 2>/dev/null || true' EXIT
echo "frontdoor pid=$FD_PID cfg=$CFG"
sleep 3

echo "=== cycle 1 ==="
timeout 300 python3 tests/e2e_fake_client.py; rc=$?; echo "cycle1_exit=$rc"; [ "$rc" -ne 0 ] && FAIL=1
sleep 30
check_stopped && echo "IDLE_STOP_1_OK stopped" || { echo "IDLE_STOP_1_FAIL still running"; FAIL=1; }

echo "=== cycle 2 (same process: stale-wake regression) ==="
timeout 300 python3 tests/e2e_fake_client.py; rc=$?; echo "cycle2_exit=$rc"; [ "$rc" -ne 0 ] && FAIL=1
sleep 30
check_stopped && echo "IDLE_STOP_2_OK stopped" || { echo "IDLE_STOP_2_FAIL still running"; FAIL=1; }

echo "=== early disconnect during Starting (idle-leak regression) ==="
timeout 60 python3 tests/e2e_early_disconnect.py; rc=$?; echo "early_exit=$rc"; [ "$rc" -ne 0 ] && FAIL=1
sleep 90
check_stopped && echo "EARLY_DISCONNECT_IDLE_OK stopped (early-disconnect idle-leak fixed)" || { echo "EARLY_DISCONNECT_IDLE_FAIL still running (early-disconnect idle-leak)"; FAIL=1; }

echo "=== frontdoor log tail ==="
tail -30 /tmp/frontdoor-e2e.log
kill -TERM "$FD_PID" 2>/dev/null
wait "$FD_PID" 2>/dev/null
echo "frontdoor_exit=$?"
exit $FAIL
