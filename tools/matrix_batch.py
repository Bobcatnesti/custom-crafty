#!/usr/bin/env python3
"""Sequential live matrix batch (M8): run tools/matrix_run.py for each
era-representative protocol, strictly one Minecraft server at a time
(Wyse RAM), with pipelined downloads: while protocol N tests, protocol
N+1's jar downloads in the background (one download at a time — only the
download is rate-limited, never serialized behind the test). Version
names come from profiles.json rows; JDK per era: >=775:25, >=766:21,
>=755:17, else 8 (1.17 on 17 is tried; see ENVIRONMENT).

Usage (Wyse):  python3 tools/matrix_batch.py [--protocols 775,766,47]
Results append to ~/dev/mc-matrix/matrix-results.jsonl.
"""
import argparse
import json
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import extract_profile as ex  # noqa: E402


class Prefetcher:
    """Downloads the next version's jar (piston, SHA-verified) on a
    background thread while the current test runs. One download in
    flight at a time; wait() joins it before its test starts, so the
    test process's own cache check always sees a complete file."""

    def __init__(self, cache_dir):
        self.cache_dir = Path(cache_dir)
        self.threads = {}

    def start(self, version):
        t = self.threads.get(version)
        if t is not None and t.is_alive():
            return
        # Audit M5: never overwrite a still-live thread (two writers
        # to the same jar tmp). Join any live thread first, bounded.
        for other in list(self.threads.values()):
            if other.is_alive():
                other.join(timeout=900)
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        dest = self.cache_dir / f"{version}.jar"

        def _dl():
            try:
                pkg = ex.piston_package(version)
                ex.download_jar(pkg, dest)
                print(f"prefetch: {version} jar ready", flush=True)
            except Exception as e:
                # matrix_run will retry the download itself at test time.
                print(f"prefetch: {version} failed ({e}); test run will retry", flush=True)

        t = threading.Thread(target=_dl, daemon=True, name=f"prefetch-{version}")
        self.threads[version] = t
        t.start()
        print(f"prefetch: downloading {version} in background", flush=True)

    def wait(self, version):
        t = self.threads.get(version)
        if t is not None:
            # Bounded overall join (audit M5): a trickling download
            # must not hang the batch forever. On timeout the test
            # run's own SHA-checked download path takes over.
            t.join(timeout=1800)
            if t.is_alive():
                print(f"prefetch: {version} still downloading after join "
                      "deadline; test run will verify/retry the jar", flush=True)
# Era boundaries: 775 (26.1) / 774 (1.21.11) / 767 (1.21) / 766 (1.20.6,
# transfer floor) / 765 (1.20.4, config-no-transfer) / 764 (1.20.2) /
# 763 (1.20, pre-config) / 762+759 (1.19.4/1.19) / 758 (1.18.2) /
# 756 (1.17.1) / 754 (1.16.5) / 735 (1.16) / 578 (1.15.2) / 498 (1.14.4) /
# 393 (1.13) / 340+335 (1.12.2/1.12) / 210 (1.10.2) / 107 (1.9.x) / 47 (1.8.9)
REPRESENTATIVES = [775, 774, 767, 766, 765, 764, 763, 762, 759, 758, 756,
                   754, 735, 578, 498, 393, 340, 335, 210, 107, 47]


def jdk_for(protocol):
    if protocol >= 775:  # 26.1+ needs Java 25 (class file 69)
        return 25
    if protocol >= 766:
        return 21
    if protocol >= 755:
        return 17
    return 8


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--protocols", default="")
    ap.add_argument("--all", action="store_true",
                    help="run every protocol row in profiles.json (bot sweep), newest first")
    ap.add_argument("--bot", action="store_true",
                    help="pass --bot to matrix_run (full in-world bot player instead of fake-client cycle)")
    ap.add_argument("--profiles", default=str(ROOT / "profiles.json"))
    ap.add_argument("--jdk-base", default=str(Path.home() / "dev" / "mc-matrix" / "jdks"))
    ap.add_argument("--results", default=str(Path.home() / "dev" / "mc-matrix" / "matrix-results.jsonl"))
    args = ap.parse_args()
    rows = {p["protocol"]: p for p in json.loads(Path(args.profiles).read_text())["profiles"]}
    protos = ([int(x) for x in args.protocols.split(",") if x.strip()]
              if args.protocols else
              sorted(rows.keys(), reverse=True) if args.all else REPRESENTATIVES)
    results_path = Path(args.results)
    results_path.parent.mkdir(parents=True, exist_ok=True)
    prefetcher = Prefetcher(Path.home() / "dev" / "mc-matrix" / "jars")
    for idx, proto in enumerate(protos):
        row = rows.get(proto)
        if not row:
            print(f"{proto}: NO PROFILE ROW in {args.profiles} — skipping", flush=True)
            with open(results_path, "a") as f:
                f.write(json.dumps({"protocol": proto, "result": "no-profile"}) + "\n")
            continue
        version = row["version_name"]
        prefetcher.wait(version)
        # Pipeline: download the NEXT jar while this test runs.
        if idx + 1 < len(protos) and protos[idx + 1] in rows:
            prefetcher.start(rows[protos[idx + 1]]["version_name"])
        java = str(Path(args.jdk_base) / f"jdk{jdk_for(proto)}" / "bin" / "java")
        t0 = time.time()
        cmd = [sys.executable, str(ROOT / "tools" / "matrix_run.py"),
               "--version", version, "--protocol", str(proto), "--java", java,
               "--profiles", args.profiles]
        if args.bot:
            cmd.append("--bot")
        # Audit H3: run in its own session/process group so a timeout
        # kill takes matrix_run's children (Front Door + Java) with
        # it instead of orphaning them on the test ports.
        import os
        import signal as _signal
        proc = subprocess.Popen(cmd, start_new_session=True)
        timed_out = False
        try:
            rc = proc.wait(timeout=1800)
        except subprocess.TimeoutExpired:
            timed_out = True
            print(f"{version} ({proto}): matrix_run exceeded 1800s; "
                  "terminating its process group", flush=True)
            try:
                os.killpg(proc.pid, _signal.SIGTERM)
            except (ProcessLookupError, PermissionError):
                pass
            try:
                rc = proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(proc.pid, _signal.SIGKILL)
                except (ProcessLookupError, PermissionError):
                    pass
                rc = proc.wait(timeout=30)
        rec = {"protocol": proto, "version": version, "java": java,
               "result": "fail-timeout" if timed_out else ("pass" if rc == 0 else "fail"),
               "secs": round(time.time() - t0, 1)}
        print(f"BATCH {json.dumps(rec)}", flush=True)
        with open(results_path, "a") as f:
            f.write(json.dumps(rec) + "\n")


if __name__ == "__main__":
    main()
