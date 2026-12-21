#!/usr/bin/env python3
"""M10 rollback drill: new binary -> old binary -> new binary on one state dir.

Proves that a release can be rolled back without losing the persisted registry
(and rolled forward again). Uses the mock status path only: no Crafty and no
Minecraft server are needed.

    uv run python packaging/rollback_drill.py \
        --new-bin target/release/frontdoor \
        --old-bin /tmp/fd-old/target/release/frontdoor

Exit 0 prints ROLLBACK_DRILL_PASS; any failure prints ROLLBACK_DRILL_FAIL with
the phase and the captured log. Temp dir removed unless --keep.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO_ROOT / "tools"))
from load_test import free_ports, status_ping, write_config  # noqa: E402


def wait_port(port: int, proc: subprocess.Popen, timeout: float = 20.0) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"process exited with {proc.returncode}")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.5):
                return
        except OSError:
            time.sleep(0.1)
    raise RuntimeError(f"port {port} did not open in {timeout}s")


def run_phase(name: str, binary: Path, cfg: Path, port: int, logdir: Path) -> dict:
    log = (logdir / f"{name}.log").open("w", encoding="utf-8")
    proc = subprocess.Popen([str(binary), "--config", str(cfg)],
                            cwd=str(REPO_ROOT), stdout=log, stderr=subprocess.STDOUT)
    try:
        wait_port(port, proc)
        status = status_ping(port)
        if status.get("players", {}).get("online") != 0:
            raise RuntimeError(f"unexpected status: {status}")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=5)
        log.close()
    text = (logdir / f"{name}.log").read_text(encoding="utf-8", errors="replace")
    errors = [ln for ln in text.splitlines() if " ERROR " in ln]
    if errors:
        raise RuntimeError(f"ERROR in log: {errors[0]}")
    return status


def read_state(state_file: Path) -> list:
    data = json.loads(state_file.read_text(encoding="utf-8"))
    backends = data.get("backends")
    if isinstance(backends, dict):  # persisted registry keys entries by id
        backends = list(backends.values())
    if not isinstance(backends, list) or not backends:
        raise RuntimeError(f"state file has no backends: {data}")
    return backends


def main() -> int:
    ap = argparse.ArgumentParser(description="M10 rollback drill (mock status path)")
    ap.add_argument("--new-bin", required=True)
    ap.add_argument("--old-bin", required=True)
    ap.add_argument("--port-base", type=int, default=32000)
    ap.add_argument("--keep", action="store_true")
    args = ap.parse_args()

    new_bin = Path(args.new_bin).resolve()
    old_bin = Path(args.old_bin).resolve()
    for b in (new_bin, old_bin):
        if not b.is_file():
            print(f"ROLLBACK_DRILL_FAIL: missing binary {b}", file=sys.stderr)
            return 2

    tmp = Path(tempfile.mkdtemp(prefix="frontdoor-rollback-"))
    try:
        public = free_ports(args.port_base, 1)
        local = free_ports(args.port_base + 1000, 1)
        cfg = write_config(tmp, 1, public, local)
        port = public[0]
        state_file = tmp / "state.json"

        print("phase 1: new binary writes state")
        run_phase("new-1", new_bin, cfg, port, tmp)
        before = read_state(state_file)

        print("phase 2: roll back to the old binary")
        run_phase("old", old_bin, cfg, port, tmp)
        after = read_state(state_file)
        if [b.get("id") for b in before] != [b.get("id") for b in after]:
            raise RuntimeError(f"registry changed across rollback: {before} -> {after}")

        print("phase 3: roll forward to the new binary")
        run_phase("new-2", new_bin, cfg, port, tmp)
        final = read_state(state_file)
        if [b.get("id") for b in final] != [b.get("id") for b in before]:
            raise RuntimeError(f"registry changed across roll-forward: {final}")

        print(f"ROLLBACK_DRILL_PASS: {len(before)} backend(s) preserved through "
              "new -> old -> new")
        return 0
    except Exception as exc:  # noqa: BLE001 - report any failure kind
        print(f"ROLLBACK_DRILL_FAIL: {exc}")
        for log in sorted(tmp.glob("*.log")):
            print(f"--- {log.name} ---")
            print(log.read_text(encoding="utf-8", errors="replace")[-2000:])
        return 1
    finally:
        if args.keep:
            print(f"kept: {tmp}")
        else:
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
