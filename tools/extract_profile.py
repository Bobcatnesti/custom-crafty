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
import urllib.request
import zipfile
from pathlib import Path


def piston_package(version):
    man = json.load(
        urllib.request.urlopen(
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json", timeout=30
        )
    )
    entry = next((v for v in man["versions"] if v["id"] == version), None)
    if not entry:
        raise SystemExit(f"version {version!r} not in piston manifest")
    pkg = json.load(urllib.request.urlopen(entry["url"], timeout=30))
    return pkg


def download_jar(pkg, dest):
    srv = pkg["downloads"]["server"]
    if dest.is_file() and hashlib.sha1(dest.read_bytes()).hexdigest() == srv["sha1"]:
        print(f"cached {dest}", file=sys.stderr)
        return
    print(f"downloading {srv['url']} ({srv['size']} bytes) ...", file=sys.stderr)
    urllib.request.urlretrieve(srv["url"], dest)
    got = hashlib.sha1(dest.read_bytes()).hexdigest()
    if got != srv["sha1"]:
        raise SystemExit(f"sha1 mismatch: got {got}, want {srv['sha1']}")
    print(f"sha1 OK {got}", file=sys.stderr)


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


def extract_profile(version, jar_path, java_bin, workdir):
    jar_path = Path(jar_path)
    workdir = Path(workdir)
    extracted = workdir / "extracted"
    extracted.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(jar_path) as z:
        z.extractall(extracted)
    inners = [p for p in extracted.rglob("server-*.jar")]
    if not inners:
        raise SystemExit("no inner server jar in bundler extraction")
    inner = inners[0]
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

    def pid(state, direction, name):
        sec = d.get(state, {}).get(direction, {})
        entry = sec.get(f"minecraft:{name}")
        return entry.get("protocol_id") if entry else None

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
            "status_response": pid("status", "clientbound", "status_response"),
            "status_pong": pid("status", "clientbound", "pong_response"),
            "status_request": pid("status", "serverbound", "status_request"),
            "status_ping": pid("status", "serverbound", "ping_request"),
            "login_disconnect": pid("login", "clientbound", "login_disconnect"),
            "login_encryption_request": pid("login", "clientbound", "hello"),
            "login_key_request": pid("login", "clientbound", "key"),
            "login_success": pid("login", "clientbound", "login_finished"),
            "login_hello": pid("login", "serverbound", "hello"),
            "login_key": pid("login", "serverbound", "key"),
            "login_acknowledged": pid("login", "serverbound", "login_acknowledged"),
            "config_disconnect": pid("configuration", "clientbound", "disconnect"),
            "config_keep_alive": pid("configuration", "clientbound", "keep_alive"),
            "config_transfer": transfer,
        },
        "flags": {
            "has_config_phase": has_config,
            "supports_transfer": transfer is not None,
            "login_start_has_uuid": flag_profile_id(),
            "login_success_session_id": flag_session_id(),
            "encryption_should_authenticate": flag_should_auth(),
        },
    }
    proto = None
    # Protocol number comes from the manifest side (caller knows it); if the
    # manifest lookup happened we filled it below in main via --protocol.
    return profile


def rust_snippet(profile, protocol):
    ids = profile["ids"]
    fl = profile["flags"]
    missing = [k for k, v in ids.items() if v is None]
    mod = f"p{protocol}"
    lines = [
        f"/// Packet IDs for Minecraft {profile['version']} / protocol {protocol},",
        "/// derived from the vanilla jar data report (tools/extract_profile.py).",
        "#[allow(dead_code)]",
        f"pub mod {mod} {{",
    ]
    const_map = [
        ("HANDSHAKE_INTENTION", 0),
        ("STATUS_RESPONSE", ids["status_response"]),
        ("STATUS_PONG", ids["status_pong"]),
        ("STATUS_REQUEST", ids["status_request"]),
        ("STATUS_PING", ids["status_ping"]),
        ("LOGIN_DISCONNECT", ids["login_disconnect"]),
        ("LOGIN_ENCRYPTION_REQUEST", ids["login_encryption_request"]),
        ("LOGIN_SUCCESS", ids["login_success"]),
        ("LOGIN_HELLO", ids["login_hello"]),
        ("LOGIN_KEY", ids["login_key"]),
        ("LOGIN_ACKNOWLEDGED", ids["login_acknowledged"]),
        ("CONFIG_DISCONNECT", ids["config_disconnect"]),
        ("CONFIG_KEEP_ALIVE", ids["config_keep_alive"]),
        ("CONFIG_TRANSFER", ids["config_transfer"]),
    ]
    for name, val in const_map:
        lines.append(f"    pub const {name}: i32 = {val if val is not None else '0'}; // {'MISSING in report!' if val is None else ''}")
    lines.append("}")
    lines.append("")
    lines.append(f"const P{protocol}: ProtocolProfile = ProtocolProfile {{")
    lines.append(f"    protocol: {protocol},")
    lines.append(f'    version_name: "{profile["version"]}",')
    for key in (
        "status_response", "status_ping", "status_pong", "status_request",
        "login_disconnect", "login_encryption_request", "login_success",
        "login_hello", "login_key", "login_acknowledged", "config_disconnect",
        "config_keep_alive", "config_transfer",
    ):
        lines.append(f"    {key}: {mod}::{key.upper()}," if False else f"    {key}: {ids[key] if ids[key] is not None else 0}, // {mod} const")
    for flag in (
        "has_config_phase", "supports_transfer", "login_start_has_uuid",
        "login_success_session_id", "encryption_should_authenticate",
    ):
        lines.append(f"    {flag}: {str(fl[flag]).lower()},")
    lines.append("};")
    if missing:
        lines.append(f"// WARNING missing IDs in report: {missing}")
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("version")
    ap.add_argument("--jar", default="")
    ap.add_argument("--java", default="java")
    ap.add_argument("--protocol", type=int, default=0, help="protocol number (0 = look up via piston? pass explicitly)")
    ap.add_argument("--workdir", default="")
    ap.add_argument("--out", default="")
    args = ap.parse_args()

    workdir = Path(args.workdir) if args.workdir else Path.home() / "dev" / "mc-matrix" / args.version
    workdir.mkdir(parents=True, exist_ok=True)
    pkg = None
    jar = Path(args.jar) if args.jar else workdir / "server.jar"
    if not jar.is_file():
        pkg = piston_package(args.version)
        download_jar(pkg, jar)
    else:
        try:
            pkg = piston_package(args.version)
        except Exception:
            pkg = None
    profile = extract_profile(args.version, jar, args.java, workdir)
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
    print("---- rust snippet ----")
    print(rust_snippet(profile, protocol or 0))


if __name__ == "__main__":
    main()
