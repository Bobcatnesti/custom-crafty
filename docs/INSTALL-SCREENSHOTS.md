# Front Door — Screenshot Install Walkthrough

Visual companion to [INSTALL.md](INSTALL.md). This walkthrough deliberately
**starts from the beginning: patch Crafty first**, before building or
configuring Front Door — the Front Door switch cannot appear in the panel
until the patch is in. The later Front Door steps then follow
[INSTALL.md](INSTALL.md) (§4 build, §5 provisioning, §6 config, §8 enroll)
by cross-reference; this file does not repeat that guide's full text.

> **Where the screenshots come from (read this before trusting them).**
> Captured in **Microsoft Edge** against the project's **isolated development
> Crafty 4.11.1** (not any production panel; 4.11.1 was the baseline at
> capture time and remains trusted), reached through an SSH tunnel:
> `ssh -L 8444:192.168.1.244:8444 wyse-muse`, then `https://localhost:8444`
> (the tunnel target is that host's LAN address because the dev container
> binds `192.168.1.244:8444`, not loopback). Shots 02–05 are from the regular
> Edge profile via the browser extension; shot 01 is from a fresh-profile
> Edge headless window because the regular profile was already signed in —
> the login form in shot 01 is empty and no credentials were typed for it.
> Capture was **view-only**: no switch was flipped, nothing was saved, and no
> server was started/stopped. Server names, ports and values you see are the
> dev instance's; yours will differ. No passwords, tokens or credentials
> appear in any image.

---

## Step 0 — Patch Crafty (do this first)

Full detail: [INSTALL.md](INSTALL.md) §3 (apply) and §14 (repair after a
Crafty update); rationale in [`crafty-patch/README.md`](../crafty-patch/README.md).

### 0.1 Get the baseline Crafty

- Target: **Crafty Controller 4.11.2** (current upstream release; 4.11.1
  remains trusted) ([INSTALL.md](INSTALL.md) §1; the version gate accepts
  both).
- Start from a **fresh clone/checkout of Crafty at the baseline** (or a fresh
  container built from patched source — there is no official patched
  image). Keep this checkout: you will rebuild/redeploy Crafty from it.

### 0.2 Apply the patch (two ways — use either)

**Way A — fast path, `git apply`** (exact command from
`crafty-patch/README.md`, run against your Crafty checkout):

```bash
git -C <crafty-clone> apply /abs/path/to/custom-crafty/crafty-patch/front_door_config_switch.patch
```

**Way B — `reapply.py`** (recommended; same fast path, with an anchor-based
fallback when the patch does not apply cleanly, idempotent — an
already-patched tree is left untouched — and marker + Python-syntax
verification afterwards):

```bash
python3 crafty-patch/reapply.py /path/to/crafty-checkout
```

- Add `--force-anchors` to exercise the anchor fallback directly:
  `python3 crafty-patch/reapply.py /path/to/crafty-checkout --force-anchors`
- Note on versions: `reapply.py` has a **version gate** — it refuses a tree
  whose `app/config/version.json` is not in the trusted set
  **(4, 11, 1) or (4, 11, 2)** (baseline 4.11.2) unless you pass
  `--allow-untested` (the deliberate-port override; then follow
  [INSTALL.md](INSTALL.md) §14). If `version.json` is missing or
  unparseable it warns and skips the gate. It also refuses a `.patch`
  touching anything but the expected 4 files, probes the Crafty symbols
  the handler couples to before writing, and in anchor mode validates
  everything in memory first (every anchor must match exactly once).
  Treat any tree outside the trusted set as untested until live-verified
  ([INSTALL.md](INSTALL.md) §14.6 checklist).

### 0.3 Rebuild/redeploy Crafty and restart it

Template/handler changes need a Crafty **restart** — there is no autoreload.

