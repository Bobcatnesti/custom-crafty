#!/usr/bin/env python3
"""Extract a Front Door ProtocolProfile for a Minecraft version from its jar.

Evidence hierarchy (mirrors docs/UPDATING.md): the version's own jar data
report (`net.minecraft.data.Main --reports` -> packets.json) is primary for
packet IDs; packet-class field descriptors in the extracted server jar are
primary for era layout flags. Downloads via piston-meta when --jar is
omitted (verified against the manifest's SHA-1).

Usage (on a machine with a JDK new enough for the target jar):
  extract_profile.py 26.4 [--java /path/to/java] [--workdir DIR] [--out FILE]
Writes JSON profile + a Rust snippet to stdout (and --out file for JSON).
"""
import argparse
import hashlib
import json
import struct
import subprocess
import sys
import time
import urllib.request
import zipfile
from pathlib import Path


def _fetch_json(url, attempts=3):
    last = None
    for attempt in range(1, attempts + 1):
        try:
            return json.load(urllib.request.urlopen(url, timeout=30))
        except Exception as e:
            last = e
            print(f"fetch {url} attempt {attempt} failed: {e}", file=sys.stderr)
    # RuntimeError, not SystemExit (audit M7): callers that probe
    # "package if available, else fall back" catch Exception only —
    # a SystemExit here bypassed that fallback and crashed offline runs.
    raise RuntimeError(f"fetch failed after {attempts} attempts: {url}: {last}")


def piston_package(version):
    man = _fetch_json("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")
    entry = next((v for v in man["versions"] if v["id"] == version), None)
    if not entry:
        raise RuntimeError(f"version {version!r} not in piston manifest")
    return _fetch_json(entry["url"])


def download_jar(pkg, dest):
    srv = pkg["downloads"]["server"]
    if dest.is_file() and hashlib.sha1(dest.read_bytes()).hexdigest() == srv["sha1"]:
        print(f"cached {dest}", file=sys.stderr)
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(".tmp")
    last = None
    for attempt in range(1, 4):
        try:
            print(f"downloading {srv['url']} ({srv['size']} bytes, attempt {attempt}) ...", file=sys.stderr)
            # urlretrieve has no timeout and can hang forever on a stalled
            # connection (observed live); stream with an inactivity timeout
            # to a temp file and only rename verified bytes into place.
            with urllib.request.urlopen(srv["url"], timeout=60) as r, open(tmp, "wb") as f:
                # Absolute deadline (audit M6): the 60s timeout is
                # per-read — a peer dripping 1MB per window could
                # otherwise extend a ~60MB jar download indefinitely.
                deadline = time.monotonic() + 900
                while True:
                    chunk = r.read(1 << 20)
                    if not chunk:
                        break
                    if time.monotonic() > deadline:
                        raise TimeoutError("jar download exceeded 900s overall deadline")
                    f.write(chunk)
            got = hashlib.sha1(tmp.read_bytes()).hexdigest()
            if got != srv["sha1"]:
                raise SystemExit(f"sha1 mismatch: got {got}, want {srv['sha1']}")
            tmp.replace(dest)
            print(f"sha1 OK {got}", file=sys.stderr)
            return
        except SystemExit:
            raise
        except Exception as e:
            last = e
            print(f"download attempt {attempt} failed: {e}", file=sys.stderr)
    raise SystemExit(f"jar download failed after 3 attempts: {last}")


