#!/usr/bin/env python3
"""Re-apply the Front Door Crafty patch to a Crafty tree.

Two modes, in order:
1. Fast path: `git apply` of the shipped .patch (works when the tree
   is the pinned base or close to it).
2. Anchor fallback (--force-anchors, or automatically when the patch
   does not apply cleanly): insert the patch's small template/handler
   snippets at unique anchor strings, and extract the new-file
   front_door.py content from the .patch itself. Every anchor must
   match exactly once; anything else aborts that file loudly instead
   of guessing. This is the future-port path when a Crafty update
   moves lines around: fix the anchor (see docs/INSTALL.md
   "Repairing the Crafty patch"), never hand-edit blindly.

Idempotent: files already carrying the Front Door markers are left
untouched. Verifies markers afterwards and byte-compiles the two
Python files. Exits non-zero on any failure.

Usage:
  python3 reapply.py /path/to/crafty-checkout [--force-anchors]
                     [--patch /path/to/front_door_config_switch.patch]
"""
import argparse
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent

# --- Snippets (must stay byte-identical to the shipped patch) ---\n
SWITCH_HTML = """\
                  {% if data['server_stats']['server_id']['type'] in ['minecraft-java', 'minecraft-bedrock'] %}
                  <div class="form-group" id="front-door-control">
                    <div class="custom-control custom-switch">
                      <input type="checkbox" class="custom-control-input" id="front_door_enabled">
                      <label class="custom-control-label" for="front_door_enabled">&nbsp;&nbsp;Front Door</label>
                    </div>
                    <small class="text-muted" id="front_door_status">Loading Front Door state...</small>
                <div class="custom-control custom-switch mt-2">
                  <input type="checkbox" class="custom-control-input" id="front_door_auto_shutdown">
                  <label class="custom-control-label" for="front_door_auto_shutdown">&nbsp;&nbsp;Auto shutdown when idle</label>
                </div>
                <div class="form-group mt-2" id="front-door-idle-group">
                  <label for="front_door_idle_timeout">Minutes with no players before auto shutdown</label>
                  <input type="number" class="form-control" id="front_door_idle_timeout" min="0" max="1440" step="0.25" value="5">
                </div>
                  </div>
                  {% end %}
"""

SAVE_HOOK = """\
        // Front Door switch (no name attr): saved via script.js __fdSave.
        if (document.getElementById("front_door_enabled") && window.__fdSave) {
          if (!(await window.__fdSave())) { return; }
        }
"""

SCRIPT_INCLUDE = (
    """<script src="/api/v2/servers/{{ data['server_stats']['server_id']"""
    """['server_id'] }}/front-door/script.js"></script>"""
)

CREDITS_CARD = """\
  <br />
  <div class="card">
    <div class="card-header header-sm">
      <h4><i class="ph-bold ph-git-merge"></i> &nbsp;Front Door Patch</h4>
    </div>
    <div class="card-body">
      <div class="row">
        <div class="col-12 col-lg-6">
          <div class="border rounded p-3 mb-4 h-100">
            <img src="/static/assets/images/credits/user-circle-solid.svg" alt="profile image" class="profile-img img-lg rounded-circle">
            <h4 class="font-weight-medium d-inline align-middle">&nbsp;Muse Ember 1.1</h4>
            <div><span class="btn btn-sm btn-info m-1">Front Door Patch</span></div>
            <h5><strong>Front Door Patch &mdash; AI Assistant</strong></h5>
            <p>Implemented the Front Door patch and Rust service together with BOBCATNESTI.</p>
          </div>
        </div>
        <div class="col-12 col-lg-6">
          <div class="border rounded p-3 mb-4 h-100">
            <img src="/static/assets/images/credits/user-circle-solid.svg" alt="profile image" class="profile-img img-lg rounded-circle">
            <h4 class="font-weight-medium d-inline align-middle">&nbsp;BOBCATNESTI</h4>
            <div><span class="btn btn-sm btn-info m-1">Front Door Patch</span></div>
            <h5><strong>Front Door Patch &mdash; Creator</strong></h5>
            <p>Created the Front Door patch project and directed its development.</p>
          </div>
        </div>
      </div>
    </div>
  </div>
"""

