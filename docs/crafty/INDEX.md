# Crafty compatibility documentation index

Entry point for the Crafty-side documentation. Start with the branch matrix,
then the family you are working on.

## Strategy and evidence

- [`BRANCH-STRATEGY.md`](BRANCH-STRATEGY.md) — branch matrix, A/B/C/D families,
  rules for forward-porting and retiring branches.
- [`crafty-patch/BACKPORT.md`](../../crafty-patch/BACKPORT.md) — 74-tag sweep
  evidence, adaptations, honest limits.
- [`crafty-patch/README.md`](../../crafty-patch/README.md) — what the patch
  does, deployment notes, re-applying after an update.

## Porting how-to (this branch: `docs/porting-kb`)

- [`porting/PORTING-GUIDE.md`](porting/PORTING-GUIDE.md) — procedure and
  decision tree.
- [`porting/PORTING-CHECKLIST.md`](porting/PORTING-CHECKLIST.md) — tick list.
- [`porting/PATCH-CONFLICTS.md`](porting/PATCH-CONFLICTS.md) — known failure
  modes with fixes.
- [`porting/templates/PORT-RECORD.md`](porting/templates/PORT-RECORD.md) —
  evidence template.
- `porting/FORWARD-PORTING.md` — lives on branch `docs/forward-port`
  (plain text; not present on this branch).

## Per-family reference (`versions/`)

Each family has an `OVERVIEW.md` (what defines it, evidence, limits) and a
`SOURCE-MAPPING.md` (purpose → upstream file/function at the reference tag →
our patch/reapply implementation → why it differs).

| Family | Crafty releases | Reference tag | Docs |
|---|---|---|---|
| A | 4.10.0–4.11.2 | v4.11.2 | [`versions/family-a/OVERVIEW.md`](versions/family-a/OVERVIEW.md) · [`SOURCE-MAPPING.md`](versions/family-a/SOURCE-MAPPING.md) |
| B | 4.4.0–4.9.x | v4.9.0 | [`versions/family-b/OVERVIEW.md`](versions/family-b/OVERVIEW.md) · [`SOURCE-MAPPING.md`](versions/family-b/SOURCE-MAPPING.md) |
| C | 4.1.x–4.3.x | v4.3.2 | [`versions/family-c/OVERVIEW.md`](versions/family-c/OVERVIEW.md) · [`SOURCE-MAPPING.md`](versions/family-c/SOURCE-MAPPING.md) |
| D | 4.0.0-beta–4.0.22 | v4.0.22 | [`versions/family-d/OVERVIEW.md`](versions/family-d/OVERVIEW.md) · [`SOURCE-MAPPING.md`](versions/family-d/SOURCE-MAPPING.md) |

## Compatibility status

- [`compatibility/FEATURE-PARITY.md`](compatibility/FEATURE-PARITY.md) —
  feature × family matrix with evidence levels (AV/BS/LJ). No family has a
  live §14.6 pass yet.
- `releases/RELEASE-INVENTORY.md` — lives on branch `docs/compat-inventory`
  (plain text; not present on this branch).

## Related project docs

- [`../ARCHITECTURE.md`](../ARCHITECTURE.md) — verified Front Door facts,
  including the Crafty UI integration.
- [`../DECISIONS.md`](../DECISIONS.md) — D-009/D-014/D-016/D-017/D-018.
- [`../INSTALL.md`](../INSTALL.md) §14 — patch repair and verification.
- [`../UPDATING.md`](../UPDATING.md) — repair manual after a Crafty update.
