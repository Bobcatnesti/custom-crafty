# Porting the Front Door Crafty patch to another Crafty 4.x

Audience: a developer moving `crafty-patch/` to a Crafty 4.x tag outside the trusted set (4.11.1/4.11.2;
pinned baseline 4.11.2). The completed sweep's evidence lives in `crafty-patch/BACKPORT.md` (branch-only, on
the compatibility branches); observed architecture families are in
[`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md); the repair manual for the current base is
[`../../INSTALL.md`](../../INSTALL.md) §14.

Use this guide for the procedure, [PORTING-CHECKLIST.md](PORTING-CHECKLIST.md) for the tick-list,
[PATCH-CONFLICTS.md](PATCH-CONFLICTS.md) for known failure modes, and
[templates/PORT-RECORD.md](templates/PORT-RECORD.md) to record what you did.

## 0. What is being ported

The patch touches exactly four files (the `EXPECTED_PATCH_FILES` guard in `reapply.py` enforces this):

| File | Change |
|---|---|
| `app/frontend/templates/panel/server_config.html` | switch HTML, 4-line save hook, 1-line script include |
| `app/frontend/templates/panel/credits.html` | cosmetic credits card |
| `app/classes/web/routes/api/api_handlers.py` | import + two route tuples (**script.js tuple first**) |
| `app/classes/web/routes/api/servers/server/front_door.py` | whole new handler file |

`reapply.py` has two modes, in order: the `git apply` fast path, then **anchor mode** (insert the small
snippets at unique anchor strings, extract `front_door.py` wholesale from the `.patch`). Anchor mode validates
everything in memory first and writes nothing when validation fails.

## 1. Pin the exact target

```bash
git -C <crafty-clone> fetch --tags
git -C <crafty-clone> tag -l 'v4.*' | sort -V
git -C <crafty-clone> rev-parse '<tag>^{commit}'
git -C <crafty-clone> worktree add /tmp/crafty-port '<tag>'
```

Record the tag **and** commit SHA. Never write "4.x" as the target. The branch matrix in
[`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md) tells you which family the tag probably belongs to (A–D) and
whether it is already covered.

## 2. Run the applier

Run from a Front Door checkout that contains the porting branch (the branch version of `reapply.py` carries
the era adaptations):

```bash
python3 crafty-patch/reapply.py /tmp/crafty-port --allow-untested
```

- `--allow-untested` is required when `app/config/version.json` is not in the trusted set
  (`crafty-patch/version-manifest.json`: 4.11.1/4.11.2); the version gate refuses otherwise. A missing or
  unparseable `version.json` warns and proceeds (fixtures only).
- Add `--force-anchors` to exercise the fallback even when `git apply` is clean.
- `--patch <file>` if you regenerated the `.patch`.
- Always run against a pristine tree. If a failed `git apply` fallback left a partial tree, recreate the
  worktree instead of trying to clean it.
- A missing `version.json` is not a licence to skip recording the version.

## 3. Read the result

Four outcome classes:

| Output | Meaning |
|---|---|
| `git apply OK (...)` … `Front Door patch applied + verified OK` | fast path; no adaptation needed for this tag |
| `patch does not apply cleanly (...); using anchor mode` … `Front Door patch applied + verified OK` | anchor mode succeeded; record it |
| `FAILED: version gate` / `FAILED: patch-file guard` / `FAILED: symbol probe` | gate refusal; **no files written**; the message names the file/symbol |
| `FAIL: <label>: anchor matched <n> times ...` (and other `FAIL:` messages) | anchor/verify failure; on anchor validation failure **no files were written** |

`FAIL:` messages include `api_handlers routes: ...`, `marker missing after
apply ...`, and `Python syntax check failed ...`; each names the failing stage.

Keep the full output. It is the evidence you paste into the port record.

## 4. Map the failure to the file

| Message label | File |
|---|---|
| `server_config switch html` | `app/frontend/templates/panel/server_config.html` |
| `server_config save hook` | same |
| `server_config script include` | same |
| `api_handlers import` | `app/classes/web/routes/api/api_handlers.py` |
| `api_handlers routes` | same |
| credits warning | `app/frontend/templates/panel/credits.html` (cosmetic) |
| `symbol probe` | the file named in the message |

