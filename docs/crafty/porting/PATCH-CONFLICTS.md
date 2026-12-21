# Patch conflicts and their fixes

Known failure modes when porting the Front Door Crafty patch to another 4.x.
Each entry quotes the message the code emits, then the fix actually used in
this project. Error text comes from the format strings in
`crafty-patch/reapply.py`; `<...>` marks the dynamic parts. `BACKPORT.md`
records outcomes, not raw console logs, so there are no saved transcripts for
every message. Sources: `crafty-patch/BACKPORT.md` (branch-only, on the
compatibility branches), [`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md),
[`../../INSTALL.md`](../../INSTALL.md) §14, [`PORTING-GUIDE.md`](PORTING-GUIDE.md).

| Symptom | Entry |
|---|---|
| Version gate refuses | [1](#1-version-gate-refusal) |
| Switch anchor mismatch | [2](#2-switch-anchor-mismatch) |
| Save-hook anchor mismatch | [3](#3-save-hook-anchor-mismatch) |
| Logs route line not found | [4](#4-logs-route-line-not-found) |
| Script include uses wrong id key | [5](#5-script-include-id-key) |
| No `load_and_validate` | [6](#6-missing-load_and_validate) |
| No permission mask helpers | [7](#7-missing-permission-mask-helpers) |
| Classic POST form | [8](#8-classic-post-form) |
| Credits card skipped | [9](#9-credits-anchor) |
| Pre-`BaseApiHandler` alpha | [10](#10-not-fixable-by-anchors-alpha-architecture) |

General note: after any anchor failure the summary is

```text
anchor validation failed with <n> error(s); NO files were written. Fix the anchor(s) per docs/INSTALL.md section 14, or restore the tree with `git checkout -- <files>`, then re-run.
```

and if the `git apply` fast path failed first, a partial tree may remain:

```text
FAILED with <n> error(s) — anchor mode writes nothing on failure, but a failed git-apply fallback may have left a partial tree; see docs/INSTALL.md section 14 patch-repair guide before retrying
```

## 1. Version gate refusal

```text
FAIL: Crafty version (<major>, <minor>, <sub>) is not in the trusted set ((4, 11, 1), (4, 11, 2)); refusing to patch an untested tree. If you are porting deliberately, re-run with --allow-untested and follow docs/INSTALL.md section 14.
FAILED: version gate (see above)
```

Cause: `app/config/version.json` is not in the trusted set
(`crafty-patch/version-manifest.json`: 4.11.1/4.11.2, the versions this patch
is apply+verify tested against; 4.11.2 is also boot-smoked).

Fix used: re-run with `--allow-untested` after reading the porting docs
(BACKPORT.md "Usage" shows exactly this command). Do not edit `version.json`.
A missing or unparseable `version.json` warns and proceeds (fixtures only),
but you must still record the real target tag.

## 2. Switch anchor mismatch

```text
FAIL: server_config switch html: anchor matched 0 times (expected 1): '                  </div>\n                  <div class="text-center">'...
```

Cause: pre-redesign templates (≤4.9) have no such anchor: the button row is a
shallower-indented `text-center` div (see the `LEGACY_SWITCH_ANCHOR` comment in
`reapply.py`).

Fix used (BACKPORT.md adaptation 3): the branch adds
`LEGACY_SWITCH_ANCHOR = '              <div class="text-center">'` and inserts
the switch before it. `switch_html_for()` picks the snippet from what the
template exposes:

| Template contains | Snippet |
|---|---|
| `['server_stats']['server_id']['type']` | `SWITCH_HTML` (type gate on `server_id.type`) |
| `['server_stats']['server_type']` | `LEGACY_SWITCH_HTML` (gate on `server_type`) |
| neither | ungated `{% if true %}` variant (≤4.0.3; handler still enforces Minecraft types server-side) |

## 3. Save-hook anchor mismatch

```text
FAIL: server_config save hook: anchor matched 0 times (expected 1): '      if (responseData.status === "ok") {\n'...
```

Cause: ≤4.0.x templates use a classic POST form; there is no AJAX response
branch to hook into.

Fix used (BACKPORT.md adaptation 6): when
`LEGACY_FORM_ANCHOR = '<form class="forms-sample" method="post"'` matches once,
insert `LEGACY_SAVE_HOOK` before the end of the `js` block. It intercepts
`#config_form` submit, awaits `__fdSave()`, then submits natively
(`form.submit()` does not re-fire the listener). Before v4.0.4-beta the classic
form has no `id`, so the hook selects
`document.getElementById("config_form") ||
document.querySelector("form.forms-sample")` (BACKPORT.md family D).

## 4. Logs route line not found

```text
FAIL: api_handlers routes: logs route line not found
```

or, when the line is found but the tuple indentation differs:

```text
FAIL: api_handlers routes: logs tuple start not found (tuple indentation changed upstream?)
```

Cause: some ≤4.0.x trees register the logs route with a numeric server id
(`r"/api/v2/servers/([0-9]+)/logs/?",`), not the 4.11 `[a-z0-9-]+` line; old
trees may also indent the tuple by 4 spaces instead of 8.

Fix used (BACKPORT.md adaptation 5): search by pattern
`r"/api/v2/servers/\([^"]*/logs/\?",`, then find the tuple start with
`\n        (\n` and fall back to `\n    (\n`. The Front Door routes are
inserted there (`script.js` tuple first). Front Door's registered
`([a-z0-9-]+)` pattern still matches numeric ids.

## 5. Script include id key

No error text. Symptom from INSTALL §14.1: `front-door/script.js` fails to
load and the switch stays on "Loading…".

Cause: 4.1–4.2 templates expose the id as
`data['server_stats']['server_id']['server_uuid']`, not
`...['server_id']`; the include renders a broken URL (BRANCH-STRATEGY family C).

Fix used (BACKPORT.md adaptation 4): `script_include_for()` inspects the
template and substitutes `['server_id']['server_uuid']` when the
`server_id` spelling is absent. The template probe requires one of the two id
keys, so a third spelling fails loudly instead of rendering a dead URL.

## 6. Missing `load_and_validate`

On `main` the symbol probe required it:

```text
FAIL: symbol probe: 'def load_and_validate' not found in app/classes/web/base_api_handler.py (upstream rename? refusing to write)
```

Cause: `BaseApiHandler.load_and_validate` exists only on Crafty ≥4.11
(BRANCH-STRATEGY family A).

Fix used (BACKPORT.md adaptation 1): the handler carries `_fd_parse_body()`,
which mirrors the contract for older trees (parse JSON, validate against
`FRONT_DOOR_SCHEMA`, send the same 400 `INVALID_JSON` / `INVALID_JSON_SCHEMA`
responses). Call site:
`self.load_and_validate(FRONT_DOOR_SCHEMA) if hasattr(self, "load_and_validate") else _fd_parse_body(self)`.
The backport branch no longer probes `load_and_validate`; the 4.11 path is
unchanged.

## 7. Missing permission mask helpers

On `main` the probe required the mask helpers:

```text
FAIL: symbol probe: 'def get_lowest_api_perm_mask(' not found in app/classes/controllers/server_perms_controller.py (upstream rename? refusing to write)
```

The branch's era-conditional probe emits this when neither API exists:

```text
FAIL: symbol probe: neither mask-based nor list-based server perms API found in app/classes/controllers/server_perms_controller.py (upstream rename? refusing to write)
```

Cause: the mask helpers arrived in Crafty 4.4; ≤4.3 uses list-based
permissions (BRANCH-STRATEGY family C).

Fix used (BACKPORT.md adaptation 2): the probe accepts one complete era path
(mask path: `get_lowest_api_perm_mask` + `get_user_permissions_mask` +
`get_permissions`; list path: `get_user_id_permissions_list`). The handler
authorization shims the same way:

```python
if hasattr(perms, "get_lowest_api_perm_mask"):
    ...  # mask helpers, unchanged 4.11 behavior
else:
    allowed = EnumPermissionsServer.CONFIG in perms.get_user_id_permissions_list(user_id, server_id)
```

The list path mirrors that era's own CONFIG-gated handlers (e.g. webhooks);
≤4.3 handlers do not narrow by API-key mask either, so this is era-faithful.

## 8. Classic POST form

Combination of [3](#3-save-hook-anchor-mismatch) plus:

- before v4.0.4-beta the form has no `id` → selector falls back to
  `form.forms-sample`;
- ≤4.0.3-beta templates have no type key → the switch is ungated (the handler
  still rejects non-Minecraft types).

Fix used: legacy switch snippet + legacy submit-interceptor save hook
(BACKPORT.md family D and adaptations 3/6). The save hook is inserted before
`</script>` + `{% end %}`, so the script-include step still finds its anchor.

## 9. Credits anchor

```text
WARN: credits anchor matched <n> times (expected 1); skipping the cosmetic credits card
```

Cause: the Credits page layout changed, so
`CREDITS_ANCHOR = "  </div>\n</div>\n<!-- content-wrapper ends -->"` is no
longer unique.

Fix used: none required. The card is cosmetic by design (`reapply.py`
credits block; INSTALL §14.2): a missing/multiple anchor warns and skips, and
verification does not require it. If you want the card, locate
`<!-- content-wrapper ends -->` in the new template and update the anchor,
then check the page visually.

## 10. Not fixable by anchors: alpha architecture

The four v4.0.0 alphas (`v4.0.0-alpha.2`, `v4.0.0-alpha-3.5`,
`v4.0.0-alpha-3-hotfix.1`, `v4.0.0-alpha-3-hotfix.2`) are **unsupported**
(BACKPORT.md). They predate `BaseApiHandler`, and `authenticate_user` lives in
`api_handler.py`; this needs an alpha-specific handler base rewrite, which was
not attempted. Record it as unsupported and stop — do not paper over it with
anchors.
