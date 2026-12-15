#!/usr/bin/env python3
"""Bot-player sweep through REAL Crafty (per user directive 2026-12-15):
for each version, create a server IN the isolated Crafty ONCE
(import_server from the SHA-verified cached jar), select the era JDK
(java_selection), provision the scoped Front Door key, run Front Door
+ the bot player against it, assert idle-stop, then STOP the server
and KEEP it (same world/dir) for reuse on the next run — reruns are
start-only, no re-import/re-download/regenerate. Use --purge to delete
server+dir after a test (old behavior).

Parallel mode (--parallel N): up to N versions concurrently on
per-slot ports, gated by a heap-budget scheduler (sum of mem_max <=
1.5 GiB and MemAvailable >= 1 GiB before each start) so the small
Wyse test box is never overcommitted. Sequential (--parallel 1) is
the default.

Usage (Wyse, from repo root, after cargo build):
  python3 tools/crafty_bot_run.py --version 1.20.6 --protocol 766
  python3 tools/crafty_bot_run.py --all [--protocols 47,107,...] [--parallel 3]
Results append to ~/dev/mc-matrix/bot-crafty-results.jsonl (--all).
Exit 0 + CRAFTY_BOT_PASS on success.
"""
import argparse
import json
import queue
import os
import shutil
import signal
import ssl
import subprocess
import sys
import threading
import time
import urllib.request
import urllib.error
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tests"))
import extract_profile as ex  # noqa: E402

CRAFTY_BASE = "https://192.168.1.244:8444"
CTX = ssl._create_unverified_context()
ISO = Path.home() / "dev" / "crafty4-isolated"
# Lazy credential load (audit M1): a top-level load here crashed even
# `--help` on any machine without the isolated instance. Only runs
# that actually talk to Crafty pay for (or fail on) the missing file.
_CREDS = None


def _creds():
    global _CREDS
    if _CREDS is None:
        _CREDS = json.loads(
            (ISO / "data/config/default-creds.txt").read_text(encoding="utf-8"))
    return _CREDS
FD_TOKEN_FILE = ISO / "frontdoor-key.txt"
PUBLIC_PORT = 26057  # outside the compose 25600-25699 publish range (docker-proxy holds those)
LOCAL_PORT = 25658  # compose range-published 25600-25699, same number in/out


def slot_ports(slot):
    """Per-slot (public, local) ports. Local stays inside the compose
    25600-25699 publish range (host port == container port there);
    public steps by 10 outside it."""
    return 26057 + slot * 10, 25658 + slot


def mem_available_gb():
    try:
        for line in open("/proc/meminfo"):
            if line.startswith("MemAvailable:"):
                return int(line.split()[1]) / (1024 * 1024)
    except Exception:
        pass
    return 99.0


class Budget:
    """Heap-budget scheduler for parallel slots: total reserved heap
    <= budget_gb AND MemAvailable >= min_avail_gb before a start."""

    def __init__(self, budget_gb=1.5, min_avail_gb=1.0):
        self.lock = threading.Lock()
        self.used = 0.0
        self.budget_gb = budget_gb
        self.min_avail_gb = min_avail_gb

    def acquire(self, heap_gb):
        # Hard deadline (audit): never hang a batch forever if RAM
        # never recovers — fail the slot loudly instead.
        deadline = time.time() + 1800
        while True:
            with self.lock:
                if self.used + heap_gb <= self.budget_gb and mem_available_gb() >= self.min_avail_gb:
                    self.used += heap_gb
                    return
                used = self.used
            if time.time() > deadline:
                raise TimeoutError(
                    f"heap budget not acquired within 1800s (used={used}G, want {heap_gb}G)")
            time.sleep(5)

    def release(self, heap_gb):
        with self.lock:
            self.used = max(0.0, self.used - heap_gb)


_ACTIVE_LOCK = threading.Lock()
_ACTIVE = 0


def active_enter():
    global _ACTIVE
    with _ACTIVE_LOCK:
        _ACTIVE += 1


