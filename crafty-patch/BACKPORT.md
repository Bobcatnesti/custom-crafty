# Backport probe — Front Door patch on older Crafty 4.x (branch only)

Branch: `compat/crafty-4.10-4.11` (compatibility branch, synced from `main`).
**Nothing here is on `main`.** The `main` patch targets the 4.11.x baseline
(**4.11.2** since 2026-12-21; 4.11.1 remains trusted). This branch carries the experimental adaptations below.

Upstream check (2026-12-21, GitLab releases API): the latest Crafty release
is **v4.11.2** (`a2005c3e`, 2026-12-16) and the patch applies+verifies on it —
no forward port is pending.

## Method (74-tag sweep + v4.11.2 re-verification)

For every `v4.*` tag in the Crafty repo (74 tags, v4.0.0-alpha through
v4.11.1; v4.11.2 was released afterwards and re-verified separately): pristine detached worktree at the tag → run this branch's
`reapply.py <tree> --allow-untested` → record exit code and mode
(`git apply` fast path vs anchor fallback) → remove worktree. Success
means: symbol probe passed, all anchors resolved, patch applied, and
post-apply verification passed (markers, route order, Python syntax).
Boot smokes (docker build + container start + front-door route probe)
were additionally run for **v4.11.2**, **v4.10.8**, **v4.9.0**, **v4.3.2**
and **v4.0.0-beta**.

## Result: 70 of 74 versions pass

| Band | Versions | Mode | Notes |
|---|---|---|---|
| v4.11.0, v4.11.1, v4.10.0–v4.10.8 (11) | `git apply` clean | No adaptation needed beyond the handler shim (below) |
| v4.9.0, v4.8.0, v4.7.0, v4.6.1–v4.6.2, v4.5.0–v4.5.5, v4.4.0–v4.4.11 (23) | anchor + legacy switch | Pre-redesign template: shallower `text-center` anchor, `server_type` type key |
| v4.3.0–v4.3.2 (3) | anchor + legacy switch | + list-based permissions API (no mask helpers; handler auth shim) |
| v4.2.0–v4.2.3, v4.1.0–v4.1.3 (8) | anchor + legacy switch | + script-include id key is `server_uuid`, not `server_id` |
| v4.0.4-beta – v4.0.22 (20: v4.0.22, v4.0.21, v4.0.20, v4.0.19, v4.0.18, v4.0.16, v4.0.15-beta, v4.0.14-beta, v4.0.13-beta, v4.0.12-beta, v4.0.11-beta, v4.0.10-beta, v4.0.9-beta, v4.0.8-beta, v4.0.7-beta, v4.0.6-beta, v4.0.5-beta, v4.0.4-hotfix, v4.0.4-beta-hotfix2, v4.0.4-beta) | anchor + legacy switch + legacy save hook | + numeric-id logs route (`([0-9]+)`) insertion fallback; classic POST form — submit-interceptor save hook |
| v4.0.0-beta, v4.0.0-beta-hotfix.1, v4.0.2, v4.0.2-beta-hotfix.1, v4.0.3-beta (5) | anchor + legacy switch (ungated) + legacy save hook | + no type key in template (switch ungated; handler still enforces Minecraft types); form has no `id` (selector falls back to `form.forms-sample`) |
| **Unsupported:** v4.0.0-alpha.2, v4.0.0-alpha-3.5, v4.0.0-alpha-3-hotfix.1, v4.0.0-alpha-3-hotfix.2 (4) | — | Pre-release alpha architecture: no `BaseApiHandler`, `authenticate_user` lives in `api_handler.py`. Would need an alpha-specific handler base rewrite; not attempted. |

Every tag from **v4.0.0-beta through v4.11.1** is covered except the
four alphas above (note: upstream has no v4.0.17, v4.0.1, or v4.6.0
tags — the 74-tag list is complete as fetched).

## Adaptations (branch only)