def class_fields(data):
    """Minimal class-file parser: (name, descriptor) per field. Handles the
    full constant-pool tag sizes (MethodHandle/InvokeDynamic included)."""
    pos = 0

    def u1():
        nonlocal pos
        v = data[pos]
        pos += 1
        return v

    def u2():
        nonlocal pos
        v = struct.unpack_from(">H", data, pos)[0]
        pos += 2
        return v

    def u4():
        nonlocal pos
        v = struct.unpack_from(">I", data, pos)[0]
        pos += 4
        return v

    if u4() != 0xCAFEBABE:
        raise ValueError("bad magic")
    u2()
    u2()
    cp_count = u2()
    cp = [None] * cp_count
    i = 1
    while i < cp_count:
        tag = u1()
        if tag == 1:
            ln = u2()
            cp[i] = data[pos : pos + ln].decode("utf-8", "replace")
            pos += ln
        elif tag in (7, 8, 16, 19, 20):
            cp[i] = u2()
        elif tag in (9, 10, 12, 17, 18):
            u2()
            u2()
        elif tag in (11, 15):  # MethodHandle: kind(1) + index(2)
            pos += 3
        elif tag in (3, 4):
            pos += 4
        elif tag in (5, 6):
            pos += 8
            i += 1
        else:
            raise ValueError(f"unknown cp tag {tag} at #{i}")
        i += 1

    def utf(idx):
        v = cp[idx]
        return v if isinstance(v, str) else f"#{idx}"

    u2()
    u2()
    u2()
    icount = u2()
    pos += 2 * icount
    fcount = u2()
    fields = []
    for _ in range(fcount):
        u2()
        name = utf(u2())
        desc = utf(u2())
        acount = u2()
        for _ in range(acount):
            u2()
            pos += u4()
        fields.append((name, desc))
    return fields


