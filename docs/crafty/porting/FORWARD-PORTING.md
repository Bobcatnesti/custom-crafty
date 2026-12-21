# Forward-porting the Front Door patch to a new Crafty release

Audience: a developer or agent deciding *how hard* a new Crafty 4.x release is and then doing the port.
Procedure in depth: [PORTING-GUIDE.md](PORTING-GUIDE.md); tick-list:
[PORTING-CHECKLIST.md](PORTING-CHECKLIST.md); known failures: [PATCH-CONFLICTS.md](PATCH-CONFLICTS.md);
evidence template: [templates/PORT-RECORD.md](templates/PORT-RECORD.md). Current branch/version matrix:
[../BRANCH-STRATEGY.md](../BRANCH-STRATEGY.md). Repair manual for the current base:
[../../INSTALL.md](../../INSTALL.md) §14.

Upstream is `https://gitlab.com/crafty-controller/crafty-4` (GPL-3.0). All numbers below were measured on
2026-12-21 against upstream (the clone `~/dev/crafty-fp`, 75 v4 tags, HEAD `v4.11.2`, or GitLab's API/raw
files) unless a source is cited.

## 1. How much effort a release costs

| Release kind | Example | Effort |
|---|---|---|
| **Patch release** (same minor) | v4.11.1 → v4.11.2 | **~1–2 h** |
| **Upcoming `dev` (4.11.3)** | v4.11.2 → `origin/dev` | Near zero |
| **Minor release** | v4.10.8 → v4.11.0 | **~0.5–2 days** |
| **Major / architecture-family boundary** | v4.9.0 → v4.10.0 | **~2–5 days** |
| **Crafty 5.x / framework break** | Unknown | **Unbounded** |

What actually changed and what drives the effort:

- **Patch release (v4.11.1 → v4.11.2):** 2 of 10 integration files:
  `base_api_handler.py` +76/−9 (orjson→stdlib `json` + JSON parse hardening),
  `base_handler.py` +2/−2. Templates and `api_handlers.py` **untouched**. Patch
  applied+verified; boot smoke PASSED. ~1–2 h = apply + smoke + gate/docs bump;
  up to a day if the base-handler change breaks a contract the handler uses.
- **Upcoming `dev` (4.11.3, v4.11.2 → `origin/dev`):** **none** of the 10
  integration files changed (`git diff v4.11.2..origin/dev --stat -- <files>`
  empty; `origin/dev` was at `f04d3ac7`, a merge commit reporting `version.json`
  4.11.3). Near zero until dev moves further.
- **Minor release (v4.10.8 → v4.11.0):** 6 of 10: `base_api_handler.py` +90/−0,
  `base_handler.py` +39/−7, `api_handlers.py` +42/−2, `servers_controller.py`
  +9/−6, `management_controller.py` +18/−0, `credits.html` +4/−1. This is where
  `load_and_validate` appeared (4.11 probe). ~0.5–2 days: diff review, maybe
  anchor/shim work, boot smoke, then INSTALL §14.6 live checklist.
- **Major / architecture-family boundary (v4.9.0 → v4.10.0):**
  `server_config.html` +100/−110 (210 changed lines; Family B→A redesign),
  `api_handlers.py` +24/−3, `servers_controller.py` +27/−0, `credits.html`
  +9/−9, `management_controller.py` +4/−2. ~2–5 days: re-derive anchors and
  snippet selection, full live checklist.
- **Crafty 5.x / framework break:** Unknown — no evidence exists yet.
  **Unbounded**, treat as unsupported until a dedicated port (see §4).

Why patch releases are cheap: the patch's surface is four files, and the handler (`front_door.py`) is a whole
new file extracted from the `.patch`, so it can never conflict. The two template files and `api_handlers.py`
are the ones that move; in v4.11.1→v4.11.2 they did not move at all.

Cadence (GitLab releases API): v4.11.0 2026-09-16, v4.11.1 2026-11-18, v4.11.2 2026-12-16. Roughly one release
every 1–3 months; checking for one monthly is enough. Future cadence is **Unknown**.

