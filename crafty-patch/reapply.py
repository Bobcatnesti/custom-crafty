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
untouched. Verifies markers afterwards and syntax-checks (in-memory
compile(), no .pyc written) the two Python files. Exits non-zero on
any failure.

Usage:
  python3 reapply.py /path/to/crafty-checkout [--force-anchors]
                     [--patch /path/to/front_door_config_switch.patch]
                     [--allow-untested]

Safety gates (2026-12-16 audit hardening): refuses trees whose
app/config/version.json is not a supported Crafty (4.11.1 / 4.11.2) unless
--allow-untested (a missing/unparseable version.json warns and proceeds —
fixtures only); refuses a .patch touching anything but the expected
4 files (regenerate only from a CLEAN clone — see docs/INSTALL.md
section 14.4); probes for the Crafty symbols the handler couples to
before writing; anchor mode validates everything in memory first and
writes nothing if any anchor fails. The credits card is cosmetic: a
missing credits anchor warns and skips instead of failing the patch.
"""
import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent

# --- Snippets (must stay byte-identical to the shipped patch) ---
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

# Backport (<=4.0.x): classic POST form, no AJAX save flow to hook into.
# Intercept #config_form submit: run __fdSave first, then submit natively
# (form.submit() does not re-fire the listener).
LEGACY_SAVE_HOOK = """\
  // Front Door switch (legacy <=4.0 classic form): saved via script.js __fdSave.
  (function () {
    var fdForm = document.getElementById("config_form") || document.querySelector("form.forms-sample");
    if (!fdForm) return;
    fdForm.addEventListener("submit", async function (e) {
      if (window.__fdSave && !(await window.__fdSave())) { e.preventDefault(); return; }
      if (window.__fdSave) { e.preventDefault(); fdForm.submit(); }
    });
  })();
"""
LEGACY_FORM_ANCHOR = '<form class="forms-sample" method="post"'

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

# Specific script.js route FIRST: a prefix-matching router must never
# let the generic front-door/? tuple swallow it (Tornado anchors its
# regexes, but do not rely on that surviving upstream).
API_ROUTES = """\
        (
            r"/api/v2/servers/([a-z0-9-]+)/front-door/script\\.js/?",
            ApiServersServerFrontDoorScriptHandler,
            handler_args,
        ),
        (
            r"/api/v2/servers/([a-z0-9-]+)/front-door/?",
            ApiServersServerFrontDoorHandler,
            handler_args,
        ),