API_IMPORT = """\
from app.classes.web.routes.api.servers.server.front_door import (
    ApiServersServerFrontDoorHandler,
    ApiServersServerFrontDoorScriptHandler,
)
"""

API_ROUTES = """\
        (
            r"/api/v2/servers/([a-z0-9-]+)/front-door/?",
            ApiServersServerFrontDoorHandler,
            handler_args,
        ),
        (
            r"/api/v2/servers/([a-z0-9-]+)/front-door/script\\.js/?",
            ApiServersServerFrontDoorScriptHandler,
            handler_args,
        ),
"""

# --- Anchors in a pristine Crafty 4.11.1 tree (each must match once) ---
SWITCH_ANCHOR = "                  </div>\n                  <div class=\"text-center\">"
SAVEHOOK_ANCHOR = '      if (responseData.status === "ok") {\n'
INCLUDE_ANCHOR = "</script>\n\n{% end %}"
CREDITS_ANCHOR = "  </div>\n</div>\n<!-- content-wrapper ends -->"
STDIN_IMPORT_ANCHOR = (
    "from app.classes.web.routes.api.servers.server.stdin import "
    "ApiServersServerStdinHandler\n"
)
LOGS_ROUTE_LINE = '            r"/api/v2/servers/([a-z0-9-]+)/logs/?",'

MARKERS = {
    "app/classes/web/routes/api/servers/server/front_door.py": "ApiServersServerFrontDoorHandler",
    "app/classes/web/routes/api/api_handlers.py": "ApiServersServerFrontDoorScriptHandler",
    "app/frontend/templates/panel/server_config.html": "front-door/script.js",
    "app/frontend/templates/panel/credits.html": "Front Door Patch",
}

FAILURES = []


def fail(msg):
    FAILURES.append(msg)
    print(f"FAIL: {msg}", flush=True)


def read(root, rel):
    p = root / rel
    if not p.is_file():
        fail(f"missing file {rel} under {root}")
        return None
    return p.read_text()


def write(root, rel, text):
    (root / rel).write_text(text)
    print(f"wrote {rel}", flush=True)


def replace_once(text, anchor, replacement, label):
    n = text.count(anchor)
    if n != 1:
        fail(f"{label}: anchor matched {n} times (expected 1): {anchor[:80]!r}...")
        return None
    return text.replace(anchor, replacement, 1)


def extract_new_file(patch_path, rel):
    """Pull a new file's content out of a unified diff patch."""
    lines = patch_path.read_text().splitlines(keepends=True)
    out = []
    in_section = False
    for ln in lines:
        if ln.startswith("diff --git "):
            in_section = f"b/{rel}" in ln
            continue
        if in_section and ln.startswith("+") and not ln.startswith("+++"):
            out.append(ln[1:])
    return "".join(out) if out else None


def already_patched(root):
    # Quiet check: a missing front_door.py on a pristine tree is the
    # normal case, not an error.
    for rel, marker in MARKERS.items():
        p = root / rel
        if not p.is_file() or marker not in p.read_text():
            return False
    return True