## 2. Forward-port workflow (exact commands)

Run in a POSIX shell (Linux, macOS, WSL or Git Bash). Do **not** run docker or cargo builds on a small dev box
while the model is loaded; see `AGENTS.md` "Hardware assumption".

### 2.1 Detect the new release

```bash
curl -s 'https://gitlab.com/api/v4/projects/crafty-controller%2Fcrafty-4/releases?per_page=5' \
  | python3 -c 'import json,sys; [print(r["tag_name"], r["released_at"][:10]) for r in json.load(sys.stdin)]'
```

(Verified working 2026-12-21; `jq '.[].tag_name'` also works if installed.)

### 2.2 Fetch the tag and record the SHA

```bash
CRAFTY_CLONE=~/dev/crafty-fp           # any full upstream clone
TAG=<new-release-tag>                  # the release you port TO, e.g. v4.11.2
BASE_TAG=<current-baseline-tag>        # the release you port FROM: pinned_baseline in version-manifest.json

git -C "$CRAFTY_CLONE" fetch --tags
git -C "$CRAFTY_CLONE" tag -l 'v4.*' | sort -V | tail -5
git -C "$CRAFTY_CLONE" rev-parse "$TAG^{commit}"
git -C "$CRAFTY_CLONE" worktree add /tmp/crafty-port "$TAG"
```

Replace **both** `<...>` values. Never copy the example tag: `TAG` is the new release, `BASE_TAG` is what
`main` targets today. Record tag **and** SHA in the port record; never write "4.x" as the target.

### 2.3 Diff the integration files

```bash
INTEG="app/classes/web/routes/api/api_handlers.py \
app/frontend/templates/panel/server_config.html \
app/frontend/templates/panel/credits.html \
app/classes/web/base_api_handler.py \
app/classes/web/base_handler.py \
app/classes/controllers/roles_controller.py \
app/classes/controllers/servers_controller.py \
app/classes/controllers/management_controller.py \
app/classes/controllers/server_perms_controller.py \
app/classes/models/server_permissions.py"

git -C "$CRAFTY_CLONE" diff "$BASE_TAG".."$TAG" --stat -- $INTEG
git -C "$CRAFTY_CLONE" diff "$BASE_TAG".."$TAG" -- $INTEG
```

Read the actual hunks, not just the stat. Map every hunk to an integration point in §3 before running the
applier.

### 2.4 Apply on a pristine tree

From the Front Door checkout, first create the port branch (never work on `main`):

```bash
git switch -c "port/crafty-$TAG" main
```

These commands use POSIX paths (`/tmp`, `$VAR`) and `python3`: run them in Linux, macOS, WSL or Git Bash.
Where `uv` is installed, `uv run python` is preferred over `python3` (AGENTS.md).

```bash
python3 crafty-patch/reapply.py /tmp/crafty-port --allow-untested
python3 -m py_compile /tmp/crafty-port/app/classes/web/routes/api/servers/server/front_door.py
python3 -m py_compile /tmp/crafty-port/app/classes/web/routes/api/api_handlers.py
```

Then prove the anchor fallback on a **fresh** worktree and compare:

```bash
git -C "$CRAFTY_CLONE" worktree add /tmp/crafty-port-anchors "$TAG"
python3 crafty-patch/reapply.py /tmp/crafty-port-anchors --allow-untested --force-anchors
diff -ru /tmp/crafty-port /tmp/crafty-port-anchors     # must print nothing
```

Save the full output of both runs. On any `FAIL`, use [PATCH-CONFLICTS.md](PATCH-CONFLICTS.md); never
hand-edit the target tree as the fix — encode the adaptation in `reapply.py` (or a regenerated `.patch`), then
re-run on a fresh tree.

### 2.5 Boot smoke

Same procedure as the v4.11.2 smoke (no committed script; PASS recorded 2026-12-21 in `docs/DECISIONS.md`
D-002). Build and run:

