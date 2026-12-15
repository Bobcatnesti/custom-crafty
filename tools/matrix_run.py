#!/usr/bin/env python3
"""Live per-version matrix cycle (M8 downward; also usable upward).

Runs ONE Minecraft version end-to-end against the real Front Door binary:
  stub-Crafty (HTTP shim spawning the real vanilla jar with a chosen JDK)
  -> Front Door (profiles.json, protocol discovered by status ping)
  -> dynamic fake client (tests/e2e_fake_client.py, era flows)
Asserts: sleeping status -> wake/hold-or-reconnect per era -> relay ->
idle-stop back to sleeping. The stub implements only the two Crafty action
endpoints Front Door calls (start_server/stop_server, {"status":"ok"});
readiness is always Front Door's own status probe, as with real Crafty.

Usage (Wyse, from repo root, after cargo build + JDK setup):
  python3 tools/matrix_run.py --version 1.20.4 --protocol 765 \
      --java ~/dev/mc-matrix/jdks/jdk17/bin/java
Exit 0 + MATRIX_PASS on success, 1 + MATRIX_FAIL otherwise. The run
directory (server world + logs) is deleted afterwards (self-cleanup);
pass --keep to retain it for debugging. Downloaded jars are cached
SHA-1-verified under ~/dev/mc-matrix/jars/.
"""
import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tests"))
import extract_profile as ex  # noqa: E402


def minimized_props(version, protocol, local_port):
    # level-type spelling changed at 1.13 (flattening).
    flat = r"minecraft\:flat" if protocol >= 393 else "FLAT"
    lines = [
        f"motd=Matrix-{version}",
        "server-ip=127.0.0.1",
        f"server-port={local_port}",
        "level-name=world",
        "gamemode=survival",
        "difficulty=peaceful",
        "spawn-protection=0",
        "allow-flight=true",
        "online-mode=false",
        "prevent-proxy-connections=false",
        "white-list=false",
        "enforce-whitelist=false",
        "accepts-transfers=true",
        f"level-type={flat}",
        "generate-structures=false",
        "view-distance=2",
    ]
    if protocol >= 758:  # simulation-distance exists from 1.18
        lines.append("simulation-distance=2")
    if protocol >= 759:  # signed-chat eras: accept bot's placeholder signatures
        lines.append("enforce-secure-profile=false")
    lines += [
        "max-players=5",
        "enable-status=true",
        "enable-command-block=false",
        "max-tick-time=60000",
        "level-seed=1",
        "network-compression-threshold=-1",
        "pvp=false",
    ]
    return "\n".join(lines) + "\n"


class JavaServer:
    def __init__(self, java_bin, jar, cwd, log_path, heap_mb=512):
        self.java_bin, self.jar, self.cwd, self.log_path = java_bin, jar, cwd, log_path
        self.heap_mb = heap_mb
        self.proc = None
        self.lock = threading.Lock()

    def is_running(self):
        return bool(self.proc and self.proc.poll() is None)

    def start(self):
        with self.lock:
            if self.proc and self.proc.poll() is None:
                return
            log = open(self.log_path, "ab")
            self.proc = subprocess.Popen(
                [self.java_bin, f"-Xms256M", f"-Xmx{self.heap_mb}M", "-jar", str(self.jar), "nogui"],
                cwd=str(self.cwd), stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT,
            )
            print(f"stub: java started pid={self.proc.pid}", flush=True)

    def stop(self):
        with self.lock:
            if not self.proc or self.proc.poll() is not None:
                return
            try:
                self.proc.stdin.write(b"stop\n")
                self.proc.stdin.flush()
                self.proc.wait(timeout=45)
            except Exception:
                try:
                    self.proc.terminate()
                    self.proc.wait(timeout=10)
                except Exception:
                    self.proc.kill()
            print(f"stub: java stopped rc={self.proc.poll()}", flush=True)
            self.proc = None


def make_handler(server):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def _reply(self):
            body = b'{"status":"ok"}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            path = urlparse(self.path).path
            length = int(self.headers.get("Content-Length") or 0)
            if length:
                self.rfile.read(length)
            parts = [p for p in path.split("/") if p]
            action = parts[-1] if parts else ""
            if action == "start_server":
                server.start()
            elif action == "stop_server":
                server.stop()
            self._reply()

        def do_GET(self):
            self._reply()

    return Handler