Handler-internal (in the new file `front_door.py`, +31 lines: 506→537;
the patch's volatile 65 lines are unchanged):

1. **`_fd_parse_body` shim** — Crafty <4.11 has no
   `BaseApiHandler.load_and_validate`. Mirrors its contract (parse JSON,
   validate against `FRONT_DOOR_SCHEMA`, same 400s) with stdlib `json`,
   the way ≤4.10 handlers parse bodies. Used only when the method is
   absent; 4.11 behavior is unchanged.
2. **List-permissions auth shim** — ≤4.3 has no mask helpers
   (`get_lowest_api_perm_mask` etc. arrived in 4.4). Falls back to
   `get_user_id_permissions_list`, mirroring that era's own
   CONFIG-gated handlers (e.g. webhooks). Era-faithful semantics: ≤4.3
   handlers do not narrow by API-key mask either.

Reapply-side (anchors/probe/snippet selection):

3. **Legacy switch anchor + snippet** for pre-redesign templates
   (≤4.9): shallower `text-center` div; type gate via `server_type`;
   absent type key (≤4.0.3-beta) → ungated variant.
4. **Script-include id-key variants**: `server_id` vs `server_uuid`
   (4.1–4.2).
5. **Logs-route insertion fallback** for numeric-id route lines
   (≤4.0.x): pattern search instead of the exact 4.11 line. Our
   registered `([a-z0-9-]+)` pattern still matches numeric ids.
6. **Legacy save hook** for classic-POST templates (≤4.0.x): intercepts
   `#config_form` submit, awaits `__fdSave()`, then submits natively.

Probe changes: `load_and_validate` and the three mask helpers are no
longer unconditional requirements; `symbol_probe()` instead requires
one complete era path (mask-based ≥4.4 **or** list-based ≤4.3) and a
template id key (either spelling). On the trusted 4.11.1/4.11.2 trees the strict path is still
fully enforced.

## Runtime evidence and honest limits

- **Boot smoke v4.10.8:** image built, container healthy,
  `/crafty/check/` OK, unauthenticated front-door route → 403
  `ACCESS_DENIED` (handler loaded, auth path executed).
- **Boot smoke v4.0.0-beta:** image built (174s), container up and
  responding, front-door route → 403 `ACCESS_DENIED`. (The
  `/api/v2/crafty/check/` endpoint itself doesn't exist in that era —
  expected, not a patch failure.)
- **Live INSTALL §14.6 evidence (2026-12-21):** family A on v4.11.2 passed flip-on -> auto-enroll -> flip-off/disable, properties restored byte-identical, audit entries both ways.
- **Not verified per old version:** full enroll/login flow for every tag.
  Apply+verify proofs cover anchors, probe symbols, and Python syntax;
  runtime auth tuple shapes and server-entry `type` keys are
  era-dependent (handler fails closed). **Before production use on a tag
  without a live pass, run the INSTALL §14.6 live checklist
  (flip/enroll/disable) on that exact version.**

## Update 2026-12-21

Shared Rust fixes (audit fixes, Bedrock 26.71 capability tolerance,
coupled shutdown) and the v4.11.2 version-gate support are in this branch.
Later the same day, `main`'s documentation refresh was synced in: shared
Markdown matches `main` (73-test suite, 4.11.2 baseline, current branch
names), while this file and the patch README's backport section stay
branch-specific. Re-verified: v4.11.2 applies via `git apply` (rc=0) and
v4.9.0 via anchor mode (rc=0), both "applied + verified OK". `src/` is
identical to `main` (verified by `git diff main -- src/`).

## Family A verification (2026-12-21)

Family A = Crafty **4.10.0–4.11.2**. Apply+verify passes on all 11 swept tags
(v4.10.0–v4.11.1) via the `git apply` fast path; **v4.11.2** (released
2026-12-16) was re-verified afterwards the same way (rc=0, markers, route
order, Python syntax). Boot smokes: **v4.11.2** (container healthy,
`/api/v2/crafty/check/` OK, unauthenticated front-door route → 403
`ACCESS_DENIED`, clean container log) and **v4.10.8**. Live INSTALL §14.6
PASS on v4.11.2: flip on → HTTP 200 `enabled:true` → auto-enroll → flip off
→ `enabled:false`, listener stopped, properties restored byte-identical,
audit entries both ways.

Apply+verify is not a runtime test; per-feature evidence levels are in
[docs/crafty/compatibility/FEATURE-PARITY.md](../docs/crafty/compatibility/FEATURE-PARITY.md).

## Usage (this branch)

```bash
git checkout compat/crafty-4.10-4.11
git -C <crafty-checkout-at-target-tag> checkout <tag>
python3 crafty-patch/reapply.py <crafty-checkout> --allow-untested
```

`--allow-untested` remains mandatory for trees outside the trusted
4.11.1/4.11.2 set (the version gate refuses by default). Merging any of this back to `main` is a
separate decision — the shims are backward-compatible by construction
(each activates only when the modern API is absent), but the probe
relaxations should be reviewed in that context.