```bash
docker build -t crafty-frontdoor:"$TAG"-patched /tmp/crafty-port
docker run -d --name crafty-fp-smoke -p 127.0.0.1:18444:8443 crafty-frontdoor:"$TAG"-patched
```

Wait until healthy, then all four must pass:

```bash
# 1. health endpoint (unauthenticated)
curl -sk https://127.0.0.1:18444/api/v2/crafty/check/          # {"status":"ok"}
# 2. handler is loaded and the auth path executes: unauthenticated front-door route
curl -sk -o /dev/null -w '%{http_code}\n' https://127.0.0.1:18444/api/v2/servers/1/front-door/   # 403
# 3. container reports healthy
docker inspect -f '{{.State.Health.Status}}' crafty-fp-smoke    # healthy
# 4. clean log (no tracebacks/errors from our code)
docker logs crafty-fp-smoke 2>&1 | grep -iE 'traceback|error' || echo clean
docker rm -f crafty-fp-smoke
```

(Substitute a real server id for `1` if needed; auth rejects before lookup, and the 403 `ACCESS_DENIED` is the
expected unauthenticated answer.)

### 2.6 Widen the version gate

The gate trusts `trusted_versions` in `crafty-patch/version-manifest.json` (currently `["4.11.1", "4.11.2"]`;
the manifest is the source of truth) and falls back to `SUPPORTED_VERSIONS` in `crafty-patch/reapply.py`
(currently `((4, 11, 1), (4, 11, 2))`, L303) when the manifest is absent. Only after apply+verify (and ideally
the boot smoke) pass, add the new version to both, e.g. for a future verified 4.12.0:

```python
# crafty-patch/reapply.py
SUPPORTED_VERSIONS = ((4, 11, 1), (4, 11, 2), (4, 12, 0))
```

```json
// crafty-patch/version-manifest.json
"trusted_versions": ["4.11.1", "4.11.2", "4.12.0"]
```

The gate exists to refuse silently patching an unread tree; never add a version you have not at least
apply+verified, and never edit the target's `version.json`. `dev` 4.11.3 applies but is deliberately not a
supported baseline (DECISIONS D-002).

### 2.7 Update the docs pin/status

Update **current-state** mentions only. A version inside a dated log entry, a "verified on ..." record or a
"renamed from ..." note is history: leave it (see `docs/SMALL-MODEL-GUIDE.md`, literal-reader rule 2).

| File | What to update |
|---|---|
| `crafty-patch/version-manifest.json` | `pinned_baseline`, `trusted_versions`, the family `max`, and its `verification` note (§2.6) |
| `crafty-patch/reapply.py` | `SUPPORTED_VERSIONS` fallback (§2.6) |
| `crafty-patch/README.md` | "Trial patch against Crafty Controller …" pin and the gate sentence |
| `docs/INSTALL.md` | §14.2 command comment and §14.3 anchor-map header (both name the pinned Crafty version); anchor map if anchors changed |
| `docs/crafty/BRANCH-STRATEGY.md` | `main` row (Crafty versions, reference tag) and the Family A range |
| `docs/crafty/releases/RELEASE-INVENTORY.md` | regenerate with `releases/gen_release_inventory.py` when a new tag exists |
| `docs/DECISIONS.md` | dated status update (policy: `main` tracks the latest release) |
| `docs/CONTINUATION.md` / `CONTINUE.md` | resume point / handoff entry |
| `crafty-patch/BACKPORT.md` | only if porting a non-baseline tag (band row + honest limits; branch-only file) |
| [templates/PORT-RECORD.md](templates/PORT-RECORD.md) | fill all seven sections for this tag |

### 2.8 Run the project tests

```bash
cargo test
cargo clippy --all-targets
```

The Crafty patch itself is Python; these guard the Rust core that consumes the same admin API. On a 6 GB-VRAM
box run them before/after the live test, not alongside a Minecraft server. On Windows the default MSVC
toolchain needs the Visual Studio C++ build tools (`link.exe`); without them the build stops at link time —
run the suite on a Linux host instead and never report a run that did not happen.

