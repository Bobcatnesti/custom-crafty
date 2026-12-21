# Crafty patch — Front Door switch (Config page)

Trial patch against **Crafty Controller 4.11.x** (baseline **4.11.2**, the
current upstream release; **4.11.1 remains trusted**), developed and
browser-verified on the isolated development instance. It applies+verifies on
every tag of family A (4.10.0–4.11.2) and was boot-smoked on v4.11.2. It adds:

- a **Front Door** switch on each Minecraft Java/Bedrock server's **Config**
  page (`panel/server_config.html`, inside the form above the Save buttons with
  no `name` attribute — saved by the existing Save submit handler via a separate
  POST after the config PATCH succeeds; if that POST fails the config stays
  saved and an alert explains the Front Door state was not saved). The switch's
  JavaScript is **served by the handler** at
  `GET /api/v2/servers/{id}/front-door/script.js` — templates carry only the
  switch HTML (~17 lines), a 4-line save hook, and a 1-line `<script src>`
  include, so a Crafty update is unlikely to conflict (minimized 2026-12-15; see
  "Re-applying after a Crafty update" below),
- a dedicated API handler `front_door.py` at
  `POST/GET /api/v2/servers/{id}/front-door/` (CONFIG permission, Minecraft
  Java/Bedrock types only, explicit audit log),
- route registration in `api_handlers.py`,
- a **Front Door Patch credits card** at the bottom of the panel Credits page
  (`panel/credits.html`, static entries for BOBCATNESTI and Muse Ember 1.1 —
  static so they render regardless of the live-fetched staff data; added
  2026-12-14 at the project owner's request).

The handler **proxies to the Rust admin API** (M7, implemented 2026-12-13): GET
calls `{FRONTDOOR_ADMIN_URL}/backends/{server_id}` and POST calls
`{FRONTDOOR_ADMIN_URL}/backends/{server_id}/enable` (3s timeout) and map the
result honestly — unreachable service → `available: false` (GET) /
`503 FRONTDOOR_UNAVAILABLE` (POST), Save shows an alert instead of pretending
success, and Cancel reverts the switch to the last loaded state. Configuration:
env `FRONTDOOR_ADMIN_URL` / `FRONTDOOR_ADMIN_TOKEN`, falling back to
`frontdoor-admin-url.txt` / `frontdoor-admin-token.txt` in Crafty's config dir —
required in Docker, where the `sudo -u crafty` launcher strips `FRONTDOOR_*` env
vars from the main process (verified live). In Docker, point the URL at
`http://host.docker.internal:<admin-port>` (compose `extra_hosts: host-gateway`)
with the Front Door process on the host; token files live in the persisted
`app/config` volume, so they survive container recreates. State truth lives in
the Rust service. See [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md) ("Crafty
UI integration") and decisions D-009/D-016/D-017 in
[docs/DECISIONS.md](../docs/DECISIONS.md).

Apply: in a Crafty 4.11.x checkout (baseline 4.11.2),
`git -C <crafty-clone> apply <abs-path-to-this-repo>/crafty-patch/front_door_config_switch.patch`,
rebuild/redeploy Crafty (template/handler changes need a Crafty restart; there
is no autoreload). Scope note: Minecraft Java and Bedrock only — this project
does not touch other game types.

## Re-applying after a Crafty update

`reapply.py` (beside this README) re-applies the patch to a Crafty checkout:

```
python3 crafty-patch/reapply.py /path/to/crafty-checkout
```

Fast path: `git apply` when it applies cleanly. Fallback: anchor-based insertion
— each snippet goes in at a unique anchor string, and `front_door.py` (a new
file, immune to update conflicts) is extracted from the `.patch` itself, so it
can never drift. Anchors must match (exactly once for the template/import
anchors; the route insertion fails on zero matches) or the script aborts loudly,
**having written nothing** on validation failure (validate-then-write; a
half-patched tree heals on re-run because each snippet is guarded by its own
marker). The script is idempotent (already-patched trees are left untouched
after full verification) and verifies markers + Python syntax afterwards. Safety
gates (2026-12-16 audit hardening): refuses trees whose
`app/config/version.json` is not in the trusted set (4.11.1 or 4.11.2; both
apply+verify, 4.11.2 boot-smoked) unless `--allow-untested` (a
missing/unparseable `version.json` warns and proceeds — fixtures only, see
INSTALL §14.2); refuses a `.patch` touching anything but the expected 4 files;
probes for the Crafty symbols the handler couples to (base-handler methods, the
`RolesController`/servers/management/server-perms controller methods,
`CONFIG`/`EnumPermissionsServer`, and the two template data keys; a missing
probe file warns and skips that file's probe) before writing. The credits card
is cosmetic — a missing credits anchor warns and skips instead of failing. Use
`--force-anchors` to exercise the fallback. `--check` runs every gate
(version/family, patch-file guard, idempotency, symbol probe) and reports what
would happen without writing anything; `--report` prints
`version-manifest.json`, the machine-readable list of supported Crafty families
(A 4.10–4.11.x git-apply, B 4.4–4.9, C 4.1–4.3, D 4.0.x; alphas unsupported)
with their recorded verification level. The version gate still trusts only
4.11.1/4.11.2 without `--allow-untested`.

## Backport probe (branch only)

This branch carries the experimental adaptations (handler shims + era anchors)
that extend this patch to older Crafty 4.x releases. Method, the 74-tag sweep
results, family ranges, adaptations and honest limits:
[BACKPORT.md](BACKPORT.md). Nothing backported is on `main`. Shared
documentation: [`docs/crafty/`](../docs/crafty/INDEX.md); branch matrix:
[`docs/crafty/BRANCH-STRATEGY.md`](../docs/crafty/BRANCH-STRATEGY.md).

**Regenerating the `.patch`:** only ever from a **clean clone of the old base**
— never from your working dev clone, whose local modifications `git diff HEAD`
would silently capture (that exact trap produced a polluted patch once). In the
clean clone: `git add -N` the new handler file, then `git diff HEAD > …patch`;
verify `--stat` shows exactly the 4 expected files before committing it here.
Full procedure: INSTALL.md §14.4.

If an anchor stops matching after a Crafty update, the tree moved — do not
guess. `docs/INSTALL.md` ("Repairing the Crafty patch after a Crafty update")
has the full diagnosis-and-repair procedure.

Auto-enroll: flipping the switch **on** for a server the Front Door has never
seen grants the automation role `COMMANDS` on it (preserving existing grants,
audit-logged) and calls the Rust admin API's auto-register with hints from the
Crafty record (name, `server_port`, and `server_dir` =
`FRONTDOOR_SERVER_DIR_PREFIX` env or `frontdoor-server-dir-prefix.txt` in the
config dir + server UUID). The Rust side allocates ports from its `[enroll]`
bases (public disjoint from the bind/local Docker-publish range) and journals
the allocated bind port into `server.properties`. Requires the role to exist
(provisioner, once per instance) and `[enroll] enabled = true` on the Rust side.

## License

This patch modifies GPL-3.0 Crafty code, so the patch — and any Crafty build
containing it — is **GPL-3.0**: distributing a patched Crafty requires GPL
compliance (include upstream's LICENSE, mark your changes, and provide
corresponding source). The Rust Front Door in the parent repository is a
separate clean-room MIT process that only interoperates with Crafty over its
HTTP API (no Crafty code copied or linked), so it remains an independent MIT
work; private, unpublished use of either triggers no obligations. Not legal
advice — see D-014 in [docs/DECISIONS.md](../docs/DECISIONS.md).