"""

# --- Anchors in a pristine Crafty 4.11.1 tree (each must match once) ---
SWITCH_ANCHOR = "                  </div>\n                  <div class=\"text-center\">"
# Backport (branch backport/crafty-older-4x): pre-redesign templates
# (<=4.9) have no such anchor; the button row is a shallower-indented
# text-center div and the type key is server_type, not server_id.type.
LEGACY_SWITCH_ANCHOR = '              <div class="text-center">'
LEGACY_SWITCH_HTML = SWITCH_HTML.replace(
    "data['server_stats']['server_id']['type']",
    "data['server_stats']['server_type']")


def switch_html_for(template_text):
    """Era-appropriate switch snippet (backport branch): type gate key
    varies — server_id.type (>=4.10), server_type (4.1-4.9), or absent
    (<=4.0.3; handler still enforces Minecraft types server-side)."""
    if "['server_stats']['server_id']['type']" in template_text:
        return SWITCH_HTML
    if "['server_stats']['server_type']" in template_text:
        return LEGACY_SWITCH_HTML
    return SWITCH_HTML.replace(
        "{% if data['server_stats']['server_id']['type'] in ['minecraft-java', 'minecraft-bedrock'] %}",
        "{% if true %}")


def script_include_for(template_text):
    """Script-include snippet with era-appropriate server id key
    (server_id, or server_uuid on 4.1-4.2 templates)."""
    if "['server_stats']['server_id']['server_id']" in template_text:
        return SCRIPT_INCLUDE
    return SCRIPT_INCLUDE.replace(
        "['server_id']['server_id']", "['server_id']['server_uuid']")
SAVEHOOK_ANCHOR = '      if (responseData.status === "ok") {\n'
INCLUDE_ANCHOR = "</script>\n\n{% end %}"
CREDITS_ANCHOR = "  </div>\n</div>\n<!-- content-wrapper ends -->"
STDIN_IMPORT_ANCHOR = (
    "from app.classes.web.routes.api.servers.server.stdin import "
    "ApiServersServerStdinHandler\n"
)
LOGS_ROUTE_LINE = '            r"/api/v2/servers/([a-z0-9-]+)/logs/?",'

FRONT_DOOR_FILE = "app/classes/web/routes/api/servers/server/front_door.py"
API_HANDLER_FILE = "app/classes/web/routes/api/api_handlers.py"
SERVER_CONFIG_FILE = "app/frontend/templates/panel/server_config.html"
CREDITS_FILE = "app/frontend/templates/panel/credits.html"

MARKERS = {
    FRONT_DOOR_FILE: "ApiServersServerFrontDoorHandler",
    API_HANDLER_FILE: "ApiServersServerFrontDoorScriptHandler",
    SERVER_CONFIG_FILE: "front-door/script.js",
    CREDITS_FILE: "Front Door Patch",
}

# The shipped patch must touch exactly these 4 files. Anything else
# means it was regenerated from a dirty tree (see INSTALL.md 14.4).
EXPECTED_PATCH_FILES = {
    API_HANDLER_FILE,
    FRONT_DOOR_FILE,
    CREDITS_FILE,
    SERVER_CONFIG_FILE,
}

# Crafty symbols front_door.py couples to (grep-verified on pristine
# 4.11.1). Probed before writing so a 5.x rename fails HERE, loudly,
# instead of at Crafty boot. Missing probe FILES warn+skip (minimal
# scratch fixtures stay testable); present file + missing symbol fails.
SYMBOL_PROBE = {
    # NOTE (backport branch): "def load_and_validate" deliberately NOT
    # probed here — it exists only on Crafty >=4.11; the handler carries
    # a fallback shim (_fd_parse_body) for older trees. See BACKPORT.md.
    "app/classes/web/base_api_handler.py": [
        "class BaseApiHandler",
    ],
    "app/classes/web/base_handler.py": [
        "def authenticate_user",
        "def finish_json",
        "def get_remote_ip",
    ],
    "app/classes/controllers/roles_controller.py": [
        "class RolesController",
        "def get_all_roles",
        "def get_roleid_by_name",
        "def get_server_ids_and_perms_from_role",
        "def get_role_with_servers",
        "def update_role",
    ],
    "app/classes/controllers/servers_controller.py": [
        "def get_server_obj(",
        "def get_server_obj_optional(",
        "def update_server(",
    ],
    "app/classes/controllers/management_controller.py": [
        "def add_to_audit_log(",
    ],
    # server_perms_controller probed era-conditionally in symbol_probe()
    # (mask-based >=4.4 vs list-based <=4.3; handler shims both).
    "app/classes/models/server_permissions.py": ["CONFIG", "EnumPermissionsServer"],
    # server_config.html template keys probed era-conditionally in
    # symbol_probe() (type gate + id key vary by template generation).
}

FAILURES = []
CREDITS_SKIPPED = False


def fail(msg):
    FAILURES.append(msg)
    print(f"FAIL: {msg}", flush=True)


def read(root, rel):
    p = root / rel
    if not p.is_file():
        fail(f"missing file {rel} under {root}")
        return None
    return p.read_text(encoding="utf-8")


def write(root, rel, text):
    target = root / rel
    target.parent.mkdir(parents=True, exist_ok=True)
    # Atomic per file (audit M15): temp in same dir + os.replace, so
    # an interruption never leaves a truncated target file.
    tmp = target.with_name(target.name + ".fd-tmp")
    try:
        tmp.write_text(text, encoding="utf-8", newline="\n")
        os.replace(tmp, target)
    except OSError:
        try:
            tmp.unlink(missing_ok=True)
        except OSError:
            pass
        raise
    print(f"wrote {rel}", flush=True)


def replace_once(text, anchor, replacement, label):
    n = text.count(anchor)
    if n != 1:
        fail(f"{label}: anchor matched {n} times (expected 1): {anchor[:80]!r}...")
        return None
    return text.replace(anchor, replacement, 1)


def extract_new_file(patch_path, rel):
    """Pull a new file's content out of a unified diff patch."""
    lines = patch_path.read_text(encoding="utf-8").splitlines(keepends=True)
    out = []
    in_section = False
    for ln in lines:
        if ln.startswith("diff --git "):
            in_section = f"b/{rel}" in ln
            continue
        if in_section and ln.startswith("+") and not ln.startswith("+++"):
            out.append(ln[1:])
    return "".join(out) if out else None