Before any production use, run the INSTALL §14.6 live checklist on that exact version. Apply+verify only
proves anchors, probe symbols and syntax.

### 2.9 Record, commit, clean up

Fill the port record, update `BACKPORT.md` if applicable, commit the docs, `reapply.py` and
`version-manifest.json` changes on the port branch, push that branch (`git push -u origin "port/crafty-$TAG"`;
never `main`), then:

```bash
git -C "$CRAFTY_CLONE" worktree remove /tmp/crafty-port
git -C "$CRAFTY_CLONE" worktree remove /tmp/crafty-port-anchors
```

## 3. Volatility table

Counts = how many of the **74 consecutive-tag intervals** between the 75 v4 tags
(`git tag -l 'v4.*' | sort -V`, v4.0.0-alpha → v4.11.2) changed the file, i.e. "releases where this file
moved". They are indicators, not per-release odds: a hotfix tag can make one interval small, and some
intervals jump several versions. Recent-era column = v4.10.0..v4.11.2 (11 intervals).

| Integration point | Upstream file | Changed v4.0→v4.11 | In 4.10→4.11 era |
|---|---|---|---|
| Switch HTML anchor | `panel/server_config.html` | 20/74 | 1/11 (v4.11.0→v4.11.1, ping-mode selector) |
| Save hook anchor | same | 20/74 | 1/11 |
| `script.js` include + id key | same | 20/74 | 1/11 |
| Credits card | `panel/credits.html` | 8/74 | 1/11 |
| Route tuples | `web/routes/api/api_handlers.py` | 15/74 | 3/11 |
| Import anchor | same | 15/74 | 3/11 |
| JSON body parse / base API | `web/base_api_handler.py` | 8/74 | **5/11** |
| Auth / base handler | `web/base_handler.py` | 16/74 | 3/11 |
| Server permissions API | `controllers/server_perms_controller.py` | 5/74 | 0/11 |
| Permission enum | `models/server_permissions.py` | 9/74 | 2/11 |
| Roles controller | `controllers/roles_controller.py` | 8/74 | 1/11 |
| Servers controller | `controllers/servers_controller.py` | 30/74 | 3/11 |
| Management controller | `controllers/management_controller.py` | 14/74 | 1/11 |
| New handler file | `…/servers/server/front_door.py` | n/a — our file | n/a |

Paths are relative to `app/classes/` except the two `app/frontend/templates/`
files (`panel/…`).

### Failure symptoms and fix paths

