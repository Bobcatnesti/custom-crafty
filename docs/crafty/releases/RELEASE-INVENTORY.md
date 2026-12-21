# Crafty 4.x release inventory

Last updated: 2026-12-21

Complete inventory of every Crafty `v4.*` git tag in the upstream clone
used for compatibility work: release date, commit, the
`app/config/version.json` contents, the architectural family assigned by
[`docs/crafty/BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md) (and
`crafty-patch/version-manifest.json`), and the known integration status
recorded in `crafty-patch/BACKPORT.md` (a branch-only file: present on the
compatibility branches and `docs/crafty-kb`, not on `main`).

Source: `~/dev/crafty-fp` on the Wyse (`ssh wyse-muse`), clone checked out at
`master` = `v4.11.2` (`a2005c3e`). The tag rows were generated 2026-12-21 from
actual git data with [`gen_release_inventory.py`](gen_release_inventory.py);
the prose sections are maintained by hand.

**Counts:** 75 v4 tags total = 52 stable + 23 prerelease. The 74-tag sweep
covered every tag through v4.11.1 (all but v4.11.2); v4.11.2 was verified
afterwards, so all 75 tags now have an evidence row.

## How rows are classified

- **Order** is `git tag --list 'v4*' | sort -V`, so it is version order, not
  chronological order (e.g. `v4.0.0-alpha.2` is the oldest tag but sorts after
  `v4.0.0-alpha-3-hotfix.*`).
- **Date** is the tag's commit author date (`git log -1 --format=%ad --date=short`),
  shown as `YYYY-MM-DD`. It is the commit date, not the annotated-tag creation date.
- **Commit** is `git rev-parse <tag>^{commit}` (the commit the tag points at).
- **version.json** is `app/config/version.json` at that tag, as `major.minor.sub`
  plus its `meta` field. It is what the Crafty build itself reports.
- **Kind:** a tag is treated as **prerelease** when `version.json` has a `meta`
  value or the tag name contains `alpha`/`beta`/`hotfix`; **stable** otherwise.
  Where name and version.json disagree, the row is still listed and the
  disagreement is recorded under [Discrepancies](#discrepancies) (e.g. `v4.0.2`
  and `v4.0.4-hotfix` carry no `-beta` suffix but report `meta: beta`).
- **Family** comes from BRANCH-STRATEGY.md: A = 4.10-4.11.x, B = 4.4-4.9.x,
  C = 4.1-4.3.x, D = 4.0.0-beta-4.0.22, Unsupported = 4.0.0 alphas.
- **Integration status** is the BACKPORT.md claim for that tag: the 74-tag sweep
  (v4.0.0-alpha ... v4.11.1, 2026-12-16) passed apply+verify on every tag except
  the four alphas (70/74), and v4.11.2 was re-verified after the 2026-12-21
  merge (git apply, rc=0). Boot smokes were run on v4.10.8, v4.11.2, v4.9.0,
  v4.3.2 and v4.0.0-beta. Apply+verify covers anchors, probe symbols and
  Python syntax; it is **not** a per-version runtime test (see BACKPORT.md's
  honest limits). If a newer tag appears, the generator marks it
  `Not yet tested`.

## Family summary

| Family | Crafty versions | Tags in this inventory | apply+verify PASS |
|---|---|---|---|
| A | 4.10.0 - 4.11.2 (+ `dev` 4.11.3) | 12 | 12 |
| B | 4.4.0 - 4.9.x | 23 | 23 |
| C | 4.1.0 - 4.3.2 | 11 | 11 |
| D | 4.0.0-beta - 4.0.22 | 25 | 25 |
| Unsupported | 4.0.0 alphas | 4 | 0 |
| **Total** | | **75** | **71** |

`crafty-patch/version-manifest.json` records `tags_tested` from the 74-tag
sweep (A 11, B 23, C 11, D 25 = 70). Family A shows 12 here because v4.11.2
was verified after the sweep; the total adds it (71 apply+verify PASS, 4
unsupported).

## Stable releases

| Tag | Date | Commit | version.json | Family | Known integration status |
|---|---|---|---|---|---|
| `v4.0.16` | 2022-10-23 | `8c4c8ba995fa680a9cd1c4fc4df850897b5b7f94` | 4.0.16 | D | PASS (apply+verify) |
| `v4.0.18` | 2022-12-01 | `8d5bd871f6d1a07c51bb4a1d9a4833e519234032` | 4.0.18 | D | PASS (apply+verify) |
| `v4.0.19` | 2023-01-07 | `932ca8613aa8d97b51abdb217f78ff306886bc43` | 4.0.19 | D | PASS (apply+verify) |
| `v4.0.20` | 2023-01-30 | `a2523beb764f3ca908e3b9d18bdb90d7c0a92008` | 4.0.20 | D | PASS (apply+verify) |
| `v4.0.21` | 2023-03-04 | `d03966a54f7a7b05b8d247608a0629ee919d9694` | 4.0.21 | D | PASS (apply+verify) |
| `v4.0.22` | 2023-04-08 | `c431a42f579ae72e5042f9218d642c732610d16c` | 4.0.22 | D | PASS (apply+verify) |
| `v4.1.0` | 2023-05-15 | `46d05830c4378400c418954697b576b5889a8280` | 4.1.0 | C | PASS (apply+verify) |
| `v4.1.1` | 2023-05-23 | `7207ac5339b00154dcde12144c32099b3ffb14d0` | 4.1.1 | C | PASS (apply+verify) |
| `v4.1.2` | 2023-06-18 | `a788b50985c9d313adbad908a6fdc0b95be368f7` | 4.1.2 | C | PASS (apply+verify) |
| `v4.1.3` | 2023-07-18 | `6421d4f2d5e3ded1510fe2cf3715d3385f6cae1e` | 4.1.3 | C | PASS (apply+verify) |
| `v4.2.0` | 2023-10-19 | `de97cb799ef6496f63b0803a2101b91165946f26` | 4.2.0 | C | PASS (apply+verify) |
| `v4.2.1` | 2023-11-01 | `46043520ba3a14b3a6e3adf644ddb6a2eb67b233` | 4.2.1 | C | PASS (apply+verify) |
| `v4.2.2` | 2023-12-13 | `3fd7638082c10c3f3356a3d681f6d2342998b499` | 4.2.2 | C | PASS (apply+verify) |
| `v4.2.3` | 2024-02-02 | `ddee3eaea783f728c23785889ed77d6f678aa6ec` | 4.2.3 | C | PASS (apply+verify) |
| `v4.3.0` | 2024-03-08 | `0a296a0095d1bedd779fffae95ad4d198f28004f` | 4.3.0 | C | PASS (apply+verify) |
| `v4.3.1` | 2024-03-18 | `e3873511289c3739701950b32dcc0a8297e865ab` | 4.3.1 | C | PASS (apply+verify) |
| `v4.3.2` | 2024-04-07 | `6652541876b9ab8f14e0fbaf5fe3b7bb624546d2` | 4.3.2 | C | PASS (apply+verify) |
| `v4.4.0` | 2024-05-11 | `e4f96f91180017b46cd0e0c00e119d81845848ec` | 4.4.0 | B | PASS (apply+verify) |
| `v4.4.1` | 2024-08-06 | `fcdebbe3e5783fc3a475f0c0e3b18f6727769d5b` | 4.4.1 | B | PASS (apply+verify) |
| `v4.4.2` | 2024-08-07 | `94a1fdd215510db78482df3acf16f48219076235` | 4.4.2 | B | PASS (apply+verify) |
| `v4.4.3` | 2024-08-08 | `2b14d514e07030ed996ecf9a1eed8792c654c5a8` | 4.4.3 | B | PASS (apply+verify) |
| `v4.4.4` | 2024-10-03 | `3a86b7e3ece289b003f1bd309bcc89811fcef266` | 4.4.4 | B | PASS (apply+verify) |
| `v4.4.5` | 2025-01-19 | `2fd4dfa128abd9214f70758ffadfbe39bb0f9290` | 4.4.5 | B | PASS (apply+verify) |
| `v4.4.6` | 2025-01-20 | `edc595b0a04138659725fa7c8b27b9c6cc16b231` | 4.4.6 | B | PASS (apply+verify) |
| `v4.4.7` | 2025-01-20 | `ea59f0d5eceb86f790e54a826d1e947e970d3f9d` | 4.4.7 | B | PASS (apply+verify) |
| `v4.4.8` | 2025-05-17 | `39f5adc4ccf09297fb10fe694e5838722c90112d` | 4.4.8 | B | PASS (apply+verify) |
| `v4.4.9` | 2025-05-20 | `09613916b83370e636f4022e2477618d4b8fbf11` | 4.4.9 | B | PASS (apply+verify) |
| `v4.4.10` | 2025-06-15 | `0d37806af83c09a47c4b2b755a17860c644d637b` | 4.4.10 | B | PASS (apply+verify) |
| `v4.4.11` | 2025-06-15 | `a44f5ea9a9566a608cbbc8753f6ac35f5cc5b063` | 4.4.11 | B | PASS (apply+verify) |
| `v4.5.0` | 2025-08-24 | `99da4d9c37e61d2e1fd2f9e0ecebd60adb55917e` | 4.5.0 | B | PASS (apply+verify) |
| `v4.5.1` | 2025-08-24 | `65a0050a54fd1b18ec5f65af4cfa459c29e51cfd` | 4.5.1 | B | PASS (apply+verify) |
| `v4.5.2` | 2025-08-31 | `def20a0c01629a3589432a03589b992a76be4dd7` | 4.5.2 | B | PASS (apply+verify) |
| `v4.5.3` | 2025-09-02 | `9e74d17faefd656ccace002b6eafe4115ebf5a09` | 4.5.3 | B | PASS (apply+verify) |
| `v4.5.4` | 2025-09-15 | `010853d4bbfe7fdad671713efd678aa6c419095b` | 4.5.4 | B | PASS (apply+verify) |
| `v4.5.5` | 2025-10-14 | `ee15e9a8ce2140b6b7d4d3e24f16d50e72243c08` | 4.5.5 | B | PASS (apply+verify) |
| `v4.6.1` | 2025-11-23 | `cdd7a9e388c97c7d8c40cadf15ed6222683a0bbf` | 4.6.1 | B | PASS (apply+verify) |
| `v4.6.2` | 2025-12-16 | `221b808e57443812260aa5d58e7ea6d4402644a5` | 4.6.2 | B | PASS (apply+verify) |
| `v4.7.0` | 2025-12-27 | `5e66a760e42b4ca105ff2ee24319106ba0a1046f` | 4.7.0 | B | PASS (apply+verify) |
| `v4.8.0` | 2026-01-22 | `1a7bb702b693991159a540bc22fe9b17dd320bd2` | 4.8.0 | B | PASS (apply+verify) |
| `v4.9.0` | 2026-01-25 | `ae80dabb77f1592afec6e178c8ce0715fe571b1a` | 4.9.0 | B | PASS (apply+verify) |
| `v4.10.0` | 2026-03-02 | `302a403aa180122cc79d40cb0b7df5e438618975` | 4.10.0 | A | PASS (apply+verify) |
| `v4.10.1` | 2026-03-05 | `03629d64e10390f6dfe1b5308919f200b1cfaa80` | 4.10.1 | A | PASS (apply+verify) |
| `v4.10.2` | 2026-03-15 | `e00cca827579f664db25129f7224c35d969a86ae` | 4.10.2 | A | PASS (apply+verify) |
| `v4.10.3` | 2026-04-13 | `0443b9393b88365c129290f0efbd928f6e742155` | 4.10.3 | A | PASS (apply+verify) |
| `v4.10.4` | 2026-04-20 | `6394bbc178feebc091b775bd4f6e4e865ffa3e96` | 4.10.4 | A | PASS (apply+verify) |
| `v4.10.5` | 2026-06-15 | `79995f25b27e91a61365631709936123a2c3978a` | 4.10.5 | A | PASS (apply+verify) |
| `v4.10.6` | 2026-06-15 | `d6a24b6477ca291da3145a9735689f28fb2a55b9` | 4.10.6 | A | PASS (apply+verify) |
| `v4.10.7` | 2026-06-16 | `5ecfda7508cd6d7324365b56ccedc127b4a3ab83` | 4.10.7 | A | PASS (apply+verify) |
| `v4.10.8` | 2026-07-29 | `992f586ab6e158c5d8e2b27c1bbf17ca5689e99c` | 4.10.8 | A | PASS (apply+verify; **boot smoke**) |
| `v4.11.0` | 2026-09-16 | `fe65b372a4388552e9f4a1fe54251b2321f042fa` | 4.11.0 | A | PASS (apply+verify) |
| `v4.11.1` | 2026-11-18 | `c5c08effa959d570075f951a364216ebd658ca22` | 4.11.1 | A | PASS (apply+verify) |
| `v4.11.2` | 2026-12-16 | `a2005c3e33a771d9ec30e8f97955f83db3850226` | 4.11.2 | A | PASS (apply+verify) - re-verified 2026-12-21 |

52 stable tags.

## Prereleases (alpha / beta / hotfix)

| Tag | Date | Commit | version.json | meta | Family | Known integration status |
|---|---|---|---|---|---|---|
| `v4.0.0-alpha-3-hotfix.1` | 2021-11-24 | `2dcdc1255b8d6dff1653a51c53584288e7a49919` | 4.0.0 | alpha.3 | Unsupported | Unsupported (no `BaseApiHandler`) |
| `v4.0.0-alpha-3-hotfix.2` | 2021-12-12 | `44297ffa44b96f4a8ed7d978ec0cacb37eb15776` | 4.0.0 | alpha.3 | Unsupported | Unsupported (no `BaseApiHandler`) |
| `v4.0.0-alpha-3.5` | 2022-03-09 | `0df4576b8af033408af26b1ecf06a77ce0cf930c` | 4.0.0 | alpha.3.5 | Unsupported | Unsupported (no `BaseApiHandler`) |
| `v4.0.0-alpha.2` | 2021-04-04 | `acfcb33bdc96bf41b7a72955912468b663d77b5b` | 4.0.0 | alpha.2 | Unsupported | Unsupported (no `BaseApiHandler`) |
| `v4.0.0-beta` | 2022-06-13 | `2ef3df472512019ea2d75f9f56f4b6d4db0b8e97` | 4.0.0 | beta | D | PASS (apply+verify; **boot smoke**) |
| `v4.0.0-beta-hotfix.1` | 2022-06-13 | `80b125071ca278498ce0fd8a93a290375b934634` | 4.0.0 | beta | D | PASS (apply+verify) |
| `v4.0.2` | 2022-06-16 | `f4ea5b81b19a91a18a3b9b1ad5b12d661b1e7dbb` | 4.0.2 | beta | D | PASS (apply+verify) |
| `v4.0.2-beta-hotfix.1` | 2022-06-17 | `471b1c5751fdbc8c68e39bf31efb5f395b8f4cb2` | 4.0.2 | beta | D | PASS (apply+verify) |
| `v4.0.3-beta` | 2022-06-18 | `8514d1332000674e07bcca2c2bdcbb874688d249` | 4.0.3 | beta | D | PASS (apply+verify) |
| `v4.0.4-beta` | 2022-06-21 | `abeec0871c45c317ee7b4e8a66bbed2d0cb0cc98` | 4.0.4 | beta | D | PASS (apply+verify) |
| `v4.0.4-beta-hotfix2` | 2022-06-21 | `a252444c520fac1765256725164f8aa0f6bbee3a` | 4.0.4 | beta | D | PASS (apply+verify) |
| `v4.0.4-hotfix` | 2022-06-21 | `0c562d4979507ec38d07e3ee4f20da7feeab623c` | 4.0.4 | beta | D | PASS (apply+verify) |
| `v4.0.5-beta` | 2022-06-24 | `8487871dd6637b68dffb21ee440ffcc40fc61dc6` | 4.0.5 | beta | D | PASS (apply+verify) |
| `v4.0.6-beta` | 2022-07-06 | `d20a5fae5aff644e557ccfddc5f4356139f56d88` | 4.0.6 | beta | D | PASS (apply+verify) |
| `v4.0.7-beta` | 2022-07-18 | `b4796523835798419872be44a388a9bea0e3610f` | 4.0.7 | beta | D | PASS (apply+verify) |
| `v4.0.8-beta` | 2022-08-04 | `f69d79b7023d6c26fccb5caeae9e47b40ebe5af2` | 4.0.8 | beta | D | PASS (apply+verify) |
| `v4.0.9-beta` | 2022-08-06 | `b242e4dc3c212f082544717c272491d97a4f9b3c` | 4.0.9 | beta | D | PASS (apply+verify) |
| `v4.0.10-beta` | 2022-08-14 | `5d021fc5c6a33e79f8a22ee638666c0b61aa78c3` | 4.0.10 | beta | D | PASS (apply+verify) |
| `v4.0.11-beta` | 2022-08-28 | `5af3c30aa51a320d909b9cb52a4c00602d14f73f` | 4.0.11 | beta | D | PASS (apply+verify) |
| `v4.0.12-beta` | 2022-09-05 | `e899753a6cfe4c1c69428b85d36ff03fedd3619d` | 4.0.12 | beta | D | PASS (apply+verify) |
| `v4.0.13-beta` | 2022-09-20 | `8dbda09f06d99f4cec9f25f8f96ef16005ba8c88` | 4.0.13 | beta | D | PASS (apply+verify) |
| `v4.0.14-beta` | 2022-09-23 | `47a06d2706658d149e5ea44d8d81d424fee2a61a` | 4.0.14 | beta | D | PASS (apply+verify) |
| `v4.0.15-beta` | 2022-10-02 | `ba8e9dc1239df57094a17ca401f8d3f374dd68c6` | 4.0.15 | beta | D | PASS (apply+verify) |

23 prerelease tags (4 alphas unsupported, 19 supported beta-era tags).

## `dev` branch (not a release tag)

`dev` at `f04d3ac78211cc85ff79e16676fbcb0597074c4c` (2026-12-16) reports version.json `4.11.3`
(meta `none`) and belongs to Family A. It is not a release,
so no integration status is claimed for it.

## Discrepancies

Checked: tag name vs `version.json` meta, tag number vs `version.json`
major/minor/sub, duplicate commits, and missing version numbers in the sequence.

### Tag name vs version.json meta

- `v4.0.0-alpha-3-hotfix.1` names a hotfix, but version.json meta is only `alpha.3` (hotfix not reflected).
- `v4.0.0-alpha-3-hotfix.2` names a hotfix, but version.json meta is only `alpha.3` (hotfix not reflected).
- `v4.0.0-beta-hotfix.1` names a hotfix, but version.json meta is only `beta` (hotfix not reflected).
- `v4.0.2` has no prerelease suffix in its name, but version.json says meta `beta`.
- `v4.0.2-beta-hotfix.1` names a hotfix, but version.json meta is only `beta` (hotfix not reflected).
- `v4.0.4-beta-hotfix2` names a hotfix, but version.json meta is only `beta` (hotfix not reflected).
- `v4.0.4-hotfix` names a hotfix, but version.json meta is only `beta` (hotfix not reflected).

### Tag number vs version.json major/minor/sub

- none - every tag's numeric part matches its version.json.

### Duplicate commits

- none - every tag points at a distinct commit.

### Missing version numbers in the sequence

- Not present as tags in the clone: 4.0.1, 4.0.17, 4.6.0.
  BACKPORT.md records that upstream has no `v4.0.1`, `v4.0.17` or `v4.6.0`
  tags, so these are gaps in upstream's numbering, not missing fetches.

## Refresh this file

Run on the machine with the upstream clone (currently the Wyse,
`ssh wyse-muse`). Light git commands only.

```bash
# 1. Collect the raw rows: tag | commit date | commit | version.json
cd ~/dev/crafty-fp
{
for t in $(git tag --list 'v4*' | sort -V); do
  d=$(git log -1 --format=%ad --date=short "$t")
  s=$(git rev-parse "$t^{commit}")
  v=$(git show "$t:app/config/version.json" 2>/dev/null | tr -d '\n\r ')
  [ -z "$v" ] && v=MISSING
  echo "$t|$d|$s|$v"
done
# optional: the dev branch row
d=$(git log -1 --format=%ad --date=short origin/dev)
s=$(git rev-parse origin/dev)
v=$(git show origin/dev:app/config/version.json 2>/dev/null | tr -d '\n\r ')
echo "dev-branch|$d|$s|$v"
} > /tmp/crafty-tags.txt

# 2. Regenerate the document (same rules for family + BACKPORT evidence)
python3 docs/crafty/releases/gen_release_inventory.py \
    /tmp/crafty-tags.txt docs/crafty/releases/RELEASE-INVENTORY.md
```

If a new tag appears, the generator marks it `Not yet tested`: run the
backport probe for it first, record the result in BACKPORT.md, and only
then extend the evidence constants at the top of the generator.
