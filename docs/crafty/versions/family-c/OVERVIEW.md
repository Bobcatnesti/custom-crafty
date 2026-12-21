# Family C overview (Crafty 4.1.x – 4.3.x)

Reference tag for this document: **v4.3.2** (`66525418`). Family range and
integration approach: [`../../BRANCH-STRATEGY.md`](../../BRANCH-STRATEGY.md).
Evidence: [`crafty-patch/BACKPORT.md`](../../../../crafty-patch/BACKPORT.md).
Exact upstream-to-ours mapping: [`SOURCE-MAPPING.md`](SOURCE-MAPPING.md).

## What defines the family

- Minimal `BaseApiHandler` (no `load_and_validate`); bodies are parsed
  inline by each handler.
- **List-based server permissions only** on ≤4.3: there are no mask helpers
  (`get_lowest_api_perm_mask` et al. arrive in 4.4). The handler uses its
  list-based authorization shim (BACKPORT.md adaptation 2).
- Legacy template: same 14-space Save row and `server_type` gate as
  family B, AJAX save flow present.
- On **4.1–4.2** the script-include server id key is
  `data['server_stats']['server_id']['server_uuid']`; at the 4.3 reference tag
  it is `server_id.server_id` (BACKPORT.md adaptation 4 covers the variant).
- `RolesController.update_role` has the 3-argument legacy signature.

## Integration

| Item | Value |
|---|---|
| Mode | anchor fallback + legacy switch; handler shims for auth and JSON |
| Reapply adaptations | `LEGACY_SWITCH_ANCHOR`/`LEGACY_SWITCH_HTML`, `script_include_for` id-key variant, `_fd_parse_body` |
| Handler shims | `_fd_parse_body`; list-permissions `_authorize` branch |
| Patch files | same four files as family A |

## Evidence and limits

- **Applied + verified:** 11 tags (`v4.3.0`–`v4.3.2`, `v4.2.0`–`v4.2.3`,
  `v4.1.0`–`v4.1.3`) per BACKPORT.md.
- **Boot smoke:** none recorded for this family.
- **Not verified:** the INSTALL §14.6 live checklist; runtime auth tuple
  shapes (fails closed); auto-enroll role grant (legacy `update_role`
  signature mismatch).
