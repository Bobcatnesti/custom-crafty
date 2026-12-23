# Branch strategy (Crafty compatibility work)

Repository: https://github.com/Bobcatnesti/custom-crafty Last updated: 2026-12-23

## Purpose

Separate Crafty-version compatibility work into branches while keeping the Front Door Rust core shared. `main`
stays the latest, most verified line. All `compat/**` branches are complete, frozen read-only references for
forward-porting (see [LEGACY_BRANCHES.md](../../LEGACY_BRANCHES.md)); new development happens on `main`.

## Branch compatibility matrix (actual Git state, 2026-12-23)

| Branch | Crafty versions | Architecture family | Crafty reference tag | Status |
|---|---|---|---|---|
| `main` | **4.11.2 (latest upstream release)**; the version gate trusts 4.11.1 and 4.11.2 | A (current) | v4.11.2 (`a2005c3e`) | Active - latest development line |
| `compat/crafty-4.x` | All supported v4 tags: 4.0.0-beta - 4.11.2 | All families (anchor mode + shims) | per family below | Legacy umbrella - read-only |
| `compat/crafty-4.10-4.11` | 4.10.0 - 4.11.2 | A | v4.11.2 | Legacy - read-only |
| `compat/crafty-4.4-4.9` | 4.4.0 - 4.9.x | B | v4.9.0 | Legacy - read-only |
| `compat/crafty-4.1-4.3` | 4.1.x - 4.3.x | C | v4.3.2 | Legacy - read-only |
| `compat/crafty-4.0` | 4.0.0-beta - 4.0.22 | D | v4.0.22 | Legacy - read-only |

Branch tips are frozen by the read-only ruleset, so this table records ranges and purpose rather than tip
SHAs; use `git log -1 <branch>` for the current tip.

All compatibility branches are protected by an active GitHub ruleset (restrict updates, deletions and force
pushes, no bypass actors). Policy and verification: [LEGACY_BRANCHES.md](../../LEGACY_BRANCHES.md).

Evidence lives in `crafty-patch/BACKPORT.md` **on the compatibility branches** (branch-only file): the 74-tag
sweep (v4.0.0-alpha ... v4.11.1, 2026-12-16) applied+verified every tag except the four v4.0.0 alphas (70/74),
and v4.11.2 was re-verified afterwards (`git apply`, rc=0). Boot smokes were run on v4.10.8, v4.11.2, v4.9.0,
v4.3.2 and v4.0.0-beta. Live INSTALL §14.6 passes are recorded for A (v4.11.2), B (v4.9.0, with a
trailing-newline restore caveat) and C (v4.3.2); family D has none yet.

Historical branch names: until 2026-12-21 the scheme was `backport/crafty-older-4x` plus `compat/family-*`;
they were renamed to the range scheme above.

## Observed architectural families (from the 74-tag sweep)

| Family | Crafty releases | Distinguishing differences | Integration approach |
|---|---|---|---|
| A (current) | 4.10.0 – 4.11.2 (+ `dev` 4.11.3) | Current layout; `load_and_validate` 4.11+; template `server_type`, runtime `server_id.type` | `git apply` of the shipped patch |
| B (legacy template) | 4.4.0 – 4.9.x | Pre-redesign template (shallower switch anchor, `server_type` key) | anchor mode, legacy switch snippet |
| C (list permissions) | 4.1.x – 4.3.x | B + list-based permissions (≤4.3) / `server_uuid` id key (4.1–4.2) | anchor mode + handler shims |
| D (classic form) | 4.0.0-beta – 4.0.22 | Classic POST form, numeric-id logs route, no type key in the oldest templates | anchor mode + legacy save hook |
| Unsupported | 4.0.0 alphas | No `BaseApiHandler` | Not supported |

`dev` 4.11.3 is not a release and not a supported baseline (D-002).

Family boundaries are verified by patch application across the whole range
(`crafty-patch/version-manifest.json` is the machine-readable copy: pinned baseline 4.11.2, trusted
4.11.1/4.11.2). Runtime evidence is per family, not per tag: boot smokes on the five tags listed above and
live §14.6 passes for A/B/C; every other tag is apply+verify only (see BACKPORT.md).

## Rules

- `main` always tracks the **latest Crafty release** (today v4.11.2) plus the latest Front Door implementation
  and shared tooling: when upstream releases a new version, forward-port onto `main`. Never let an older
  compatibility branch make `main` outdated.
- `compat/**` branches are frozen: no commits, no deletion, no force push (enforced by the GitHub ruleset
  described in [LEGACY_BRANCHES.md](../../LEGACY_BRANCHES.md)). Changes flow old → new only.
- Do not create a branch per patch release, and do not create new branches under `compat/**`: branch creation
  is not restricted, but the new branch would immediately be read-only and undeletable.
- Record the exact upstream tag + commit SHA a branch targets.
- Each agent gets its own branch or worktree and owns a defined file list.
- Shared fixes go to `main` only. Never synchronize a legacy branch from `main`.
- Never force-push or rewrite `main`; never delete a branch without checking it.

## Naming scheme

`compat/crafty-<range>` for compatibility branches (`4.x` = umbrella over all supported versions, otherwise an
inclusive range like `4.4-4.9`). Family letters A-D stay in the documentation, not in branch names. The former
`docs/crafty-kb` documentation branch was retired on 2026-12-21: its knowledge base is consolidated into
`main` under `docs/crafty/`.

Create a new branch only when a porting task actually needs one, and never under `compat/**`; the umbrella
already covers all families.

## Forward-porting from a legacy branch

1. Inspect the legacy branch read-only (`git show`, `git diff`, or a detached worktree).
2. Decide whether the improvement is shared Rust/core behavior or Crafty-adapter-specific.
3. Implement it on `main` against the current Crafty layout.
4. Do not cherry-pick into the legacy branch: it stays frozen.
5. Update this matrix and the family evidence on `main`, recording the source branch.

Backward-porting (new → old) is prohibited; see [LEGACY_BRANCHES.md](../../LEGACY_BRANCHES.md).

## Retiring a branch

Branches are preserved permanently. Deletion is blocked by the read-only ruleset; if it ever becomes
necessary, follow the exceptional-modification process in
[LEGACY_BRANCHES.md](../../LEGACY_BRANCHES.md).
