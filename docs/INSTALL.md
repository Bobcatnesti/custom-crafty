# Front Door — Install & Operations Guide

Front Door is a small Rust service that sits in front of Minecraft servers
managed by [Crafty Controller](https://craftycontrol.com). Players connect to
Front Door instead of directly to the Minecraft server:

- Server asleep → Front Door shows a **"☾ Sleeping"** entry in the server list
  (the backend's own last-known status, faithfully reproduced) and **wakes the
  server via Crafty** when a player joins.
- The player is held on the login/config screen with keep-alives while the
  backend starts, then **transferred** (modern eras) or relayed straight
  through (pre-transfer eras) into the real server.
- When nobody has played for the configured idle timeout, Front Door asks
  Crafty to **stop the server** again.
- A Crafty **Config-page switch** enrolls servers automatically: flip it
  on and Front Door allocates ports, starts listening, and manages the
  server's lifecycle. State truth always lives in Front Door (`frontdoor.toml`
  + the JSON state file), never in Crafty.

This guide covers building, deploying (both supported shapes), the Crafty
patch, day-to-day operations, troubleshooting, and — in depth — how to repair
the Crafty patch after a Crafty update breaks it.

> **Finish-line document.** If you only read one file before deploying, read
> §2 (deployment shapes) and §8 (ports). If Crafty updates break the patch,
> go straight to §12.

---

## 1. What you need

| Component | Requirement |
|---|---|
| Crafty Controller | 4.x (patch verified live on **4.11.1**, commit `c5c08eff`). Minecraft Java + Bedrock servers only. |
| Rust toolchain | stable via rustup (user-local install is fine, no admin rights needed). `cargo` must be on your PATH for the build machine only. |
| A JDK per Minecraft era | Only needed if Crafty runs servers on the host without its own JVMs. The official Crafty Docker image bundles JDK 8/11/17/21/25 — nothing extra to install for the Docker shape. |
| OS | Linux x86_64 recommended (the documented Docker shape). The Rust binary also builds/runs on Windows/macOS for same-host loopback deployments and tests. |

Front Door itself has **no runtime dependencies** beyond the single binary,
its TOML config, the JSON state file, and `profiles.json`.

## 2. Deployment shapes

Front Door always runs as a **separate host process next to Crafty** — never
inside the Crafty container (its wake/stop calls go through the Crafty HTTP
API; the container's `sudo -u crafty` launcher strips environment variables,
which is why configuration reaches the patch through files — see §5).

### 2a. Docker Crafty (recommended, the tested shape)

```
players ──► Front Door (host process) ──► 127.0.0.1:<published port> ──► Crafty container ──► Minecraft server
                ▲                                    (docker-proxy)          │
                └──────────── Crafty HTTP API (scoped token) ◄───────────────┘
```

- Minecraft servers bind **loopback/container ports only**; docker-proxy
  publishes a port range (the reference compose publishes `25600-25699`).
  Front Door's public listeners must bind **outside** that range.
- Crafty reaches Front Door's admin API at `http://host.docker.internal:<port>`
  — your compose needs `extra_hosts: ["host.docker.internal:host-gateway"]`
  (examples below).
- Token/URL files live in Crafty's persisted `app/config` volume (§5), so
  they survive container recreates. The patch files themselves live in the
  container layer — §12 covers re-applying them after recreates/updates.

### 2b. Same-host (Crafty on bare metal, loopback backends)

Crafty launches Minecraft on the host; servers bind `127.0.0.1`. Front Door
runs beside it, backends use `loopback_bind = true` (the default), and ports
are allocated from disjoint public/local ranges (§7). Simpler networking,
same patch and enrollment flow.

## 3. Build Front Door

```bash
git clone https://github.com/Bobcatnesti/custom-crafty.git
cd custom-crafty
cargo build --release
# binary: target/release/frontdoor
```

If `cargo` is missing, install rustup user-local (no sudo):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
export PATH="$HOME/.cargo/bin:$PATH"
```

(Windows: use the rustup installer from <https://rustup.rs>; the same-host
shape works, Docker does not.)

Sanity checks before first deploy:

```bash
cargo test            # 70 unit tests, all must pass
cargo clippy --all-targets
```

## 4. Apply the Crafty patch

The patch adds the Config-page Front Door switch, its API handler, and a
credits card. It is deliberately minimal — templates carry ~22 added lines on
the config page (the switch JavaScript is served by the handler itself), so
Crafty updates rarely conflict. Full rationale: `crafty-patch/README.md`.

```bash
# In a pristine Crafty 4.11.1 checkout:
git -C <crafty-clone> apply /abs/path/to/custom-crafty/crafty-patch/front_door_config_switch.patch
```

Or use the reapply script (§12), which does the same thing with an
anchor-based fallback:

```bash
python3 crafty-patch/reapply.py /path/to/crafty-checkout
```

Then rebuild/redeploy Crafty (template/handler changes need a Crafty
**restart**; there is no autoreload). For the Docker shape used during
development, copying the four patched files into the container and restarting
it is equivalent:

```bash
docker cp <clone>/app/classes/web/routes/api/servers/server/front_door.py \
  crafty:/crafty/app/classes/web/routes/api/servers/server/front_door.py
docker cp <clone>/app/classes/web/routes/api/api_handlers.py \
  crafty:/crafty/app/classes/web/routes/api/api_handlers.py
docker cp <clone>/app/frontend/templates/panel/server_config.html \
  crafty:/crafty/app/frontend/templates/panel/server_config.html
docker cp <clone>/app/frontend/templates/panel/credits.html \
  crafty:/crafty/app/frontend/templates/panel/credits.html
docker restart crafty
```

## 5. Provision Crafty access (one-time)

Front Door needs a **scoped** Crafty API key limited to lifecycle actions on
enrolled servers — never the admin password.

1. In Crafty, create a user (convention: `frontdoor`) and an API key for it,
   or use the bundled provisioner (recommended; idempotent):

   ```bash
   python3 tools/provision-frontdoor-user.py \
     --base-url https://<crafty-host>:8444 --insecure \
     --admin-creds-file /path/to/default-creds.txt \
     --server-id <crafty-server-uuid> \
     --key-name frontdoor \
     --token-out /path/to/frontdoor-token.txt
   ```

   The provisioner creates/merges the automation role grant per server and
   writes the token to a **0600** file. Front Door refuses token files that
   are group/world-readable or shorter than 8 characters.

2. Point the patch at Front Door's admin API. In Docker the launcher strips
   `FRONTDOOR_*` env vars, so use the config-dir files (persisted volume):

   ```
   /crafty/app/config/frontdoor-admin-url.txt      → http://host.docker.internal:26565
   /crafty/app/config/frontdoor-admin-token.txt    → the admin bearer token (0600)
   /crafty/app/config/frontdoor-server-dir-prefix.txt → host-side servers-dir prefix
   ```

   (Same-host installs may use env vars `FRONTDOOR_ADMIN_URL`,
   `FRONTDOOR_ADMIN_TOKEN`, `FRONTDOOR_SERVER_DIR_PREFIX` instead.)

3. Front Door reads its own Crafty token from `token_file` in
   `frontdoor.toml` (§6) — the same 0600 file.

## 6. `frontdoor.toml` reference

Minimal same-host example (one backend — usually you enroll via the switch
instead of hand-writing backends; see §7):

```toml
state_file = "/var/lib/frontdoor/state.json"
profiles_file = "/opt/frontdoor/profiles.json"   # ship the repo's profiles.json

[crafty]
base_url = "https://192.168.1.244:8444"
token_file = "/etc/frontdoor/crafty-token.txt"
allow_insecure_tls = false   # true only for dev instances with self-signed certs

[limits]
max_total_connections = 100
max_waiting_per_backend = 10

[admin]
bind = "127.0.0.1"           # loopback only (host.docker.internal reaches it in Docker shape via gateway)
port = 26565
token_file = "/etc/frontdoor/admin-token.txt"

[enroll]
enabled = true               # required for Config-page switch auto-enroll
transfer_host = "192.168.1.10"  # host/IP players use in Transfer packets
loopback_bind = false        # false = Docker shape (allocate bind port), true = same-host
port_mode = "allocate"       # "allocate" (FD picks ports) or "crafty" (Crafty record port is truth)

[[backends]]
id = "my-server"
name = "My Server"
crafty_server_id = "<crafty-uuid>"
public_port = 25565
local_port = 25566
transfer_host = "192.168.1.10"
server_dir = "/path/to/crafty/data/servers/<crafty-uuid>"
loopback_bind = false
max_players = 20
wake_timeout_secs = 240
idle_timeout_secs = 300
auto_shutdown = true
```

Key semantics:

- **`state_file`** — JSON registry of admin-enrolled backends. Back it up;
  TOML `[[backends]]` are seeds reconciled into it at startup.
- **`profiles_file`** — packet IDs/era flags per Minecraft protocol
  (data, not code). Missing rows are auto-created from backend status pings
  and marked `auto_generated` — verify/correct them with
  `tools/extract_profile.py` before trusting exotic versions (§10).
- **`[admin]`** — loopback admin API used by the Crafty patch. Token file is
  required for any bind and must be 0600, ≥8 chars. Omit `bind` to disable.
- **`[enroll]`** — auto-enroll requires `enabled = true`. Port modes:
  - `allocate`: Front Door allocates disjoint public/bind ports from the
    `[enroll]` bases and journals the bind port into `server.properties`;
    the Crafty record port is synced to the allocated bind port.
  - `crafty`: the Crafty record port is authoritative (bind = public =
    record port, requires `public_bind` on a specific non-loopback IP);
    Front Door only wakes/stops. Use when your compose already publishes
    per-server ports deliberately.
- **Per-backend** `wake_timeout_secs` (how long a held player waits),
  `idle_timeout_secs` + `auto_shutdown` (idle-stop policy, also switchable
  from the Config page — UI minutes ↔ Rust seconds internally).
- **Bedrock backends** add `public_udp_port` / `local_udp_port` (same number
  serves RakNet UDP and NetherNet TCP signaling). See `docs/ARCHITECTURE.md`
  for the dual-transport details.

Run it:

```bash
frontdoor --config /etc/frontdoor/frontdoor.toml
# logs go to stdout/stderr; use systemd/journald or your supervisor of choice
```

## 7. Ports & firewall

| Listener | Default | Notes |
|---|---|---|
| Player-facing TCP per backend | allocated (≥26000s in examples) | Must **never** collide with the Docker publish range (`25600-25699` in the reference compose) — docker-proxy holds those host ports. |
| Backend local TCP | loopback / published range | Inside Crafty container or host loopback only. Never bind `0.0.0.0` publicly. |
| Bedrock UDP per backend | allocated | Same number also used for NetherNet TCP signaling. |
| Admin API | `127.0.0.1:26565` | Loopback only. In Docker shape the container reaches it via `host.docker.internal` — firewall the host gateway accordingly; never expose publicly. |
| Crafty API | your Crafty bind | **Never public.** Front Door reaches it over LAN/localhost with the scoped token. |

Startup validates port disjointness and fails loudly on conflicts
(`PORT_IN_USE` surfaces in the admin status, logs, and the Crafty panel).

## 8. Enrolling a server (day-one walkthrough)

1. Start Front Door with `[enroll] enabled = true`.
2. Open the server's **Config** page in Crafty → flip **Front Door** on
   (the switch only renders for Minecraft Java/Bedrock servers, and saving
   requires the CONFIG permission).
3. On first enable Front Door auto-enrolls: grants its automation role
   `COMMANDS` on that server (existing grants preserved, audit-logged),
   allocates ports, journals `server.properties`, and starts listening.
   Disabling reverts `server.properties` from the journal.
4. Test: ping the public port in your server list — asleep servers show the
   sleeping entry; join → server wakes, you are held briefly, then dropped
   into the world. Leave → after the idle timeout the server stops itself.

Manual enrollment (API, for scripting):

```bash
curl -H "Authorization: Bearer $(cat admin-token.txt)" \
  -H 'Content-Type: application/json' \
  -d '{"crafty_server_id":"<uuid>","name":"My Server","server_dir":"/path/servers/<uuid>","enabled":true}' \
  http://127.0.0.1:26565/backends/auto-register
```

## 9. Operations

- **Logs**: Front Door logs to stdout (INFO/WARN/ERROR). Wake, hold, transfer
  and idle-stop decisions are all logged with the backend id. Crafty-side
  actions appear in Crafty's audit log.
- **State files**: `state.json` (registry), `<id>-properties-journal.json`
  (journaled `server.properties` edits, next to the state file),
  `<id>-last-seen.json` (sleeping-status cache). Back up the state directory.
- **`server.properties` journaling**: enabling a backend rewrites `server-ip`
  / `server-port` / `accepts-transfers` to Front Door's values and journals
  the originals; disabling restores them. If Front Door crashes mid-disable,
  startup reconciliation restores automatically. Never hand-edit those keys
  while a backend is enrolled — change them through the switch instead.
- **Unregistering**: `DELETE /backends/{id}` (admin API) or remove from TOML
  and restart. TOML-managed backends cannot be unregistered via API (by
  design — startup would resurrect them).
- **Upgrading Front Door**: rebuild, replace the binary, restart. State and
  journals are forward-compatible; `profiles.json` rows are additive.

## 10. Minecraft versions & profiles

- Supported/tested set: see the verified table in `docs/ARCHITECTURE.md`
  (all 51 Java protocol representatives 47–778 live-verified through real
  Crafty with a bot player; Bedrock RakNet-era tested, NetherNet-era status
  tested with reply relay — full NetherNet sessions need a real signed-in
  Bedrock client, §14).
- Front Door learns a backend's protocol from its own status ping. A missing
  `profiles.json` row is auto-created (`auto_generated: true`) — treat those
  as **candidates**: correct them from the version's jar data report with
  `tools/extract_profile.py`, live-test, then the row is trustworthy.
- **Never guess packet IDs.** IDs differ per version; sources in order:
  jar data report → minecraft-data → wiki (which documents only the newest
  protocol). See `docs/UPDATING.md`.

## 11. Troubleshooting

| Symptom | Likely cause / fix |
|---|---|
| Panel switch shows "Unavailable" | Front Door admin API unreachable from Crafty: check `frontdoor-admin-url.txt` (Docker: `host.docker.internal:<port>` + compose `extra_hosts`), token file present/0600, FD running. |
| Switch flips but server never enrolls | `[enroll] enabled` false, automation role missing (run the provisioner once), or `server_dir` prefix wrong (auto-register needs the host-side servers path). Check Crafty audit log + FD logs. |
| `FRONTDOOR_PORT_IN_USE` in panel | Another process owns the allocated/record port. Free it or change the allocation. FD refuses to relay (wrong-server guardrail) — this is protective, not a bug. |
| Players hang in "logging in…" then drop | Backend failed to start: check Crafty console for the server; verify JDK selection matches the Minecraft version (`java_selection`); check FD wake timeout vs slow first boot (world generation). |
| Server never idle-stops | `auto_shutdown` off (Config page switch), or players still connected. Check `idle_timeout_secs` (UI shows minutes). |
| Sleeping entry shows wrong name/version | Stale last-seen cache from a previous jar in that dir; start the backend once so FD refreshes discovery, or delete `<id>-last-seen.json` while stopped. |
| Crafty wedged (start issued, nothing launches) | Known Crafty command-consumer flake. Restart the Crafty container (`docker restart <crafty>`); patch files in the container layer survive, data volume untouched. The test runner does this automatically on retry. |
| TLS errors to Crafty API | `allow_insecure_tls` is dev-only. For production, use a cert Crafty trusts (public CA or your internal CA in the system store) and leave verification on. |

## 12. Repairing the Crafty patch after a Crafty update

The patch is small by design, but a Crafty update can still move lines.
Work through this section in order; stop at the first step that succeeds.

### 12.1 Symptoms

- `git apply` rejects one or more hunks, or
- the Config page renders without the Front Door switch, or
- `/api/v2/servers/{id}/front-door/` returns 404, or
- `frontdoor/script.js` fails to load (switch stuck on "Loading…").

### 12.2 Fast path: `reapply.py`

```bash
python3 crafty-patch/reapply.py /path/to/crafty-checkout
```

- First tries `git apply` (clean on the pinned base and near versions).
- Falls back to **anchor mode**: the new-file handler
  (`front_door.py`, update-proof) is extracted from the `.patch` itself;
  the small template/handler snippets are inserted at unique anchor
  strings. Any anchor matching ≠1 time aborts that file loudly — fix the
  anchor (12.3), never guess-insert.
- Idempotent: already-patched trees are detected by markers and left alone.
- Verifies markers afterwards and byte-compiles both Python files.

### 12.3 Anchor map (current, Crafty 4.11.1 pristine)

| File | Insertion | Anchor (must match exactly once) |
|---|---|---|
| `app/frontend/templates/panel/server_config.html` | Switch HTML (before Save buttons) | `                  </div>\n                  <div class="text-center">` |
| same | Save hook (inside submit handler) | `      if (responseData.status === "ok") {\n` |
| same | `<script src="…/front-door/script.js">` | `</script>\n\n{% end %}` (end of the `js` block) |
| `app/frontend/templates/panel/credits.html` | Credits card | `  </div>\n</div>\n<!-- content-wrapper ends -->` |
| `app/classes/web/routes/api/api_handlers.py` | Import + route tuples | stdin-import line; route tuples inserted before the `…/logs/?` tuple |
| `app/classes/web/routes/api/servers/server/front_door.py` | whole new file | extracted from the `.patch` — no anchor needed |

If an anchor moved, find the same logical spot in the new template
(search for the surrounding UI text, e.g. `text-center` Save button,
`content-wrapper ends`), update the anchor string in **both**
`crafty-patch/reapply.py` and this table, and re-run.

### 12.4 Manual repair (when anchors moved semantically)

1. Create a pristine worktree of the new Crafty version B:
   `git -C <clone> worktree add /tmp/crafty-vB <tag-B>`.
2. Try `git apply` there; for each reject, open the `.rej` file and apply
   the change by hand at the equivalent location (the hunks are small: a
   switch block, a 3-line save hook, a 1-line script include, route
   registration, credits card).
3. `python3 -m py_compile` the two Python files.
4. Boot Crafty from that tree (or copy the four files into a test
   container) and run the verification checklist (12.6).
5. Regenerate the shipped patch **from a clean clone of the old base**:
   apply your repaired files there, then
   `git -C <old-base-clone> diff HEAD > crafty-patch/front_door_config_switch.patch`.
   ⚠ Use `git diff HEAD`, not `git diff` — if the old patch was staged in
   the clone index, plain `git diff` produces only the incremental delta
   (this exact trap bit us once; the changeset must show 4 files,
   ~22 added template lines on `server_config.html`).
6. Verify the regenerated patch on a pristine worktree of the **old**
   base too (`git apply --check` + apply + `py_compile`), then update the
   anchor table above and the snippets in `reapply.py` if locations
   changed. Re-run `reapply.py --force-anchors` on a pristine tree and
   diff the result against your repaired tree — it must be byte-identical.

### 12.5 Redeploy

Copy the four files into the Crafty container/image and restart Crafty
(no autoreload). In Docker dev setups:

```bash
docker cp <clone>/app/classes/web/routes/api/servers/server/front_door.py crafty:/crafty/app/classes/web/routes/api/servers/server/front_door.py
docker cp <clone>/app/classes/web/routes/api/api_handlers.py             crafty:/crafty/app/classes/web/routes/api/api_handlers.py
docker cp <clone>/app/frontend/templates/panel/server_config.html        crafty:/crafty/app/frontend/templates/panel/server_config.html
docker cp <clone>/app/frontend/templates/panel/credits.html              crafty:/crafty/app/frontend/templates/panel/credits.html
docker restart crafty
```

### 12.6 Verification checklist (all must pass)

- [ ] `GET /api/v2/servers/{id}/front-door/script.js` → 200, JavaScript containing `__fdSave`.
- [ ] `GET /api/v2/servers/{id}/front-door/` → 200 JSON state (`available` honest about FD reachability).
- [ ] Server Config page renders the Front Door switch, auto-shutdown
      switch, and idle-minutes input; status line leaves "Loading…".
- [ ] Flip on a throwaway server → auto-enroll logs in both Crafty audit
      log and Front Door; ports allocated; `server.properties` journaled.
- [ ] Flip off → properties restored, listener stops.
- [ ] Credits page shows the Front Door Patch card.

### 12.7 Rollback

Remove the four patched files (restore pristine copies from the Crafty
tag), restart Crafty. Front Door itself is unaffected — enrolled backends
keep working via `frontdoor.toml`/state (the switch just disappears);
re-apply when ready. To fully unenroll a server, flip the switch off
first (restores `server.properties`), then stop Front Door.

## 13. Testing & development

```bash
cargo test && cargo clippy --all-targets   # unit suite (no server needed)
```

Live verification uses the bot sweep (`tools/crafty_bot_run.py` — creates a
real Crafty server per Minecraft version, drives a bot player through Front
Door, asserts idle-stop; servers are **kept stopped for reuse**, `--purge`
deletes). Grammars/recipes: `docs/SMALL-MODEL-GUIDE.md`. The one-server-at-a-time
RAM rule on small hosts is handled by the runner's heap-budget scheduler
(`--parallel N`); never point it at a production Crafty.

## 14. Known limitations

- **NetherNet (26.50+) full sessions**: signaling/status relay is live and
  transparent, but a complete WebRTC session requires a real signed-in
  Bedrock client (BDS gates fake-client SDP with a `37` response pending
  Mojang identity / service registration). Front Door relays faithfully;
  real clients work. RakNet-era Bedrock is fully tested incl. live login
  packet dispatch through the proxy.
- **Java online-mode on 26.4 (protocol 778)**: the new options-carrying
  login packets are not yet supported on the fabricated path; offline-mode
  servers are unaffected.
- **Legacy 0xFE server-list ping** (pre-1.7 clients): not answered
  (below the supported floor of 1.8.9).
- **Bedrock IPv6** backends: RakNet address encoding follows the IPv4 fork
  format; IPv6 binds are untested.
- **Pre-1.20.5 jar reports**: some profile rows rely on minecraft-data
  (exact/sibling) rather than jar reports; all 51 representative protocols
  are nonetheless live-verified end-to-end (see `docs/ARCHITECTURE.md`).

## 15. Security notes

- Admin API binds loopback by default; token file 0600, ≥8 chars, enforced.
- Crafty access uses a **scoped** per-server key (provisioner), never the
  admin password; the token is never logged.
- Wrong-server guardrail: Front Door verifies Crafty reports *this* backend
  running before relaying/transferring (protects against a foreign process
  squatting on the backend port). Port conflicts fail loudly
  (`FRONTDOOR_PORT_IN_USE` in panel + logs) instead of silently joining the
  wrong server.
- Backends bind loopback/container ports only; the Crafty API must never be
  exposed publicly.
