#!/usr/bin/env python3
"""Regenerate docs/crafty/releases/RELEASE-INVENTORY.md from raw Crafty tag data.

Usage:
    python3 gen_release_inventory.py <rows.txt> [out.md]

<rows.txt> is the output of the collection loop documented in the generated
document's "Refresh this file" section: one line per tag,
    tag|commit-date|commit-sha|version.json
where version.json is the compact contents of app/config/version.json at that
tag (or MISSING). A line tagged `dev-branch` may be appended for upstream dev.

This script only rearranges real git data: it never invents a tag, date, SHA or
version. Integration status is evidence-gated: a tag is marked PASS only when
it is covered by the BACKPORT.md sweep (all non-alpha tags up to v4.11.1) or by
the recorded v4.11.2 re-verification. Any newer tag is reported as untested
until EVIDENCE is updated.
"""
import json
import re
import sys
from collections import Counter

# --- evidence recorded in crafty-patch/BACKPORT.md (branch compat/crafty-4.x) ---
SWEEP_LAST = (4, 11, 1)          # 74-tag sweep, 2026-12-16: 70/74 pass, alphas unsupported
RECHECKED = {"v4.11.2"}          # re-verified 2026-12-21 after merging main (git apply rc=0)
BOOT_SMOKE = {"v4.10.8", "v4.0.0-beta"}


def version_tuple(tag):
    m = re.match(r"v(\d+)\.(\d+)\.(\d+)", tag)
    return tuple(int(x) for x in m.groups()) if m else (99, 99, 99)


def numeric(tag):
    m = re.match(r"v4\.(\d+)\.(\d+)", tag)
    return (int(m.group(1)), int(m.group(2))) if m else (99, 99)


def family(tag):
    if tag == "dev-branch":
        return "A"
    minor, _ = numeric(tag)
    if tag.startswith("v4.0.0-alpha"):
        return "Unsupported"
    if minor == 0:
        return "D"
    if 1 <= minor <= 3:
        return "C"
    if 4 <= minor <= 9:
        return "B"
    return "A"


def status(r):
    tag = r["tag"]
    if tag.startswith("v4.0.0-alpha"):
        return "Unsupported (no `BaseApiHandler`)"
    covered = version_tuple(tag) <= SWEEP_LAST or tag in RECHECKED
    if not covered:
        return "Not yet tested"
    s = "PASS (apply+verify)"
    if tag in BOOT_SMOKE:
        s = "PASS (apply+verify; **boot smoke**)"
    if tag in RECHECKED:
        s += " - re-verified 2026-12-21"
    return s


def vstr(r):
    v = r["ver"]
    return f"{v['major']}.{v['minor']}.{v['sub']}" if v else "MISSING"


def meta(r):
    return (r["ver"] or {}).get("meta", "")