def active_exit():
    global _ACTIVE
    with _ACTIVE_LOCK:
        _ACTIVE -= 1


def active_count():
    with _ACTIVE_LOCK:
        return _ACTIVE
JAVA_PATHS = {
    8: "/usr/lib/jvm/java-8-openjdk-amd64/jre/bin/java",
    17: "/usr/lib/jvm/java-17-openjdk-amd64/bin/java",
    21: "/usr/lib/jvm/java-21-openjdk-amd64/bin/java",
    25: "/usr/lib/jvm/java-25-openjdk-amd64/bin/java",
}


def jdk_for(protocol):
    if protocol >= 775:
        return 25
    if protocol >= 766:
        return 21
    if protocol >= 755:
        return 17
    return 8


def crafty(method, path, token, body=None, timeout=60):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(CRAFTY_BASE + path, data=data, method=method)
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", "Bearer " + token)
    try:
        with urllib.request.urlopen(req, context=CTX, timeout=timeout) as r:
            raw = r.read().decode()
            return r.status, (json.loads(raw) if raw else {})
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            return e.code, json.loads(raw or "{}")
        except Exception:
            return e.code, {"raw": raw[:400]}


def admin_token():
    creds = _creds()
    s, d = crafty("POST", "/api/v2/auth/login/", None,
                  {"username": creds["username"], "password": creds["password"]})
    assert s == 200, (s, d)
    return d["data"]["token"]


def server_running(tok, sid):
    s, d = crafty("GET", "/api/v2/servers/status/", tok)
    for x in (d.get("data") or []):
        if x.get("id") == sid:
            return bool(x.get("running"))
    return None


