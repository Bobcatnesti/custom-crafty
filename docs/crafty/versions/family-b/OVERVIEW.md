# Family B overview (Crafty 4.4.0 – 4.9.x)

Reference tag for this document: **v4.9.0** (`ae80dabb`). Family range and
integration approach: [`../../BRANCH-STRATEGY.md`](../../BRANCH-STRATEGY.md).
Machine-readable range: `crafty-patch/version-manifest.json` (family B,
`apply_mode: anchor-legacy`). Evidence: `crafty-patch/BACKPORT.md` on the
compatibility branches. Exact upstream-to-ours mapping:
[`SOURCE-MAPPING.md`](SOURCE-MAPPING.md).

## What defines the family

The pre-redesign era, after the permission-mask API arrived in 4.4:

- `BaseApiHandler` is minimal (`check_xsrf_cookie`, `_unimplemented_method`,
  `options`) — no `load_and_validate`, no `parse_json_body`.
- Mask-based permissions already exist
  (`get_lowest_api_perm_mask`, `get_user_permissions_mask`,
  `get_permissions`), alongside the list-based API.
- The Config template is shallower: the Save row is a 14-space
  `<div class="text-center">`, the type gate is `server_type`, and the AJAX
  save flow (`responseData.status === "ok"`) is still present.
- `RolesController.update_role` still has the 3-argument
  `(role_id, role_data, permissions_mask)` signature.

## Integration

| Item | Value |
|---|---|
| Mode | anchor fallback + legacy switch snippet (BACKPORT.md adaptation 3) |
| Reapply adaptations | `LEGACY_SWITCH_ANCHOR` (14-space `text-center`), `LEGACY_SWITCH_HTML` (`server_type` gate), `_fd_parse_body` shim |
| Handler shims | JSON body shim; permission shim not needed (mask API present) |
| Patch files | same four files as family A |

## Evidence and limits

- **Applied + verified:** 23 tags (`v4.4.0`–`v4.4.11`, `v4.5.0`–`v4.5.5`,
  `v4.6.1`–`v4.6.2`, `v4.7.0`, `v4.8.0`, `v4.9.0`) per BACKPORT.md.
- **Boot smoke:** `v4.9.0` (2026-12-21): patched image built, container
  healthy, `/api/v2/crafty/check/` → `{"status":"ok"}`, unauthenticated
  front-door route → 403 `ACCESS_DENIED`, clean container log.
- **Live §14.6:** PASS on `v4.9.0` (2026-12-21): flip on → auto-enroll
  `mc-f683a45e` → journal written → flip off → backend disabled/not listening
  → audit entries both ways. Caveat: restore is semantically exact but not
  byte-exact — the original `server.properties` had no trailing newline, the
  restored file has one (values/ports correct).
- **Not verified:** runtime behavior on the other 22 B tags; the
  signature-adaptive role shim in isolation (the live pass is recorded as a
  whole, the shim has no separate test).
