#!/usr/bin/env python3
"""Generate tools/bot_profiles.json: per-protocol packet IDs + field
layouts the bot player (tests/e2e_bot_client.py) needs beyond the
Front Door hold subset in profiles.json.

Sources, in order:
  1. Jar data-report packets.json (exact; used for 776/777/778 whose
     minecraft-data coverage lags — reports cached under
     ~/dev/mc-matrix/{26.3,26.4}/reports, 26.2 generated from the GC1 jar).
  2. minecraft-data protocol-<version>.json (md-cache or fetch).

Layouts (client_information/settings fields, teleport id format) come
from minecraft-data when available; jar-only protocols borrow the
nearest minecraft-data layout (bot smoke runs verify live).

Usage (Wyse): python3 tools/gen_bot_profiles.py [--out tools/bot_profiles.json]
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import extract_profile as ex  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
JAR_REPORTS = {
    776: Path.home() / "dev" / "mc-matrix" / "26.2" / "reports" / "reports" / "packets.json",
    777: Path.home() / "dev" / "mc-matrix" / "26.3" / "reports" / "reports" / "packets.json",
    778: Path.home() / "dev" / "mc-matrix" / "26.4" / "reports" / "reports" / "packets.json",
}


def discover_jar_reports(profiles):
    """Map protocol -> packets.json for any cached jar reports found
    under ~/dev/mc-matrix/{<version>,jar-<version>}/reports."""
    ver_to_proto = {r["version_name"]: r["protocol"] for r in profiles}
    base = Path.home() / "dev" / "mc-matrix"
    found = {}
    for packets in base.glob("*/reports/reports/packets.json"):
        dirname = packets.parent.parent.parent.name
        version = dirname[4:] if dirname.startswith("jar-") else dirname
        proto = ver_to_proto.get(version)
        if proto is not None and proto not in found:
            found[proto] = packets
    return found
GC1_JAR_GLOB = ("dev/crafty4-isolated/data/servers/"
                "d4e897b0-5207-4fd5-b70c-547333fce609")

# Bot-relevant packet names per (state, direction).
WANTED = {
    ("configuration", "toClient"): [
        "custom_payload", "disconnect", "finish_configuration", "keep_alive",
        "ping", "registry_data", "transfer", "known_packs", "cookie_request",
        "update_tags", "feature_flags", "resource_pack_push", "store_cookies",
    ],
    ("configuration", "toServer"): [
        "client_information", "custom_payload", "finish_configuration",
        "keep_alive", "known_packs", "pong", "resource_pack", "cookie_response",
    ],
    ("play", "toClient"): [
        "login", "join_game", "keep_alive", "player_position_and_look",
        "disconnect", "ping", "system_chat", "player_chat_message", "chat",
        "chunk_data", "level_chunk_with_light", "game_state_change",
        "set_title_text",
    ],
    ("play", "toServer"): [
        "confirm_teleport", "chat", "chat_message", "chat_command",
        "chat_command_signed", "player_position", "player_look",
        "player_position_and_look", "player_flying", "flying",
        "settings", "client_information", "pong", "keep_alive",
    ],
}


def apply_aliases(state, direction, m):
    """Newer minecraft-data/jar naming: config client-info packet is
    'settings', known-packs is 'select_known_packs', play teleport is
    'position', teleport-confirm is 'teleport_confirm', movement is
    'position_look'/'position'/'flying'. Normalize to canonical bot names."""
    if state == "configuration" and direction == "toServer":
        if "client_information" not in m and "settings" in m:
            m["client_information"] = m["settings"]
    if "known_packs" not in m and "select_known_packs" in m:
        m["known_packs"] = m["select_known_packs"]
    if state == "play" and direction == "toClient":
        if "player_position_and_look" not in m and "position" in m:
            m["player_position_and_look"] = m["position"]
        if "player_position_and_look" not in m and "player_position" in m:
            m["player_position_and_look"] = m["player_position"]
        if "disconnect" not in m and "kick_disconnect" in m:
            m["disconnect"] = m["kick_disconnect"]
    if state == "play" and direction == "toServer":
        if "confirm_teleport" not in m and "teleport_confirm" in m:
            m["confirm_teleport"] = m["teleport_confirm"]
        if "confirm_teleport" not in m and "accept_teleportation" in m:
            m["confirm_teleport"] = m["accept_teleportation"]
        if "player_position_and_look" not in m and "position_look" in m:
            m["player_position_and_look"] = m["position_look"]
        if "player_position_and_look" not in m and "move_player_pos_rot" in m:
            m["player_position_and_look"] = m["move_player_pos_rot"]
        if "player_position" not in m and "position" in m:
            m["player_position"] = m["position"]
        if "player_position" not in m and "move_player_pos" in m:
            m["player_position"] = m["move_player_pos"]
        if "player_look" not in m and "move_player_rot" in m:
            m["player_look"] = m["move_player_rot"]
        if "player_flying" not in m and "flying" in m:
            m["player_flying"] = m["flying"]
        if "player_flying" not in m and "move_player_status_only" in m:
            m["player_flying"] = m["move_player_status_only"]


def jar_ids(packets_json):
    """packets.json -> {(state, direction-kebab): {name: id}}."""
    d = json.load(open(packets_json))
    out = {}
    for state, dirs in d.items():
        for direction, table in dirs.items():
            m = {}
            for full_name, info in table.items():
                name = full_name.split(":", 1)[-1]
                m[name] = info.get("protocol_id")
            apply_aliases(state, "toClient" if direction == "clientbound" else "toServer", m)
            out[(state, direction)] = m
    return out


def md_ids_and_layouts(version, workdir, sibling_versions=()):
    """Return (ids dict, layouts dict) from minecraft-data protocol.json.
    Tries the exact version, then same-protocol sibling names (patch
    releases often have no folder of their own)."""
    d = None
    last_exc = None
    for cand in (version, *sibling_versions):
        cache = Path(workdir) / f"protocol-{cand}.json"
        if cache.is_file() and cache.stat().st_size < 1000:
            cache.unlink()
        if cache.is_file():
            try:
                d = json.load(open(cache))
                break
            except Exception:
                cache.unlink()  # poisoned cache (e.g. saved 404 body)
        try:
            # urllib fetch (Wyse curl to raw.githubusercontent has been
            # observed failing/poisoning the cache; urllib works).
            import urllib.request
            url = (f"https://raw.githubusercontent.com/PrismarineJS/"
                   f"minecraft-data/master/data/pc/{cand}/protocol.json")
            req = urllib.request.Request(
                url, headers={"User-Agent": "Mozilla/5.0 (frontdoor bot-profiles)"})
            with urllib.request.urlopen(req, timeout=20) as r:
                raw = r.read()
            d = json.loads(raw)
            cache.write_bytes(raw)
            break
        except BaseException as e:
            last_exc = e
            d = None
    if d is None:
        raise RuntimeError(f"minecraft-data unavailable for {version} (+siblings): {last_exc}")

    def mapper(state, direction):
        t = d.get(state, {}).get(direction, {}).get("types", {}).get("packet", [None, []])[1]
        for field in t:
            if isinstance(field, dict) and field.get("name") == "name":
                return {v: int(k, 16) for k, v in field["type"][1]["mappings"].items()}
        return {}

    def fields_of(state, direction, type_name):
        entry = d.get(state, {}).get(direction, {}).get("types", {}).get(type_name)
        if not entry:
            return []
        try:
            return [(f.get("name"), str(f.get("type"))) for f in entry[1] if isinstance(f, dict)]
        except Exception:
            return []

    ids = {}
    for (state, direction), names in WANTED.items():
        m = mapper(state, direction)
        apply_aliases(state, direction, m)
        ids[(state, direction)] = {n: m.get(n) for n in names}

    layouts = {
        "client_info_config_fields": fields_of("configuration", "toServer", "packet_client_information")
        or fields_of("configuration", "toServer", "packet_settings"),
        "client_info_play_fields": fields_of("play", "toServer", "packet_settings")
        or fields_of("play", "toServer", "packet_client_information"),
        "teleport_fields": fields_of("play", "toClient", "packet_player_position_and_look"),
        "chat_fields": fields_of("play", "toServer", "packet_chat")
        or fields_of("play", "toServer", "packet_chat_message"),
        "move_poslook_fields": fields_of("play", "toServer", "packet_player_position_and_look"),
        "known_packs_fields": fields_of("configuration", "toClient", "packet_known_packs")
        or fields_of("configuration", "toClient", "packet_select_known_packs"),
        "teleport_id_type": (
            (fields_of("play", "toServer", "packet_teleport_confirm")
             or fields_of("play", "toServer", "packet_confirm_teleport")
             or [[None, None]])[0][1]
        ),
    }
    return ids, layouts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(ROOT / "tools" / "bot_profiles.json"))
    ap.add_argument("--workdir", default=str(Path.home() / "dev" / "mc-matrix" / "md-cache"))
    args = ap.parse_args()
    workdir = Path(args.workdir)

    profiles = json.load(open(ROOT / "profiles.json"))["profiles"]
    for proto, path in discover_jar_reports(profiles).items():
        JAR_REPORTS.setdefault(proto, path)
    try:
        import gen_all_profiles as gall
        reps = gall.load_release_representatives(workdir)
    except Exception as e:
        print(f"protocolVersions load failed ({e}); exact-version md only", flush=True)
        reps = {}

    # Generate the 26.2 jar report if missing (GC1 jar + JDK 25).
    if not JAR_REPORTS.get(776, Path("/nonexistent")).exists():
        gc1_dir = Path.home() / GC1_JAR_GLOB
        jars = sorted(gc1_dir.glob("*.jar"))
        jdk25 = Path.home() / "dev" / "mc-matrix" / "jdks" / "jdk25" / "bin" / "java"
        if jars and jdk25.exists():
            print(f"generating 26.2 jar report from {jars[0]} ...", flush=True)
            ex.extract_profile("26.2", jars[0], str(jdk25), Path.home() / "dev" / "mc-matrix" / "26.2")
            JAR_REPORTS[776] = (Path.home() / "dev" / "mc-matrix" / "26.2"
                                / "reports" / "reports" / "packets.json")

    out = {}
    layouts_by_proto = {}
    for row in sorted(profiles, key=lambda r: r["protocol"]):
        proto, version = row["protocol"], row["version_name"]
        entry = {"version_name": version}
        layouts = None
        # 1) Jar report (exact ids) when available.
        jar_path = JAR_REPORTS.get(proto)
        if jar_path and Path(jar_path).exists():
            try:
                tables = jar_ids(jar_path)
                ids = {}
                for (state, direction), names in WANTED.items():
                    kebab = "clientbound" if direction == "toClient" else "serverbound"
                    table = tables.get((state, kebab), {})
                    ids[f"{state}:" + direction] = {n: table.get(n) for n in names}
                entry["ids"] = ids
                entry["ids_source"] = "jar-report"
            except Exception as e:
                print(f"[{proto}] jar report parse failed: {e}", flush=True)
        # 2) minecraft-data ids + layouts (also the layout fallback).
        try:
            md_ids, layouts = md_ids_and_layouts(version, workdir, reps.get(proto, ()))
            layouts_by_proto[proto] = layouts
            if "ids" not in entry:
                entry["ids"] = {f"{s}:{d}": v for (s, d), v in md_ids.items()}
                entry["ids_source"] = "minecraft-data"
        except Exception as e:
            print(f"[{proto}] minecraft-data unavailable for {version}: {e}", flush=True)
        if layouts:
            nonempty = {k: v for k, v in layouts.items() if v}
            if nonempty:
                entry["layouts"] = nonempty
        out[str(proto)] = entry
        print(f"[{proto}] {version}: source={entry.get('ids_source', 'NONE')}", flush=True)

    # Borrow layouts (and, where ids are missing entirely, ids) from
    # the nearest lower protocol that has minecraft-data coverage.
    # Borrowed ids are a hypothesis the live bot run must verify —
    # patch releases usually share layouts but ids can shift.
    have = sorted(int(p) for p, l in layouts_by_proto.items() if any(l.values()))
    have_ids = sorted(int(p) for p, e in out.items() if "ids" in e)
    for proto_s, entry in sorted(out.items(), key=lambda kv: int(kv[0])):
        proto = int(proto_s)
        if "layouts" not in entry and have:
            lower = [p for p in have if p < proto]
            if lower:
                src_l = max(lower)
                entry["layouts"] = layouts_by_proto[src_l]
                entry["layouts_from"] = str(src_l)
        if "ids" not in entry and have_ids:
            lower = [p for p in have_ids if p < proto]
            if lower:
                # have_ids is not kept sorted (borrowed protos are
                # appended), so take the max rather than the last.
                src = max(lower)
                entry["ids"] = out[str(src)]["ids"]
                entry["ids_source"] = f"borrowed-from-{src}"
                have_ids.append(proto)
    missing = [p for p, e in out.items() if "ids" not in e]
    print(f"protocols with NO ids at all: {missing}")

    Path(args.out).write_text(json.dumps({"profiles": out}, indent=1) + "\n")
    print(f"wrote {args.out} ({len(out)} protocols)")


if __name__ == "__main__":
    raise SystemExit(main())
