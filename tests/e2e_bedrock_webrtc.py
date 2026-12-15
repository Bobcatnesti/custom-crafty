#!/usr/bin/env python3
"""Live NetherNet WebRTC session test through Front Door (slice 2 proof).

Requires: aiortc (`pip install aiortc` user-local; skipped with a clear
message if unavailable), the Crafty-managed BDS-Minimal server from the
slice-1 setup (see docs/ENVIRONMENT.md), and the built Front Door binary.

Flow: Front Door up -> GET /v1/join wakes BDS via Crafty -> aiortc peer
connection with the two Bedrock data channels -> SDP offer POSTed to
Front Door signaling (proxied to BDS, ICE candidates rewritten to
Front Door UDP relays) -> answer applied -> channels open through the
relay -> framed RequestNetworkSettings -> NetworkSettings response.
Prints BEDROCK_WEBRTC_PASS on success. Cleans up: Front Door stopped,
BDS stopped via Crafty (fixture server stays in Crafty, stopped).
"""
import asyncio
import http.client
import json
import shutil
import signal
import ssl
import struct
import subprocess
import sys
import time
import urllib.request
import uuid
from pathlib import Path

try:
    from aiortc import RTCPeerConnection, RTCSessionDescription
except ImportError:
    print("SKIP: aiortc not installed (pip install aiortc --user)")
    raise SystemExit(77)

HOME = Path.home()
INFO = json.loads(Path("/tmp/bds-server.json").read_text())
SID = INFO["server_id"]
SDIR = INFO["server_dir"]
BIN = HOME / "dev" / "custom-crafty" / "target" / "debug" / "frontdoor"
PROFILES = HOME / "dev" / "custom-crafty" / "profiles.json"
TOKEN = HOME / "dev" / "crafty4-isolated" / "frontdoor-key.txt"
RUN = Path("/tmp/bds-webrtc-run")
PUBLIC_UDP = 19133
PROTOCOL = 2225  # BDS 1.26.66.1 (see docs; update if BDS version changes)


def varint(v):
    out = b""
    v &= 0xFFFFFFFF
    while True:
        b = v & 0x7F
        v >>= 7
        out += bytes([b | 0x80]) if v else bytes([b])
        if not v:
            return out


def read_varint(data, pos):
    n = 0
    shift = 0
    while True:
        b = data[pos]
        pos += 1
        n |= (b & 0x7F) << shift
        shift += 7
        if not (b & 0x80):
            return n, pos


def crafty_call(method, path, token=True):
    req = urllib.request.Request(
        "https://192.168.1.244:8444" + path, method=method,
        headers={"Authorization": "Bearer " + TOKEN.read_text().strip()},
    )
    with urllib.request.urlopen(req, context=ssl._create_unverified_context(), timeout=30) as r:
        return r.status, r.read().decode()


def crafty_running():
    req = urllib.request.Request(
        "https://192.168.1.244:8444/api/v2/servers/status/",
        headers={"Authorization": "Bearer " + TOKEN.read_text().strip()},
    )
    with urllib.request.urlopen(req, context=ssl._create_unverified_context(), timeout=10) as r:
        data = json.loads(r.read().decode())
    return next((x.get("running") for x in data.get("data") or [] if x.get("id") == SID), None)


def http_join(method, path, body=None, ctype=None):
    c = http.client.HTTPConnection("127.0.0.1", PUBLIC_UDP, timeout=10)
    c.request(method, path, body=body, headers={"Content-Type": ctype} if ctype else {})
    r = c.getresponse()
    data = r.read().decode("utf-8", "replace")
    c.close()
    return r.status, data


async def main_async():
    pc = RTCPeerConnection()
    reliable = pc.createDataChannel("ReliableDataChannel")
    unreliable = pc.createDataChannel("UnreliableDataChannel", ordered=False, maxRetransmits=0)
    opened = asyncio.Event()
    got_settings = asyncio.Event()
    received = {}

    @reliable.on("open")
    def _on_open():
        print("reliable channel open", flush=True)
        opened.set()

    @reliable.on("message")
    def _on_msg(msg):
        print(f"reliable <- {len(msg)} bytes: {msg[:40]!r}", flush=True)
        if isinstance(msg, str):
            msg = msg.encode()
        received["msg"] = msg
        got_settings.set()

    @unreliable.on("open")
    def _on_uopen():
        print("unreliable channel open", flush=True)

    offer = await pc.createOffer()
    await pc.setLocalDescription(offer)
    # aiortc gathers ICE candidates asynchronously; wait for completion
    # so the offer actually carries host candidates (BDS rejects empty).
    for _ in range(100):
        if pc.iceGatheringState == "complete":
            break
        await asyncio.sleep(0.1)
    print("local SDP gathered, candidates:", pc.localDescription.sdp.count("a=candidate"), flush=True)

    # NetworkID is currently a 64-bit unsigned integer rendered as a
    # decimal string (Mojang NetherNet guide §9); BDS rejects other forms.
    network_id = str(uuid.uuid4().int & ((1 << 64) - 1))
    status, answer_sdp = await asyncio.to_thread(
        http_join, "POST", f"/v1/join/{network_id}", pc.localDescription.sdp, "application/sdp"
    )
    print(f"SDP POST via Front Door -> {status} ({len(answer_sdp)} bytes)", flush=True)
    print("answer head:", answer_sdp[:300].replace("\r\n", " | "), flush=True)
    assert status == 200, f"SDP exchange failed: HTTP {status} {answer_sdp[:200]!r}"

    await pc.setRemoteDescription(RTCSessionDescription(sdp=answer_sdp, type="answer"))
    await asyncio.wait_for(opened.wait(), timeout=30)
    print("PASS data channels open through Front Door relay", flush=True)

    # Framed RequestNetworkSettings: [0x00 header][varint id 0xC1][BE i32 protocol]
    payload = b"\x00" + varint(0xC1) + struct.pack(">i", PROTOCOL)
    reliable.send(payload)
    print("sent RequestNetworkSettings", flush=True)
    await asyncio.wait_for(got_settings.wait(), timeout=30)
    msg = received["msg"]
    assert msg and msg[0] == 0, f"expected fragment header 0, got {msg[:8]!r}"
    pid, pos = read_varint(msg, 1)
    assert pid == 0x8F, f"expected NetworkSettings 0x8F, got {pid:#x}"
    threshold = struct.unpack_from("<H", msg, pos)[0] if len(msg) >= pos + 2 else None
    print(f"PASS NetworkSettings received through relay (compression threshold={threshold})", flush=True)
    await pc.close()
    print("BEDROCK_WEBRTC_PASS", flush=True)
    return 0


