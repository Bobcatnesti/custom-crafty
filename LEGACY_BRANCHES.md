# Legacy Crafty compatibility branches (read-only)

Status: **active policy** (2026-12-23). The Crafty compatibility branches are complete and frozen. They are
kept as historical references and as sources for forward-porting; they are not development targets.

`main` is **not** legacy: it is the active line tracking the latest Crafty release (v4.11.2 baseline).

## Legacy branches

| Branch | Crafty versions | Family | State |
|---|---|---|---|
| `compat/crafty-4.x` | 4.0.0-beta – 4.11.2 (umbrella) | A–D | Legacy, read-only |
| `compat/crafty-4.10-4.11` | 4.10.0 – 4.11.2 | A | Legacy, read-only |
| `compat/crafty-4.4-4.9` | 4.4.0 – 4.9.x | B | Legacy, read-only |
| `compat/crafty-4.1-4.3` | 4.1.x – 4.3.x | C | Legacy, read-only |
| `compat/crafty-4.0` | 4.0.0-beta – 4.0.22 | D | Legacy, read-only |

Every branch matching `compat/**` is legacy. The 4.0.0 alphas are unsupported (they lack `BaseApiHandler`).
Family definitions and evidence live in [`docs/crafty/BRANCH-STRATEGY.md`](docs/crafty/BRANCH-STRATEGY.md) and
the per-family documents under `docs/crafty/versions/`.

## Why they are frozen

All supported Crafty 4.x tags have been swept and the branches are considered COMPLETE. Their only remaining
purpose is to preserve evidence and working implementations that newer Crafty versions can learn from.
Freezing them prevents accidental edits, keeps the historical record trustworthy and stops backward-porting.

## Read-only policy

GitHub protects the branches with the repository ruleset **Legacy compat branches (read-only)**
(id `30300486`):

- Target: branches matching `refs/heads/compat/**` (no exclusions).
- Rules: **restrict updates**, **restrict deletions**, **block force pushes**
  (`update`, `deletion`, `non_fast_forward`).
- Enforcement: **Active**.
- Bypass list: **empty** (no administrators, apps or bots).

Consequences: no commits can be pushed, no branch can be deleted and no history can be rewritten. `main` is
outside the ruleset and stays available for active development.

> Do not create new branches under `compat/**`. Branch creation is not restricted, but a new branch would
> immediately inherit the rules above and could not be updated or deleted without changing the ruleset.

## Development direction: old → new only

1. Older compatibility branches are reference-only.
2. New development happens on `main` (or another active branch outside `compat/**`).
3. Improvements from older Crafty versions may be **forward-ported** into newer versions.
4. Changes made on `main` never propagate backward automatically.
5. Never modify an older compatibility branch just to keep it synchronized with `main`.
6. When a legacy implementation needs investigation, inspect it without changing its branch.

Forward-porting is allowed and encouraged; backward-porting is prohibited. The procedure lives in
[`docs/crafty/porting/FORWARD-PORTING.md`](docs/crafty/porting/FORWARD-PORTING.md).

## Referencing a legacy implementation

Read the branch, never commit to it:

```bash
git fetch origin
git log --oneline -10 compat/crafty-4.4-4.9
git show compat/crafty-4.0:crafty-patch/BACKPORT.md
git diff main...compat/crafty-4.10-4.11 -- crafty-patch/
# detached worktree for deeper inspection (no branch is created)
git worktree add --detach ../legacy-4.0 compat/crafty-4.0
git worktree remove ../legacy-4.0
```

The GitHub web UI and `git archive` work too. Evidence files such as `crafty-patch/BACKPORT.md` exist only on
these branches; read them from there instead of copying them onto `main`.

## Exceptional modification

The default answer is no: forward-port the change instead. If a legacy branch genuinely must be corrected
(security issue or corrupted evidence):

1. Open an issue describing the branch, the reason, the minimal diff and the tests.
2. Get explicit maintainer approval.
3. The maintainer temporarily narrows the ruleset (exclude that single branch or add a time-limited bypass);
   never disable the whole ruleset.
4. Apply the minimal fix without rewriting history.
5. Restore the ruleset immediately.
6. Verify it (below) and record the change in [`docs/CONTINUATION.md`](docs/CONTINUATION.md).

## Verifying protection

GitHub UI: repository **Settings → Rules → Rulesets → Legacy compat branches (read-only)**. Confirm enforcement
is Active, the target includes `refs/heads/compat/**`, the three rules are listed and the bypass list is empty.

API (requires an authenticated token with repository admin read access):

```bash
gh api repos/Bobcatnesti/custom-crafty/rulesets

# Active rules per branch: legacy branches must list update, deletion, non_fast_forward.
gh api repos/Bobcatnesti/custom-crafty/rules/branches/compat%2Fcrafty-4.0
gh api repos/Bobcatnesti/custom-crafty/rules/branches/compat%2Fcrafty-4.1-4.3
gh api repos/Bobcatnesti/custom-crafty/rules/branches/compat%2Fcrafty-4.4-4.9
gh api repos/Bobcatnesti/custom-crafty/rules/branches/compat%2Fcrafty-4.10-4.11
gh api repos/Bobcatnesti/custom-crafty/rules/branches/compat%2Fcrafty-4.x

# main must return an empty list.
gh api repos/Bobcatnesti/custom-crafty/rules/branches/main
```

Also confirm the branch list is unchanged: `git ls-remote --heads origin`.
