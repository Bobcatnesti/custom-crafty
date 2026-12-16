#!/usr/bin/env python3
"""Batch-generate candidate profiles.json rows for every release protocol
(47+; no upper cap in code) from minecraft-data (secondary source; jar reports remain
primary where available — see docs/UPDATING.md).

Writes ~/dev/mc-matrix/all-profiles-candidates.json (or --out) and prints
a per-protocol summary (transfer/config-phase/uuid/session flags + core-id
gaps). Snapshots are excluded: only `release` entries from
protocolVersions.json, first (newest) name per protocol number. Rows are
candidates — live-verify per era before claiming support (docs/MILESTONES.md M8).

Usage (Wyse):
  python3 tools/gen_all_profiles.py [--out PATH] [--workdir DIR]
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import extract_profile as ex  # noqa: E402

PV_URL = "https://raw.githubusercontent.com/PrismarineJS/minecraft-data/master/data/pc/common/protocolVersions.json"


def load_release_representatives(workdir):
    cache = Path(workdir) / "protocolVersions.json"
    data = None
    for _attempt in range(2):
        if cache.is_file() and cache.stat().st_size >= 1000:
            try:
                data = json.loads(cache.read_text(encoding="utf-8"))
                if isinstance(data, list):
                    break
            except Exception:
                pass
            # Poisoned/truncated cache (audit M9): unlink + refetch.
            cache.unlink(missing_ok=True)
            data = None
        r = subprocess.run(
            ["curl", "-sL", "-m", "120", "-o", str(cache), PV_URL],
            capture_output=True, text=True,
        )
        if r.returncode != 0:
            raise SystemExit(f"protocolVersions fetch failed: {r.stderr[:300]}")
    if data is None:
        raise SystemExit("protocolVersions cache unreadable after refetch")
    # Older protocolVersions entries have no releaseType; releases are
    # plain dotted numbers (1.20.6, 26.1.2), snapshots carry week codes
    # (20w30a), suffixes (1.20.2-rc1), or explicit snapshot markers.
    release_re = re.compile(r"^\d+\.\d+(\.\d+)?$")
    reps = {}
    for e in data:
        proto, ver = e.get("version"), e.get("minecraftVersion")
        if proto is None or ver is None or not (proto >= 47):
            continue
        if e.get("releaseType") == "snapshot" or not release_re.match(ver):
            continue
        names = reps.setdefault(proto, [])
        if ver not in names:
            names.append(ver)
        # NOTE: no majorVersion fallback — a major (e.g. "1.20") spans
        # several protocols (763/764/765/766), so its folder holds a
        # DIFFERENT protocol's layout. Same-protocol siblings only.
    return reps


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="")
    ap.add_argument("--workdir", default="")
    args = ap.parse_args()
    workdir = Path(args.workdir) if args.workdir else Path.home() / "dev" / "mc-matrix" / "md-cache"
    workdir.mkdir(parents=True, exist_ok=True)
    reps = load_release_representatives(workdir)
    print(f"release representatives: {len(reps)} protocols {min(reps)}..{max(reps)}")
    rows, problems = [], []
    for proto in sorted(reps, reverse=True):
        version = reps[proto][0]
        profile = None
        last_err = None
        # minecraft-data has no folder for some patch releases (1.20.6,
        # 1.21.10): siblings share the protocol, so the layout is identical.
        for candidate in reps[proto]:
            cache_file = Path(workdir) / f"protocol-{candidate}.json"
            try:
                if cache_file.is_file() and cache_file.stat().st_size < 1000:
                    cache_file.unlink()  # poisoned by an earlier 404 fetch
                profile = ex.md_profile(candidate, workdir)
                if candidate != version:
                    print(f"{proto}: fetched via sibling {candidate} (representative {version} absent)")
                break
            except SystemExit as e:
                last_err = e
                profile = None
            except Exception as e:  # keep the batch going; report at the end
                last_err = e
                profile = None
        if profile is None:
            problems.append((proto, version, f"all fetch candidates failed: {last_err}"))
            print(f"{proto} {version}: FETCH/PARSE FAIL {last_err}")
            continue
        row = ex.json_row({**profile, "version": version}, proto)
        rows.append(row)
        missing = [k for k in ("status_response", "login_success", "login_hello", "login_disconnect")
                   if profile["ids"].get(k) is None]
        fl = row
        print(f"{proto} {version}: transfer={row['config_transfer']} config={row['has_config_phase']} "
              f"uuid={row['login_start_has_uuid']} session={row['login_success_session_id']} "
              f"enc_req={row['login_encryption_request']} missing={missing or '-'}")
        if missing:
            problems.append((proto, version, f"missing core ids {missing}"))
    out = Path(args.out) if args.out else Path.home() / "dev" / "mc-matrix" / "all-profiles-candidates.json"
    out.write_text(json.dumps({"profiles": sorted(rows, key=lambda r: r["protocol"])}, indent=2) + "\n")
    print(f"wrote {out} rows={len(rows)} problems={len(problems)}")
    for proto, version, msg in problems:
        print(f"PROBLEM {proto} {version}: {msg}")


if __name__ == "__main__":
    main()