def main():
    # Let wrapper timeouts (SIGTERM) run finally-cleanup instead of
    # orphaning Front Door/Java children (audit M13; pattern from
    # tests/e2e_bedrock_login_bot.py).
    def _term(signum, frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, _term)
    ap = argparse.ArgumentParser()
    ap.add_argument("--version", required=True)
    ap.add_argument("--protocol", type=int, required=True)
    ap.add_argument("--java", required=True)
    ap.add_argument("--public-port", type=int, default=26057)
    ap.add_argument("--local-port", type=int, default=26058)
    ap.add_argument("--stub-port", type=int, default=26059)
    ap.add_argument("--profiles", default=str(ROOT / "profiles.json"))
    ap.add_argument("--bin", default=str(ROOT / "target/debug/frontdoor"))
    ap.add_argument("--runs-dir", default="")
    ap.add_argument("--keep", action="store_true",
                    help="keep the run directory (world/logs) afterwards; default cleans it up")
    ap.add_argument("--bot", action="store_true",
                    help="drive tests/e2e_bot_client.py (full in-world bot player) instead of the fake-client cycle")
    args = ap.parse_args()

    # Fake-client module reads these at import time (dynamic profile load).
    os.environ["FRONTDOOR_PROTOCOL"] = str(args.protocol)
    os.environ["FRONTDOOR_PUBLIC_PORT"] = str(args.public_port)
    os.environ["FRONTDOOR_PROFILES"] = args.profiles
    os.environ["FRONTDOOR_EXPECT_MAX"] = "5"
    import e2e_fake_client as fc  # noqa: E402

    # Everything from run-dir creation on is inside the cleanup try
    # (audit M4): setup failures (jar download, stub, FD spawn) must
    # not leak the partially-created server dir.
    proc = java = stub = fd_log = None
    run_dir = None
    try:
        runs = Path(args.runs_dir) if args.runs_dir else Path.home() / "dev" / "mc-matrix" / "runs"
        run_dir = runs / f"{args.version}-{args.protocol}"
        server_dir = run_dir / "server"
        server_dir.mkdir(parents=True, exist_ok=True)
        # Shared jar cache (survives per-run cleanup; SHA-1 verified by
        # download_jar, which also re-downloads partial/corrupt cache files).
        jar_cache = runs.parent / "jars"
        jar_cache.mkdir(parents=True, exist_ok=True)
        jar = jar_cache / f"{args.version}.jar"
        pkg = ex.piston_package(args.version)
        ex.download_jar(pkg, jar)
        (server_dir / "server.properties").write_text(
            minimized_props(args.version, args.protocol, args.local_port))
        (server_dir / "eula.txt").write_bytes(b"eula=true")  # no trailing newline (Crafty quirk parity)
        token = run_dir / "token.txt"
        token.write_text("stub-token\n")
        state = run_dir / "state.json"
        cfg_path = run_dir / "frontdoor.toml"
        cfg_path.write_text(f'''state_file = "{state}"
profiles_file = "{args.profiles}"

[crafty]
base_url = "http://127.0.0.1:{args.stub_port}"
token_file = "{token}"
allow_insecure_tls = false

[limits]
max_total_connections = 100
max_waiting_per_backend = 10

[[backends]]
id = "matrix"
name = "Matrix-{args.version}"
crafty_server_id = "00000000-0000-4000-8000-0000000000aa"
public_port = {args.public_port}
local_port = {args.local_port}
transfer_host = "127.0.0.1"
server_dir = "{server_dir}"
loopback_bind = true
max_players = 5
wake_timeout_secs = 240
idle_timeout_secs = 15
auto_shutdown = true
''')

        # 1.18+ worldgen OOMs at 512M on the Wyse (observed live); scale heap by era.
        heap_mb = 1024 if args.protocol >= 757 else 768 if args.protocol >= 393 else 512
        java = JavaServer(args.java, jar, server_dir, run_dir / "java.log", heap_mb=heap_mb)
        stub = ThreadingHTTPServer(("127.0.0.1", args.stub_port), make_handler(java))
        threading.Thread(target=stub.serve_forever, daemon=True).start()

        def sleeping():
            # Sleeping status is backend-faithful now (same MOTD live/asleep),
            # so asleep-ness is the stub Java process state (plus proof that
            # Front Door still answers status pings).
            if java.is_running():
                return False
            c = fc.Conn(args.public_port)
            c.send_handshake(args.public_port, 1)
            c.s.sendall(fc.packet(0, b""))
            _pid, data = c.read_packet()
            _text, _ = fc.parse_str(data, 0)
            c.close()
            return True

        def wait_sleeping(timeout=90):
            deadline = time.time() + timeout
            while time.time() < timeout:
                try:
                    if sleeping():
                        return True
                except Exception:
                    pass
                time.sleep(3)
            return False

        fd_log = open(run_dir / "frontdoor.log", "ab")
        proc = subprocess.Popen([args.bin, "--config", str(cfg_path)], stdout=fd_log, stderr=fd_log)
        time.sleep(3)
        if proc.poll() is not None:
            print(open(run_dir / "frontdoor.log").read()[-3000:])
            raise AssertionError("frontdoor exited at startup")
        assert wait_sleeping(30), "no sleeping status at start"
        if args.bot:
            print(f"{args.version} ({args.protocol}): sleeping OK, running BOT player...", flush=True)
            import e2e_bot_client as bot  # noqa: E402
            bot.main()
        else:
            print(f"{args.version} ({args.protocol}): sleeping OK, running fake client...", flush=True)
            fc.main()
        assert wait_sleeping(90), "did not return to sleeping after idle-stop"
        print(f"MATRIX_PASS {args.version} protocol={args.protocol}")
        return 0
    except KeyboardInterrupt:
        print(f"MATRIX_FAIL {args.version} protocol={args.protocol}: interrupted", flush=True)
        return 1
    except Exception as e:
        print(f"MATRIX_FAIL {args.version} protocol={args.protocol}: {e}", flush=True)
        try:
            print(open(run_dir / "frontdoor.log").read()[-2500:])
        except Exception:
            pass
        try:
            print(open(run_dir / "java.log").read()[-1500:])
        except Exception:
            pass
        return 1
    finally:
        if proc is not None and proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
                try:
                    proc.wait(timeout=5)
                except Exception:
                    pass
        if java is not None:
            java.stop()
        if stub is not None:
            stub.shutdown()
        if fd_log is not None:
            try:
                fd_log.close()
            except Exception:
                pass
        # Self-cleanup: the test server (world, logs, Front Door state)
        # created by this run is deleted afterwards. The shared jar cache
        # and the batch results file live outside run_dir and remain.
        if run_dir is not None and not args.keep:
            shutil.rmtree(run_dir, ignore_errors=True)
            print(f"cleaned up run dir {run_dir}", flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
