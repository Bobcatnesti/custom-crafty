#!/usr/bin/env python3
"""Regression test for the bot's signed-chat encoder (no server needed).

Covers every signed-era chat_message layout in tools/bot_profiles.json,
including 760 (1.19.2) whose layout uniquely carries `previousMessages`
and `lastRejectedMessage` -- the encoder raised ValueError on those
before the fix, failing the live 760 bot run while 759/761 passed.

Run from the repo root:  python3 tests/test_bot_chat_encode.py
Exits 0 on pass, 1 on failure.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tests"))

import e2e_bot_client as bot  # noqa: E402


def main() -> int:
    profiles = json.loads((ROOT / "tools" / "bot_profiles.json").read_text())["profiles"]
    failures = []
    checked = []
    for proto_str, prof in sorted(profiles.items(), key=lambda kv: int(kv[0])):
        layouts = prof.get("layouts") or {}
        fields = layouts.get("chat_fields") or []
        if not any(name == "signature" for name, _ in fields):
            continue  # plain-chat era; signed encoder not involved
        bot.LAYOUTS = layouts
        try:
            out = bot.encode_signed_chat("BOTCHAT_REGRESSION")
        except Exception as e:  # noqa: BLE001 - test must report any raise
            failures.append(f"{proto_str}: {e}")
            continue
        checked.append(int(proto_str))
        if not out:
            failures.append(f"{proto_str}: empty encoding")
        if proto_str == "760":
            # Empty previousMessages (varint 0) + absent
            # lastRejectedMessage (option 0x00) are the final two bytes.
            if out[-2:] != b"\x00\x00":
                failures.append(f"760: unexpected tail {out[-2:].hex()}")
    if 760 not in checked:
        failures.append("760: layout not exercised (missing from bot_profiles?)")
    if failures:
        print(f"FAIL ({len(failures)}):")
        for f in failures:
            print(f"  - {f}")
        return 1
    print(f"PASS signed-chat encode for protocols: {checked}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