def minimized_props(version, protocol, port):
    flat = r"minecraft\:flat" if protocol >= 393 else "FLAT"
    lines = [
        f"motd=BotTest-{version}",
        "server-ip=",
        f"server-port={port}",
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
    if protocol >= 758:
        lines.append("simulation-distance=2")
    if protocol >= 759:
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


def delete_server(tok, sid, sdir_host):
    if sid:
        try:
            crafty("POST", f"/api/v2/servers/{sid}/action/stop_server", tok, timeout=30)
        except Exception:
            pass
        for _ in range(20):
            if server_running(tok, sid) is False:
                break
            time.sleep(2)
        try:
            crafty("DELETE", f"/api/v2/servers/{sid}/", tok, timeout=60)
        except Exception as e:
            print(f"warn: delete server {sid} failed: {e}", flush=True)
    if sdir_host and Path(sdir_host).exists():
        shutil.rmtree(sdir_host, ignore_errors=True)


def run_one(tok, version, protocol, slot=0, keep=False, purge=False, budget=None):
    active_enter()
    name = f"BotTest-{version}"
    run_dir = Path(f"/tmp/crafty-bot-{version}")
    public_port, local_port = slot_ports(slot)
    mem_max = 1.0 if protocol >= 757 else 0.75 if protocol >= 393 else 0.5
    sid = None
    sdir_host = None
    fd_proc = None
    fd_log = None
    zip_path = ISO / "data" / "import" / "upload" / f"bottest-{version}.zip"
    reserved = False
    try:
        # Find a kept server from a prior run (stop-and-reuse): same
        # world, same dir; (re)create only when missing.
        s, servers = crafty("GET", "/api/v2/servers/", tok)
        existing = None
        for x in (servers.get("data") or []):
            if x.get("server_name") == name:
                existing = x
                break
        # Safety: refuse to run alongside a NON-test server (RAM rule).
        # Other BotTest-* slots are expected in parallel mode.
        s, status = crafty("GET", "/api/v2/servers/status/", tok)
        running = [x.get("world_name") for x in (status.get("data") or [])
                   if x.get("running")
                   and not str(x.get("world_name") or "").startswith("BotTest-")]
        if running:
            raise AssertionError(f"refusing: non-test servers already running in Crafty: {running}")

        if existing is not None:
            sid = str(existing.get("server_id"))
            sdir_host = ISO / "data" / "servers" / sid
            print(f"reusing kept server {name} sid={sid} slot={slot}", flush=True)
            assert sdir_host.is_dir(), f"kept server dir missing: {sdir_host}"
            if server_running(tok, sid):
                print(f"stopping reused {name} before test", flush=True)
                crafty("POST", f"/api/v2/servers/{sid}/action/stop_server", tok, timeout=30)
                for _ in range(30):
                    if server_running(tok, sid) is False:
                        break
                    time.sleep(2)
            # Record port is cosmetic (java binds server.properties);
            # best-effort keep it aligned with this slot's local port.
            try:
                s2, _ = crafty("PATCH", f"/api/v2/servers/{sid}/", tok,
                               {"server_port": local_port}, timeout=30)
                print(f"record port patch -> {local_port}: status={s2}", flush=True)
            except Exception as e:
                print(f"warn: record port patch failed (continuing): {e}", flush=True)
        else:
            # Stage jar zip for import (cached jars make this a copy).
            jar_cache = Path.home() / "dev" / "mc-matrix" / "jars"
            jar = jar_cache / f"{version}.jar"
            ex.download_jar(ex.piston_package(version), jar)
            zip_path.parent.mkdir(parents=True, exist_ok=True)
            with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED) as z:
                z.write(jar, "server.jar")

            payload = {
                "name": name,
                "monitoring_type": "minecraft_java",
                "minecraft_java_monitoring_data": {"host": "127.0.0.1", "port": local_port},
                "create_type": "minecraft_java",
                "minecraft_java_create_data": {
                    "create_type": "import_server",
                    "import_server_create_data": {
                        "archive_name": zip_path.name,
                        "archive_internal_path": "",
                        "jarfile": "server.jar",
                        "mem_min": 0.25,
                        "mem_max": mem_max,
                        "server_properties_port": local_port,
                    },
                },
            }
            s, created = crafty("POST", "/api/v2/servers/", tok, payload, timeout=300)
            assert s in (200, 201), (s, created)
            sid = str(created["data"]["new_server_id"])
            sdir_host = ISO / "data" / "servers" / sid
            print(f"created {name} sid={sid} slot={slot}", flush=True)

            # Wait for extraction (server.jar present + size stable).
            deadline = time.time() + 300
            last_size = -1
            while time.time() < deadline:
                jar_path = sdir_host / "server.jar"
                if jar_path.exists():
                    size = jar_path.stat().st_size
                    if size == last_size and size > 0:
                        break
                    last_size = size
                time.sleep(3)
            else:
                raise AssertionError("server.jar extraction never settled")
            time.sleep(2)

        # Era JDK via java_selection patch.
        jdk = jdk_for(protocol)
        java_path = JAVA_PATHS[jdk]
        s, patched = crafty("PATCH", f"/api/v2/servers/{sid}/", tok,
                            {"java_selection": java_path}, timeout=60)
        print(f"java_selection patch -> JDK{jdk}: status={s}", flush=True)
        s, srv = crafty("GET", f"/api/v2/servers/{sid}/", tok)
        data = srv.get("data") or srv
        print(f"execution_command={data.get('execution_command')}", flush=True)
        assert java_path in str(data.get("execution_command")), data.get("execution_command")

        # Minimized properties + eula (overwrite Crafty defaults).
        (sdir_host / "server.properties").write_text(minimized_props(version, protocol, local_port))
        (sdir_host / "eula.txt").write_bytes(b"eula=true")

        # Provision scoped key scope for the server id. Per-slot token
        # file so parallel slots never race on one path.
        token_file_slot = ISO / f"frontdoor-key-slot{slot}.txt"
        r = subprocess.run(
            [sys.executable, str(ROOT / "tools" / "provision-frontdoor-user.py"),
             "--base-url", CRAFTY_BASE, "--insecure",
             "--admin-creds-file", str(ISO / "data" / "config" / "default-creds.txt"),
             "--server-id", sid, "--key-name", "frontdoor-gc1",
             "--token-out", str(token_file_slot)],
            capture_output=True, text=True, timeout=180)
        assert r.returncode == 0, (r.stdout[-500:], r.stderr[-500:])

        # Front Door instance for this run.
        shutil.rmtree(run_dir, ignore_errors=True)
        run_dir.mkdir(parents=True, exist_ok=True)
        cfg_path = run_dir / "frontdoor.toml"
        cfg_path.write_text(f'''state_file = "{run_dir}/state.json"
profiles_file = "{ROOT}/profiles.json"

[crafty]
base_url = "{CRAFTY_BASE}"
token_file = "{token_file_slot}"
allow_insecure_tls = true

[limits]
max_total_connections = 100
max_waiting_per_backend = 10

[[backends]]
id = "bottest"
name = "{name}"
crafty_server_id = "{sid}"
public_port = {public_port}
local_port = {local_port}
transfer_host = "127.0.0.1"
server_dir = "{sdir_host}"
loopback_bind = false
max_players = 5
wake_timeout_secs = 240
idle_timeout_secs = 15
auto_shutdown = true
''')
        fd_log = open(run_dir / "frontdoor.log", "ab")
        bin_path = ROOT / "target" / "debug" / "frontdoor"
        fd_proc = subprocess.Popen([str(bin_path), "--config", str(cfg_path)],
                                   stdout=fd_log, stderr=fd_log)
        time.sleep(3)
        assert fd_proc.poll() is None, open(run_dir / "frontdoor.log").read()[-2000:]

        # Bot wakes/joins through Front Door (status_step runs against
        # the sleeping FD; first login wakes the backend via Crafty).
        # Subprocess per version: module globals/env are per-process,
        # which is what makes parallel slots safe.
        env = dict(os.environ)
        env["FRONTDOOR_PROTOCOL"] = str(protocol)
        env["FRONTDOOR_PUBLIC_PORT"] = str(public_port)
        env["FRONTDOOR_PROFILES"] = str(ROOT / "profiles.json")
        env.pop("FRONTDOOR_EXPECT_MAX", None)
        bot_log_path = run_dir / "bot.log"
        if budget is not None and slot > 0:
            # Stagger wake-starts: Crafty's command consumer wedges on
            # near-simultaneous start_server commands (observed live:
            # two starts 1.6s apart, neither ever launched). Boots
            # still overlap; only the start instants are spaced.
            delay = slot * 20
            print(f"[{name}] staggering start by {delay}s (Crafty wedge avoidance)", flush=True)
            time.sleep(delay)
        if budget is not None:
            print(f"[{name}] waiting for heap budget ({mem_max}G)...", flush=True)
            budget.acquire(mem_max)
            reserved = True
            print(f"[{name}] budget acquired; starting bot", flush=True)
        with open(bot_log_path, "ab") as bot_log:
            r = subprocess.run(
                [sys.executable, str(ROOT / "tests" / "e2e_bot_client.py")],
                env=env, stdout=bot_log, stderr=bot_log, timeout=900)
        bot_lines = bot_log_path.read_text(errors="replace").splitlines()
        print(f"--- bot log tail ({name}) ---\n" + "\n".join(bot_lines[-15:]), flush=True)
        assert r.returncode == 0, f"bot failed rc={r.returncode} (full log: {bot_log_path})"

        # Idle-stop assertion: FD stops the backend via Crafty after 15s.
        deadline = time.time() + 150
        while time.time() < deadline:
            if server_running(tok, sid) is False:
                break
            time.sleep(3)
        else:
            raise AssertionError("backend did not idle-stop via Front Door/Crafty")
        print(f"CRAFTY_BOT_PASS {version} protocol={protocol}", flush=True)
        return 0
    finally:
        if fd_proc is not None and fd_proc.poll() is None:
            fd_proc.send_signal(signal.SIGTERM)
            try:
                fd_proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                fd_proc.kill()
        if fd_log is not None:
            try:
                fd_log.close()
            except Exception:
                pass
        # Stop-and-reuse: stop the backend and KEEP server+world for
        # the next run; delete only with --purge.
        if sid and purge:
            delete_server(tok, sid, sdir_host)
        elif sid:
            try:
                if server_running(tok, sid):
                    crafty("POST", f"/api/v2/servers/{sid}/action/stop_server", tok, timeout=30)
                    for _ in range(15):
                        if server_running(tok, sid) is False:
                            break
                        time.sleep(2)
            except Exception as e:
                print(f"warn: stop kept server {name} failed: {e}", flush=True)
            print(f"kept server {name} (stopped) + world for reuse", flush=True)
        if budget is not None and reserved:
            budget.release(mem_max)
        active_exit()
        try:
            zip_path.unlink(missing_ok=True)
        except Exception:
            pass
        if not keep:
            shutil.rmtree(run_dir, ignore_errors=True)
            print(f"cleaned run dir {run_dir}", flush=True)
        else:
            print(f"kept run dir {run_dir} and server dir {sdir_host}", flush=True)


