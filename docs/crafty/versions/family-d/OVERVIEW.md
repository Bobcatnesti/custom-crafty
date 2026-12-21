# Family D overview (Crafty 4.0.0-beta – 4.0.22)

Reference tag for this document: **v4.0.22** (`c431a42f`). Family range and
integration approach: [`../../BRANCH-STRATEGY.md`](../../BRANCH-STRATEGY.md).
Machine-readable range: `crafty-patch/version-manifest.json` (family D,
`apply_mode: anchor-legacy+savehook`). Evidence: `crafty-patch/BACKPORT.md` on
the compatibility branches. Exact upstream-to-ours mapping:
[`SOURCE-MAPPING.md`](SOURCE-MAPPING.md).

**Excluded:** the four v4.0.0 alphas (`v4.0.0-alpha.2`, `v4.0.0-alpha-3.5`,
`v4.0.0-alpha-3-hotfix.1`, `v4.0.0-alpha-3-hotfix.2`). They predate
`BaseApiHandler` and are unsupported; do not paper over them with anchors.

## What defines the family

- Minimal `BaseApiHandler` (no `load_and_validate`); bodies are parsed inline
  with `json`/`orjson`.
- List-based server permissions only.
- Config page uses the **classic POST form**
  (`<form class="forms-sample" method="post" id="config_form" action="/panel/server_detail">`),
  with no AJAX `responseData.status` branch → the legacy submit-interceptor save
  hook is required (BACKPORT.md adaptation 6).
- Logs route is registered with a numeric server id: `([0-9]+)` → pattern-based
  route insertion (BACKPORT.md adaptation 5).
- Type key `server_type` exists from v4.0.4-beta (verified: absent on
  v4.0.0-beta/v4.0.3-beta, present from v4.0.4-beta); the earliest templates
  have no type key, so the switch is ungated there (the handler still enforces
  Minecraft types server-side). The form `id="config_form"` also appears at
  v4.0.4-beta.
- `RolesController.update_role` has the 3-argument legacy signature.

## Integration

| Item | Value |
|---|---|
| Mode | anchor fallback + legacy switch + legacy save hook |
| Reapply adaptations | legacy switch anchor/snippet, numeric logs-route fallback, `LEGACY_SAVE_HOOK`, `LEGACY_FORM_ANCHOR`, `_fd_parse_body` |
| Handler shims | `_fd_parse_body`; list-permissions `_authorize` branch |
| Patch files | same four files as family A |

## Evidence and limits

- **Applied + verified:** 25 tags (the 20 listed v4.0.4-beta–v4.0.22 band plus
  `v4.0.0-beta`, `v4.0.0-beta-hotfix.1`, `v4.0.2`, `v4.0.2-beta-hotfix.1`,
  `v4.0.3-beta`) per BACKPORT.md.
- **Boot smoke:** `v4.0.0-beta` (image built, container responding,
  unauthenticated front-door route → 403 `ACCESS_DENIED`; the
  `/api/v2/crafty/check/` endpoint does not exist in that era).
- **Live §14.6:** none. FEATURE-PARITY also records that a 4.0.x image build
  fails on that era's requirements against the current base image (upstream-era,
  not a patch defect).
- **Not verified:** runtime auth-tuple shapes; the signature-adaptive role shim
  has no isolated live test; the classic-form save hook at runtime.
