# Family A overview (Crafty 4.10.0 – 4.11.2)

Reference tag for this document: **v4.11.2** (`a2005c3e`). Family range and
integration approach: [`../../BRANCH-STRATEGY.md`](../../BRANCH-STRATEGY.md).
Evidence: [`crafty-patch/BACKPORT.md`](../../../../crafty-patch/BACKPORT.md).
Exact upstream-to-ours mapping: [`SOURCE-MAPPING.md`](SOURCE-MAPPING.md).

## What defines the family

The current Crafty layout:

- `BaseApiHandler` in `app/classes/web/base_api_handler.py`; the JSON body
  helper `load_and_validate` exists only on **4.11+** (4.10 uses the handler's
  `_fd_parse_body` shim).
- Mask-based server permissions (`get_lowest_api_perm_mask`,
  `get_user_permissions_mask`, `get_permissions`) exist since 4.4; the
  list-based API also still exists.
- Config-page template still uses the AJAX save flow
  (`responseData.status === "ok"`) and exposes `server_type` (never
  `server_id['type']`) plus `server_id.server_id`.
- The shipped patch's switch gates on
  `data['server_stats']['server_id']['type']`; that key is supplied at
  runtime, it is not written in the template at this tag. In anchor mode
  `reapply.py` therefore selects the `server_type`-gated snippet.

## Integration

| Item | Value |
|---|---|
| Mode | `git apply` fast path on 4.10.0–4.11.2 (v4.11.2 re-verified rc=0 on 2026-12-21); anchor fallback also supported |
| Reapply adaptations | `_fd_parse_body` shim only where `load_and_validate` is absent (4.10); legacy switch snippet selection |
| Handler shims | JSON body shim; permission shim not needed (mask API present) |
| Patch files | `server_config.html`, `credits.html`, `api_handlers.py`, new `front_door.py` |

## Evidence and limits

- **Applied + verified:** 11 tags (`v4.10.0`–`v4.10.8`, `v4.11.0`, `v4.11.1`,
  `v4.11.2`) per BACKPORT.md.
- **Boot smoke:** `v4.10.8`; `v4.11.2` per
  [`crafty-patch/README.md`](../../../../crafty-patch/README.md).
- **Not verified:** the INSTALL §14.6 live checklist (flip/enroll/disable) on
  any family-A tag; runtime auth-tuple shapes on 4.10; the `server_id.type`
  runtime key on 4.10. Apply+verify only proves anchors, probe symbols and
  Python syntax.