def main():
    # SIGTERM -> KeyboardInterrupt so finally-cleanup runs (audit M13).
    def _term(signum, frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, _term)
    RUN.mkdir(parents=True, exist_ok=True)
    cfg = RUN / "frontdoor.toml"
    cfg.write_text(f'''state_file = "{RUN}/state.json"
profiles_file = "{PROFILES}"

[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "{TOKEN}"
allow_insecure_tls = true

[[backends]]
id = "bds-crafty"
name = "BDS-Minimal"
crafty_server_id = "{SID}"
public_port = 26057
local_port = 19132
transfer_host = "127.0.0.1"
server_dir = "{SDIR}"
loopback_bind = false
public_udp_port = {PUBLIC_UDP}
local_udp_port = 19132
max_players = 5
wake_timeout_secs = 240
idle_timeout_secs = 15
auto_shutdown = true
''')
    fd_log = open(RUN / "frontdoor.log", "ab")
    proc = subprocess.Popen([str(BIN), "--config", str(cfg)], stdout=fd_log, stderr=fd_log)
    try:
        time.sleep(3)
        assert proc.poll() is None, "frontdoor died at startup"
        # Start BDS through Crafty directly (launch flakiness of the
        # pipe-fed BDS startup under Crafty is a known retry case; the
        # Front Door wake path itself is proven by the slice-1 test).
        # Retry the start once if signaling does not come up.
        live = None
        for attempt in range(2):
            if not crafty_running():
                crafty_call("POST", f"/api/v2/servers/{SID}/action/start_server")
            deadline = time.time() + 300
            while time.time() < deadline:
                try:
                    c = http.client.HTTPConnection("127.0.0.1", 19132, timeout=5)
                    c.request("GET", "/v1/join")
                    r = c.getresponse()
                    info = json.loads(r.read().decode()) if r.status == 200 else {}
                    c.close()
                except Exception:
                    info = {}
                if info.get("protocol", 0) > 0 and crafty_running():
                    live = info
                    break
                time.sleep(3)
            if live:
                break
            print(f"BDS not live after attempt {attempt}; restarting via Crafty", flush=True)
            try:
                crafty_call("POST", f"/api/v2/servers/{SID}/action/stop_server")
            except Exception:
                pass
            time.sleep(5)
        assert live, "BDS never came live"
        print("BDS live (direct):", json.dumps(live), flush=True)
        st, body = http_join("GET", "/v1/join")
        info = json.loads(body) if st == 200 else {}
        assert info.get("protocol", 0) > 0, f"Front Door live proxy failed: {st} {body[:200]}"
        print("PASS Front Door proxies live /v1/join:", json.dumps(info), flush=True)
        return asyncio.run(main_async())
    except Exception as e:
        print(f"BEDROCK_WEBRTC_FAIL: {e}", flush=True)
        try:
            print(open(RUN / "frontdoor.log").read()[-2000:], flush=True)
        except Exception:
            pass
        return 1
    finally:
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
        try:
            fd_log.close()
        except Exception:
            pass
        try:
            if crafty_running():
                crafty_call("POST", f"/api/v2/servers/{SID}/action/stop_server")
                for _ in range(20):
                    time.sleep(3)
                    if crafty_running() is False:
                        break
        except Exception as e:
            print(f"crafty stop failed: {e}", flush=True)
        try:
            pp = Path(SDIR) / "server.properties"
            lines = [ln for ln in pp.read_text().splitlines() if not ln.startswith("server-ip=")]
            pp.write_text("\n".join(lines) + "\n")
        except Exception:
            pass
        shutil.rmtree(RUN, ignore_errors=True)
        print("cleaned up (BDS left stopped in Crafty)", flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
