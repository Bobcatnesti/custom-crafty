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
| `main` | **4.11.2 (latest upstream release)**; 4.11.1 dev baseline | Current (git-apply clean) | `f7a7eca` | Active — latest development line |
| `compat/crafty-4.x` | All supported v4 tags: v4.0.0-beta … v4.11.2 | All families (anchor mode + shims) | `407f565` | Active umbrella |
| `compat/crafty-4.10-4.11` | 4.10.0 – 4.11.2 | A | `3444d53` | Verification branch |
| `compat/crafty-4.4-4.9` | 4.4.0 – 4.9.0 | B | `c01017e` | Verification branch |
| `compat/crafty-4.1-4.3` | 4.1.0 – 4.3.2 | C | `68579cd` | Verification branch |
| `compat/crafty-4.0` | 4.0.0-beta – 4.0.22 | D | `ac76fd9` | Verification branch |
| `docs/crafty-kb` | (documentation) | — | `7681670` | Porting knowledge base |

Evidence lives in `crafty-patch/BACKPORT.md` **on the compat branches**:
apply+verify on every non-alpha tag (the four v4.0.0 alphas lack
`BaseApiHandler` and are unsupported), plus boot smokes on v4.10.8,
v4.11.2, v4.9.0, v4.3.2 and v4.0.0-beta. Renamed 2026-12-21 from
`backport/crafty-older-4x` and `compat/family-*` to the range scheme.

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

## Naming scheme

`compat/crafty-<range>` for compatibility branches (`4.x` = umbrella over all
supported versions, otherwise an inclusive range like `4.4-4.9`), and
`docs/crafty-kb` for the consolidated porting knowledge base. Family letters
A–D stay in the documentation, not in branch names.

Create a new branch only when a porting task actually needs one; the umbrella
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
