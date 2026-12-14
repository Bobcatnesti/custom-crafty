# UPDATING — for the next agent: when Crafty (or Minecraft) changes and this breaks

**Audience:** a future AI agent or developer picking this project up cold, possibly after an
upstream Crafty update. Read [README.md](../README.md) → [docs/ARCHITECTURE.md](ARCHITECTURE.md) → [docs/CRAFTY-API.md](CRAFTY-API.md) first.
This file is the repair manual. Worked examples and exact procedures, not theory.

## 0. Golden rules
1. **Never trust the official OpenAPI spec alone.** It is incomplete (no API-key endpoints, no
   `/servers/status/`, wrong create status code, a wrong GET-server schema — register in
   [docs/CRAFTY-API.md](CRAFTY-API.md)). Authority order: **live instance behaviour → pinned source → spec**.
2. **Never report compatibility from mocks or source reading.** Compatibility means tested
   against the real pinned Crafty (and, for protocol work, a real Minecraft server).
3. **Record every significant change as a new D-entry** in [docs/DECISIONS.md](DECISIONS.md) (date, problem,
   options, chosen, why, tradeoffs, revisit trigger). Do not silently rewrite history — append.
4. **Credentials never enter the repo or chat logs.** Tokens/passwords live only on the dev
   machine in `0600` files (see [ENVIRONMENT.md](ENVIRONMENT.md)). If you must use one, use it inside a script
   running on that machine and print only statuses/lengths, never values.
5. Finish with the audit sequence: dynamic search → static search → cross-verify → only then
   commit/push. A green build alone proves nothing (see the verification hierarchy in [WIKI-RESEARCH.md](WIKI-RESEARCH.md)).