def md_fetch(version, dest):
    """Fetch minecraft-data protocol.json via curl (urllib hangs on some
    networks where curl works). Returns parsed JSON."""
    import subprocess as _sp

    url = f"https://raw.githubusercontent.com/PrismarineJS/minecraft-data/master/data/pc/{version}/protocol.json"
    dest = Path(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    r = _sp.run(["curl", "-sL", "-m", "120", "-o", str(dest), url], capture_output=True, text=True)
    if r.returncode != 0 or not dest.is_file() or dest.stat().st_size < 1000:
        raise SystemExit(f"minecraft-data fetch failed for {version}: curl rc={r.returncode} {r.stderr[:300]}")
    return json.load(open(dest))


def md_profile(version, workdir):
    """Profile from minecraft-data protocol.json (secondary source; primary
    remains the jar report where available — see docs/UPDATING.md)."""
    cache = Path(workdir) / f"protocol-{version}.json"
    d = None
    if cache.is_file() and cache.stat().st_size >= 1000:
        try:
            d = json.loads(cache.read_text(encoding="utf-8"))
            if not isinstance(d, dict):
                raise ValueError("cached minecraft-data is not an object")
        except Exception:
            # Poisoned/truncated cache (audit M9): unlink + refetch
            # instead of trusting it forever (gen_bot_profiles pattern).
            cache.unlink(missing_ok=True)
            d = None
    if d is None:
        d = md_fetch(version, cache)

    def mapper(state, direction):
        t = d[state][direction]["types"]["packet"][1]
        for field in t:
            if field.get("name") == "name":
                return field["type"][1]["mappings"]  # hex id -> packet name
        return {}

    def fields_of(state, direction, type_name):
        sec = d.get(state, {}).get(direction, {}).get("types", {})
        entry = sec.get(type_name)
        if not entry:
            return []
        # ["container", [{name,type}, ...]] or ["position", ...] variants
        try:
            container = entry[1]
            return [(f.get("name"), str(f.get("type"))) for f in container if isinstance(f, dict)]
        except Exception:
            return []

    def pid(state, direction, *names):
        m = mapper(state, direction)
        inv = {v: int(k, 16) for k, v in m.items()}
        for n in names:
            if n in inv:
                return inv[n]
        return None

    def has_field(state, direction, type_name, needle):
        return any(needle.lower() in (name or "").lower() for name, _ in fields_of(state, direction, type_name))

    def has_type(state, direction, type_name, needle):
        return any(needle in typ for _, typ in fields_of(state, direction, type_name))

    has_config = "configuration" in d
    transfer = pid("configuration", "toClient", "transfer") if has_config else None
    return {
        "version": version,
        "protocol": None,
        "source": "minecraft-data",
        "ids": {
            "status_response": pid("status", "toClient", "server_info", "response", "status_response"),
            "status_pong": pid("status", "toClient", "ping", "pong_response", "ping_response"),
            "status_request": pid("status", "toServer", "request", "status_request"),
            "status_ping": pid("status", "toServer", "ping", "ping_request"),
            "login_disconnect": pid("login", "toClient", "disconnect", "login_disconnect"),
            "login_encryption_request": pid("login", "toClient", "encryption_begin", "hello"),
            "login_success": pid("login", "toClient", "success", "login_finished"),
            "login_hello": pid("login", "toServer", "login_start", "hello"),
            "login_key": pid("login", "toServer", "encryption_begin", "key"),
            "login_acknowledged": pid("login", "toServer", "login_acknowledged", "acknowledge"),
            "config_disconnect": pid("configuration", "toClient", "disconnect") if has_config else None,
            "config_keep_alive": pid("configuration", "toClient", "keep_alive") if has_config else None,
            "config_transfer": transfer,
        },
        "flags": {
            "has_config_phase": has_config,
            "supports_transfer": transfer is not None,
            # Mandatory UUID only: 1.19.3-1.20.1 has an OPTIONAL uuid
            # (["option", "UUID"] + presence byte) parsed name-only downstream.
            "login_start_has_uuid": any(
                ("uuid" in (name or "").lower() or "uuid" in typ.lower())
                and "option" not in typ.lower()
                for name, typ in fields_of("login", "toServer", "packet_login_start")
            ),
            "login_start_optional_fields": sum(
                1 for _, typ in fields_of("login", "toServer", "packet_login_start")
                if "option" in typ.lower()
            ),
            "login_success_session_id": has_field("login", "toClient", "packet_success", "session"),
            "encryption_should_authenticate": has_field("login", "toClient", "packet_encryption_begin", "shouldAuthenticate"),
        },
    }


def extract_profile(version, jar_path, java_bin, workdir):
    jar_path = Path(jar_path)
    workdir = Path(workdir)
    extracted = workdir / "extracted"
    extracted.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(jar_path) as z:
        z.extractall(extracted)
    inners = [p for p in extracted.rglob("server-*.jar")]
    if inners:
        inner = inners[0]
    else:
        # Plain (pre-bundler, <=1.16.x) server.jar: the file itself is the
        # fat jar to run the data generator from.
        inner = jar_path.resolve()
    libs = sorted(str(p) for p in extracted.rglob("*.jar") if p != inner)
    # Bundler layouts vary: libraries may live under META-INF/libraries.
    if not libs:
        libs = sorted(
            str(p) for p in extracted.rglob("*.jar") if "versions" not in str(p)
        )
    reports = workdir / "reports"
    packets = reports / "reports" / "packets.json"
    if not packets.is_file():
        cp = inner.as_posix() + ":" + ":".join(libs)
        cmd = [
            java_bin,
            "-Xmx768M",
            "-cp",
            cp,
            "net.minecraft.data.Main",
            "--reports",
            "--output",
            str(reports),
        ]
        print("running:", " ".join(cmd[:6]) + " ...", file=sys.stderr)
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=600)
        if r.returncode != 0:
            raise SystemExit(f"data generation failed:\n{r.stderr[-2000:]}")
    d = json.load(open(packets))

    def pid(state, direction, *names):
        sec = d.get(state, {}).get(direction, {})
        for name in names:
            entry = sec.get(f"minecraft:{name}")
            if entry:
                return entry.get("protocol_id")
        return None

    def class_fields_for(name):
        with zipfile.ZipFile(inner) as z:
            try:
                data = z.read(name)
            except KeyError:
                return None
        try:
            return class_fields(data)
        except Exception as e:
            print(f"warning: field parse failed for {name}: {e}", file=sys.stderr)
            return None

    lf = class_fields_for(
        "net/minecraft/network/protocol/login/ClientboundLoginFinishedPacket.class"
    )
    if lf is None:  # pre-1.20.5 name
        lf = class_fields_for(
            "net/minecraft/network/protocol/login/ClientboundLoginSuccessPacket.class"
        )
    hello_sb = class_fields_for(
        "net/minecraft/network/protocol/login/ServerboundHelloPacket.class"
    )
    hello_cb = class_fields_for(
        "net/minecraft/network/protocol/login/ClientboundHelloPacket.class"
    )
    if hello_cb is None:
        # 26.4 replaced the hello (encryption request) packet with a key packet.
        hello_cb = class_fields_for(
            "net/minecraft/network/protocol/login/ClientboundKeyPacket.class"
        )

    def contains_field(class_name, needle):
        """Fallback flag detection via constant-pool name presence when the
        structural parser desyncs on newer class files."""
        with zipfile.ZipFile(inner) as z:
            try:
                return needle in z.read(class_name)
            except KeyError:
                return False

    def flag_session_id():
        if lf is not None:
            return any(n == "sessionId" for n, _ in lf)
        return contains_field(
            "net/minecraft/network/protocol/login/ClientboundLoginFinishedPacket.class",
            b"sessionId",
        )

    def flag_profile_id():
        if hello_sb is not None:
            return any(desc == "Ljava/util/UUID;" for _, desc in hello_sb)
        return contains_field(
            "net/minecraft/network/protocol/login/ServerboundHelloPacket.class",
            b"profileId",
        )

    def flag_should_auth():
        if hello_cb is not None:
            return any(desc == "Z" for _, desc in hello_cb)
        return contains_field(
            "net/minecraft/network/protocol/login/ClientboundHelloPacket.class",
            b"shouldAuthenticate",
        ) or contains_field(
            "net/minecraft/network/protocol/login/ClientboundKeyPacket.class",
            b"shouldAuthenticate",
        )
    has_config = "configuration" in d
    transfer = pid("configuration", "clientbound", "transfer") if has_config else None
    profile = {
        "version": version,
        "protocol": pid("handshake", "serverbound", "intention") and None or None,
        "ids": {
            "status_response": pid("status", "clientbound", "status_response", "response"),
            "status_pong": pid("status", "clientbound", "pong_response", "ping_response"),
            "status_request": pid("status", "serverbound", "status_request", "request"),
            "status_ping": pid("status", "serverbound", "ping_request", "ping"),
            "login_disconnect": pid("login", "clientbound", "login_disconnect", "disconnect"),
            "login_encryption_request": pid("login", "clientbound", "hello", "encryption_begin"),
            "login_key_request": pid("login", "clientbound", "key"),
            "login_success": pid("login", "clientbound", "login_finished", "success"),
            "login_hello": pid("login", "serverbound", "hello", "login_start"),
            "login_key": pid("login", "serverbound", "key", "encryption_begin"),
            "login_acknowledged": pid("login", "serverbound", "login_acknowledged"),
            "config_disconnect": pid("configuration", "clientbound", "disconnect"),
            "config_keep_alive": pid("configuration", "clientbound", "keep_alive"),
            "config_transfer": transfer,
        },
        "flags": {
            "has_config_phase": has_config,
            "supports_transfer": transfer is not None,
            "login_start_has_uuid": flag_profile_id(),
            "login_start_optional_fields": (
                sum(1 for _, desc in hello_sb if desc == "Ljava/util/Optional;")
                if hello_sb is not None else 0
            ),
            "login_success_session_id": flag_session_id(),
            "encryption_should_authenticate": flag_should_auth(),
        },
    }
    proto = None
    # Protocol number comes from the manifest side (caller knows it); if the
    # manifest lookup happened we filled it below in main via --protocol.
    return profile


