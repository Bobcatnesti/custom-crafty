#!/usr/bin/env python3
"""M9 load test: concurrent server-list pings across many sleeping backends.

Mock-only scale sweep (D-006): no Minecraft server and no Crafty are started.
The status path answers from the backend-faithful sleeping synthesis, so this
measures the Front Door's own concurrency, latency, memory and descriptor
behaviour - not Minecraft server performance.

Run on a Linux host (it reads /proc for RSS/fd metrics) with a built binary:

    uv run python tools/load_test.py --binary target/release/frontdoor
    uv run python tools/load_test.py --backends 16 --concurrency 128 --rounds 50

It prints a metrics line and LOAD_PASS, or LOAD_FAIL plus the reasons and the
Front Door log. The temporary config/state/log directory is removed unless
--keep is given.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HOST = "127.0.0.1"
REPO_ROOT = Path(__file__).resolve().parent.parent


def put_varint(n: int) -> bytes:
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def read_varint(sock: socket.socket) -> int:
    n = 0
    for shift in range(0, 35, 7):
        b = sock.recv(1)
        if not b:
            raise EOFError("connection closed while reading varint")
        n |= (b[0] & 0x7F) << shift
        if not b[0] & 0x80:
            return n
    raise ValueError("varint too long")


def recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("connection closed")
        buf += chunk
    return bytes(buf)


def status_ping(port: int, timeout: float = 5.0) -> dict:
    """One Minecraft status ping; returns the decoded status JSON."""
    with socket.create_connection((HOST, port), timeout=timeout) as s:
        host = HOST.encode()
        handshake = (
            put_varint(0)          # packet id: handshake
            + put_varint(776)      # protocol (only echoed back)
            + put_varint(len(host))
            + host
            + struct.pack(">H", port)
            + put_varint(1)        # next state: status
        )
        s.sendall(put_varint(len(handshake)) + handshake)
        s.sendall(put_varint(1) + put_varint(0))  # status request

        length = read_varint(s)
        body = recv_exact(s, length)

        # packet id + JSON string
        i = 0
        pid = 0
        shift = 0
        while True:
            b = body[i]
            i += 1
            pid |= (b & 0x7F) << shift
            shift += 7
            if not b & 0x80:
                break
        if pid != 0:
            raise ValueError(f"unexpected status packet id {pid}")
        slen = 0
        shift = 0
        while True:
            b = body[i]
            i += 1
            slen |= (b & 0x7F) << shift
            shift += 7
            if not b & 0x80:
                break
        return json.loads(body[i:i + slen].decode("utf-8"))


def free_ports(start: int, count: int) -> list[int]:
    ports: list[int] = []
    candidate = start
    while len(ports) < count:
        if candidate >= 65535:
            raise RuntimeError("no free port range found")
        with socket.socket() as s:
            try:
                s.bind((HOST, candidate))
                ports.append(candidate)
            except OSError:
                pass
        candidate += 1
    return ports


def write_config(tmp: Path, backends: int, public: list[int], local: list[int]) -> Path:
    token = tmp / "crafty-token.txt"
    token.write_text("load-test-token-0123456789\n", encoding="utf-8")
    os.chmod(token, 0o600)

    lines = [
        f'state_file = "{tmp / "state.json"}"',
        f'profiles_file = "{REPO_ROOT / "profiles.json"}"',
        "",
        "[crafty]",
        'base_url = "http://127.0.0.1:1"   # never contacted by the status path',
        f'token_file = "{token}"',
        "",
        "[limits]",
        "max_total_connections = 1000",
        "max_waiting_per_backend = 50",
        "",
    ]
    for i in range(backends):
        srv = tmp / f"server-{i}"
        srv.mkdir()
        (srv / "server.properties").write_text(
            f"online-mode=false\nwhite-list=false\nserver-port={local[i]}\n",
            encoding="utf-8",
        )
        lines += [
            "[[backends]]",
            f'id = "load-{i}"',
            f'name = "Load {i}"',
            f'crafty_server_id = "00000000-0000-4000-8000-{i:012x}"',
            f"public_port = {public[i]}",
            f"local_port = {local[i]}",
            'transfer_host = "127.0.0.1"',
            f'server_dir = "{srv}"',
            "protocol_version = 776",
            'server_version_name = "26.2"',
            "",
        ]
    cfg = tmp / "frontdoor.toml"
    cfg.write_text("\n".join(lines), encoding="utf-8")
    return cfg


def sample_process(pid: int) -> tuple[int, int]:
    """Return (RSS bytes, open fd count) from /proc."""
    rss = 0
    with open(f"/proc/{pid}/status", encoding="utf-8") as fh:
        for line in fh:
            if line.startswith("VmRSS:"):
                rss = int(line.split()[1]) * 1024
                break
    return rss, len(os.listdir(f"/proc/{pid}/fd"))


def main() -> int:
    ap = argparse.ArgumentParser(
        description="M9 load test: concurrent server-list pings across many "
                    "sleeping backends (mock-only scale sweep, D-006).",
        epilog="Examples: uv run python tools/load_test.py --binary "
               "target/release/frontdoor | uv run python tools/load_test.py "
               "--backends 16 --concurrency 128 --rounds 50")
    ap.add_argument("--backends", type=int, default=8)
    ap.add_argument("--concurrency", type=int, default=64)
    ap.add_argument("--rounds", type=int, default=25,
                    help="requests per worker (total = concurrency * rounds)")
    ap.add_argument("--binary", default="target/release/frontdoor")
    ap.add_argument("--port-base", type=int, default=31000)
    ap.add_argument("--max-rss-mb", type=int, default=256)
    ap.add_argument("--max-p99-ms", type=float, default=500.0)
    ap.add_argument("--keep", action="store_true", help="keep the temp dir and log")
    args = ap.parse_args()

    if not sys.platform.startswith("linux"):
        print("LOAD_FAIL: this harness reads /proc and must run on Linux", file=sys.stderr)
        return 2

    binary = (REPO_ROOT / args.binary).resolve()
    if not binary.is_file():
        print(f"LOAD_FAIL: binary not found: {binary}\n"
              "Build it first: cargo build --release", file=sys.stderr)
        return 2

    tmp = Path(tempfile.mkdtemp(prefix="frontdoor-load-"))
    log_path = tmp / "frontdoor.log"
    proc: subprocess.Popen | None = None
    try:
        public = free_ports(args.port_base, args.backends)
        local = free_ports(args.port_base + 1000, args.backends)
        cfg = write_config(tmp, args.backends, public, local)

        log = open(log_path, "w", encoding="utf-8")
        proc = subprocess.Popen([str(binary), "--config", str(cfg)],
                                cwd=str(REPO_ROOT), stdout=log,
                                stderr=subprocess.STDOUT)
        deadline = time.time() + 30
        while time.time() < deadline:
            if proc.poll() is not None:
                break
            try:
                with socket.create_connection((HOST, public[0]), timeout=0.5):
                    break
            except OSError:
                time.sleep(0.1)
        else:
            print("LOAD_FAIL: Front Door listeners did not come up in 30s")
            print(log_path.read_text(encoding="utf-8", errors="replace"))
            return 1
        if proc.poll() is not None:
            print(f"LOAD_FAIL: Front Door exited with {proc.returncode}")
            print(log_path.read_text(encoding="utf-8", errors="replace"))
            return 1

        rss0, fd0 = sample_process(proc.pid)
        latencies: list[float] = []
        errors: list[str] = []
        lock = threading.Lock()
        peak = {"rss": rss0, "fd": fd0}
        stop = threading.Event()

        def monitor() -> None:
            while not stop.is_set():
                try:
                    rss, fds = sample_process(proc.pid)
                except OSError:
                    return
                with lock:
                    peak["rss"] = max(peak["rss"], rss)
                    peak["fd"] = max(peak["fd"], fds)
                time.sleep(0.05)

        def worker(seed: int) -> None:
            rng = random.Random(seed)
            for _ in range(args.rounds):
                port = rng.choice(public)
                t0 = time.perf_counter()
                try:
                    status = status_ping(port)
                    dt = (time.perf_counter() - t0) * 1000.0
                    if status.get("players", {}).get("online") != 0:
                        raise AssertionError(f"sleeping status online != 0: {status.get('players')}")
                    if not status.get("version", {}).get("name"):
                        raise AssertionError("sleeping status has no version name")
                    with lock:
                        latencies.append(dt)
                except Exception as exc:  # noqa: BLE001 - report every failure kind
                    with lock:
                        errors.append(f"{type(exc).__name__}: {exc}")

        mon = threading.Thread(target=monitor, daemon=True)
        mon.start()
        threads = [threading.Thread(target=worker, args=(i,)) for i in range(args.concurrency)]
        t_start = time.perf_counter()
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        elapsed = time.perf_counter() - t_start
        stop.set()
        mon.join(timeout=1)

        rss_end, fd_end = sample_process(proc.pid)
        alive = proc.poll() is None
        log_text = log_path.read_text(encoding="utf-8", errors="replace")
        log_errors = [ln for ln in log_text.splitlines() if " ERROR " in ln or ln.startswith("ERROR")]

        latencies.sort()
        total = len(latencies) + len(errors)
        p50 = latencies[int(len(latencies) * 0.50)] if latencies else 0.0
        p95 = latencies[int(len(latencies) * 0.95)] if latencies else 0.0
        p99 = latencies[int(len(latencies) * 0.99)] if latencies else 0.0
        metrics = {
            "backends": args.backends,
            "concurrency": args.concurrency,
            "rounds": args.rounds,
            "requests": total,
            "ok": len(latencies),
            "errors": len(errors),
            "elapsed_s": round(elapsed, 2),
            "rps": round(total / elapsed, 1) if elapsed else 0.0,
            "p50_ms": round(p50, 1),
            "p95_ms": round(p95, 1),
            "p99_ms": round(p99, 1),
            "max_ms": round(latencies[-1], 1) if latencies else 0.0,
            "rss_start_mb": round(rss0 / 1048576, 1),
            "rss_peak_mb": round(peak["rss"] / 1048576, 1),
            "rss_end_mb": round(rss_end / 1048576, 1),
            "fd_start": fd0,
            "fd_peak": peak["fd"],
            "fd_end": fd_end,
            "log_errors": len(log_errors),
        }
        print("METRICS " + json.dumps(metrics))

        reasons = []
        if errors:
            reasons.append(f"{len(errors)} request errors (first: {errors[0]})")
        if p99 > args.max_p99_ms:
            reasons.append(f"p99 {p99:.1f}ms > {args.max_p99_ms}ms")
        if peak["rss"] / 1048576 > args.max_rss_mb:
            reasons.append(f"peak RSS {peak['rss'] / 1048576:.1f}MB > {args.max_rss_mb}MB")
        if peak["fd"] > fd0 + args.concurrency + 64:
            reasons.append(f"fd peak {peak['fd']} > baseline {fd0} + {args.concurrency} + 64")
        if not alive:
            reasons.append("Front Door process died during the run")
        if log_errors:
            reasons.append(f"{len(log_errors)} ERROR lines in the log (first: {log_errors[0]})")

        if reasons:
            print("LOAD_FAIL: " + "; ".join(reasons))
            print(log_text[-4000:])
            return 1
        print(f"LOAD_PASS: {total} requests, 0 errors, p99 {p99:.1f}ms, "
              f"peak RSS {peak['rss'] / 1048576:.1f}MB, fd peak {peak['fd']}")
        return 0
    finally:
        if proc is not None and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5)
        if args.keep:
            print(f"kept: {tmp}")
        else:
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
