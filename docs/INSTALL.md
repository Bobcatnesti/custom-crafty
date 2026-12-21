# Front Door — Install & Operations Guide

Front Door is a small Rust service that sits in front of Minecraft servers managed by [Crafty
Controller](https://craftycontrol.com). Players connect to Front Door instead of directly to the Minecraft
server:

- Server asleep → Front Door answers the server-list ping with the backend's own last-known status at 0
  players (Front Door is invisible in the list — no special "sleeping" branding), and **wakes the server via
  Crafty** when a player actually joins.
- The player is held on the login/config screen with keep-alives while the backend starts, then
  **transferred** (1.20.5+/protocol 766 and later). On pre-transfer eras the client is asked to reconnect once
  the backend is up — it is never relayed into a still-sleeping backend.
- When nobody has played for the configured idle timeout, Front Door asks Crafty to **stop the server** again.
- A Crafty **Config-page switch** enrolls servers automatically: flip it on **and click Save** and Front Door
  provisions the automation role grant, allocates ports, starts listening, and manages the lifecycle. State
  truth always lives in Front Door (`frontdoor.toml` + the JSON state file), never in Crafty.

**Order of work in this guide: patch Crafty first (§3)** — the switch cannot appear until the patch is in —
then build/configure Front Door (§§4–7), enroll (§8), and verify a real first wake (§10).

> **Finish-line document.** If you only read one file before deploying, read §2 (deployment shapes), §9 (ports
> & firewall), and §16 (limitations — read the online-mode warning before choosing server settings). If Crafty
> updates break the patch, go straight to §14.

> Visual companion (patch-first screenshot walkthrough, captured in Edge against the dev instance):
> [INSTALL-SCREENSHOTS.md](INSTALL-SCREENSHOTS.md).

---

## 1. What you need

| Component | Requirement |
|---|---|
| Crafty Controller | **4.11.2** (current upstream release, 2026-12-16; 4.11.1 remains trusted) |
| Rust toolchain | Stable via rustup; project sets `rust-version = "1.85"` (build machine only) |
| Python 3 | For the provisioner and `reapply.py` (both stdlib-only) |
| git, curl, openssl | Clone/apply commands, API smoke tests, token generation |
| Docker + compose | Shape §2a only |
| Era JDKs | Per-server era JDK (Docker: from the Crafty image; same-host: install it) |

### Details

- **Crafty Controller** — The patch applies+verifies on 4.11.2 and 4.11.1, and every tag of family A
  (4.10.0–4.11.2) has apply+verify evidence
  ([crafty-patch/version-manifest.json](../crafty-patch/version-manifest.json)); §3's version gate trusts only
  4.11.1/4.11.2 unless you deliberately override with `--allow-untested`. Version-pin history:
  [DECISIONS.md](DECISIONS.md) D-002. Minecraft Java + Bedrock servers only.
- **Rust toolchain** — Stable via rustup (user-local install is fine, no admin rights). The project sets
  `rust-version = "1.85"` in `Cargo.toml` — older toolchains fail with cryptic errors. Build machine only; the
  deploy host needs no Rust.
- **Python 3** — Needed by `tools/provision-frontdoor-user.py` and `crafty-patch/reapply.py` (both
  stdlib-only).
- **git, curl, openssl** — Clone/apply commands, API smoke tests, token generation.
- **Docker + compose** — Only needed for shape §2a.
- **Era JDKs** — Docker shape: pick the era JDK per server in Crafty (`java_selection`); the Crafty image
  ships JDK 8/11/17/21/25 (container image contents; the portable matrix JDKs in
  `tools/setup_matrix_jdks.sh` are 8/17/21/25) — verify the era you run is offered (`java -version` in the
  container) instead of assuming. Same-host shape: install the era JDK yourself.

OS: **Linux x86_64 is the supported deploy target** (both shapes below are documented/tested there). The
binary can also be built for same-host dev use on Windows/macOS (Windows needs the MSVC C++ build tools for
its default rustup toolchain), but that path is untested in this repo — don't deploy it there.

Front Door itself has **no runtime dependencies** beyond the single binary, its TOML config, the JSON state
file, and `profiles.json`.

## 2. Deployment shapes

Front Door always runs as a **separate host process next to Crafty** — never inside the Crafty container (its
wake/stop calls go through the Crafty HTTP API; the container's `sudo -u crafty` launcher strips environment
variables, which is why configuration reaches the patch through files — §5).

### 2a. Docker Crafty (recommended, the tested shape)

```
players ──► Front Door (host process) ──► 127.0.0.1:<published port> ──► Crafty container ──► Minecraft server
                ▲                                    (docker-proxy)          │
                └──────────── Crafty HTTP API (scoped token) ◄───────────────┘
```

- Minecraft servers bind **container ports only**; compose publishes a host range (the reference compose
  publishes `25600-25699`, host port = container port). Front Door's public listeners bind **outside** that
  range (exception: a specific non-loopback `public_bind` IP may reuse a range number — D-022, §9).
- Crafty reaches Front Door's admin API at `http://host.docker.internal:<port>` — compose needs
  `extra_hosts: ["host.docker.internal:host-gateway"]`. ⚠ That name resolves to the Docker **gateway** IP, not
  loopback, so in this shape `[admin] bind` must be the gateway IP (§6), discoverable with
  `ip -4 addr show docker0` (dev instance: `172.17.0.1`). A `127.0.0.1` bind silently never accepts container
  connections — the panel switch would show "Unavailable" forever.
- Token/URL files live in Crafty's persisted `app/config` volume (§5), so they survive container recreates.
  The patch files themselves live in the container layer — §3/§14 cover re-applying them after
  recreates/updates.

### 2b. Same-host (Crafty on bare metal, loopback backends)

Crafty launches Minecraft on the host; servers bind `127.0.0.1`. Front Door runs beside it, backends use
`loopback_bind = true` (the default), the admin API binds `127.0.0.1`, and ports are allocated from disjoint
public/local ranges (§9). Simpler networking, same patch and enrollment flow.

## 3. Patch Crafty first

The patch adds the Config-page Front Door switch, its API handler, and a credits card. It is deliberately
minimal — the config template carries ~22 added lines (the switch JavaScript is served by the handler itself
at `…/front-door/script.js`), so Crafty updates rarely conflict. Rationale:
[crafty-patch/README.md](../crafty-patch/README.md). Visual walkthrough of this whole section:
[INSTALL-SCREENSHOTS.md](INSTALL-SCREENSHOTS.md) Step 0.

**Step 1 — get a fresh Crafty checkout at the baseline.** Run these two commands one at a time. Keep this
checkout: you build your patched image from it in step 3, and you need it again whenever Crafty is updated
(§14).

```bash
git clone <crafty-repo> <crafty-clone>
git -C <crafty-clone> checkout v4.11.2
```

(Concrete example: `git clone https://gitlab.com/crafty-controller/crafty-4.git ~/dev/crafty-4-v4.11.2`, then
`git -C ~/dev/crafty-4-v4.11.2 checkout v4.11.2`. The 2026-12-16 from-scratch reinstall test used the same
commands with v4.11.1, which stays trusted — just substitute the tag and directory name.)

**Step 2 — apply the patch. Use either way:**

```bash
# Way A — fast path, git apply (absolute path to the patch file):
git -C <crafty-clone> apply /abs/path/to/custom-crafty/crafty-patch/front_door_config_switch.patch
```

```bash
# Way B — reapply script (same fast path + anchor fallback + safety gates):
python3 crafty-patch/reapply.py /path/to/crafty-checkout
```

`reapply.py` gates (each refusal is loud and writes nothing): tree `app/config/version.json` must be in the
trusted set **(4, 11, 1) or (4, 11, 2)** (baseline 4.11.2) unless `--allow-untested` (a missing/unparseable
`version.json` warns and skips this gate — fixture trees only); the `.patch` must touch exactly the expected 4
files; the Crafty symbols the handler couples to must exist (probe); in anchor mode every anchor must match
exactly once before anything is written. The credits card is cosmetic — a missing credits anchor warns and
skips.

**Step 3 — build your patched Crafty image.** This is the durable path: the patch is baked into an image you
own, so container recreates keep it.

```bash
docker build -t crafty-frontdoor:4.11.2-patched <crafty-clone>
```

**Step 4 — deploy it with compose.** Create the data directories, write a `compose.yml` like this one next to
them (adjust the panel bind IP and ports to your host), then start it:

```bash
mkdir -p ./data/config ./data/servers ./data/logs ./data/backups ./data/import
```

```yaml
services:
  crafty:
    image: crafty-frontdoor:4.11.2-patched
    container_name: crafty
    restart: "no"
    extra_hosts:
      - "host.docker.internal:host-gateway"
    environment:
      - TZ=Etc/UTC
    ports:
      - "<your-host-ip>:8444:8443"          # panel: LAN bind only, never public (§9)
      - "127.0.0.1:25600-25699:25600-25699"
      - "127.0.0.1:19132:19132/udp"
      - "127.0.0.1:19132:19132/tcp"
    volumes:
      - ./data/backups:/crafty/backups
      - ./data/logs:/crafty/logs
      - ./data/servers:/crafty/servers
      - ./data/config:/crafty/app/config
      - ./data/import:/crafty/import
    deploy:
      resources:
        limits:
          memory: 2048M
          cpus: "2.0"
```

```bash
docker compose up -d
```

On first start Crafty generates its admin credentials in `data/config/default-creds.txt` — that's your first
panel login, and the `--admin-creds-file` for the provisioner in §5. (Template/handler changes always need a
restart; there is no autoreload.)

**Dev/test shortcut (not durable):** for a throwaway container you can instead copy the four patched files
into a running stock container. That survives `docker restart` but **not** a recreate — use YOUR container
name (there is no canonical `crafty` name):

```bash
docker cp <clone>/app/classes/web/routes/api/servers/server/front_door.py \
  <your-container>:/crafty/app/classes/web/routes/api/servers/server/front_door.py
docker cp <clone>/app/classes/web/routes/api/api_handlers.py             <your-container>:/crafty/app/classes/web/routes/api/api_handlers.py
docker cp <clone>/app/frontend/templates/panel/server_config.html        <your-container>:/crafty/app/frontend/templates/panel/server_config.html
docker cp <clone>/app/frontend/templates/panel/credits.html              <your-container>:/crafty/app/frontend/templates/panel/credits.html
docker restart <your-container>
```

Survival rule: files copied into a container survive `docker restart` but **not** a recreate/rebuild. Anything
durable must be baked into the image you deploy from. Verify in the panel: open `https://<your-host-ip>:8444`
(accept the self-signed-certificate warning — trusted LAN only), log in with the first-boot credentials → open
a Minecraft server → Config page shows the Front Door switch
+ auto-shutdown + idle-minutes above Save, and Credits shows the Front Door Patch card (screenshots in the
  companion doc). If the switch settles on "Unavailable", that's §§5–6, not the patch.

## 4. Build Front Door and lay out the install

```bash
git clone https://github.com/Bobcatnesti/custom-crafty.git
cd custom-crafty
cargo build --release
cargo test
cargo clippy --all-targets   # sanity: 73 unit tests pass, clippy clean
# binary: target/release/frontdoor
```

If `cargo` is missing, install rustup user-local (no sudo):
`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`, then `export PATH="$HOME/.cargo/bin:$PATH"`.
(Windows: rustup installer from
<https://rustup.rs>; dev only, see §1.)

Install layout (used by the config example and the systemd unit in §7):

```bash
sudo mkdir -p /etc/frontdoor /var/lib/frontdoor /opt/frontdoor
sudo useradd --system --no-create-home --shell /usr/sbin/nologin frontdoor   # skip if you changed User= in the unit
sudo chown -R frontdoor:frontdoor /var/lib/frontdoor /opt/frontdoor
sudo cp target/release/frontdoor /opt/frontdoor/
sudo cp profiles.json /opt/frontdoor/          # ship the repo's file; FD updates rows in place
```

**Preflight checklist** (do all of it before first start):

- [ ] **Tokens generated, both sides, same strings.** Admin token: run
  `sudo sh -c 'openssl rand -hex 32 > /etc/frontdoor/admin-token.txt'`, then
  `sudo chown frontdoor:frontdoor /etc/frontdoor/admin-token.txt && sudo chmod 600 /etc/frontdoor/admin-token.txt`
  (the 0600 file must be owned by the service user to be readable at startup) The *same string* goes into
  Crafty's `frontdoor-admin-token.txt` (§5) — and that in-container copy must be readable by the in-container
  `crafty` user (`docker exec <your-container> id crafty` tells you who; a host-owned `0600` file it cannot
  read is the #1 "Unavailable" cause).
- [ ] **Directories** above exist and the service user can write what it must: the state dir, `profiles.json`
  for auto-created rows, and journal temp files inside each backend's `server_dir` (the layout above chowns
  `/var/lib/frontdoor` and `/opt/frontdoor`; the token files are owned by the service user, §above).
- [ ] **A seed backend is kept forever.** Startup validation hard-requires ≥1 `[[backends]]` entry — even
  enroll-only installs bail with `at least one [[backends]] entry is required` without one. Hand-write your
  first backend in §6 (you need its Crafty UUID — it's the `id=` in the panel URL — and its host `server_dir`,
  i.e. your compose servers volume path + `/<uuid>`).
- [ ] **Absolute paths everywhere** in the config (relative paths resolve against the working directory —
  `profiles_file` tries the config directory first, then the cwd; `state_file` is cwd-relative. Absolute paths
  remove the ambiguity under systemd).
- [ ] Docker shape only: admin `bind` = gateway IP (§2a/§6), compose publishes the `bind_port_base` range
  (§§6/9).

### 4b. Alternative: run Front Door from the container image

The repo also packages Front Door itself as a container (`Dockerfile`;
build/publish details in [packaging/README.md](../packaging/README.md)). Crafty
stays in its own container/install, so the Crafty-side steps (§3, §5, §8) do not
change. This is an alternative to the binary + systemd layout above, not a
replacement for it.

```bash
docker build -t frontdoor:0.1.0 .
docker run -d --name frontdoor --restart unless-stopped \
  -p 25565:25565 \
  -p 127.0.0.1:26565:26565 \
  -v /etc/frontdoor/frontdoor.toml:/etc/frontdoor/frontdoor.toml:ro \
  -v /etc/frontdoor/crafty-token.txt:/etc/frontdoor/crafty-token.txt:ro \
  -v /etc/frontdoor/admin-token.txt:/etc/frontdoor/admin-token.txt:ro \
  -v frontdoor-state:/var/lib/frontdoor \
  -v /path/to/crafty/servers:/crafty/servers \
  frontdoor:0.1.0
```

Differences you must account for (the host install does not have them):

- The container runs as uid **10001** (`frontdoor`): token files must be
  `0600` and readable by that uid.
- `server_dir` is the path **inside the container**. Mount the Crafty servers
  tree at a known path (`/crafty/servers` above) and use
  `/crafty/servers/<uuid>` in the TOML.
- `state_file` and `profiles_file` must be on writable mounts
  (`/var/lib/frontdoor/…`; the image ships `/opt/frontdoor/profiles.json`).
- Set `loopback_bind = false` for Minecraft servers running in other
  containers: `127.0.0.1` inside the Front Door container is not the host.
- Publish one TCP port per Java backend (UDP + TCP for Bedrock). Keep the admin
  port on `127.0.0.1` at the host side; inside the container the admin API may
  bind `0.0.0.0` because the publish restricts it.
- Crafty's handler reaches the admin API through the host gateway
  (`host.docker.internal`, §2a), not `127.0.0.1`.

## 5. Provision Crafty access (one-time)

Front Door needs a **scoped** Crafty API key limited to lifecycle actions on enrolled servers — never the
admin password. ⚠ Trap: a scoped key created on the **superuser/admin account sees zero servers**. The
supported route is a dedicated user + role (the bundled provisioner does exactly this, idempotently; `--check`
re-verifies role/user/key coverage afterwards):

```bash
python3 tools/provision-frontdoor-user.py \
  --base-url https://<crafty-host>:8444 --insecure \
  --admin-creds-file /path/to/default-creds.txt \
  --server-id <crafty-server-uuid> \
  --key-name frontdoor \
  --token-out /etc/frontdoor/crafty-token.txt
```

The provisioner merges the automation role grant per server and writes the token to a **0600** file (on first
user creation it also writes a `<token>.user-password` sidecar — keep it with the token file, same
permissions). Front Door refuses token files that are group/world-readable or shorter than 8 characters.
**Token rotation:** Front Door reads its Crafty token once at startup — after rotating the key on the Crafty
side, restart Front Door.

Point the patch at Front Door's admin API. In Docker the launcher strips `FRONTDOOR_*` env vars, so use the
config-dir files (persisted volume):

```
/crafty/app/config/frontdoor-admin-url.txt        → http://host.docker.internal:26565
/crafty/app/config/frontdoor-admin-token.txt      → the admin token from §4 (same string)
/crafty/app/config/frontdoor-server-dir-prefix.txt → host-side servers-dir prefix
```

(The automation role **must already exist** before anyone flips a switch — provision first, enroll second; the
handler aborts enrollment if the role is missing. A wrong server-dir prefix makes auto-register fall back to
the in-container path, which Front Door on the host cannot see.) Same-host installs may use env vars
`FRONTDOOR_ADMIN_URL` / `FRONTDOOR_ADMIN_TOKEN` / `FRONTDOOR_SERVER_DIR_PREFIX` instead.

⚠ **Token-file permissions:** the handler refuses to use `frontdoor-admin-token.txt` if it is
group/world-accessible (`chmod 600` it). Some Crafty versions create the file `660` inside the config volume
on container start, which surfaces as a 503 `FRONTDOOR_UNAVAILABLE` on flip with no request reaching Front
Door.

## 6. `frontdoor.toml` reference

Minimal **same-host** example (Docker-shape differences flagged inline). ⚠ At least one `[[backends]]` seed is
mandatory (§4) — enrollments add more:

```toml
state_file = "/var/lib/frontdoor/state.json"
profiles_file = "/opt/frontdoor/profiles.json"

[crafty]
base_url = "https://<crafty-host>:8444"     # your Crafty's real address (e.g. its LAN IP on a trusted LAN)
token_file = "/etc/frontdoor/crafty-token.txt"
allow_insecure_tls = true   # stock Crafty ships a self-signed cert; see TLS note below

[limits]                                # optional; shown at reduced values — defaults are 1000 / 50
max_total_connections = 100
max_waiting_per_backend = 10

[admin]
bind = "127.0.0.1"        # same-host. Docker shape: bind = "<docker gateway IP>" instead (§2a)
port = 26565
token_file = "/etc/frontdoor/admin-token.txt"   # required whenever bind is set; 0600, >= 8 chars, same string as §5

[enroll]
enabled = true            # required for Config-page auto-enroll (§8)
transfer_host = "192.168.1.10"   # host/IP players use in Transfer packets (must be reachable BY players)
loopback_bind = true      # same-host. Docker shape: false (allocate + journal bind_port)
# port_mode: "allocate" (FD picks ports) or "crafty" (bind/local follow the Crafty record port;
# public = record only with `public_bind`)
port_mode = "allocate"
# public_port_base = 25700   # optional; defaults shown. Public ports allocated from here…
# bind_port_base = 25600     # …and backend bind ports from here. Size your compose publish range to match.

[[backends]]
id = "my-server"
name = "My Server"
crafty_server_id = "<crafty-uuid>"          # panel URL id=…
public_port = 25565                          # player-facing, outside any Docker publish range
local_port = 25566                           # same-host: backend's loopback port.
                                             # Docker: the HOST published port (see bind_port).
# bind_port = 25566                        # Docker offset publishes only: the CONTAINER port
                                             # journaled into server.properties (25570->25565 style).
transfer_host = "192.168.1.10"
server_dir = "/path/to/crafty/data/servers/<crafty-uuid>"   # host-side path (journaling writes here)
loopback_bind = true                         # Docker shape: false
max_players = 20
wake_timeout_secs = 240
idle_timeout_secs = 300
auto_shutdown = true
```

TLS, honestly: a stock Crafty serves a self-signed certificate (SANs typically `localhost`/its LAN IP as
generated). `allow_insecure_tls = true` accepts that and is **only accepted for private/LAN Crafty addresses**
— use it on a trusted LAN, never across untrusted networks. With verification on (`false`), Crafty needs a
certificate chaining to a **publicly trusted** CA with a SAN matching `base_url` — the client uses webpki
roots only; there is no custom-CA config option, so "add your internal CA to the system store" does not work.
Provisioner `--insecure` is the CLI equivalent for that tool.

Field semantics (complete list — anything not here doesn't exist):

### Top-level keys

- **`state_file`** — JSON registry of enrolled backends (backup it, §11). TOML backends are seeds reconciled
  into it at startup.
- **`profiles_file`** — Packet IDs/era flags per protocol. Missing rows auto-created from status pings
  (`auto_generated` candidates — §12).

### `[crafty]`

- **`base_url`, `token_file`, `allow_insecure_tls`** — Token read once at startup (restart FD after rotating
  it).
- **`exit_when_unreachable_secs`** (default **0 = disabled**) — Front Door keeps running (sleeping status from
  cache) while Crafty is down. Set >0 (e.g. 60) to couple lifecycles: if Crafty's health endpoint is
  unreachable continuously for that long, Front Door exits cleanly (code 0) — with systemd
  `Restart=on-failure` it then **stays down** until you start it again with Crafty. Live-tested 2026-12-16
  (container stop → clean FD exit ~threshold; container start + FD start → healthy).

### `[admin]`

- **`bind`** (omit = **disabled**), **`port`**, **`token_file`** — Token required for any bind, 0600, ≥8 chars.

### `[limits]`

- **`max_total_connections`, `max_waiting_per_backend`** — Defaults **1000 / 50**.

### `[runtime]`

- **`worker_threads`** — Optional Tokio worker count; leave unset unless measured (D-015).

### `[enroll]`

- **`enabled`, `transfer_host`, `loopback_bind`, `port_mode`** — `allocate` + Docker (`loopback_bind=false`):
  bind allocated from `bind_port_base`, public allocated from `public_port_base` (public = bind if
  `public_bind` is set), journal = bind port, Crafty record synced to it. `allocate` + loopback
  (`loopback_bind=true`): bind = `bind_port_hint` (required), public allocated (public = hint if
  `public_bind` is set). `crafty`: bind/local = Crafty record port; public = record only when `public_bind`
  is set, otherwise allocated from `public_port_base` (Front Door only wakes/stops).
- **`public_port_base`, `bind_port_base`** — Defaults **25700 / 25600**.
- **`public_bind`** (also a backend field) — Optional specific IP for the public listener. In `crafty` mode
  this is what makes public == record port legal; a specific non-loopback IP may also reuse a publish-range
  number (D-022) — never bind `0.0.0.0` into the Docker range.
- **`protocol_version`, `version_name`** — Optional seeds for auto-enrolled backends' sleeping status before
  first discovery (otherwise a minimal stub until the first ping).

### `[[backends]]`

- **`id`, `name`, `crafty_server_id`, `server_dir`** — Identity + host paths.
- **`public_port`, `local_port`, `bind_port`** — `bind_port` unset/0 = `local_port`. Docker offset publish
  (`host 25666 → container 25565`): `local_port = 25666`, `bind_port = 25565`. Must be settable or such
  publishes are inexpressible.
- **`wake_timeout_secs`, `idle_timeout_secs`, `auto_shutdown`, `max_players`** — Defaults
  **300 / 300 / true / 20** (the worked example above sets wake to 240). Hold wait; idle-stop policy (UI
  minutes ↔ Rust seconds).
- **`loopback_bind`** — `true` = same-host (journal writes `server-ip=127.0.0.1`); `false` = Docker (blank
  `server-ip`, journals `bind_port`).
- **`transfer_host`** — Overrides `[enroll]` for this backend.
- **`protocol_version`, `server_version_name`, `motd`** — Optional seeds for the sleeping status before first
  discovery (otherwise the first sleeping entry is a minimal stub until the backend runs once).
- **Bedrock: `public_udp_port`, `local_udp_port`** (backend) — `0` = disabled / same-as-public. Same number
  serves RakNet UDP + NetherNet TCP signaling (TCP/UDP spaces are separate — sharing the number across
  transports is by design). Same-host shapes need public ≠ effective local UDP (config validation enforces it
  unless `public_bind` is a specific non-loopback IP).

⚠ **Bedrock auto-enroll limitation:** flipping the switch enrolls a Java-shaped backend
(`public_udp_port = 0`) — no Bedrock listener spawns until you add the UDP fields above. If the backend was
created by auto-enroll (registry-only; its `mc-<short>` id is in `GET /backends`), there is no TOML entry to
edit: read its current public/local ports from `GET /backends`, unregister it
(`POST /backends/{id}/unregister`), and re-register with the full config including the UDP fields (same Crafty
UUID and same public/local ports — a fresh register under a new id collides on the Crafty UUID). If the
backend was TOML-seeded, add the UDP fields to its existing TOML entry (ports unchanged) and restart Front
Door. Confirm with `GET /backends` that `public_udp_port > 0`. A Bedrock server enrolled only via the switch
will answer Java status on its public TCP port and nothing on UDP.

## 7. Run Front Door

```bash
/opt/frontdoor/frontdoor --config /etc/frontdoor/frontdoor.toml
# logs to stdout/stderr; RUST_LOG=debug for troubleshooting (INFO is default)
curl -H "Authorization: Bearer $(cat /etc/frontdoor/admin-token.txt)" \
  http://127.0.0.1:26565/health     # same-host; Docker shape: use the gateway bind IP from the HOST
```

Recommended: the shipped sample unit [`examples/frontdoor.service`](../examples/frontdoor.service) (system
unit running as user `frontdoor`, `WorkingDirectory=/opt/frontdoor`, restart-on-failure, ordered after
Docker). Adjust the user/paths to §4's layout, then `systemctl enable --now frontdoor`. Token-file
permission/length refusals and the ≥1-backend validation bail appear at startup — read the first error lines
(raise verbosity with `RUST_LOG=debug` if needed) before touching anything else.

**Is Front Door running?** Any of these tells you (in increasing strength): `systemctl status frontdoor` (when
run as a service), `pgrep -af frontdoor`, `ss -lntp | grep <public-port>` (its listeners exist), the admin
`GET /health` above, or the Crafty Config page switch settling on a real state instead of "Unavailable" (§13).
`systemctl --user status frontdoor` is the equivalent for a user unit.

**Should Front Door die when Crafty dies?** By default, no: Front Door is a separate host process (D-017) and
keeps serving sleeping entries from cache through a Crafty outage, recovering on its own when Crafty returns.
If you want the pair lifecycled together, set `[crafty] exit_when_unreachable_secs = 60` (§6): Front Door then
exits cleanly (code 0) after Crafty's health endpoint has been unreachable continuously for 60s, and with the
sample unit's `Restart=on-failure` it stays down until you start it again — start Crafty's container first,
then `systemctl start frontdoor` (on the Wyse scratch instance this pair is deployed exactly that way, as a
user unit with linger enabled).

## 8. Enrolling a server (day-one walkthrough)

Prerequisites, in order: patch live (§3) → provisioner run (§5, role exists) → Front Door running with
`[enroll] enabled = true` (§§6–7) → seed backend kept (§4).

1. Open the server's **Config** page in Crafty (Minecraft Java/Bedrock only; saving requires the CONFIG
   permission).
2. Flip **Front Door** on — **and click Save**. The switch has no form `name`; it is POSTed only by the Save
   handler. Flipping and navigating away does nothing.
3. On save-enable Front Door auto-enrolls: grants its automation role `COMMANDS` (existing grants preserved,
   audit-logged), allocates ports, journals `server.properties`, and starts listening. Flip off **and Save**
   to revert `server.properties` from the journal and stop listening.

Manual enrollment (API, for scripting):

```bash
curl -H "Authorization: Bearer $(cat /etc/frontdoor/admin-token.txt)" \
  -H 'Content-Type: application/json' \
  -d '{"crafty_server_id":"<uuid>","name":"My Server","server_dir":"/path/servers/<uuid>","enabled":true,"bind_port_hint":25566}' \
  http://<admin-bind>:26565/backends/auto-register
curl -H "Authorization: Bearer $(cat /etc/frontdoor/admin-token.txt)" http://<admin-bind>:26565/backends
curl -X POST -H "Authorization: Bearer $(cat /etc/frontdoor/admin-token.txt)" \
  http://<admin-bind>:26565/backends/<id>/unregister
```

`<admin-bind>` is `127.0.0.1` same-host, the gateway IP from the host in the Docker shape. `bind_port_hint` is
**required** in `crafty` mode and in loopback mode (`loopback_bind=true`, including `allocate`+loopback); it
is ignored only in `allocate`+Docker (`loopback_bind=false`), where the bind port is allocated from
`bind_port_base`. There is no `DELETE` route (405) — the unregister route above is the only one; TOML-managed
backends cannot be unregistered via API by design (startup would resurrect them).

## 9. Ports & firewall

| Listener | Default |
|---|---|
| Player-facing TCP per backend | `public_port_base` (**25700**) |
| Backend local TCP | `bind_port_base` (**25600**, allocate+Docker) |
| Bedrock | manual `public_udp_port` (auto-enroll: `0` = disabled) |
| Admin API | off unless `[admin] bind` set (`26565` in examples) |
| Crafty API | your Crafty bind |

### Port details

- **Player-facing TCP per backend** — Allocated from `public_port_base` (**25700**), except `crafty` mode with
  `public_bind` set (public = Crafty record port). Must **never** collide with the Docker publish range
  (reference: `25600-25699`) — docker-proxy holds those host ports. Exception: a specific non-loopback
  `public_bind` IP may reuse a range number (D-022).
- **Backend local TCP** — `bind_port_base` (**25600**) in allocate+Docker mode (`loopback_bind=false`);
  allocate+loopback uses the Crafty record port as `bind_port_hint`. Loopback (same-host) or
  container-published (Docker) only. Never bind `0.0.0.0` publicly.
- **Bedrock** — `public_udp_port` must be set per backend (auto-enroll leaves it `0` = disabled, §6). UDP
  listener + same number (TCP signaling); publish both UDP+TCP in compose for container BDS.
- **Admin API** — Loopback or Docker gateway only. **Never** forward it at your router.
- **Crafty API** — **Never public.** Front Door reaches it over LAN/localhost with the scoped token.

Router/host firewall: forward **only** Front Door's public ports (TCP, plus UDP+TCP for Bedrock). Never
forward admin, the backend/publish range, or Crafty. On the host firewall, allow the public ports from the
internet and the admin bind only from loopback / the Docker bridge. Startup validation bails the whole process
on TOML-level duplicate/conflicting ports; `FRONTDOOR_PORT_IN_USE` is different — a per-backend listener bind
failure recorded as `start_error` (enroll returns 409) while other backends keep running (§13).

## 10. Verify the first wake (checklist)

- [ ] **Sleeping entry looks like the backend itself**: same name/MOTD/ max-players as the real server,
  `players.online = 0` — Front Door adds no "sleeping" text. A never-started backend shows a minimal stub
  until it has run once or you seed `protocol_version`/`server_version_name`.
- [ ] **Pinging never wakes** (status probes don't start servers) — that's success, not failure. Joining does.
- [ ] Join an asleep server: you may be held for up to `wake_timeout_secs` (first boot + worldgen can take
  minutes). Modern eras then Transfer you in; pre-transfer/mismatched clients are asked to reconnect once up —
  "hang, then a reconnect message" there is by design.
- [ ] Admission can kick you **without waking anything**: non-whitelisted players on `white-list=true`
  backends, and failed online-mode takeover on `white-list=true` + `online-mode=true` backends may be refused
  by design before wake (`white-list=false` + `online-mode=true` skips pre-wake auth and lets the backend
  re-authenticate — §16). Don't debug the backend for an admission kick; check FD logs.
- [ ] `transfer_host` must be an address **players** can reach (a LAN IP for LAN players, a public name/IP
  beyond it — `127.0.0.1` only works for same-machine testing).
- [ ] Confirm the loop end-to-end: `GET /backends` shows it live → leave → after `idle_timeout_secs` Crafty
  stops it and the entry goes back to the sleeping (0-player) form. Crafty audit log shows start/stop; FD logs
  show wake/hold/transfer/idle-stop with the backend id.

## 11. Operations

- **Logs**: stdout (INFO/WARN/ERROR); `RUST_LOG=debug` for detail. Crafty-side actions appear in Crafty's
  audit log.
- **State files**: `state.json` (registry), `<id>-properties-journal.json` (journaled `server.properties`
  edits, beside the state file), `<id>-last-seen.json` (sleeping-status cache, loaded once at startup).
- **Backup**: stop Front Door, then snapshot **as one consistent set**: `frontdoor.toml`, `profiles.json`,
  `state.json` + journals + `<id>-last-seen.json` caches. If journals are lost, enrolled `server.properties`
  keep Front Door's values — recover by restoring `server-ip`/`server-port`/`accepts-transfers` from your
  pre-enroll snapshot (or the Crafty record port), then flip the switch off/on to re-journal cleanly.
- **`server.properties` journaling**: enabling rewrites `server-ip`/`server-port`/`accepts-transfers` and
  journals the originals; disabling restores them; a crash mid-disable is reconciled at next startup. Never
  hand-edit those keys while enrolled.
- **Upgrading Front Door**: backup (§above) → replace binary → restart → §10 checklist. The state schema is
  hard-versioned (`version == 1`, no migration mechanism) — keep the previous binary + backup until the new
  one passes §10; rollback = old binary + restored backup. `profiles.json` rows are additive across upgrades.
- **Token rotation**: Crafty token is read once at startup — rotate the key in Crafty, then restart Front
  Door. Admin-token rotation likewise needs the same new string on both sides (§5) before restart.
- **Uninstall, in this order**: (1) flip every switch **off** and Save (restores `server.properties`); (2)
  stop/disable the Front Door service; (3) remove the Crafty patch per §14.7; (4) delete tokens/dirs. Stopping
  FD alone leaves journaled properties in place.

## 12. Minecraft versions & profiles

- All **51 rows** in `profiles.json` (protocols 47–778) are live-verified end-to-end through real Crafty with
  the bot player (2026-12-15 sweep; see the table and per-era detail in [ARCHITECTURE.md](ARCHITECTURE.md) and
  the record in [CONTINUATION.md](CONTINUATION.md)). Bedrock: RakNet-era relay TESTED; NetherNet-era
  status/signaling tested, and a real signed-in client join was VERIFIED live 2026-12-21 (BDS 1.26.71.1) while
  the automated fake-client session stays gated (§16).
- Front Door learns a backend's protocol from its own status ping. A missing row is auto-created
  (`auto_generated: true`) — treat those as **candidates**: remove the candidate row, re-extract it from the
  version's jar data report with `tools/extract_profile.py` (it refuses an existing protocol; UPDATING §5.2),
  live-test (tokens in [SMALL-MODEL-GUIDE.md](SMALL-MODEL-GUIDE.md)), then the row is trustworthy.
- **Never guess packet IDs.** IDs differ per version; sources in order: jar data report → minecraft-data →
  wiki (which documents only the newest protocol). Procedure: [UPDATING.md](UPDATING.md) §5.

## 13. Troubleshooting

- **Panel switch shows "Unavailable"** — Admin API unreachable/unconfigured from Crafty. Check, in order: FD
  running; `frontdoor-admin-url.txt` correct; `[admin] bind` matches the shape (Docker = gateway IP, **not**
  loopback — §2a); token strings **match** on both sides (not just present), files 0600 **and readable by the
  in-container `crafty` user**; `extra_hosts` present. Note "not enrolled" is also reported honestly before
  first enable.
- **Switch flips (and Saves) but server never enrolls** — `[enroll] enabled` false; automation role missing
  (provisioner must run **before** first flip, §5); wrong `frontdoor-server-dir-prefix` (auto-register falls
  back to the in-container path FD-on-host can't see); renamed role vs `FRONTDOOR_ROLE_NAME` (env-only in the
  handler, no config-file fallback — in the Docker shape keep the provisioner's default role name, since
  container env is stripped, §5). Check Crafty audit log + FD logs.
- **Startup bail: `at least one [[backends]] entry is required`** — Enroll-only config with no seed backend.
  Keep ≥1 `[[backends]]` forever (§4).
- **`FRONTDOOR_PORT_IN_USE` in panel** — The backend's **public listener** port is already taken (D-024):
  another FD backend, or docker-proxy holding a range port. Free it or change allocation; that backend is
  refused (409 + `start_error`) while others run.
- **Player refused although something answers the backend port** — Wrong-server guardrail (D-025): Crafty
  says this backend is **not running**, so FD refuses to relay to whatever squats its port. Protective — find
  and kill the squatter; don't "fix" FD. (Distinct symptom from `PORT_IN_USE`.)
- **Players hang in "logging in…" then drop / reconnect** — Expected on pre-transfer eras and protocol
  mismatch (wake-then-reconnect, §10). Else: backend failed to start (Crafty console; era JDK via
  `java_selection`), wake slower than `wake_timeout_secs` (first boot/worldgen), admission kick
  (whitelist/online-mode — §16), or `transfer_host` unreachable from the client.
- **Server never idle-stops** — `auto_shutdown` off (Config page), or players still connected. UI shows
  minutes; Rust config is seconds.
- **Sleeping entry shows wrong name/version** — Stale last-seen cache. Delete `<id>-last-seen.json` **while FD
  is stopped**, then start FD (the cache is loaded once at startup — deleting under a running FD changes
  nothing until restart), or just start the backend once so discovery refreshes.
- **Crafty wedged (start issued, nothing launches)** — Known Crafty command-consumer flake (simultaneous
  starts can wedge it). Restart the container (`docker restart <your-container>`, stagger starts); patch
  files in the container layer survive, data volume untouched. The test runner handles this automatically.
- **TLS errors to Crafty API** — Stock Crafty = self-signed. Private/LAN: `allow_insecure_tls = true` (§6).
  Verification-on requires a publicly-trusted cert on Crafty whose SAN matches `base_url`; there is no
  custom-CA/system-store option in the client.

## 14. Repairing the Crafty patch after a Crafty update

The patch is small by design, but a Crafty update can still move lines. Work through this section in order;
stop at the first step that succeeds.

### 14.1 Symptoms

- `git apply` rejects one or more hunks, or `reapply.py` refuses (version gate), or
- the Config page renders without the Front Door switch, or
- `/api/v2/servers/{id}/front-door/` returns 404, or
- `front-door/script.js` fails to load (switch stuck on "Loading…").

### 14.2 Fast path: `reapply.py`

```bash
python3 crafty-patch/reapply.py /path/to/crafty-checkout            # trusted 4.11.1 / 4.11.2
python3 crafty-patch/reapply.py /path/to/crafty-checkout --allow-untested   # deliberate port to another 4.x
```

- First tries `git apply` (clean on the trusted bases and near versions).
- Falls back to **anchor mode**: the new-file handler (`front_door.py`, update-proof) is extracted from the
  `.patch` itself; the small template/handler snippets (route tuples **script.js first**, then the generic
  handler) are inserted at unique anchor strings. Anchor mode validates everything in memory first and
  **writes nothing** on any validation failure (a write-phase I/O error mid-loop can still leave earlier files
  written — per-file atomic, cross-file partial, healable on re-run); each snippet is marker-guarded
  individually, so a half-patched tree heals on re-run. The credits anchor alone is non-fatal (warn + skip).
- Idempotent: already-patched trees are fully verified, then left alone.
- Dry run: `--check` runs every gate and reports what would happen without writing anything; `--report` prints
  the supported-family manifest (`version-manifest.json`). Flag details:
  [crafty-patch/README.md](../crafty-patch/README.md).
- Gates before writing: version (above; missing/unparseable `version.json` warns
  + skips — fixtures only), patch touches exactly the expected 4 files, and a probe for the Crafty symbols the
    handler couples to (base-handler methods, the `RolesController`/servers/management/ server-perms
    controller methods, `CONFIG`/`EnumPermissionsServer`, and the two template data keys; a missing probe file
    warns and skips that file's probe — fixtures only). Verifies markers, script-route-before- generic order,
    and Python syntax (in-memory `compile()`, no `.pyc`) on both Python files afterwards.

### 14.3 Anchor map (current, Crafty 4.11.x pristine)

| File | Insertion | Anchor (must match exactly once) |
|---|---|---|
| `app/frontend/templates/panel/server_config.html` | Switch HTML (before Save buttons) | `                  </div>\n                  <div class="text-center">` |
| same | Save hook (inside submit handler) | `      if (responseData.status === "ok") {\n` |
| same | `<script src="…/front-door/script.js">` | `</script>\n\n{% end %}` (end of the `js` block) |
| `app/frontend/templates/panel/credits.html` | Credits card | `  </div>\n</div>\n<!-- content-wrapper ends -->` |
| `app/classes/web/routes/api/api_handlers.py` | Import + route tuples (script.js tuple first) | stdin-import line; route tuples inserted before the `…/logs/?` tuple |
| `app/classes/web/routes/api/servers/server/front_door.py` | whole new file | extracted from the `.patch` — no anchor needed |

If an anchor moved, find the same logical spot in the new template (search for the surrounding UI text, e.g.
`text-center` Save button, `content-wrapper ends`), update the anchor string in **both**
`crafty-patch/reapply.py` and this table, and re-run.

### 14.4 Manual repair (when anchors moved semantically)

1. Create a pristine worktree of the new Crafty version B:
   `git -C <clone> worktree add /tmp/crafty-vB <tag-B>`.
2. Try `git apply` there; for each reject, open the `.rej` file and apply the change by hand at the equivalent
   location (the hunks are small: a switch block, a 4-line save hook, a 1-line script include, route
   registration, credits card).
3. `python3 -m py_compile` the two Python files.
4. Boot Crafty from that tree (or copy the four files into a test container) and run the verification
   checklist (14.6).
5. Regenerate the shipped patch **from a clean clone of the old base** (never your working dev clone —
   `git diff HEAD` there captures every local modification): apply your repaired files there, then
   `git add -N` the new handler file **first** (plain `git diff` silently omits untracked files —
   `front_door.py` would be dropped), then
   `git -C <old-base-clone> diff HEAD > crafty-patch/front_door_config_switch.patch`. ⚠ Use `git diff HEAD`,
   not `git diff` — if the old patch was staged in the clone index, plain `git diff` produces only the
   incremental delta (this exact trap bit us once; the changeset must show **4 files**, ~22 added template
   lines on `server_config.html`).
6. Verify the regenerated patch on a pristine worktree of the **old** base too (`git apply --check` + apply +
   `py_compile`), then update the anchor table above and the snippets in `reapply.py` if locations changed.
   Re-run `reapply.py --force-anchors` on a pristine tree and diff the result against your repaired tree — it
   must be byte-identical.

### 14.5 Redeploy

Bake the four files into the image you deploy from (durable), or — dev/test containers only — copy them in and
restart (they survive restart, not recreate; use YOUR container name):

```bash
docker cp <clone>/app/classes/web/routes/api/servers/server/front_door.py \
  <your-container>:/crafty/app/classes/web/routes/api/servers/server/front_door.py
docker cp <clone>/app/classes/web/routes/api/api_handlers.py             <your-container>:/crafty/app/classes/web/routes/api/api_handlers.py
docker cp <clone>/app/frontend/templates/panel/server_config.html        <your-container>:/crafty/app/frontend/templates/panel/server_config.html
docker cp <clone>/app/frontend/templates/panel/credits.html              <your-container>:/crafty/app/frontend/templates/panel/credits.html
docker restart <your-container>
```

### 14.6 Verification checklist (all must pass)

Endpoints require CONFIG authorization — a bare unauthenticated `curl` correctly gets 401/403. Use the
logged-in browser session, or send your Crafty session credentials.

- [ ] `GET /api/v2/servers/{id}/front-door/script.js` → 200, JavaScript containing `__fdSave`.
- [ ] `GET /api/v2/servers/{id}/front-door/` → 200 JSON state (`available` honest about FD reachability; stop
  FD → it must report unavailable, never fake success).
- [ ] Server Config page renders the Front Door switch, auto-shutdown switch, and idle-minutes input; status
  line leaves "Loading…".
- [ ] Non-Minecraft server type shows **no** switch; COMMANDS-only user gets 403 on save (negative tests).
- [ ] Flip on a throwaway server → auto-enroll logs in both Crafty audit log and Front Door; ports allocated;
  `server.properties` journaled.
- [ ] Flip off → properties restored, listener stops.
- [ ] Credits page shows the Front Door Patch card.

### 14.7 Rollback

**Order matters:** flip every switch **off** and Save first (restores `server.properties` from the journal),
then remove the four patched files (restore pristine copies from the Crafty tag), then restart Crafty. The
Front Door process and registry are unaffected, and enrollments remain recorded (disabled, because flip-off
stopped their listeners and restored properties); re-applying the patch later shows the same recorded state,
and backends can be re-enabled via the admin API. Stopping Front Door alone does **not** unenroll anything.

## 15. Testing & development

```bash
cargo test
cargo clippy --all-targets   # unit suite (no server needed)
```

Live verification uses the bot sweep (`tools/crafty_bot_run.py` — creates a real Crafty server per Minecraft
version, drives a bot player through Front Door, asserts idle-stop; servers are **kept stopped for reuse**,
`--purge` deletes). The stub-Crafty matrix needs no Crafty or Docker: `tools/matrix_run.py` tests one version,
`tools/matrix_batch.py` many, both printing `MATRIX_PASS`. Recipes:
[SMALL-MODEL-GUIDE.md](SMALL-MODEL-GUIDE.md). The one-server-at-a-time rule on small hosts is handled by the
runner's heap-budget scheduler (`--parallel N`, UPDATING §5.3); never point it at a production Crafty.

## 16. Known limitations (read before deploying)

- **Java online-mode is NOT live-verified — for any version.** The Mojang login takeover path is unit-tested
  only; no real account has ever run through it. Since `online-mode=true` is the Minecraft default, either run
  backends `offline-mode` (with your own whitelist/admission story), use the `white-list=false` path (any
  valid login name wakes the backend, which then re-authenticates the player itself after transfer), or accept
  the takeover as unproven upstream-login behavior. (Protocol 778's new login packet forms additionally break
  the online-mode takeover; the fabricated offline path is unaffected — it is what the TESTED 778 sweep
  exercised.)
- **NetherNet (26.50+) sessions are PARTIAL:** status/signaling relay is live and transparent, and a **real
  signed-in Bedrock client joined through Front Door on BDS 1.26.71.1 (2026-12-21)** — `Player Spawned` in the
  BDS log, `bedrock SDP relay established relays=2` in Front Door's. The automated fake-client session remains
  unproven: BDS answers every fake-client SDP offer with `37` pending Mojang identity/service registration.
  RakNet-era Bedrock is tested incl. live login-packet dispatch through the proxy. Also: Bedrock auto-enroll
  needs the manual UDP-field step (§6).
- **Legacy 0xFE server-list ping** (pre-1.7 clients): not answered (below the supported floor of 1.8.9).
- **IPv6 (all listeners):** implemented (bind accepts IPv4/IPv6, RakNet address codec now uses the
  capture-verified 29-byte IPv6 form, media relays bind in the advertised family), but **UNVERIFIED with a
  real client**: as of 2026-12-21 the maintainer's network could not route a LAN client to the host's global
  IPv6 (phone got Terracotta/InitialConnection-149 at the network layer; the dev laptop has no global IPv6),
  so only self-tests from the host itself (TCP probe + UDP pong over `::1` and the host address) passed. IPv4
  is the tested path; use it unless you can test IPv6 on your own network. The host's global IPv6 is also
  dynamic and may change.
- **Pre-1.20.5 jar reports:** some profile rows rely on minecraft-data (exact/sibling) rather than jar
  reports; all 51 rows are nonetheless live-verified end-to-end by the bot sweep (§12).

## 17. Security notes

- Admin API is **disabled by default** (no `bind` = no listener). When enabled: loopback (same-host) or Docker
  gateway (Docker shape) only, token file 0600, ≥8 chars, enforced at startup. Never expose it publicly.
- Crafty access uses a **scoped** per-server key (provisioner, §5), never the admin password; the token is
  never logged.
- Wrong-server guardrail: when Crafty **explicitly** reports this backend not-running, Front Door refuses
  relay/Transfer instead of joining a foreign process squatting on its port (D-025). On unknown/unreachable
  Crafty status it deliberately **fails open** — a Crafty outage must not block already-running servers — so
  treat this as protection against squatters, not as authentication.
- Port conflicts fail loudly (`FRONTDOOR_PORT_IN_USE` in panel + logs, 409 on enroll) instead of silently
  joining the wrong server.
- Backends bind loopback/container ports only; the Crafty API must never be exposed publicly (§9).