def json_row(profile, protocol):
    """One profiles.json row (see profiles.json / proto::ProtocolProfile)."""
    ids = profile["ids"]
    fl = profile["flags"]

    def v(key, default=-1):
        val = ids.get(key)
        return default if val is None else val

    return {
        "protocol": protocol,
        "version_name": profile["version"],
        "auto_generated": False,
        "handshake_intention": 0,
        "status_response": v("status_response", 0),
        "status_ping": v("status_ping", 1),
        "status_pong": v("status_pong", 1),
        "status_request": v("status_request", 0),
        "login_disconnect": v("login_disconnect", 0),
        "login_encryption_request": v("login_encryption_request"),
        "login_success": v("login_success", 0),
        "login_hello": v("login_hello", 0),
        "login_key": v("login_key", 0),
        "login_acknowledged": v("login_acknowledged", 3),
        "config_disconnect": v("config_disconnect"),
        "config_keep_alive": v("config_keep_alive"),
        "config_transfer": v("config_transfer"),
        "has_config_phase": bool(fl["has_config_phase"]),
        "supports_transfer": bool(fl["supports_transfer"]),
        "login_start_has_uuid": bool(fl["login_start_has_uuid"]),
        "login_start_optional_fields": int(fl.get("login_start_optional_fields", 0)),
        "login_success_session_id": bool(fl["login_success_session_id"]),
        "encryption_should_authenticate": bool(fl["encryption_should_authenticate"]),
    }