def is_prerelease(r):
    return bool(meta(r)) or bool(re.search(r"(alpha|beta|hotfix)", r["tag"]))


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    rows = []
    for line in open(sys.argv[1], encoding="utf-8-sig"):
        line = line.strip()
        if not line or "|" not in line:
            continue
        tag, date, sha, vj = line.split("|", 3)
        try:
            ver = json.loads(vj)
        except json.JSONDecodeError:
            ver = None
        rows.append({"tag": tag, "date": date, "sha": sha, "ver": ver})

    dev = [r for r in rows if r["tag"] == "dev-branch"]
    tags = [r for r in rows if r["tag"] != "dev-branch"]
    stable = [r for r in tags if not is_prerelease(r)]
    pre = [r for r in tags if is_prerelease(r)]
    fam_count = Counter(family(r["tag"]) for r in tags)
    fam_pass = Counter(family(r["tag"]) for r in tags if status(r).startswith("PASS"))

    meta_vs_name = []
    for r in tags:
        m = meta(r)
        name_pre = bool(re.search(r"(alpha|beta|hotfix)", r["tag"]))
        if m and not name_pre:
            meta_vs_name.append(f"`{r['tag']}` has no prerelease suffix in its name, but version.json says meta `{m}`.")
        elif not m and name_pre:
            meta_vs_name.append(f"`{r['tag']}` has a prerelease suffix in its name, but version.json has no meta.")
        elif "hotfix" in r["tag"] and "hotfix" not in m:
            meta_vs_name.append(f"`{r['tag']}` names a hotfix, but version.json meta is only `{m}` (hotfix not reflected).")

    num_mismatch = []
    for r in tags:
        if not r["ver"]:
            continue
        m = re.match(r"v4\.(\d+)\.(\d+)", r["tag"])
        if m and (int(m.group(1)), int(m.group(2))) != (r["ver"]["minor"], r["ver"]["sub"]):
            num_mismatch.append(f"`{r['tag']}` -> version.json {vstr(r)}")

    by_minor = {}
    for r in tags:
        minor, sub = numeric(r["tag"])
        by_minor.setdefault(minor, set()).add(sub)
    gaps = []
    for minor, subs in sorted(by_minor.items()):
        for n in range(0, max(subs) + 1):
            if n not in subs:
                gaps.append(f"4.{minor}.{n}")

    dups = [(s, [r["tag"] for r in tags if r["sha"] == s])
            for s, c in Counter(r["sha"] for r in tags).items() if c > 1]

    L = []
    L.append("# Crafty 4.x release inventory")
    L.append("")
    L.append("Last updated: 2026-12-21")
    L.append("")
    L.append("Complete inventory of every Crafty `v4.*` git tag in the upstream clone")
    L.append("used for compatibility work: release date, commit, the")
    L.append("`app/config/version.json` contents, the architectural family assigned by")
    L.append("[`docs/crafty/BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md), and the known")
    L.append("integration status recorded in `crafty-patch/BACKPORT.md` (which lives on")
    L.append("the compatibility branches, e.g. `compat/crafty-4.x`, not on `main`).")
    L.append("")
    L.append("Source: `~/dev/crafty-fp` on the Wyse (`ssh wyse-muse`), clone checked out at")
    L.append("`master` = `v4.11.2` (`a2005c3e`). Generated 2026-12-21 from actual git data")
    L.append("with [`gen_release_inventory.py`](gen_release_inventory.py) - nothing here is")
    L.append("typed by hand.")
    L.append("")
    L.append(f"**Counts:** {len(tags)} v4 tags total = {len(stable)} stable + {len(pre)} prerelease.")
    L.append("")
    L.append("## How rows are classified")
    L.append("")
    L.append("- **Order** is `git tag --list 'v4*' | sort -V`, so it is version order, not")
    L.append("  chronological order (e.g. `v4.0.0-alpha.2` is the oldest tag but sorts after")
    L.append("  `v4.0.0-alpha-3-hotfix.*`).")
    L.append("- **Date** is the tag's commit author date (`git log -1 --format=%ad --date=short`),")
    L.append("  shown as `YYYY-MM-DD`. It is the commit date, not the annotated-tag creation date.")
    L.append("- **Commit** is `git rev-parse <tag>^{commit}` (the commit the tag points at).")
    L.append("- **version.json** is `app/config/version.json` at that tag, as `major.minor.sub`")
    L.append("  plus its `meta` field. It is what the Crafty build itself reports.")
    L.append("- **Kind:** a tag is treated as **prerelease** when `version.json` has a `meta`")
    L.append("  value or the tag name contains `alpha`/`beta`/`hotfix`; **stable** otherwise.")
    L.append("  Where name and version.json disagree, the row is still listed and the")
    L.append("  disagreement is recorded under [Discrepancies](#discrepancies) (e.g. `v4.0.2`")
    L.append("  and `v4.0.4-hotfix` carry no `-beta` suffix but report `meta: beta`).")
    L.append("- **Family** comes from BRANCH-STRATEGY.md: A = 4.10-4.11.x, B = 4.4-4.9.x,")
    L.append("  C = 4.1-4.3.x, D = 4.0.0-beta-4.0.22, Unsupported = 4.0.0 alphas.")
    L.append("- **Integration status** is the BACKPORT.md claim for that tag: the 74-tag sweep")
    L.append("  (v4.0.0-alpha ... v4.11.1, 2026-12-16) passed apply+verify on every tag except")
    L.append("  the four alphas (70/74), and v4.11.2 was re-verified after the 2026-12-21")
    L.append("  merge (git apply, rc=0). Boot smokes were run only on v4.10.8 and")
    L.append("  v4.0.0-beta. Apply+verify covers anchors, probe symbols and Python syntax;")
    L.append("  it is **not** a per-version runtime test (see BACKPORT.md's honest limits).")
    L.append("  Tags newer than the evidence above are marked `Not yet tested`.")
    L.append("")
    L.append("## Family summary")
    L.append("")
    L.append("| Family | Crafty versions | Tags in this inventory | apply+verify PASS |")
    L.append("|---|---|---|---|")
    L.append(f"| A | 4.10.0 - 4.11.2 (+ `dev` 4.11.3) | {fam_count['A']} | {fam_pass['A']} |")
    L.append(f"| B | 4.4.0 - 4.9.x | {fam_count['B']} | {fam_pass['B']} |")
    L.append(f"| C | 4.1.0 - 4.3.2 | {fam_count['C']} | {fam_pass['C']} |")
    L.append(f"| D | 4.0.0-beta - 4.0.22 | {fam_count['D']} | {fam_pass['D']} |")
    L.append(f"| Unsupported | 4.0.0 alphas | {fam_count['Unsupported']} | {fam_pass['Unsupported']} |")
    L.append(f"| **Total** | | **{len(tags)}** | **{sum(fam_pass.values())}** |")
    L.append("")
    L.append("## Stable releases")
    L.append("")
    L.append("| Tag | Date | Commit | version.json | Family | Known integration status |")
    L.append("|---|---|---|---|---|---|")
    for r in stable:
        L.append(f"| `{r['tag']}` | {r['date']} | `{r['sha']}` | {vstr(r)} | {family(r['tag'])} | {status(r)} |")
    L.append("")
    L.append(f"{len(stable)} stable tags.")
    L.append("")
    L.append("## Prereleases (alpha / beta / hotfix)")
    L.append("")
    L.append("| Tag | Date | Commit | version.json | meta | Family | Known integration status |")
    L.append("|---|---|---|---|---|---|---|")
    for r in pre:
        L.append(f"| `{r['tag']}` | {r['date']} | `{r['sha']}` | {vstr(r)} | {meta(r) or '-'} | {family(r['tag'])} | {status(r)} |")
    L.append("")
    L.append(f"{len(pre)} prerelease tags ({sum(1 for r in pre if family(r['tag']) == 'Unsupported')} alphas unsupported, "
             f"{sum(1 for r in pre if family(r['tag']) != 'Unsupported')} supported beta-era tags).")
    L.append("")
    L.append("## `dev` branch (not a release tag)")
    L.append("")
    if dev:
        r = dev[0]
        L.append(f"`dev` at `{r['sha']}` ({r['date']}) reports version.json `{vstr(r)}`")
        L.append(f"(meta `{meta(r) or 'none'}`) and belongs to Family A. It is not a release,")
        L.append("so no integration status is claimed for it.")
    else:
        L.append("No `dev` row was supplied when this file was generated.")
    L.append("")
    L.append("## Discrepancies")
    L.append("")
    L.append("Checked: tag name vs `version.json` meta, tag number vs `version.json`")
    L.append("major/minor/sub, duplicate commits, and missing version numbers in the sequence.")
    L.append("")
    L.append("### Tag name vs version.json meta")
    L.append("")
    L.extend(f"- {s}" for s in meta_vs_name) if meta_vs_name else L.append("- none")
    L.append("")
    L.append("### Tag number vs version.json major/minor/sub")
    L.append("")
    L.extend(f"- {s}" for s in num_mismatch) if num_mismatch else L.append("- none - every tag's numeric part matches its version.json.")
    L.append("")
    L.append("### Duplicate commits")
    L.append("")
    if dups:
        for s, names in dups:
            L.append(f"- `{s}` is shared by: " + ", ".join(f"`{n}`" for n in names))
    else:
        L.append("- none - every tag points at a distinct commit.")
    L.append("")
    L.append("### Missing version numbers in the sequence")
    L.append("")
    if gaps:
        L.append("- Not present as tags in the clone: " + ", ".join(gaps) + ".")
        L.append("  BACKPORT.md records that upstream has no `v4.0.1`, `v4.0.17` or `v4.6.0`")
        L.append("  tags, so these are gaps in upstream's numbering, not missing fetches.")
    else:
        L.append("- none")
    L.append("")
    L.append("## Refresh this file")
    L.append("")
    L.append("Run on the machine with the upstream clone (currently the Wyse,")
    L.append("`ssh wyse-muse`). Light git commands only.")
    L.append("")
    L.append("```bash")
    L.append("# 1. Collect the raw rows: tag | commit date | commit | version.json")
    L.append("cd ~/dev/crafty-fp")
    L.append("{")
    L.append("for t in $(git tag --list 'v4*' | sort -V); do")
    L.append("  d=$(git log -1 --format=%ad --date=short \"$t\")")
    L.append("  s=$(git rev-parse \"$t^{commit}\")")
    L.append("  v=$(git show \"$t:app/config/version.json\" 2>/dev/null | tr -d '\\n\\r ')")
    L.append("  [ -z \"$v\" ] && v=MISSING")
    L.append("  echo \"$t|$d|$s|$v\"")
    L.append("done")
    L.append("# optional: the dev branch row")
    L.append("d=$(git log -1 --format=%ad --date=short origin/dev)")
    L.append("s=$(git rev-parse origin/dev)")
    L.append("v=$(git show origin/dev:app/config/version.json 2>/dev/null | tr -d '\\n\\r ')")
    L.append("echo \"dev-branch|$d|$s|$v\"")
    L.append("} > /tmp/crafty-tags.txt")
    L.append("")
    L.append("# 2. Regenerate the document (same rules for family + BACKPORT evidence)")
    L.append("python3 docs/crafty/releases/gen_release_inventory.py \\")
    L.append("    /tmp/crafty-tags.txt docs/crafty/releases/RELEASE-INVENTORY.md")
    L.append("```")
    L.append("")
    L.append("If a new tag appears, the generator marks it `Not yet tested`: run the")
    L.append("backport probe for it first, record the result in BACKPORT.md, and only")
    L.append("then extend the evidence constants at the top of the generator.")
    L.append("")
    text = "\n".join(L)
    if len(sys.argv) > 2:
        open(sys.argv[2], "w", encoding="utf-8", newline="\n").write(text)
    else:
        print(text)


if __name__ == "__main__":
    main()
