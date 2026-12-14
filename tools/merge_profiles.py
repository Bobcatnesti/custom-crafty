#!/usr/bin/env python3
"""Merge candidate profile rows into profiles.json.

Existing profiles.json rows win on protocol conflict (hand-verified rows
are never overwritten). Candidate rows are added with auto_generated=true
(unverified until a live matrix cycle passes), except protocols listed in
--verified (comma-separated) which are written with auto_generated=false.
Output sorted by protocol, atomic rewrite.

Usage (Wyse):
  python3 tools/merge_profiles.py --candidates ~/dev/mc-matrix/all-profiles-candidates.json \
      [--profiles profiles.json] [--verified 775,766,47]
"""
import argparse
import json
from pathlib import Path


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--candidates", required=True)
    ap.add_argument("--profiles", default=str(Path(__file__).resolve().parents[1] / "profiles.json"))
    ap.add_argument("--verified", default="")
    args = ap.parse_args()
    verified = {int(x) for x in args.verified.split(",") if x.strip()}
    profiles_path = Path(args.profiles)
    current = json.loads(profiles_path.read_text())["profiles"]
    by_proto = {p["protocol"]: p for p in current}
    candidates = json.loads(Path(args.candidates).read_text())["profiles"]
    added, kept_verified = [], []
    for row in candidates:
        proto = row["protocol"]
        if proto in verified and proto in by_proto:
            by_proto[proto] = {**by_proto[proto], "auto_generated": False}
            kept_verified.append(proto)
            continue
        if proto in by_proto:
            continue
        row = dict(row)
        row["auto_generated"] = proto not in verified
        by_proto[proto] = row
        added.append(proto)
    rows = [by_proto[p] for p in sorted(by_proto)]
    tmp = profiles_path.with_suffix(".tmp")
    tmp.write_text(json.dumps({"profiles": rows}, indent=2) + "\n")
    tmp.replace(profiles_path)
    print(f"profiles={len(rows)} added={len(added)} {added}")
    print(f"verified-flipped={kept_verified}")


if __name__ == "__main__":
    main()
