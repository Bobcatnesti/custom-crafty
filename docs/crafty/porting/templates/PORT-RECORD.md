# Port record — <Crafty tag>

> Reusable template. Copy this file (or paste it into the PR description /
> `crafty-patch/BACKPORT.md` row) for every port. Fill every field; write "not
> run" or "unknown" instead of guessing. Companion docs:
> [../PORTING-GUIDE.md](../PORTING-GUIDE.md),
> [../PORTING-CHECKLIST.md](../PORTING-CHECKLIST.md),
> [../PATCH-CONFLICTS.md](../PATCH-CONFLICTS.md).

## Target

| Field | Value |
|---|---|
| Crafty tag | `<v4.x.y>` |
| Commit SHA | `<sha>` (`git rev-parse '<tag>^{commit}'`) |
| Date | `<yyyy-mm-dd>` |
| Porter | `<name/agent>` |
| Branch | `<branch>` |
| Family guess (A/B/C/D) | `<A/B/C/D or "unknown">` |
| Manifest range (`version-manifest.json`) | `<e.g. 4.4.0-4.9.99>` |
| Front Door commit | `<sha>` |

## Source investigation

What the target tree actually looks like (facts, not assumptions):

- `app/config/version.json`: `<major.minor.sub or missing>`
- `server_config.html` type-gate key: `<server_id.type | server_type | absent>`
- `server_config.html` server-id key:
  `<server_id.server_id | server_id.server_uuid>`
- form shape: `<AJAX save (id?) | classic POST (form id?)>`
- `api_handlers.py` logs route line: `<exact line>`
- `server_perms_controller.py` API: `<mask helpers | list helper>`
- `base_api_handler.py`: `load_and_validate` `<present | absent>`
- Other upstream changes noticed: `<...>`

Commands used to check:

```bash
grep -n "<pattern>" <file>
```

## Implementation

What was changed to make the port reproducible:

- `reapply.py` anchors: `<none | list>`
- `reapply.py` snippet selection:
  `<none | switch_html_for | script_include_for | ...>`
- `reapply.py` route handling: `<exact line | pattern fallback>`
- `reapply.py` probes: `<none | era-conditional ...>`
- Handler shims in `front_door.py`:
  `<none | _fd_parse_body | list-perms auth | ...>`
- `.patch` regenerated?
  `<no | yes, from clean clone of <tag>, --stat = 4 files>`

## Feature parity

Tick what exists and is reachable on this target:

- [ ] Front Door switch HTML on Java/Bedrock Config page
- [ ] Save hook (AJAX) or legacy submit interceptor (classic form)
- [ ] `script.js` include with the era-correct server-id key
- [ ] `front-door/script.js` route (before the generic route)
- [ ] `front-door/` generic route
- [ ] Handler: JSON body parse/validate
- [ ] Handler: CONFIG authorization
- [ ] Handler: Minecraft-type enforcement
- [ ] Handler: audit log entries
- [ ] Credits card (cosmetic; may be skipped with a warning)
- [ ] Enroll on flip-on / disable on flip-off (live check only)

Notes on any deviation: `<...>`

## Testing

| Check | Command | Result |
|---|---|---|
| Version gate | target listed in `version-manifest.json` `trusted_versions`, or `--allow-untested` deliberate | `<trusted / override recorded>` |
| Apply | `python3 crafty-patch/reapply.py <tree> --allow-untested` | `<rc=0, mode>` |
| Anchor fallback | `... --force-anchors` | `<rc=0 / n/a>` |
| Byte-identical | `diff -ru <repaired> <anchor-run>` | `<identical / n/a>` |
| Syntax | `python3 -m py_compile <two files>` | `<ok>` |
| Boot smoke | `<exact image/container command>` | `<PASS/FAIL/not run>` |
| INSTALL §14.6 | see checklist | `<PASS/FAIL/PARTIAL/not run>` |

Raw output (trimmed):

```text
<reapply output with exit code>
```

## Results

- Status: `<PASS | PARTIAL | FAIL | UNSUPPORTED>`
- Evidence level: `<applied+verified | boot smoke | live §14.6 PASS>`
- Honest limits: `<what was not verified, e.g. full enroll/login flow>`
- Versions proven by this record: `<exact tag only>`

## Maintenance

- Re-check when: `<upstream template/permission/base-handler changes>`
- Related records: `<other tags in the same band>`
- Manifest/docs: `crafty-patch/version-manifest.json` updated if the verified
  range changed; `docs/crafty/BRANCH-STRATEGY.md` matrix updated if branch
  status changed
- Follow-up: `<issue/PR/none>`
