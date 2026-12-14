#!/usr/bin/env python3
"""Sequential live matrix batch (M8): run tools/matrix_run.py for each
era-representative protocol, strictly one Minecraft server at a time
(Wyse RAM). Version names come from profiles.json rows; JDK per era:
>=776:25, >=766:21, >=755:17, else 8 (1.17 on 17 is tried; see ENVIRONMENT).

Usage (Wyse):  python3 tools/matrix_batch.py [--protocols 775,766,47]
Results append to ~/dev/mc-matrix/matrix-results.jsonl.
"""
import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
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
    ap.add_argument("--profiles", default=str(ROOT / "profiles.json"))
    ap.add_argument("--jdk-base", default=str(Path.home() / "dev" / "mc-matrix" / "jdks"))
    ap.add_argument("--results", default=str(Path.home() / "dev" / "mc-matrix" / "matrix-results.jsonl"))
    args = ap.parse_args()
    rows = {p["protocol"]: p for p in json.loads(Path(args.profiles).read_text())["profiles"]}
    protos = ([int(x) for x in args.protocols.split(",") if x.strip()]
              if args.protocols else REPRESENTATIVES)
    results_path = Path(args.results)
    results_path.parent.mkdir(parents=True, exist_ok=True)
    for proto in protos:
        row = rows.get(proto)
        if not row:
            print(f"{proto}: NO PROFILE ROW in {args.profiles} — skipping", flush=True)
            with open(results_path, "a") as f:
                f.write(json.dumps({"protocol": proto, "result": "no-profile"}) + "\n")
            continue
        version = row["version_name"]
        java = str(Path(args.jdk_base) / f"jdk{jdk_for(proto)}" / "bin" / "java")
        t0 = time.time()
        r = subprocess.run(
            [sys.executable, str(ROOT / "tools" / "matrix_run.py"),
             "--version", version, "--protocol", str(proto), "--java", java,
             "--profiles", args.profiles],
            timeout=1800,
        )
        rec = {"protocol": proto, "version": version, "java": java,
               "result": "pass" if r.returncode == 0 else "fail",
               "secs": round(time.time() - t0, 1)}
        print(f"BATCH {json.dumps(rec)}", flush=True)
        with open(results_path, "a") as f:
            f.write(json.dumps(rec) + "\n")


if __name__ == "__main__":
    main()