def api_handlers_complete(text):
    """All four api_handlers pieces present, script.js route FIRST?
    (import alone is NOT enough — that false-positive was found by the
    2026-12-16 audit; route order added 2026-12-16 so a prefix-matching
    router can never let the generic tuple swallow script.js.)"""
    if not all(s in text for s in (
        "server.front_door import",
        "ApiServersServerFrontDoorHandler",
        "ApiServersServerFrontDoorScriptHandler",
        "/front-door/script",
        "/front-door/?",
    )):
        return False
    return text.find("/front-door/script") < text.find("/front-door/?")


def patch_files_ok(patch_path):
    try:
        text = patch_path.read_text(encoding="utf-8")
    except OSError as e:
        fail(f"cannot read patch file {patch_path}: {e}")
        return False
    found = set()
    for ln in text.splitlines():
        if ln.startswith("diff --git "):
            for tok in ln.split()[2:]:
                if tok.startswith("b/"):
                    found.add(tok[2:])
    if found != EXPECTED_PATCH_FILES:
        fail("patch touches unexpected files: "
             f"got {sorted(found)}, expected {sorted(EXPECTED_PATCH_FILES)}. "
             "Regenerate the patch only from a CLEAN clone of the old base "
             "(see docs/INSTALL.md section 14.4) — never from a dirty dev tree.")
        return False
    return True


# Crafty versions this patch is verified against (apply + verify; v4.11.2
# also boot-smoked). Used when version-manifest.json is absent; the
# manifest (same directory) is the machine-readable source of truth.
SUPPORTED_VERSIONS = ((4, 11, 1), (4, 11, 2))

MANIFEST_PATH = HERE / "version-manifest.json"


def load_manifest():
    """Load version-manifest.json (None when absent/invalid)."""
    try:
        return json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def _ver_tuple(s):
    nums = []
    for part in s.split("-")[0].split(".")[:3]:
        nums.append(int(part) if part.isdigit() else 0)
    while len(nums) < 3:
        nums.append(0)
    return tuple(nums)


def family_for(version_str, manifest):
    """Compatibility family for a Crafty version string, from the manifest."""
    if not manifest:
        return None
    for u in manifest.get("unsupported", []):
        if u.get("match") and u["match"] in version_str:
            return {"id": "unsupported", "name": "unsupported",
                    "verification": u.get("reason", "")}
    ver = _ver_tuple(version_str)
    for fam in manifest.get("families", []):
        if _ver_tuple(fam["min"]) <= ver <= _ver_tuple(fam["max"]):
            return fam
    return None


def trusted_versions(manifest):
    if manifest and manifest.get("trusted_versions"):
        return tuple(_ver_tuple(v) for v in manifest["trusted_versions"])
    return SUPPORTED_VERSIONS


def version_gate(root, allow_untested):
    vp = root / "app/config/version.json"
    if not vp.is_file():
        print("WARN: no app/config/version.json under root; skipping version gate",
              flush=True)
        return True
    try:
        data = json.loads(vp.read_text(encoding="utf-8"))
    except Exception as e:
        print(f"WARN: cannot parse {vp} ({e}); skipping version gate", flush=True)
        return True
    ver = (data.get("major"), data.get("minor"), data.get("sub"))
    manifest = load_manifest()
    meta = str(data.get("meta") or "")
    version_str = ".".join(str(x) for x in ver) + (f"-{meta}" if meta else "")
    fam = family_for(version_str, manifest)
    if fam:
        print(f"Crafty {ver} -> family {fam['id']} ({fam.get('name', '')}): "
              f"{fam.get('verification', 'no recorded verification')}", flush=True)
    supported = trusted_versions(manifest)
    if ver in supported:
        return True
    if allow_untested:
        print(f"WARN: Crafty version {ver} is not in the trusted set {supported}; "
              "--allow-untested given, proceeding", flush=True)
        return True
    fail(f"Crafty version {ver} is not in the trusted set {supported}; refusing to patch an "
         "untested tree. If you are porting deliberately, re-run with "
         "--allow-untested and follow docs/INSTALL.md section 14.")
    return False