def anchor_mode(root, patch_path):
    # front_door.py: wholesale from the patch (new file, zero drift).
    rel = "app/classes/web/routes/api/servers/server/front_door.py"
    content = extract_new_file(patch_path, rel)
    if not content:
        fail(f"could not extract {rel} from {patch_path}")
    else:
        write(root, rel, content)

    # api_handlers.py: import after the history import block; routes
    # before the logs tuple.
    rel = "app/classes/web/routes/api/api_handlers.py"
    text = read(root, rel)
    if text is not None:
        if "ApiServersServerFrontDoorScriptHandler" not in text:
            new = replace_once(text, STDIN_IMPORT_ANCHOR,
                                 STDIN_IMPORT_ANCHOR + API_IMPORT,
                                 "api_handlers import")
            if new is not None:
                text = new
            idx = text.find(LOGS_ROUTE_LINE)
            if idx < 0:
                fail("api_handlers routes: logs route line not found")
            else:
                start = text.rfind("\n        (\n", 0, idx) + 1
                text = text[:start] + API_ROUTES + text[start:]
                print("inserted routes before logs tuple", flush=True)
            write(root, rel, text)

    # server_config.html: switch HTML, save hook, script include.
    rel = "app/frontend/templates/panel/server_config.html"
    text = read(root, rel)
    if text is not None:
        if "front-door/script.js" not in text:
            new = replace_once(
                text, SWITCH_ANCHOR,
                "                  </div>\n" + SWITCH_HTML +
                '                  <div class="text-center">',
                "server_config switch html")
            if new is not None:
                text = new
            new = replace_once(text, SAVEHOOK_ANCHOR,
                                 SAVEHOOK_ANCHOR + SAVE_HOOK,
                                 "server_config save hook")
            if new is not None:
                text = new
            new = replace_once(text, INCLUDE_ANCHOR,
                                 "</script>\n" + SCRIPT_INCLUDE + "\n\n{% end %}",
                                 "server_config script include")
            if new is not None:
                text = new
            write(root, rel, text)

    # credits.html: compact card before the closing wrapper div.
    rel = "app/frontend/templates/panel/credits.html"
    text = read(root, rel)
    if text is not None and "Front Door Patch" not in text:
        new = replace_once(
            text, CREDITS_ANCHOR,
            "  </div>\n\n" + CREDITS_CARD + "</div>\n<!-- content-wrapper ends -->",
            "credits card")
        if new is not None:
            write(root, rel, new)


def verify(root):
    ok = True
    for rel, marker in MARKERS.items():
        text = read(root, rel)
        if text is None or marker not in text:
            fail(f"marker missing after apply in {rel}: {marker!r}")
            ok = False
    for rel in ("app/classes/web/routes/api/servers/server/front_door.py",
                "app/classes/web/routes/api/api_handlers.py"):
        p = root / rel
        if p.is_file():
            try:
                compile(p.read_text(), str(p), "exec")
            except SyntaxError as e:
                fail(f"py_compile failed for {rel}: {e}")
                ok = False
    return ok


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("crafty_root")
    ap.add_argument("--force-anchors", action="store_true")
    ap.add_argument("--patch", default=str(HERE / "front_door_config_switch.patch"))
    args = ap.parse_args()
    root = Path(args.crafty_root).resolve()
    patch_path = Path(args.patch)
    if not root.is_dir():
        print(f"FAIL: crafty root not a directory: {root}")
        return 1
    if already_patched(root):
        print("already patched (all markers present); nothing to do")
        return 0
    applied = False
    if not args.force_anchors:
        chk = subprocess.run(["git", "-C", str(root), "apply", "--check", str(patch_path)],
                             capture_output=True, text=True)
        if chk.returncode == 0:
            r = subprocess.run(["git", "-C", str(root), "apply", str(patch_path)],
                               capture_output=True, text=True)
            if r.returncode == 0:
                print(f"git apply OK ({patch_path.name})")
                applied = True
            else:
                print(f"git apply failed: {r.stderr.strip()}; falling back to anchors")
        else:
            print("patch does not apply cleanly; using anchor mode")
    if not applied:
        anchor_mode(root, patch_path)
    if FAILURES:
        print(f"FAILED with {len(FAILURES)} error(s) — tree may be partially patched; "
              "see docs/INSTALL.md patch-repair guide before retrying")
        return 1
    if not verify(root):
        print("FAILED verification (see above)")
        return 1
    print("Front Door patch applied + verified OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