def restart_crafty():
    """Recover from Crafty's wedged command consumer (start issued but
    never launched — seen twice live). Restart keeps the container
    layer (patch files) and the data volume; re-copy patch files from
    the clone anyway as belt-and-suspenders, then wait for health."""
    clone = Path.home() / "dev" / "crafty-4-v4.11.1"

    def _checked(cmd, timeout):
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        if r.returncode != 0:
            raise RuntimeError(
                f"command failed rc={r.returncode}: {' '.join(cmd)}\n"
                f"stderr tail: {(r.stderr or r.stdout or '')[-500:]}")
        return r

    _checked(["docker", "restart", "crafty4-isolated"], 120)
    files = [
        ("app/classes/web/routes/api/servers/server/front_door.py",
         "/crafty/app/classes/web/routes/api/servers/server/front_door.py"),
        ("app/classes/web/routes/api/api_handlers.py",
         "/crafty/app/classes/web/routes/api/api_handlers.py"),
        ("app/frontend/templates/panel/server_config.html",
         "/crafty/app/frontend/templates/panel/server_config.html"),
        ("app/frontend/templates/panel/credits.html",
         "/crafty/app/frontend/templates/panel/credits.html"),
    ]
    for src, dst in files:
        _checked(["docker", "cp", str(clone / src), f"crafty4-isolated:{dst}"], 60)
    _checked(["docker", "restart", "crafty4-isolated"], 120)
    healthy = False
    for _ in range(60):
        try:
            with urllib.request.urlopen(
                    CRAFTY_BASE + "/api/v2/crafty/check/",
                    context=CTX, timeout=5) as r:
                if r.status == 200:
                    healthy = True
                    break
        except Exception:
            pass
        time.sleep(3)
    if not healthy:
        raise RuntimeError("Crafty did not become healthy within ~3 min after restart")
    time.sleep(5)
    print("crafty restarted + patch re-applied", flush=True)