def symbol_probe(root):
    ok = True
    for rel, symbols in SYMBOL_PROBE.items():
        p = root / rel
        if not p.is_file():
            print(f"WARN: probe file missing, skipping: {rel}", flush=True)
            continue
        with p.open(encoding="utf-8", errors="ignore") as fh:
            text = fh.read()
        for s in symbols:
            if s not in text:
                fail(f"symbol probe: {s!r} not found in {rel} "
                     "(upstream rename? refusing to write)")
                ok = False
    # Era-conditional server-perms probe (backport branch): >=4.4 uses
    # mask helpers; <=4.3 uses list helpers. Require one complete path.
    sp = root / "app/classes/controllers/server_perms_controller.py"
    if sp.is_file():
        sp_text = sp.read_text(encoding="utf-8", errors="ignore")
        if "def get_lowest_api_perm_mask(" in sp_text:
            for s in ("def get_user_permissions_mask(", "def get_permissions("):
                if s not in sp_text:
                    fail(f"symbol probe: {s!r} not found in "
                         "app/classes/controllers/server_perms_controller.py "
                         "(upstream rename? refusing to write)")
                    ok = False
        elif "def get_user_id_permissions_list" not in sp_text:
            fail("symbol probe: neither mask-based nor list-based "
                 "server perms API found in "
                 "app/classes/controllers/server_perms_controller.py "
                 "(upstream rename? refusing to write)")
            ok = False
    # Era-conditional template probe (backport branch): require the
    # server_stats context and an id key (server_id or server_uuid);
    # a type-gate key is optional (see switch_html_for).
    tpl = root / SERVER_CONFIG_FILE
    if tpl.is_file():
        tpl_text = tpl.read_text(encoding="utf-8", errors="ignore")
        if "['server_stats']" not in tpl_text:
            fail("symbol probe: no server_stats context in "
                 "app/frontend/templates/panel/server_config.html "
                 "(upstream rename? refusing to write)")
            ok = False
        elif ("['server_stats']['server_id']['server_id']" not in tpl_text
              and "['server_stats']['server_id']['server_uuid']" not in tpl_text):
            fail("symbol probe: no server id key (server_id/server_uuid) in "
                 "app/frontend/templates/panel/server_config.html "
                 "(upstream rename? refusing to write)")
            ok = False
    return ok


def already_patched(root):
    # Quiet check: a missing front_door.py on a pristine tree is the
    # normal case, not an error. Requires EVERY piece (both route
    # tuples, all three server_config snippets, credits) — substring
    # presence of one marker proved insufficient in audit testing.
    def text_of(rel):
        p = root / rel
        if not p.is_file():
            return None
        return p.read_text(encoding="utf-8")

    t = text_of(FRONT_DOOR_FILE)
    if t is None or MARKERS[FRONT_DOOR_FILE] not in t:
        return False
    t = text_of(API_HANDLER_FILE)
    if t is None or not api_handlers_complete(t):
        return False
    t = text_of(SERVER_CONFIG_FILE)
    if t is None or not all(s in t for s in (
            "front-door/script.js", "__fdSave", 'id="front-door-control"')):
        return False
    # credits.html is cosmetic (warn+skip policy), so it must NOT gate the
    # idempotent fast path; verify() checks it separately when present.
    return True


