# Development Environment Record (2026-12-13)

## Wyse 5070 (`wyse5070thin`, Ubuntu 26.04.1 LTS, x86_64, 4 cores, 3.3 GiB RAM)
SSH alias `wyse-muse` → `bobcat@192.168.1.244:22` (LAN, key auth; does not transit Caddy/cloudflared/Tailscale). No passwordless sudo (`sudo -n` fails) — systemd changes requiring sudo are run by the user in their own terminal.

### Temporary workload shutdown (preparation, reversible, nothing deleted)
Gracefully stopped all 6 Docker containers and left Docker itself running:

| Container | Stop result |
|---|---|
| coder, coder-db, forgejo, forgejo-runner-runner-1, forgejo-runner-dind-1 | `Exited (0)` |
| faithtech | `Exited (137)` — ignored SIGTERM through the 30 s grace period and was killed; container/image/volumes preserved |

`caddy` and `cloudflared` were stopped by the user (`systemctl stop`, not disabled). SSH, Tailscale (100.91.190.67), networking, Docker/containerd left running. RAM used: 945 MiB → 648 MiB after both steps.

**Restart (rollback):**
```bash
docker start coder coder-db forgejo faithtech forgejo-runner-runner-1 forgejo-runner-dind-1
sudo systemctl start caddy cloudflared   # user-run
```