- **Switch HTML anchor** — `FAIL: server_config switch html: anchor matched 0
  times` → [PATCH-CONFLICTS §2](PATCH-CONFLICTS.md#2-switch-anchor-mismatch):
  `LEGACY_SWITCH_ANCHOR` + `switch_html_for()`.
- **Save hook anchor** — `FAIL: server_config save hook: anchor matched 0 times`
  → [§3](PATCH-CONFLICTS.md#3-save-hook-anchor-mismatch) /
  [§8](PATCH-CONFLICTS.md#8-classic-post-form): `LEGACY_SAVE_HOOK`.
- **`script.js` include + id key** — switch stuck on "Loading…", or include
  anchor fail → [§5](PATCH-CONFLICTS.md#5-script-include-id-key):
  `script_include_for()` (`server_uuid` fallback).
- **Credits card** — `WARN: credits anchor matched n times … skipping` →
  [§9](PATCH-CONFLICTS.md#9-credits-anchor): cosmetic, warn+skip is fine.
- **Route tuples** — `FAIL: api_handlers routes: logs route line not found` →
  [§4](PATCH-CONFLICTS.md#4-logs-route-line-not-found): pattern fallback,
  `script.js` tuple first.
- **Import anchor** — `FAIL: api_handlers import` → update
  `STDIN_IMPORT_ANCHOR` to the new import line.
- **JSON body parse / base API** — `FAIL: symbol probe: 'def
  load_and_validate' not found` →
  [§6](PATCH-CONFLICTS.md#6-missing-load_and_validate): `_fd_parse_body` shim
  (era-conditional call).
- **Auth / base handler** — probe fail on `authenticate_user`-family symbols;
  login breaks → update probe + handler; if the contract changed, stop and
  record.
- **Server permissions API** — `FAIL: symbol probe: neither mask-based nor
  list-based …` →
  [§7](PATCH-CONFLICTS.md#7-missing-permission-mask-helpers): era-conditional
  auth shim.
- **Permission enum** — probe fail on `CONFIG`/`EnumPermissionsServer` → find
  the new enum location, update probe + import.
- **Roles controller** — probe fail on role methods → update probe/import;
  auto-enroll path is the risk.
- **Servers controller** — probe fail on server methods → update probe;
  handler uses few methods.
- **Management controller** — probe fail on management methods → update probe.
- **New handler file** — no failure mode: extracted from the `.patch`; cannot
  conflict.

What this says: the handler's *backend* coupling (`base_api_handler.py`) is the most volatile part in the
current era, while the *template* anchors were stable through 4.10→4.11 (the one template change survived: the
patch applies on v4.11.1). Across the whole 4.x history the template changed most often (20/74), which is why
the patch minimizes template lines.

## 4. When it stops being easy

Stop and record **UNSUPPORTED** rather than papering over with anchors when:

1. **`BaseApiHandler`/`BaseHandler` architecture is gone or renamed again** — `load_and_validate` renamed a
   second time is a warning; `BaseApiHandler` missing entirely is the v4.0.0-alpha precedent (PATCH-CONFLICTS
   §10). Needs a handler-base rewrite, not an anchor.
2. **`authenticate_user`/auth decorators move** out of `base_handler.py` into a new framework layer.
3. **The server-config template is redesigned again** (new form shape, no `text-center` save row, no AJAX
   success branch) or the frontend leaves server-rendered templates. Anchor mode has nothing to hold on to.
4. **Route registration moves** from the `api_handlers.py` tuple list to decorators/blueprints/routers.
5. **The permission model is replaced** (neither mask helpers nor list helper).
6. **`app/config/version.json` disappears or changes schema** — the gate needs rewriting, and you lose the
   cheap version check.
7. **Crafty 5.x**: any framework-level restructure (different web framework, Python version beyond the
   handler's syntax, packaging changes). Treat as a new project: keep the 4.11 line working, open a port
   record with the exact upstream evidence, and only attempt it as a dedicated port with a live test.

In those cases: do not guess and do not hand-edit a deployed tree. Record the failure in
`crafty-patch/BACKPORT.md` / the port record, keep `main` on the last verified Crafty version, and tell the
maintainer what upstream change broke the assumption.

## Appendix: evidence for this document

```text
git -C ~/dev/crafty-fp diff v4.11.1..v4.11.2 --stat
  → 55 files overall; of the 10 integration files only:
    app/classes/web/base_api_handler.py | 85 +++++++++++++++++++++++----
    app/classes/web/base_handler.py     |  4 +-
git -C ~/dev/crafty-fp diff v4.11.2..origin/dev --stat -- <10 integration files>
  → empty (origin/dev f04d3ac7, version.json 4.11.3)
git show v4.11.1:app/classes/web/base_api_handler.py | grep -c orjson   → 3
git show v4.11.2:app/classes/web/base_api_handler.py | grep -c orjson   → 0
git show <tag>:app/classes/web/base_api_handler.py | grep -c 'def load_and_validate'
  → 1 in both v4.11.1 and v4.11.2
per-file changed-interval counts: see §3 (script loops consecutive tags,
  `git diff --quiet <prev> <tag> -- <file>`)
```

Boot smoke on v4.11.2 (2026-12-21): image built, container healthy, `/api/v2/crafty/check/` →
`{"status":"ok"}`, unauthenticated front-door route → 403 `ACCESS_DENIED`, no errors in the log. Patch
applies+verifies on v4.11.2 and `dev`. Sources: `CONTINUE.md`, `docs/DECISIONS.md`,
`docs/crafty/BRANCH-STRATEGY.md`.