The anchors are deliberately tied to stable UI text, not line numbers: the Save button row (`text-center`),
the AJAX success branch (`responseData.status === "ok"`), the end of the `js` block (`</script>` +
`{% end %}`), `<!-- content-wrapper ends -->`, the `stdin` import, and the `logs` route tuple. Open the target
file and find the equivalent logical spot; do not guess from the old line number.

## 5. Choose the adaptation

Decision tree, least invasive first:

1. **Patch applies with `git apply`** → no adaptation for this tag. Still run `--force-anchors` once to prove
   the fallback.
2. **Anchor moved but the same logical spot exists** → update the anchor string in `reapply.py` (and the
   anchor table in `INSTALL.md` §14.3 if the pinned base changed).
3. **Anchor exists but the snippet is era-wrong** (type-gate key, server-id key) → add a snippet selector
   keyed off what the template actually contains; see `switch_html_for()` / `script_include_for()`.
4. **Template structure differs** (classic POST form, no form id) → legacy save hook + selector fallback
   (`LEGACY_SAVE_HOOK`, `LEGACY_FORM_ANCHOR`).
5. **Route line differs** (numeric server ids) → pattern fallback for the logs tuple; keep the `script.js`
   tuple before the generic one.
6. **Backend API differs** (`load_and_validate`, mask helpers) → handler shim inside `front_door.py` plus an
   era-conditional probe; keep 4.11 behavior unchanged (each shim activates only when the modern API is
   absent).
7. **Symbol renamed or architecture missing** (e.g. no `BaseApiHandler`) → stop, record it as unsupported, do
   not guess.

Never treat a hand edit of the target tree as the fix. The port must be encoded in `reapply.py` (or the
regenerated `.patch`) so it is reproducible.

## 6. Re-verify

On two fresh pristine worktrees of the same tag (recreate them if §1's tree was already patched):

```bash
git -C <crafty-clone> worktree add /tmp/crafty-port '<tag>'
git -C <crafty-clone> worktree add /tmp/crafty-port-anchors '<tag>'
python3 crafty-patch/reapply.py /tmp/crafty-port --allow-untested
python3 crafty-patch/reapply.py /tmp/crafty-port-anchors --allow-untested --force-anchors
diff -ru /tmp/crafty-port /tmp/crafty-port-anchors   # must print nothing (INSTALL §14.4 step 6)
python3 -m py_compile /tmp/crafty-port/app/classes/web/routes/api/servers/server/front_door.py
python3 -m py_compile /tmp/crafty-port/app/classes/web/routes/api/api_handlers.py
```

Then runtime checks: a boot smoke (build the image, start the container, probe the front-door route) and,
before any production use, the [`INSTALL.md` §14.6](../../INSTALL.md#146-verification-checklist-all-must-pass)
live checklist on that exact version. Apply+verify only proves anchors, probe symbols and Python syntax; it
does not prove the auth tuple shapes or template keys of an old era at runtime (see BACKPORT.md "honest
limits").

## 7. Record evidence

- Add the band/row to `crafty-patch/BACKPORT.md`.
- Fill [templates/PORT-RECORD.md](templates/PORT-RECORD.md) (copy it into the branch's port record file or the
  PR description).
- Evidence levels, weakest to strongest: applied+verified (rc=0) → boot smoke → INSTALL §14.6 live pass. Never
  write TESTED without a live PASS in terminal output (AGENTS.md hard rule 2).
- Update the matrix in [`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md) and
  `crafty-patch/version-manifest.json` if the branch status or verified range changed; regenerate
  `../releases/RELEASE-INVENTORY.md` if a new tag exists.

## 8. Keep the `.patch` maintainable

Regenerate the `.patch` only from a **clean clone of the old base** (INSTALL §14.4): apply the repaired files
there, `git add -N` the new handler file first, then `git diff HEAD` (not plain `git diff`), and check
`--stat` shows exactly the four expected files. Never regenerate from a working dev clone.
