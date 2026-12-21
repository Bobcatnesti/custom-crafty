# Family A overview (Crafty 4.10.0 – 4.11.2)

Reference tag for this document: **v4.11.2** (`a2005c3e`). Family range and
integration approach: [`../../BRANCH-STRATEGY.md`](../../BRANCH-STRATEGY.md).
Machine-readable range: `crafty-patch/version-manifest.json` (family A,
`apply_mode: git-apply`). Evidence: `crafty-patch/BACKPORT.md` on the
compatibility branches. Exact upstream-to-ours mapping:
[`SOURCE-MAPPING.md`](SOURCE-MAPPING.md).

## What defines the family

The current Crafty layout:

- `BaseApiHandler` in `app/classes/web/base_api_handler.py`; the JSON body
  helper `load_and_validate` exists only on **4.11+** (4.10 uses the handler's
  `_fd_parse_body` shim).
- Mask-based server permissions (`get_lowest_api_perm_mask`,
  `get_user_permissions_mask`, `get_permissions`) exist since 4.4; the
  list-based API also still exists.
- Config-page template still uses the AJAX save flow
  (`responseData.status === "ok"`) and exposes `server_type` plus
  `server_id.server_id`. Verified at v4.11.2: the template contains no
  `server_id['type']` key.
- The shipped patch's switch gates on
  `data['server_stats']['server_id']['type']`; that key is supplied in the
  rendered runtime data, not written in the template. In anchor mode
  `reapply.py` therefore selects the `server_type`-gated snippet.

## Integration

| Item | Value |
|---|---|
| Mode | `git apply` fast path on all 12 family-A tags (v4.11.2 re-verified rc=0 on 2026-12-21); anchor fallback also supported |
| Reapply adaptations | `_fd_parse_body` shim only where `load_and_validate` is absent (4.10); `switch_html_for()` selects the `server_type` snippet |
| Handler shims | JSON body shim; permission shim not needed (mask API present) |
| Patch files | `server_config.html`, `credits.html`, `api_handlers.py`, new `front_door.py` |

## Evidence and limits

- **Applied + verified:** 12 tags: the 11 swept A tags (`v4.10.0`–`v4.10.8`,
  `v4.11.0`, `v4.11.1`) plus `v4.11.2` re-verified afterwards. The manifest's
  `tags_tested: 11` counts the sweep only.
- **Boot smoke:** `v4.10.8`; `v4.11.2` (also recorded in `docs/DECISIONS.md`
  D-002 and [`crafty-patch/README.md`](../../../../crafty-patch/README.md)).
- **Live §14.6:** PASS on `v4.11.2` (2026-12-21): flip on → HTTP 200
  `enabled:true` → auto-enroll `mc-80a8ec42` + journal → flip off → HTTP 200
  `enabled:false` → backend disabled, listener stopped, properties restored
  byte-identical → audit entries both ways (full detail in
  [`../../compatibility/FEATURE-PARITY.md`](../../compatibility/FEATURE-PARITY.md)).
- **Not verified:** runtime behavior on the other 11 A tags (only v4.11.2 has a
  live pass); auth-tuple shapes and the `server_id.type` runtime key on 4.10.
  Apply+verify only proves anchors, probe symbols and Python syntax.