def append_to_profiles(path_str, row):
    """Append (sorted by protocol) to profiles.json; refuse duplicates —
    an existing row is edited/removed by hand in the file, never silently
    overwritten by a re-extraction."""
    p = Path(path_str)
    data = json.loads(p.read_text(encoding="utf-8")) if p.is_file() else {"profiles": []}
    rows = data.get("profiles", [])
    if any(r.get("protocol") == row["protocol"] for r in rows):
        raise SystemExit(
            f"protocol {row['protocol']} already in {p}; edit/remove that row in the profiles file"
        )
    rows.append(row)
    rows.sort(key=lambda r: r["protocol"])
    data["profiles"] = rows
    tmp = p.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    tmp.replace(p)
    print(f"appended protocol {row['protocol']} ({row['version_name']}) to {p}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("version")
    ap.add_argument("--jar", default="")
    ap.add_argument("--source", choices=["auto", "jar", "md"], default="auto")
    ap.add_argument("--java", default="java")
    ap.add_argument("--protocol", type=int, default=0, help="protocol number (0 = look up via piston? pass explicitly)")
    ap.add_argument("--workdir", default="")
    ap.add_argument("--out", default="")
    ap.add_argument("--append-to", default="", help="profiles.json to append the extracted row to")
    ap.add_argument("--force", action="store_true",
                    help="append even when core packet ids are missing (row is marked auto_generated)")
    args = ap.parse_args()

    workdir = Path(args.workdir) if args.workdir else Path.home() / "dev" / "mc-matrix" / args.version
    workdir.mkdir(parents=True, exist_ok=True)
    pkg = None
    jar = Path(args.jar) if args.jar else workdir / "server.jar"
    use_md = args.source == "md" or (args.source == "auto" and not args.jar)
    if use_md:
        profile = md_profile(args.version, workdir)
        try:
            pkg = piston_package(args.version)
        except Exception:
            pkg = None
    else:
        if not jar.is_file():
            pkg = piston_package(args.version)
            download_jar(pkg, jar)
        else:
            try:
                pkg = piston_package(args.version)
            except Exception:
                pkg = None
        profile = extract_profile(args.version, jar, args.java, workdir)
        profile["source"] = "jar-report"
    protocol = args.protocol or profile.get("protocol") or 0
    if not protocol:
        raise SystemExit("--protocol is required (protocol number for this version, e.g. from minecraft-data protocolVersions.json)")
    profile["protocol"] = protocol
    if pkg:
        profile["java_major"] = (pkg.get("javaVersion") or {}).get("majorVersion")
        profile["jar_sha1"] = pkg.get("downloads", {}).get("server", {}).get("sha1")
    out_json = json.dumps(profile, indent=2)
    if args.out:
        Path(args.out).write_text(out_json)
    print(out_json)
    core_missing = [
        k for k in ("status_response", "login_success", "login_hello", "login_disconnect")
        if profile["ids"].get(k) is None
    ]
    row = json_row(profile, protocol)
    if core_missing:
        # Audit M8: a row with fabricated default ids is a CANDIDATE,
        # never silently "verified" — flag it and refuse to append it
        # to profiles.json without an explicit --force.
        row["auto_generated"] = True
        print(f"WARNING: core packet ids missing in source, defaults substituted: {core_missing}; "
              "row marked auto_generated", file=__import__("sys").stderr)
    print("---- profiles.json row ----")
    print(json.dumps(row, indent=2))
    if args.append_to:
        if core_missing and not args.force:
            raise SystemExit(
                f"refusing to append unverified row (missing core ids {core_missing}); "
                "fix the source ids or pass --force to append it as auto_generated")
        append_to_profiles(args.append_to, row)


if __name__ == "__main__":
    main()
