# Branch strategy (Crafty compatibility work)

Repository: https://github.com/Bobcatnesti/custom-crafty
Last updated: 2026-12-21

## Purpose

Separate Crafty-version compatibility work into branches while keeping the
Front Door Rust core shared. `main` stays the latest, most verified line; older
Crafty releases get compatibility branches only when a shared branch stops being
practical.

## Branch compatibility matrix (actual Git state)

| Branch | Crafty versions | Architecture family | Base commit | Status |
|---|---|---|---|---|
| `main` | **4.11.2 (latest upstream release)**; 4.11.1 dev baseline | Current (git-apply clean) | `fad5fa5` | Active — latest development line |
| `backport/crafty-older-4x` | 70 of 74 v4 tags: v4.0.0-beta … v4.11.1 | All legacy families (anchor mode + shims) | `064d6db` (main ancestor) | Active experimental umbrella |

`backport/crafty-older-4x` was pushed 2026-12-16 (`32d4e73`, updated 2026-12-21
to `3bd5f2c` after merging `main`). Its evidence table lives in
`crafty-patch/BACKPORT.md` **on that branch**: 70/74 tags
apply+verify; the four v4.0.0 alphas lack `BaseApiHandler` and are unsupported.
Boot smokes passed on v4.10.8 and v4.0.0-beta.

## Observed architectural families (from the 74-tag sweep)

| Family | Crafty releases | Distinguishing differences | Integration approach |
|---|---|---|---|
| A | 4.10.0 – 4.11.2 (and `dev` 4.11.3) | Current layout; `load_and_validate` exists (4.11+); `server_id.type` template key | `git apply` of the shipped patch |
| B | 4.4.0 – 4.9.x | Pre-redesign template (shallower switch anchor, `server_type` key) | anchor mode, legacy switch snippet |
| C | 4.1.x – 4.3.x | B + list-based permissions (≤4.3) / `server_uuid` (4.1–4.2) | anchor mode + handler shims |
| D | 4.0.0-beta – 4.0.22 | Classic POST form, numeric-id logs route, no type key in template | anchor mode + legacy save hook |
| Unsupported | 4.0.0 alphas | No `BaseApiHandler` | Not supported |

Family boundaries are verified by patch application only; per-family runtime
tests beyond the two boot smokes are still pending (see BACKPORT.md).

## Rules

- `main` always tracks the **latest Crafty release** (today v4.11.2) plus the
  latest Front Door implementation and shared tooling: when upstream releases a
  new version, forward-port onto `main` first, then adapt older compatibility
  branches. Never let an older compatibility branch make `main` outdated.
- Do not create a branch per patch release; group by family (`compat/crafty-<x>`).
- Record the exact upstream tag + commit SHA a branch targets.
- Each agent gets its own branch or worktree and owns a defined file list.
- Shared fixes go to `main` first, then are adapted to compatibility branches.
- Never force-push or rewrite `main`; never delete a branch without checking it.

## Suggested next branches (not yet created)

```
compat/crafty-4.11   # Family A: 4.10.0–4.11.2, from main
compat/family-legacy-a  # Family B: 4.4–4.9, from backport branch
compat/family-legacy-b  # Families C/D: 4.0–4.3, from backport branch
```

Create them only when a porting task actually needs one; the backport umbrella
already verifies all families today.

## Synchronizing a fix across branches

1. Decide whether the fix is shared Rust/core behavior or adapter-specific.
2. Fix shared items on `main`.
3. Identify affected compatibility branches (matrix above).
4. Port manually or cherry-pick only when the upstream architectures match.
5. Re-run that branch's tests and record the result in BACKPORT.md / this file.
6. Push and update this table.

## Retiring a branch

Verify its contents are merged or superseded, update this matrix, then delete
local+remote only with authorization.
