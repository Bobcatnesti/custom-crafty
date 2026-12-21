# Crafty compatibility feature parity

Families and reference tags: A = 4.10–4.11.x (`v4.11.2`), B = 4.4–4.9.x
(`v4.9.0`), C = 4.1–4.3.x (`v4.3.2`), D = 4.0.x (`v4.0.22`; 4.0.0 alphas
unsupported). Architecture: [`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md).
Per-family detail: [`../versions/`](../versions/). Evidence source:
[`crafty-patch/BACKPORT.md`](../../../crafty-patch/BACKPORT.md).

**Status** is about code-path compatibility, **evidence** is what was actually
proven:

| Code | Evidence level | Where recorded |
|---|---|---|
| AV | Applied + verified (rc=0, markers, route order, Python syntax) | BACKPORT.md 74-tag sweep (70 pass) |
| BS | Boot smoke (image built, container up, front-door route → 403) | BACKPORT.md: v4.10.8, v4.0.0-beta; crafty-patch/README.md: v4.11.2 |
| LJ | Live INSTALL §14.6 checklist pass | **None recorded for any family** |

`Supported` = works without an era shim; `Supported-with-shim` = one of the
backport shims/variants is required; `Unsupported` = known to fail as written;
`Unverified` = code exists but no runtime evidence.

| Feature | A (4.10–4.11.x) | B (4.4–4.9.x) | C (4.1–4.3.x) | D (4.0.x) |
|---|---|---|---|---|
| Enable/disable switch | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Auto-shutdown toggle | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Idle timeout | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Dedicated API handler | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| script.js delivery | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV)¹ | Supported-with-shim (AV, BS) |
| Rust admin API calls | Unverified | Unverified | Unverified | Unverified |
| Error mapping PORT_IN_USE / UNAVAILABLE | Unverified | Unverified | Unverified | Unverified |
| Auto-enroll role grant | Unverified (AV)² | Unsupported (AV)³ | Unsupported (AV)³ | Unsupported (AV)³ |
| Record-port sync | Unverified (AV)² | Unverified (AV)³ | Unverified (AV)³ | Unverified (AV)³ |
| Audit logging | Supported (AV) | Supported (AV) | Supported (AV) | Supported (AV) |
| CONFIG authorization | Supported (AV, BS) | Supported (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Java/Bedrock type gate | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Cancel/revert | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |

¹ On 4.1–4.2 the script include uses the `server_uuid` id key
(`script_include_for`, BACKPORT.md adaptation 4); at 4.3.2 it is `server_id`.

² Signature matches at A (`RolesController.update_role` is 4.11-shaped), but
no authenticated call was ever exercised; boot smoke only proved the
unauthenticated 403 path.

³ `_grant_frontdoor_role` calls the 4.11-shaped `update_role(role_id, None,
servers, manager, mfa)`; the legacy signature is
`update_role(role_id, role_data=None, permissions_mask="00000000")`, so the
call raises `TypeError`, is caught, and the grant fails closed. Auto-enroll is
skipped unless the role already holds the server. A family-specific role
shim is required before this can be claimed.

**No cell has LJ evidence.** Do not mark any version TESTED until a live
INSTALL §14.6 pass is recorded in terminal output (AGENTS.md hard rule 2).