Rebuild/redeploy Crafty from the patched source as you normally would.
For a Docker dev/test container, copying the four patched files in and
restarting is equivalent ([INSTALL.md](INSTALL.md) §3; replace
`<your-container>` with your container's name):

```bash
docker cp <clone>/app/classes/web/routes/api/servers/server/front_door.py \
  <your-container>:/crafty/app/classes/web/routes/api/servers/server/front_door.py
docker cp <clone>/app/classes/web/routes/api/api_handlers.py \
  <your-container>:/crafty/app/classes/web/routes/api/api_handlers.py
docker cp <clone>/app/frontend/templates/panel/server_config.html \
  <your-container>:/crafty/app/frontend/templates/panel/server_config.html
docker cp <clone>/app/frontend/templates/panel/credits.html \
  <your-container>:/crafty/app/frontend/templates/panel/credits.html
docker restart <your-container>
```

Survival rule: patched files copied into a container **survive a restart
but not a container recreate** (they live in the container layer). The
Front Door token/URL files (§2 below) live in the persisted `app/config`
volume and do survive recreates. After a recreate/update, re-apply with
Step 0.2 — see [INSTALL.md](INSTALL.md) §14.

### 0.4 Verify the patch in Edge (the screenshots are this sequence)

Open your panel at `https://<crafty-host>:8444` (dev example:
`https://localhost:8444` through the tunnel above; accept the self-signed
certificate warning only on a trusted LAN/dev host). Then:

**1 — Log in.** `https://<crafty-host>:8444/login` redirects to
`/panel/dashboard` after login. Fill **Username** and **Password**, leave
the Authenticator code blank unless MFA is enabled on your account, and
click the blue **Log In** button.

![Crafty login page with empty Username and Password fields and a blue Log In button](install-screenshots/01-crafty-login.jpg)

**2 — Find your server on the Dashboard.** `/panel/dashboard` lists every
server in the **All Servers** table (Server / Actions / CPU Usage / Memory
Usage / Server Dir Size / Players / Status). Click a Minecraft Java or
Bedrock server's name to open it — or use **Create New Server** if you are
creating one. (The dev instance in this shot lists test servers; yours
lists yours.)

![Crafty Dashboard showing the All Servers table with server names, actions, usage and Offline/Online status](install-screenshots/02-dashboard-server-list.png)

**3 — Open the server, then its Config tab.** A server opens on its
**Terminal** subpage (`/panel/server_detail?id=<server-uuid>` by default).
The subpage tabs are across the top — click **Config** (gear icon), i.e.
`/panel/server_detail?id=<server-uuid>&subpage=config`. Start/Restart/Stop
at the bottom are lifecycle controls; leave them alone during enrollment.

![Server detail page for GC1-Minimal-26.2 on the Terminal tab, with Config among the top subpage tabs](install-screenshots/03-server-detail-gc1.png)

**4 — Confirm the Front Door switch is on the Config page.** Scroll to the
bottom of the Config form, just above **Save / Cancel / Delete Server**.
You should see, in order: the **Front Door** switch with a status line
under it, the **Auto shutdown when idle** switch, and the **Minutes with
no players before auto shutdown** field. In this dev-instance shot the
server is already enrolled — switch on, status line reads
"Front Door enabled", idle minutes `5`. When the page first loads the
status line briefly reads "Loading Front Door state..."; if it settles on
"Unavailable", Front Door's admin API is not reachable from Crafty yet —
that is fixed by Steps 1–2 below, see
[INSTALL.md](INSTALL.md) §13. The switch only renders for Minecraft
Java/Bedrock servers, and saving it requires the CONFIG permission.
⚠ The red **Delete Server** button sits right next to Save — don't click it.

![Server Config page scrolled to the Front Door switch (on, "Front Door enabled"), Auto shutdown when idle switch, idle-minutes field showing 5, and Save/Cancel/Delete Server buttons](install-screenshots/04-server-config-frontdoor-switch.png)

**5 — Confirm the credits card.** Left navigation → **Credits**
(`/panel/credits`), then scroll to the bottom of the page. The patch adds
a **Front Door Patch** card there. If the card (or the switch in step 4) is
missing, the patch is not loaded: re-check Step 0.2/0.3 and
[INSTALL.md](INSTALL.md) §14.

![Crafty Credits page scrolled to the "Front Door Patch" card at the bottom, with Muse Ember 1.1 and BOBCATNESTI entries](install-screenshots/05-credits-frontdoor-card.png)

**6 — Confirm the handler script answers.** While logged in, this URL must
return HTTP 200 JavaScript containing `__fdSave` ([INSTALL.md](INSTALL.md)
§14.6):

```
GET https://<crafty-host>:8444/api/v2/servers/<server-uuid>/front-door/script.js
```

All six checks green = patch verified. **Now** build and configure Front
Door itself.

---

## Step 1 — Build Front Door

Detail: [INSTALL.md](INSTALL.md) §4. On a machine with a Rust toolchain:

```bash
git clone https://github.com/Bobcatnesti/custom-crafty.git
cd custom-crafty
cargo build --release
# binary: target/release/frontdoor
```

No `cargo`? Install rustup user-local (no sudo) per
[INSTALL.md](INSTALL.md) §4. Sanity checks: `cargo test` and
`cargo clippy --all-targets` must pass.

## Step 2 — Provision Crafty access (one-time)

Detail: [INSTALL.md](INSTALL.md) §5. Front Door needs a **scoped** Crafty
API key (dedicated `frontdoor` user, lifecycle permission on enrolled
servers) — never the admin password. The bundled provisioner does this
idempotently and writes a `0600` token file:

```bash
python3 tools/provision-frontdoor-user.py \
  --base-url https://<crafty-host>:8444 --insecure \
  --admin-creds-file /path/to/default-creds.txt \
  --server-id <crafty-server-uuid> \
  --key-name frontdoor \
  --token-out /path/to/frontdoor-token.txt
```

Then point the patch at Front Door's admin API (Docker shape; files in
Crafty's persisted config volume):

```
/crafty/app/config/frontdoor-admin-url.txt      → http://host.docker.internal:26565
/crafty/app/config/frontdoor-admin-token.txt    → the admin bearer token (0600)
/crafty/app/config/frontdoor-server-dir-prefix.txt → host-side servers-dir prefix
```

## Step 3 — Configure and run Front Door

Detail: [INSTALL.md](INSTALL.md) §6 (`frontdoor.toml` reference). Minimum:
`[crafty]` base URL + `token_file`, `[admin]` bind for your shape (loopback
`127.0.0.1:26565` same-host; the Docker **gateway** IP in the Docker shape —
not loopback, §6), token file `0600`, at least one `[[backends]]` seed entry
(startup refuses an empty list, §4), and — required for the Config-page
switch to enroll servers — `[enroll] enabled = true` with
`transfer_host` set to the host/IP players use. Run it:

```bash
frontdoor --config /etc/frontdoor/frontdoor.toml
```

## Step 4 — Enroll a server (flip the switch from shot 04)

Detail: [INSTALL.md](INSTALL.md) §8. In Crafty, open the server's
**Config** page (shot 04; direct address
`https://<crafty-host>:8444/panel/server_detail?id=<server-uuid>&subpage=config`):

1. Flip **Front Door** on.
2. Optionally flip **Auto shutdown when idle** on, and set **Minutes with
   no players before auto shutdown** (e.g. `5` in the screenshot).
3. Click the green **Save** button (not Delete Server!).

First enable auto-enrolls the server: Front Door grants its automation
role `COMMANDS` on that server, allocates public/backend ports (disjoint in
allocate mode), journals `server.properties`, and starts listening.
Disabling the switch and saving reverts `server.properties` from the
journal. *(Capture note: these screenshots are view-only, so the
flip-and-Save moment itself was not performed or photographed — the steps
above are the text procedure.)*

## Step 5 — Ports, then verify in Minecraft

Player-facing ports (detail: [INSTALL.md](INSTALL.md) §9): each enrolled
backend gets an allocated **public TCP port** (in the default allocate
mode from `public_port_base`, default 25700, outside your Docker publish
range; `crafty` mode with a specific `public_bind` instead reuses the
Crafty record port — INSTALL.md §9)
that players connect to, plus a loopback/container-only backend port. The
admin API bind is shape-dependent (loopback same-host, Docker gateway IP in
the Docker shape — [INSTALL.md](INSTALL.md) §6). Forward only the public
Front Door ports at your router/firewall.

Verify: in a Minecraft client, add the server as
`<your-host>:<public-port>`, ping it, then join — an asleep backend
answers with its last-known status at 0 players and wakes via Crafty on
join; after the idle minutes with nobody playing, it stops again
([INSTALL.md](INSTALL.md) §10).

> **Honestly missing screenshot — sleeping entry in a Minecraft client.**
> No Minecraft GUI client was launched for this walkthrough (the project's
> bot tooling speaks the protocol but has no server-list GUI), so there is
> no screenshot of the sleeping entry to show. Rather than fake one, the
> check above is given as text; the behavior itself is live-verified (see
> the compatibility table in [ARCHITECTURE.md](ARCHITECTURE.md)).

## If something above doesn't match your panel

- Switch shows **Unavailable** / status stuck: admin API unreachable from
  Crafty — check the Step 2 files, `extra_hosts`, and that Front Door is
  running ([INSTALL.md](INSTALL.md) §13).
- Switch or credits card **missing entirely**: patch not loaded —
  redo Step 0 and [INSTALL.md](INSTALL.md) §14.
- `FRONTDOOR_PORT_IN_USE`: another process owns the allocated port —
  protective refusal, see [INSTALL.md](INSTALL.md) §13.