def anchor_mode(root, patch_path):
    # Two-phase: compute/validate EVERYTHING in memory first; write
    # only when zero failures were recorded. A partial tree from an
    # interrupted run is resumable because each snippet below is
    # guarded by its OWN marker (the old single script.js guard, plus
    # the switch insertion destroying its own anchor, deadlocked).
    global CREDITS_SKIPPED
    planned = {}

    # front_door.py: wholesale from the patch (new file, zero drift).
    # Refuse to silently overwrite a same-named upstream file.
    content = extract_new_file(patch_path, FRONT_DOOR_FILE)
    if not content:
        fail(f"could not extract {FRONT_DOOR_FILE} from {patch_path}")
    else:
        existing = root / FRONT_DOOR_FILE
        if existing.is_file():
            old = existing.read_text(encoding="utf-8")
            if old != content and MARKERS[FRONT_DOOR_FILE] not in old:
                fail(f"{FRONT_DOOR_FILE} already exists with different "
                     "content and no Front Door marker; refusing to "
                     "overwrite a possible upstream file")
            else:
                planned[FRONT_DOOR_FILE] = content
        else:
            planned[FRONT_DOOR_FILE] = content

    # api_handlers.py: import after the stdin import; routes before
    # the logs tuple. Import and routes guarded separately.
    text = read(root, API_HANDLER_FILE)
    if text is not None:
        new = text
        if "server.front_door import" not in new:
            r = replace_once(new, STDIN_IMPORT_ANCHOR,
                             STDIN_IMPORT_ANCHOR + API_IMPORT,
                             "api_handlers import")
            if r is not None:
                new = r
        if "/front-door/script" not in new:
            idx = new.find(LOGS_ROUTE_LINE)
            if idx < 0:
                # Backport (<=4.0.x): numeric-id logs route line, e.g.
                # r"/api/v2/servers/([0-9]+)/logs/?", — find by pattern.
                m = re.search(r'r"/api/v2/servers/\([^"]*/logs/\?",', new)
                idx = m.start() if m else -1
            if idx < 0:
                fail("api_handlers routes: logs route line not found")
            else:
                nl = new.rfind("\n        (\n", 0, idx)
                if nl < 0:
                    nl = new.rfind("\n    (\n", 0, idx)
                if nl < 0:
                    fail("api_handlers routes: logs tuple start not found "
                         "(tuple indentation changed upstream?)")
                else:
                    start = nl + 1
                    new = new[:start] + API_ROUTES + new[start:]
                    print("inserted routes before logs tuple", flush=True)
        if new != text:
            planned[API_HANDLER_FILE] = new

    # server_config.html: switch HTML, save hook, script include —
    # each guarded by its own marker so a half-patched file heals.
    text = read(root, SERVER_CONFIG_FILE)
    if text is not None:
        new = text
        if 'id="front-door-control"' not in new:
            if new.count(SWITCH_ANCHOR) == 1:
                r = replace_once(
                    new, SWITCH_ANCHOR,
                    "                  </div>\n" + switch_html_for(new) +
                    '                  <div class="text-center">',
                    "server_config switch html")
                if r is not None:
                    new = r
            elif new.count(LEGACY_SWITCH_ANCHOR) == 1:
                # <=4.9 template (backport branch): insert the legacy
                # variant directly before the button-row div.
                new = new.replace(
                    LEGACY_SWITCH_ANCHOR,
                    switch_html_for(new) + LEGACY_SWITCH_ANCHOR, 1)
                print("inserted legacy switch html (<=4.9 anchor)", flush=True)
            else:
                # Emit the standard loud failure for the primary anchor.
                replace_once(
                    new, SWITCH_ANCHOR,
                    "                  </div>\n" + switch_html_for(new) +
                    '                  <div class="text-center">',
                    "server_config switch html")
        if "__fdSave" not in new:
            if new.count(SAVEHOOK_ANCHOR) == 1:
                r = replace_once(new, SAVEHOOK_ANCHOR,
                                 SAVEHOOK_ANCHOR + SAVE_HOOK,
                                 "server_config save hook")
                if r is not None:
                    new = r
            elif new.count(LEGACY_FORM_ANCHOR) == 1:
                # <=4.0.x classic-post template: insert the submit-
                # interceptor hook just before the js block closes
                # (INCLUDE_ANCHOR stays intact for the include step).
                new = new.replace(
                    INCLUDE_ANCHOR,
                    LEGACY_SAVE_HOOK + "</script>\n\n{% end %}", 1)
                print("inserted legacy save hook (<=4.0 form)", flush=True)
            else:
                replace_once(new, SAVEHOOK_ANCHOR,
                             SAVEHOOK_ANCHOR + SAVE_HOOK,
                             "server_config save hook")
        if "front-door/script.js" not in new:
            r = replace_once(new, INCLUDE_ANCHOR,
                             "</script>\n" + script_include_for(new) + "\n\n{% end %}",
                             "server_config script include")
            if r is not None:
                new = r
        if new != text:
            planned[SERVER_CONFIG_FILE] = new

    # credits.html: cosmetic only — a missing anchor OR a missing
    # file warns + skips, never fails the functional patch (audit M16).
    if not (root / CREDITS_FILE).is_file():
        CREDITS_SKIPPED = True
        print(f"WARN: {CREDITS_FILE} missing; skipping the cosmetic "
              "credits card", flush=True)
    else:
        text = read(root, CREDITS_FILE)
        if text is not None and "Front Door Patch" not in text:
            if text.count(CREDITS_ANCHOR) == 1:
                planned[CREDITS_FILE] = text.replace(
                    CREDITS_ANCHOR,
                    "  </div>\n\n" + CREDITS_CARD +
                    "</div>\n<!-- content-wrapper ends -->", 1)
            else:
                CREDITS_SKIPPED = True
                print(f"WARN: credits anchor matched {text.count(CREDITS_ANCHOR)} "
                      "times (expected 1); skipping the cosmetic credits card",
                      flush=True)

    if FAILURES:
        print(f"anchor validation failed with {len(FAILURES)} error(s); "
              "NO files were written. Fix the anchor(s) per "
              "docs/INSTALL.md section 14, or restore the tree with "
              "`git checkout -- <files>`, then re-run.", flush=True)
        return
    for rel in sorted(planned):
        try:
            write(root, rel, planned[rel])
        except OSError as e:
            fail(f"writing {rel} failed: {e}")