def run_with_retry(version, proto, slot, keep, purge, budget):
    tok = admin_token()
    try:
        return run_one(tok, version, proto, slot=slot, keep=keep, purge=purge, budget=budget)
    except Exception as e:
        import traceback
        traceback.print_exc()
        # Deterministic refusals (e.g. a non-test server is running)
        # will fail identically on retry — don't waste a Crafty
        # restart on them (audit M3).
        if "refusing: non-test servers" in str(e):
            raise
        if budget is None and active_count() <= 1:
            # Sequential mode, sole slot: safe to restart Crafty
            # (wedge recovery).
            print(f"[{proto}] first attempt failed; restarting Crafty and retrying once", flush=True)
            restart_crafty()
        else:
            # Parallel mode: NEVER restart the container from a worker
            # (would kill sibling slots / refuse their connections).
            # Retry in place on the kept (stopped) server; a wedged
            # consumer fails this slot loudly for a later sequential
            # rerun instead of taking the whole batch down.
            print(f"[{proto}] first attempt failed (parallel: no restart); retrying in place", flush=True)
        tok = admin_token()
        return run_one(tok, version, proto, slot=slot, keep=keep, purge=purge, budget=budget)


def main():
    # Let wrapper timeouts (SIGTERM) run finally-cleanup instead of
    # orphaning Front Door/Java children (audit M13; pattern from
    # tests/e2e_bedrock_login_bot.py).
    import signal as _signal

    def _term(signum, frame):
        raise KeyboardInterrupt

    _signal.signal(_signal.SIGTERM, _term)
    ap = argparse.ArgumentParser()
    ap.add_argument("--version", default="")
    ap.add_argument("--protocol", type=int, default=0)
    ap.add_argument("--all", action="store_true", help="run every profile row, newest first")
    ap.add_argument("--protocols", default="")
    ap.add_argument("--keep", action="store_true", help="keep FD/bot run dir (logs) after the run")
    ap.add_argument("--purge", action="store_true", help="delete Crafty server+dir after the test (old behavior; default keeps stopped server for reuse)")
    ap.add_argument("--parallel", type=int, default=1, help="concurrent slots (heap-budget gated; 1 = sequential)")
    ap.add_argument("--results", default=str(Path.home() / "dev" / "mc-matrix" / "bot-crafty-results.jsonl"))
    args = ap.parse_args()
    if not (1 <= args.parallel <= 8):
        ap.error("--parallel must be between 1 and 8 (slot ports + RAM budget)")

    rows = {p["protocol"]: p for p in json.load(open(ROOT / "profiles.json"))["profiles"]}
    if args.all or args.protocols:
        protos = ([int(x) for x in args.protocols.split(",") if x.strip()]
                  if args.protocols else sorted(rows.keys(), reverse=True))
    else:
        assert args.version and args.protocol, "need --version/--protocol or --all"
        protos = [args.protocol]
        rows[args.protocol] = {"version_name": args.version}
    # Dedupe (audit): duplicate protocols under --parallel would race
    # on the same server name/zip/dir from different slots.
    protos = list(dict.fromkeys(protos))

    results_path = Path(args.results)
    results_path.parent.mkdir(parents=True, exist_ok=True)
    budget = Budget() if args.parallel > 1 else None
    results_lock = threading.Lock()

    def record(proto, version, result, secs):
        rec = {"protocol": proto, "version": version, "result": result,
               "secs": round(secs, 1)}
        print(f"BATCH {json.dumps(rec)}", flush=True)
        with results_lock:
            with open(results_path, "a") as f:
                f.write(json.dumps(rec) + "\n")
        return result == "pass"

    def worker(proto, slot):
        version = rows[proto]["version_name"]
        t0 = time.time()
        try:
            rc = run_with_retry(version, proto, slot, args.keep, args.purge, budget)
            result = "pass" if rc == 0 else "fail"
        except Exception as e:
            import traceback
            traceback.print_exc()
            print(f"CRAFTY_BOT_FAIL {version} protocol={proto}: {e}", flush=True)
            result = "fail"
        return record(proto, version, result, time.time() - t0)

    if args.parallel > 1:
        from concurrent.futures import ThreadPoolExecutor, as_completed
        slot_pool = queue.Queue()
        for i in range(args.parallel):
            slot_pool.put(i)

        def slot_worker(proto):
            slot = slot_pool.get()
            try:
                return worker(proto, slot)
            finally:
                slot_pool.put(slot)

        all_ok = True
        with ThreadPoolExecutor(max_workers=args.parallel) as pool:
            futs = [pool.submit(slot_worker, p) for p in protos]
            for fut in as_completed(futs):
                all_ok = fut.result() and all_ok
        return 0 if all_ok else 1

    all_ok = True
    for proto in protos:
        all_ok = worker(proto, 0) and all_ok
    return 0 if all_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