### Rust toolchain (user-local, no sudo)
- rustup 1.29.3, default toolchain `stable-x86_64-unknown-linux-gnu`
- rustc/cargo **1.100.1** (2026-11-25), rustfmt 1.11.0, clippy 0.1.100; disk ~645 MiB
- Login shells get `~/.cargo/bin` on PATH (rustup edits `~/.profile`); non-login SSH commands need `. "$HOME/.cargo/env"` or `export PATH="$HOME/.cargo/bin:$PATH"`.
- Smoke test: `cargo new` + build + run hello-world in `~/dev/toolchain-smoke` — passed.
- Present already: gcc 15.2, make, perl, python3 3.14.4, git 2.53, Docker 29.10 / Compose v5.8.
- Missing (apt, needs user's sudo; **not required** for planned rustls-based deps): `pkg-config`, `jq`. Optional user command: `sudo apt-get install -y pkg-config jq`.

### Tools installed by the agent on the Wyse (user-local only) — removal
Authorized 2026-12-13: anything safe/user-local that cannot brick the machine. No system (apt/sudo) packages were installed by the agent. Everything below is removable without touching production services:
- **cargo-audit 0.23.0** (`cargo install cargo-audit --locked`, 2026-12-13; advisory DB cache under `~/.cargo/advisory-db`). Purpose: scan `Cargo.lock` vs the RustSec advisory DB. Remove: `cargo uninstall cargo-audit` (or `rm -f ~/.cargo/bin/cargo-audit`) and `rm -rf ~/.cargo/advisory-db`; verify with `cargo audit --version` (should fail afterwards).
- **JRE 25 copy** at `~/dev/jdk25` (copied out of the Crafty image for the outside-image test; `conf/` and `lib/security/cacerts` dereferenced from the container `/etc`). Remove: `rm -rf ~/dev/jdk25`.
- **Outside-image Crafty test rig** at `~/dev/crafty-outside/` (git worktree of pinned source + patch, Python venv, logs/pid, `frontdoor-*` secret files `0600`). Stop if running (guarded; a stale pidfile must never signal a reused PID): `PIDF=~/dev/crafty-outside/crafty.pid; [ -f "$PIDF" ] && kill -0 "$(cat "$PIDF")" 2>/dev/null && kill "$(cat "$PIDF")"` — then confirm `:8445` no longer answers (`curl -sk -m 5 https://127.0.0.1:8445/api/v2/crafty/check/` fails) before removing. Remove: `git -C ~/dev/crafty-4-v4.11.1 worktree remove --force ~/dev/crafty-outside/src && git -C ~/dev/crafty-4-v4.11.1 worktree prune`, then `rm -rf ~/dev/crafty-outside`. (Removal commands below assume cargo/rustup on PATH — source `~/.cargo/env` in non-login shells first.)
- **Rust toolchain** (above): remove with `rustup self uninstall` (deletes `~/.cargo` + `~/.rustup` and cleans the PATH lines rustup added to shell profiles) — note this also removes cargo-audit above.

### Isolated real Crafty 4 (primary integration target — see D-001/D-002)
- Source clone (study/patch base): `~/dev/crafty-4-v4.11.1` (tag `v4.11.1`, commit `c5c08eff…`, ~103 MiB)
- Isolated instance: `~/dev/crafty4-isolated/` (`compose.yml`, own `data/` volumes: backups/logs/servers/config/import)
- Image: `registry.gitlab.com/crafty-controller/crafty-4:4.11.1@sha256:e40accbe…` (2.67 GB), `restart: "no"`, memory cap **2 GiB** (raised from 1.5 GiB for the G-C1 Minecraft server), 2 CPUs
- Ports: `192.168.1.244:8444 → 8443` (HTTPS, LAN interface only — changed from loopback for browser access per user decision 2026-12-13; not `0.0.0.0`, no public exposure, no firewall changes made) plus loopback-only Minecraft publishes `127.0.0.1:25566 → 25566` (GC1) and `127.0.0.1:25570 → 25565` (test_by_user, added 2026-12-13 for the M5 second-backend test; pre-change backup `compose.yml.pre-m5-test`).
- Browser access path used for G-C1: Windows-user trust of this instance's self-signed cert (CN `ed127545d298`, SANs include `localhost`/`127.0.0.1`; added to the **current-user** Root store with user acceptance — removable via certmgr) + SSH tunnel `localhost:8444 → 192.168.1.244:8444` via `ssh wyse-muse` (ephemeral; stop tunnel process when done).
- Idle usage measured: ~88 MiB at first boot (~151–162 MiB after a server run), ~0.2% CPU. Host available RAM 2.6 GiB with Crafty alone, 2.2 GiB with the test server running.
- Default admin credentials were generated by Crafty into `data/config/default-creds.txt` (`0600`, on the Wyse only — **values are never copied into this repo**). Rotation deferred by user decision (dev-only instance); Front Door automation uses the dedicated least-privilege user/key instead (below).
- Control: `docker compose -f ~/dev/crafty4-isolated/compose.yml up -d|down` (note: `down` here only removes this isolated test container; data dir persists). Note: container received an external clean SIGTERM once (2026-12-13 10:14, actor unknown) — with `restart: "no"` it stays down until manually started.
- **Trial Front Door patch applied to the running container** (in addition to the source clone): `front_door.py` handler + route + Config-page switch; survives `docker restart`, lost on container recreate (reapply [crafty-patch/front_door_config_switch.patch](../crafty-patch/front_door_config_switch.patch) in the source/image then).

### G-C1 test server (isolated instance only)
- `GC1-Minimal-26.2` (id `d4e897b0-…-547333fce609`), vanilla 26.2, container port **25566** (published on host loopback only: `127.0.0.1:25566 → 25566`), dir `data/servers/<id>/`
- JVM (Crafty-generated): `java -Xms250M -Xmx750M -jar vanilla.jar nogui` on container-default OpenJDK 25.0.5
- Minimized `server.properties`: flat world, `generate-structures=false`, view+simulation distance 2, peaceful, `online-mode=false`, `white-list=false`, `accepts-transfers=true`, `max-players=5`, seed 1 (full file in server dir; not a production template). Two test-only adjustments after G-C1: `server-ip=` blank (a container-loopback bind is unreachable via Docker's published port — host probes get refused; still only published on host loopback) and `network-compression-threshold=-1` (keeps the fake-client E2E on the plain login path; relay to real clients is opaque either way)
- Host reachability: compose publishes `127.0.0.1:25566 → 25566` (loopback only) so the host-side Front Door can probe/proxy the containerized backend. On a normal same-host (non-container) deployment the intended bind remains `server-ip=127.0.0.1` with no publishing needed
- Measured: start→"Done" ≈21 s (spawn prep 1,088 ms), Java RSS ≈494 MiB, stop→saved+exited ≈5 s poll, world 124.8 MB (all 3 dimensions generated on first boot — vanilla floor)
- Front Door automation identity: user `frontdoor` (uid 3) + role `front door automation` (COMMANDS-only; covers GC1 and, since the 2026-12-13 M5 merge, also `test_by_user`) + API key `frontdoor-gc1` (`full_access=false`); bearer + user password stored `0600` in `~/dev/crafty4-isolated/` (`frontdoor-key.txt`, `frontdoor-user-password.txt`) — never in this repo. Admin-owned scoped keys see zero servers (admin has no roles) — do not reuse that pattern.
- `test_by_user` (id `0fe14167-…-4705b4`, user-created via the Crafty UI, never started by the user): wizard fetched vanilla **26.4** (protocol 778) with `-Xms500M -Xmx1000M`; for the M5 drill its jar was temporarily swapped for the pinned 26.2 jar and swapped back afterwards (a 26.2-generated `world/`/`logs/` from that test boot remain in its dir — delete them in Crafty if unwanted), and its properties were restored byte-for-byte to the pristine 2-line file (journal-managed keys removed again; `eula.txt` left in Crafty's canonical no-trailing-newline format so a UI start works). Compose publishes `127.0.0.1:25570 → 25565` for it (backup `compose.yml.pre-m5-test`).

## Minecraft Wiki offline reference (Windows-local)
- Archive: `minecraft.wiki_en_all_full_2026-11/minecraft.wiki_en_all_full_2026-11.zim` (2,391,167,713 bytes; SHA-256 + internal MD5 verified — [references/minecraft-wiki/SOURCE.md](../references/minecraft-wiki/SOURCE.md)). Identity from contents: Minecraft Wiki, `minecraft.wiki_en_all` full, updated 2026-11-19, 66,269 articles.
- Reader: official Kiwix tools **3.8.1** win-x86_64 (MD5-verified download) extracted to `references/minecraft-wiki/tools/extracted/` (gitignored, user-local, no installer). Wrapper: `references/minecraft-wiki/scripts/wiki.py selftest` passes (search + article + section + canonical URL). Not copied to the Wyse (see D-007); Wyse fallback packages recorded in [references/minecraft-wiki/README.md](../references/minecraft-wiki/README.md).

## Reboot record (2026-12-13)
- User installed a reboot-only sudoers rule (`/etc/sudoers.d/muse-reboot`: `bobcat … NOPASSWD: /usr/bin/systemctl reboot` — verified: that exact command allowed, `systemctl stop` still requires password). Agent rebooted the Wyse with it; back online in ~1 minute (SSH attempts at 20:12:50→20:13:26 local).
- Post-boot state verified: production containers stayed down (explicit stops respected), **Caddy/cloudflared auto-started again** (enabled services — re-stop manually if the quiet dev state is wanted), isolated Crafty stayed down (`restart: "no"`) until manually started via its Compose file (trial patch in container layer intact, endpoint answering).

## Front Door build (M1–M5, 2026-12-13)
- Source: Windows workspace (primary, git). Wyse build mirror: `~/dev/custom-crafty/` — sync by `scp` of [src/](../src/), [tests/](../tests/), [tools/](../tools/), [Cargo.toml](../Cargo.toml), [Cargo.lock](../Cargo.lock), [examples/](../examples/) (target/ and wiki archive never synced).
- Build/test: `. $HOME/.cargo/env; cd ~/dev/custom-crafty && cargo test` → **41 passed** (config/registry/crafty/admission/auth/proto/status/backend/listener/properties/admin tests); `cargo clippy --all-targets` clean (0 warnings); `cargo fmt` applied (formatted sources copied back to Windows). Release binary: `cargo build --release` → `target/release/frontdoor` (run with `--config <toml>`).
- Smoke (M1): `frontdoor --config examples/frontdoor.toml` bound 25565/25567/25569, accepted+closed placeholder connections per backend, persisted `frontdoor-state.json`, SIGTERM exit 0.
- Live E2E (M2–M4, 2026-12-13; harness now in repo `tests/e2e-run.sh` + `tests/e2e_fake_client.py`): GC1 config (public 25567 → local 25566, idle 15s): sleeping status (no wake) → login held with keep-alives → Transfer at ~22s → backend Login Success + config packets `[1,12,14,4]` via relay → disconnect → idle-stop via Crafty. **PASS**, incl. second-cycle-in-one-process and early-disconnect-during-Starting regressions. Online-mode path: unit-tested only (hash vectors, RSA, CFB8 vector/duplex — the fake client is offline-only) but **not** live-verified against a real Mojang account (none available) — PARTIAL. `cargo-audit` 0.23.0 (installed 2026-12-13, see Tools above): first scan found **rsa 0.9.10 RUSTSEC-2023-0071** (Marvin timing attack, medium) — fixed by upgrading to rsa 0.10 (+rand 0.10, `pkcs1v15` feature); rescan **clean** (193 dependencies, exit 0).
- Deps resolved on first build (tokio 1.54.2, serde/toml/tracing — see committed [Cargo.lock](../Cargo.lock)).
- **Outside-image test (2026-12-13) PASS:** Crafty v4.11.1 run directly on the Wyse host (no Docker): git worktree of the pinned source + our Config-page patch, Python 3.14.4 venv (`--without-pip` + `get-pip.py` bootstrap — host lacks `python3.14-venv`/`ensurepip`; `requirements.txt` then installed cleanly), `https_port=8445`, fresh minimized server `Outside-Minimal-26.2` (`87ea7a84-…-5ec0`, port 25568, true loopback topology `server-ip=127.0.0.1`, no port publishing), scoped `frontdoor` identity created the same way. JRE 25 was copied out of the Docker image, but its `conf/` is an absolute symlink into the container `/etc` — on the host Java died instantly (`InternalError: Error loading java.security file`, first E2E cycle timed out at 300s); dereferencing `conf/` from `/etc/java-25-openjdk` and `lib/security/cacerts` fixed it (manual launch reached "Done"). Full regression (`tests/e2e-run.sh`, public 25570 → local 25568) then **PASS**: two wake cycles in one process (Transfer at 18.2s each) + early-disconnect idle-stop. Outside instance stopped cleanly afterwards (pid file kill, `:8445` down); its state remains under `~/dev/crafty-outside/` for reuse. This proves the Front Door against non-Docker Crafty, not only the image.
- **M5 live drills (2026-12-13) PASS:** `tests/e2e_admin_drill.py` — admin 401 without token, journal apply/restore, disable-by-Crafty-UUID closes the public port and restores properties, kill-9 crash recovery, simulated crash-mid-disable (registry disabled + live journal) reconciliation on restart, real wake/Transfer cycle, idle-stop; `tests/e2e_second_backend_drill.py` — `test_by_user` dynamically registered (no restart) alongside GC1 in one process (`loopback_bind=false`, `bind_port=25565`, host publish `25570→25565`), sleeping status on 25571, duplicate-register 409, full wake/Transfer/idle-stop cycle (~20s), GC1 unaffected, unregister restores properties. Both drills use admin port **26566** (`M5_ADMIN_PORT`) vs the example default 26565. Regression `tests/e2e-run.sh` re-run green after M5 hardening (incl. auto-generation of `/tmp/frontdoor-e2e.toml` from `tests/frontdoor-e2e.toml` and nonzero-exit-on-failure harness behaviour). Eula quirk found en route: Crafty compares the eula first line unstripped — `eula=true\n` silently refuses to spawn (see UPDATING.md troubleshooting). Prism real-client attempt (2026-12-13): drove the running 26.2 client by keyboard to the Multiplayer screen (synthetic mouse clicks don't register on the GLFW window; Tab/Enter do), where a **Windows Firewall prompt for javaw** appeared — that SYSTEM-integrity dialog rejects synthetic input, so the test stopped there by design (no firewall rule created by the agent; the user clicks Allow/Cancel on return). Minecraft was closed afterwards and the Front Door stopped; real-client login remains pending that one click.

## Windows workspace
`C:\Users\ascen\Documents\custom-crafty` — git repo, source editing + documentation. No Rust/Docker on Windows by design (D-004).
