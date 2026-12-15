#!/usr/bin/env bash
set -uo pipefail
cd ~/dev/custom-crafty || exit 1
echo "===== [1/3] Bedrock RakNet e2e ====="
timeout 600 python3 -u tests/e2e_bedrock_raknet.py > /tmp/reg-raknet.out 2>&1
echo "raknet_rc=$?"
grep -E "PASS|FAIL" /tmp/reg-raknet.out | tail -5
echo "===== [2/3] Java bot spots (parallel x2, reuse+create) ====="
timeout 1500 python3 -u tools/crafty_bot_run.py --protocols 776,47,764,777 --parallel 2 --results /tmp/regression-results.jsonl > /tmp/reg-bots.out 2>&1
echo "bots_rc=$?"
grep -E "CRAFTY_BOT_PASS|CRAFTY_BOT_FAIL|BATCH" /tmp/reg-bots.out | head -12
echo "===== [3/3] Decoy guardrail ====="
# GC1 must be stopped for the decoy test (fixture requirement).
python3 - <<'PY'
import json, ssl, urllib.request
from pathlib import Path
tok = Path.home().joinpath("dev/crafty4-isolated/frontdoor-key.txt").read_text().strip()
def call(m, p, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request("https://192.168.1.244:8444" + p, data=data, method=m,
        headers={"Authorization": "Bearer " + tok})
    if data: req.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(req, context=ssl._create_unverified_context(), timeout=30) as r:
        return json.loads(r.read().decode() or "{}")
d = call("GET", "/api/v2/servers/status/")
gc1 = next((x for x in d.get("data") or [] if x.get("id") == "d4e897b0-5207-4fd5-b70c-547333fce609"), {})
print("GC1 running:", gc1.get("running"))
if gc1.get("running"):
    call("POST", "/api/v2/servers/d4e897b0-5207-4fd5-b70c-547333fce609/action/stop_server")
    print("stopped GC1 for decoy test")
PY
sleep 3
timeout 600 python3 -u tests/e2e_decoy_guardrail.py > /tmp/reg-decoy.out 2>&1
echo "decoy_rc=$?"
grep -E "PASS|FAIL" /tmp/reg-decoy.out | tail -5
echo "===== final state ====="
docker exec crafty4-isolated bash -c "ps aux | grep -E 'java|bedrock' | grep -v grep" || echo "no mc processes - clean"
ls ~/dev/crafty4-isolated/data/servers/ | grep -c . || true
