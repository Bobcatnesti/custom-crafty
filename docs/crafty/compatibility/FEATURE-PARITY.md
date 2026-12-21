# Crafty compatibility feature parity

Families and reference tags: A = 4.10.0–4.11.2 (`v4.11.2`), B = 4.4.0–4.9.x
(`v4.9.0`), C = 4.1.x–4.3.x (`v4.3.2`), D = 4.0.0-beta–4.0.22 (`v4.0.22`;
4.0.0 alphas unsupported). Architecture:
[`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md).
Per-family detail: [`../versions/`](../versions/). Evidence source:
`crafty-patch/BACKPORT.md` (branch-only file, present on `docs/crafty-kb` and
the compatibility branches; not on `main`).

**Status** is about code-path compatibility, **evidence** is what was actually
proven:

| Code | Evidence level | Where recorded |
|---|---|---|
| AV | Applied + verified (rc=0, markers, route order, Python syntax) | BACKPORT.md 74-tag sweep (70 pass) |
| BS | Boot smoke (image built, container up, front-door route → 403) | BACKPORT.md: v4.10.8, v4.9.0, v4.3.2, v4.0.0-beta; crafty-patch/README.md: v4.11.2 |
| LJ | Live INSTALL §14.6 checklist pass | Family A v4.11.2, Family B v4.9.0 (restore semantically exact, not byte-exact: trailing newline) and Family C v4.3.2, all 2026-12-21 (evidence below) |

`Supported` = works without an era shim; `Supported-with-shim` = one of the
backport shims/variants is required; `Unsupported` = known to fail as written;
`Unverified` = code exists but no runtime evidence.

| Feature | A (4.10–4.11.x) | B (4.4–4.9.x) | C (4.1–4.3.x) | D (4.0.x) |
|---|---|---|---|---|
| Enable/disable switch | Supported (AV, BS, LJ) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Auto-shutdown toggle | Supported (AV, BS, LJ) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Idle timeout | Supported (AV, BS, LJ) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Dedicated API handler | Supported (AV, BS, LJ) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| script.js delivery | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV)¹ | Supported-with-shim (AV, BS) |
| Rust admin API calls | Supported (LJ) | Supported (LJ) | Supported (LJ) | Unverified |
| Error mapping PORT_IN_USE / UNAVAILABLE | Unverified | Unverified | Unverified | Unverified |
| Auto-enroll role grant | Supported (LJ) | Supported-with-shim (AV)² | Supported-with-shim (AV)² | Supported-with-shim (AV)² |
| Record-port sync | Unverified (AV) | Unverified (AV) | Unverified (AV) | Unverified (AV) |
| Audit logging | Supported (AV, LJ) | Supported (AV, LJ) | Supported (AV, LJ) | Supported (AV) |
| CONFIG authorization | Supported (AV, BS, LJ) | Supported (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Java/Bedrock type gate | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |
| Cancel/revert | Supported (AV, BS) | Supported-with-shim (AV) | Supported-with-shim (AV) | Supported-with-shim (AV, BS) |

**Family B live evidence (2026-12-21, v4.9.0, isolated real Crafty):**
flip on → auto-enroll `mc-f683a45e` (public 25742, local 25642) → journal
written → flip off → backend disabled/not listening → audit entries both
ways. ⚠ Caveat: restore is semantically exact but not byte-exact — the
original `server.properties` had no trailing newline, the restored file has
one (values/ports correct). **Family C live evidence (2026-12-21, v4.3.2):**
flip on → 200 → auto-enroll `mc-d7156bc6` (public 25764, local 25664) → journal
→ flip off → 200 → backend disabled/not listening → properties restored
byte-identical → audit entries both ways. C needed old-schema fallbacks:
role create without `mfa_required` and key creation with `superuser` instead of
`full_access` (both now in the provisioner); the admin token file had to be
`600` (container start left it `660`). Family D: patch applies; image build
fails on 4.0.x requirements against the current base image (upstream-era, not
a patch defect).

**Family A live evidence (2026-12-21, v4.11.2, isolated real Crafty):**
flip on → HTTP 200 `enabled:true` → Front Door auto-enrolled `mc-80a8ec42`
(public 25720, local 25620) and journaled `server-port=25620`,
`accepts-transfers=true`, `server-ip=` → flip off → HTTP 200
`enabled:false` → FD backend disabled, listener stopped, properties restored
byte-identical → both actions present in Crafty's audit log. Operational
note: the FD admin API must bind the Docker bridge gateway for the container
to reach it (127.0.0.1 yields `FRONTDOOR_UNAVAILABLE`).

¹ On 4.1–4.2 the script include uses the `server_uuid` id key
(`script_include_for`, BACKPORT.md adaptation 4); at 4.3.2 it is `server_id`.

² Auto-enroll on B/C/D: `_grant_frontdoor_role` calls the 4.11-shaped
`update_role(role_id, None, servers, manager, mfa)`; the legacy signature is
`update_role(role_id, role_data=None, permissions_mask="00000000")`, so
without a shim the call raises `TypeError`, is caught, and the grant fails
closed (auto-enroll is skipped unless the role already holds the server).
The compatibility branches carry a signature-adaptive role shim for this
(see `crafty-patch/BACKPORT.md` there); it has no isolated live test, so the
B/C/D cells stay Supported-with-shim (AV).

**LJ evidence is recorded for families A (v4.11.2), B (v4.9.0) and C
(v4.3.2).** Family D has no live pass. Per-feature cells above stay at the
evidence level recorded for that feature; do not upgrade one without a new
live INSTALL §14.6 PASS in terminal output (AGENTS.md hard rule 2).