## 1. Symptom → likely cause → first check
| Symptom | Likely cause | First check |
|---|---|---|
| Front Door gets `403 NOT_AUTHORIZED` on every Crafty action | Key/user/role provisioning drift (upstream auth change, or admin-owned key seeing zero servers) | `GET /servers/` with the fd key: empty list ⇒ authorized-servers/role problem, not the action. Re-verify §3 |
| `start_server` returns 200 but backend never comes up | Action enum/dispatch changed upstream, or server crash-looping | Crafty server `latest.log` in its server dir; `GET /servers/status/`; compare action handling in new `tasks.py` |
| Backend never spawns at all (no `logs/` dir, no Java process, Crafty logs only "Launching Server") | `eula.txt` first line is not exactly `eula=true`: Crafty compares `readline().lower()` **unstripped** against `"eula=true"`, so a trailing newline/CR silently refuses the start (only a browser bootbox to the clicked user) — verified live 2026-12-13 on `test_by_user` | `od -c eula.txt`; rewrite as exactly `eula=true` with **no trailing newline** (Crafty's own format, 9 bytes) |
| Config-page Front Door switch missing after upgrade | Our patch was overwritten by a fresh Crafty image | Reapply patch (§4); check `grep front_door` in the deployed Crafty tree |
| Switch visible but always “unavailable” | Rust Front Door service down/wrong URL, or handler proxy config missing | Front Door process logs; `GET …/front-door/` with admin session (expect `available:false` only pre-service) |
| Players connect but hang/fail in login or Configuration | Minecraft protocol/packet-ID change in a new MC version | §5 (jar data reports are authoritative per version) |
| Status ping to sleeping backend fails/times out | Backend port/bind changed, or **Crafty stats lag** (status endpoint caches on its polling cadence — wait ~30 s and probe the MC port directly) | Raw status probe to `127.0.0.1:<local_port>` |
| Everything worked, then Crafty restarted and our patch vanished | Patch lived in the container layer only | §4 reapply; for durable deployment rebuild the image from patched source |

Known non-bugs that look like bugs (verified live, see [CRAFTY-API.md](CRAFTY-API.md)): admin-owned scoped keys
see zero servers; `api_keys.name` globally unique (duplicate → HTTP 500); role names lowercased;
`GET /crafty/config/` and `…/servers_dir/` return the *roles* list (upstream copy-paste bug);
`PATCH servers_dir` raises `NotImplementedError` in Docker; stopped servers report
`version:"False"`/`max:0` in `/servers/status/`; permission endpoint for the fd user returns 403
by design of its handler — server permissions come from role masks, not that endpoint.

## 2. Re-verify after a Crafty update (checklist)
1. Note the new version/tag + commit. Update the pin **deliberately** (new D-entry):
   images are `registry.gitlab.com/crafty-controller/crafty-4:<tag-without-v>@sha256:<digest>`
   (tags have **no** `v` prefix). Clone that tag shallow next to the old source clone.
2. Diff the API surface: compare `app/classes/web/routes/api/api_handlers.py` (+ metrics handlers)
   route tuples and the handler classes' HTTP methods between old and new tags.
   Download the new `openapi-spec.yml` from the docs site and diff path lists.
   Anything in our required list ([docs/CRAFTY-API.md](CRAFTY-API.md) §Required) that moved/changed = investigate before coding.
3. Diff the specific behaviours we depend on: `action.py` authz/AUDIT + `tasks.py` action dispatch,
   `base_handler.py` token parsing + `effective_superuser`, `server_perms_controller` mask AND-ing,
   key endpoints in `users/user/api.py`, role/user creation schemas. These have all bitten us once.
4. Spin the **new** version as another isolated instance (own compose project/dir/ports — never
   overwrite the known-good one's data blindly; back up `data/config/db` first). Point a scratch
   Front Door config at it.
5. Re-run the G-C1 lifecycle proof on the new instance: login → list → status → start via scoped
   key → raw Minecraft status probe (version/protocol) → wrong-permission key 403 → stop →
   audit trail; then the same start/stop **from the Crafty UI in a browser**, comparing UI vs API.
6. Update [docs/CRAFTY-API.md](CRAFTY-API.md) (verification dates/labels per endpoint), [docs/ENVIRONMENT.md](ENVIRONMENT.md)
   (image digest, ports, caps), and this file if procedures changed. Commit per milestone.

## 3. Rebuilding the automation identity (when auth breaks)
Shortcut: `tools/provision-frontdoor-user.py` in this repo does steps 1–4 idempotently
(`--check` verifies role coverage, user/key existence and scoped-key shape only — step 5's
live-action checks remain manual; an existing token file must match the current key unless
`--overwrite-token` is passed). Manual sequence below works on v4.11.1; re-verify after updates.
In order (admin **session** for steps 1–4; step 4 retrieval also works with an fd session):
1. `POST /api/v2/roles/` `{name, servers:[{server_id, permissions:"10000000"}], manager:null, mfa_required:false}`
   (mask bit 0 = `COMMANDS`; add bits per EnumPermissionsServer order in [CRAFTY-API.md](CRAFTY-API.md)).
2. `POST /api/v2/users/` `{username:"frontdoor", password:<generated, stored 0600 on host>,
   email:…, enabled:true, roles:[<role_id as number>]}` (role ids as **numbers**, strings are rejected).
3. Mint the key: `PATCH /api/v2/users/{fd_uid}/key/` `{name:<unique>, server_permissions_mask:"10000000",
   crafty_permissions_mask:"000", full_access:false}` — do this with the **admin session** (fd-session
   minting once 403'd; name must be globally unique or Crafty 500s).
4. Read the bearer once: `GET /api/v2/users/{fd_uid}/key/{key_id}/` (admin or fd session), store `0600`.
5. Verify: key `GET /servers/` lists exactly the intended servers; `GET /servers/status/` works;
   a TERMINAL-only second key must 403 on `stop_server`. Delete any admin-owned test keys.
6. Enrolling another backend later = `PATCH /roles/{id}` adding `{server_id, permissions}` — no new key.

## 4. Reapplying / rebasing the Crafty Config-switch patch
Our patch ([crafty-patch/front_door_config_switch.patch](../crafty-patch/front_door_config_switch.patch), 4 files) will conflict eventually —
that is expected. Files: new `…/servers/server/front_door.py`, route+import in
`api_handlers.py`, switch block + JS in `templates/panel/server_config.html` (inside the form, above the Save buttons — D-013),
and a static Front Door Patch credits card at the bottom of `templates/panel/credits.html`.
1. In a fresh clone of the new Crafty tag: `git -C <crafty-clone> apply <abs-path-to-this-repo>/crafty-patch/front_door_config_switch.patch`
   (the patch lives in *this* repo, not in the Crafty clone — a bare relative path fails there).
2. Resolve conflicts **by intent**, not by picking sides blindly: keep upstream changes, re-insert
   (a) the `front_door` import + route tuple, (b) the switch block inside the config form above Save
   gated to `minecraft-java`/`minecraft-bedrock`, (c) the JS fetch handlers. The handler file
   itself is new — it should apply cleanly unless upstream added a same-named file.
3. Preserve the invariants: CONFIG permission gate, authorized-server check, Minecraft-type check,
   explicit audit log, **no new permission enum bit**, no DB field, no action-string toggle
   (unknown actions fall through to the server console — verified upstream behaviour).
4. Until the M7 handler proxy lands the handler must keep returning `available:false` /
   `FRONTDOOR_UNAVAILABLE` — never fake success (the Rust admin API itself exists since M5).
   The proxy calls it with a short timeout and returns clean JSON errors (see [ARCHITECTURE.md](ARCHITECTURE.md) UI section).
5. Rebuild/redeploy the isolated instance from the patched source (or apply into the running
   container for a smoke test: file edits survive `docker restart`, **not** recreate/rebuild —
   rebuild the image for anything durable), restart Crafty (`autoreload=False`), then browser-test:
   Config page shows the switch only on Minecraft servers; Save → unavailable alert (config
   saved, Front Door state not saved) and Cancel reverts the controls;
   admin audit entry appears. Refresh `crafty-patch/*.patch` from the new source diff:
   `git add -N` the new handler file first (plain `git diff` omits untracked files and would
   silently drop `front_door.py`), then `git diff > …patch` and verify the new-file diff is
   present; update its README (version, files, apply steps).

## 5. When Minecraft changes (new version support)
Order of evidence (never copy packet IDs across versions — 776 Transfer=11 vs 777 Transfer=12):
1. Vanilla server jar `version.json` (protocol + Java version) from piston-meta/piston-data.
2. **Data-generation packet report from that version's jar**:
   run `net.minecraft.data.Main --reports` (bundler jar: extract `META-INF/versions/<ver>/server-<ver>.jar`
   + libraries, classpath them, `java -Xmx1G -cp … net.minecraft.data.Main --reports --output ...`)
   → `reports/packets.json` gives exact per-state/direction IDs. Also parse packet class fields
   from the jar when a field layout is in doubt (e.g. Login Success `sessionId` exists in 26.2).
3. Wiki (offline ZIM via [references/minecraft-wiki/scripts/wiki.py](../references/minecraft-wiki/scripts/wiki.py)) for field formats/history —
   remember its Packets article documents only the *current stable* protocol.
4. PrismarineJS `minecraft-data` as secondary reference (may lag new versions entirely).
5. Real client/server test (fake-client harness in the audit trail, then a real launcher client
   when a human can click) before labelling any version TESTED in the compatibility table.
New-version work lands as: protocol table entry → unit tests → E2E vs that version's real server
(sequential on the dev box; RAM measured, mock-scale labelled as mock) → docs table update → commit.

## 6. Dev-environment essentials (full detail in [ENVIRONMENT.md](ENVIRONMENT.md))
- Windows = source/Git/docs. Wyse (`ssh wyse-muse`, `bobcat`, key auth, **no passwordless sudo**
  except the reboot-only rule in `/etc/sudoers.d/muse-reboot`) = Linux builds/tests/integration.
  Sync source with `scp -r src tests tools Cargo.toml Cargo.lock examples → ~/dev/custom-crafty/`, then
  `. $HOME/.cargo/env; cd ~/dev/custom-crafty && cargo test`. `/tmp` on the Wyse is wiped on reboot — verification scripts
  kept only there are gone after a reboot; regenerate them from the procedures in [CRAFTY-API.md](CRAFTY-API.md)
  (the committed `tests/` drills self-generate their configs; `tests/e2e-run.sh` auto-generates its default
  GC1 config from `tests/frontdoor-e2e.toml`).
- Isolated Crafty: `~/dev/crafty4-isolated/` (compose, LAN bind `192.168.1.244:8444`, 2 GiB cap,
  `restart:"no"` — manually `docker compose up -d` after any reboot). Trial patch lives in its
  container layer (lost on recreate; reapply per §4). Browser access: SSH tunnel
  `localhost:8444 → LAN bind` + the instance cert in the Windows *user* Root store.
- Production containers/Caddy/cloudflared: stopped-state is deliberate dev prep (see [ENVIRONMENT.md](ENVIRONMENT.md)
  restart commands). Enabled services (Caddy/cloudflared) return on reboot — re-stop if needed.
- Real Minecraft servers: **sequential only** on this 3.3 GiB box; record measured RAM/CPU, never estimates.

## 7. Before you push anything
Run the audit sequence from the task spec: dynamic search (run it, break it, fix it, regression-test,
repeat) → static line-by-line search → cross-verify dynamic after static fixes → only then review the
full diff (no secrets/binaries/unrelated files), final build+tests, commit, push (no force-push).
Use read-only sub-agents for the dynamic/static sweeps if available; validate their findings yourself
before acting. “Tests pass” is not “bug-free” — say what was and wasn't tested, honestly.