def verify(root):
    ok = True
    for rel, marker in MARKERS.items():
        if rel == CREDITS_FILE and CREDITS_SKIPPED:
            print("WARN: credits card skipped earlier; not required",
                  flush=True)
            continue
        text = read(root, rel)
        if rel == API_HANDLER_FILE:
            good = text is not None and api_handlers_complete(text)
        elif rel == SERVER_CONFIG_FILE:
            good = text is not None and all(s in text for s in (
                "front-door/script.js", "__fdSave", 'id="front-door-control"'))
        else:
            good = text is not None and marker in text
        if not good:
            if rel == CREDITS_FILE:
                print("WARN: credits card marker missing; cosmetic, not required",
                      flush=True)
                continue
            fail(f"marker missing after apply in {rel}: {marker!r}")
            ok = False
    for rel in (FRONT_DOOR_FILE, API_HANDLER_FILE):
        p = root / rel
        if p.is_file():
            try:
                compile(p.read_text(encoding="utf-8"), str(p), "exec")
            except SyntaxError as e:
                fail(f"Python syntax check failed for {rel}: {e}")
                ok = False
    return ok


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("crafty_root", nargs="?")
    ap.add_argument("--check", action="store_true",
                    help="validate only: run every gate and report what would "
                         "happen; writes nothing")
    ap.add_argument("--report", action="store_true",
                    help="print version-manifest.json (supported Crafty "
                         "families + verification) and exit")
    ap.add_argument("--force-anchors", action="store_true")
    ap.add_argument("--patch", default=str(HERE / "front_door_config_switch.patch"))
    ap.add_argument("--allow-untested", action="store_true",
                    help="patch a Crafty tree whose version.json is not the "
                         "supported (4.11.1/4.11.2) — deliberate-port override")
    args = ap.parse_args()
    if args.report:
        m = load_manifest()
        print(json.dumps(m, indent=2) if m else
              f"no {MANIFEST_PATH.name} beside this script")
        return 0
    if not args.crafty_root:
        ap.error("crafty_root is required (unless --report)")
    root = Path(args.crafty_root).resolve()
    patch_path = Path(args.patch)
    if not root.is_dir():
        print(f"FAIL: crafty root not a directory: {root}")
        return 1
    if not version_gate(root, args.allow_untested):
        print("FAILED: version gate (see above)")
        return 1
    if not patch_files_ok(patch_path):
        print("FAILED: patch-file guard (see above)")
        return 1
    if already_patched(root):
        if verify(root):
            print("already patched (all markers verified); nothing to do")
            return 0
        print("FAILED verification of supposedly patched tree (see above)")
        return 1
    if not symbol_probe(root):
        print("FAILED: symbol probe (see above); no files were written")
        return 1
    if args.check:
        print("CHECK OK: every gate passed; the patch would apply. "
              "Nothing was written (--check).")
        return 0
    applied = False
    if not args.force_anchors:
        try:
            chk = subprocess.run(["git", "-C", str(root), "apply", "--check", str(patch_path)],
                                 capture_output=True, text=True, timeout=180)
        except FileNotFoundError:
            print("WARN: git not found on PATH; using anchor mode", flush=True)
            chk = None
        if chk is not None and chk.returncode == 0:
            r = subprocess.run(["git", "-C", str(root), "apply", str(patch_path)],
                               capture_output=True, text=True, timeout=180)
            if r.returncode == 0:
                print(f"git apply OK ({patch_path.name})")
                applied = True
            else:
                print(f"git apply failed: {r.stderr.strip()}; falling back to anchors")
        elif chk is not None:
            detail = chk.stderr.strip().replace("\n", " ")[:300]
            print(f"patch does not apply cleanly ({detail}); using anchor mode")
    if not applied:
        anchor_mode(root, patch_path)
    if FAILURES:
        print(f"FAILED with {len(FAILURES)} error(s) — anchor mode writes "
              "nothing on failure, but a failed git-apply fallback may "
              "have left a partial tree; see docs/INSTALL.md section 14 "
              "patch-repair guide before retrying")
        return 1
    if not verify(root):
        print("FAILED verification (see above)")
        return 1
    print("Front Door patch applied + verified OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
