# Minecraft Front Door for Crafty Controller 4

> Resuming work in this repository? Read [CONTINUE.md](CONTINUE.md) (short
> handoff) and [docs/CONTINUATION.md](docs/CONTINUATION.md) (dated resume log)
> first.

## Start here — the projects this one builds on

- **Base platform: [Crafty Controller
  4](https://gitlab.com/crafty-controller/crafty-4)** —
  <https://gitlab.com/crafty-controller/crafty-4> Go to the Crafty project for
  the server manager this Front Door plugs into. This repository is a companion
  service *for* Crafty; it does not replace it.
- **Reference studied:
  [Brett-D/mc-frontdoor](https://github.com/Brett-D/mc-frontdoor)** —
  <https://github.com/Brett-D/mc-frontdoor> An existing wake-on-join front door
  for a single Minecraft server. We studied its protocol handling, edge cases,
  and test approach as research material. Per our decision D-008 this project is
  a **clean rewrite developed from scratch** — Brett-D's code is **not** copied
  as the foundation of this implementation.

## What this is, and why

Minecraft servers usually run 24/7 and burn CPU/RAM (and cloud money) even when
nobody is playing. This project adds a small always-on **Front Door** in front
of your Crafty-managed Minecraft servers (Java and Bedrock) so that:

- a stopped server still answers the server-list ping with **its own last-known
  status at 0 players** (Front Door is invisible in the list — no added
  "sleeping" text),
- an authorized player joining **wakes the right backend through Crafty** (and
  only that one),
- unauthorized players are turned away **without waking anything** (on backends
  that enforce a whitelist; with `white-list=false` any valid name wakes and the
  backend itself re-authenticates after transfer),
- players with a matching protocol version wait through startup and are
  transferred in automatically when the backend is ready (other versions are
  woken in the background and asked to reconnect),
- backends **stop again when idle** (unless auto-shutdown is disabled for that
  backend), so you only pay for uptime while someone is actually playing.

One shared Front Door process serves many backends: each backend gets its own
public port that maps to a private localhost port, its own lifecycle, its own
`online-mode` / `white-list` rules, and its own Crafty server ID. No hostname
tricks required — the port you connect to *is* the routing.

## How it works

```mermaid
flowchart TD
    P[Player] -->|joins the public port| FD[Front Door<br/>single shared process]
    FD -->|status ping while backend sleeps| SLEEP[Show sleeping status<br/>never starts the server]
    SLEEP --> P
    FD -->|join attempt| ADM{That backend's own<br/>online-mode + whitelist?}
    ADM -->|not allowed| KICK[Kick the player<br/>backend stays asleep]
    ADM -->|allowed| WAKE[Wake via Crafty API<br/>start_server]
    WAKE --> HOLD[Hold the player during startup<br/>Configuration state + keep-alives]
    HOLD -->|backend answers status pings| XFER[Transfer packet<br/>back through the Front Door]
    XFER --> PROXY[Proxy to 127.0.0.1:local backend port]
    PROXY --> MC[Minecraft server<br/>Java / Bedrock]
    MC -->|last player leaves + idle timeout| STOP[Crafty API stop_server]
    STOP -.-> FD
    ADMIN[Admin in Crafty UI] -->|Front Door switch<br/>on the server Config page| FD
```

## Install & connect to Crafty — is it just "download and it works"?

**No — and it's important to understand why before you install anything.** The
Front Door is **not** a Crafty plugin you drop into Crafty (Crafty has no plugin
system for this), and there is **no published release yet** — the Rust core
service, the dynamic admin API, and the Crafty-handler proxy wiring (M7,
implemented 2026-12-13) are implemented and tested; M10 now provides a
`Dockerfile` and `packaging/release.sh`, but nothing is published yet. Until
then you build from source (step 3) and connect the pieces below — **starting
with patching Crafty (step 2)**, or the switch will never appear. Full
walkthrough: [docs/INSTALL.md](docs/INSTALL.md) (patch-first), with screenshots
in [docs/INSTALL-SCREENSHOTS.md](docs/INSTALL-SCREENSHOTS.md).

```mermaid
flowchart LR
    subgraph Crafty["Crafty Controller 4 (your existing install)"]
        UI["Server Config page<br/>Front Door switch"]
        API["Crafty API v2<br/>start/stop, server list"]
    end
    subgraph Host["Same machine / LAN as Crafty"]
        FD2["Front Door binary<br/>(this project, Rust)"]
        TOK[("Scoped API key<br/>dedicated frontdoor user")]
    end
    MC2["Minecraft backend(s)<br/>bind 127.0.0.1 only"]
    UI -->|your patch,<br/>see crafty-patch/| API
    FD2 -->|Bearer token| API
    FD2 -->|wake / status probe / proxy| MC2
    TOK -.->|read by| FD2
```

1. **Keep your Crafty install as the base platform** (link at the top of this
   page) — you add a patch in step 2, but Front Door never replaces Crafty. It
   talks to Crafty through its official v2 API.
2. **Patch Crafty first** ([crafty-patch/](crafty-patch/) in this repo): in a
   fresh checkout of the pinned Crafty 4.11.x baseline (**4.11.2**; 4.11.1
   remains trusted), `git apply` the shipped 4-file patch (or run
   `python3 crafty-patch/reapply.py <crafty-checkout>`), rebuild/redeploy Crafty
   with it, and restart Crafty once. That adds the **Front Door switch on each
   Minecraft (Java/Bedrock) server's Config page** — there is no plugin install
   button. The switch was verified live on an isolated 4.11.1 instance
   (render/Save/Cancel/audit, handler proxy to the Rust admin API) and passed
   the full flip-on → auto-enroll → flip-off → properties-restore checklist on
   4.11.2 (2026-12-21, family A). `reapply.py` carries a version gate driven by
   `crafty-patch/version-manifest.json` (families A–D, Crafty 4.0.0-beta–4.11.2;
   the 4.0.0 alphas are unsupported) plus anchor fallback for future Crafty
   updates (repair manual: [docs/INSTALL.md](docs/INSTALL.md) §14).
3. **Build and place the Front Door binary next to Crafty** — same host or same
   LAN. There is no published binary or container image yet (build them with
   `Dockerfile` or `packaging/release.sh`), so build from source on a Linux
   machine with a Rust toolchain: `cargo build --release` produces
   `target/release/frontdoor`; run it with `--config <path-to-frontdoor.toml>`
   (see `examples/frontdoor.toml`). Give it: Crafty base URL (localhost/LAN only
   — the Crafty API must **not** be exposed to the public internet for this),
   the key from a protected `0600` file, one port mapping per backend
   (`public → 127.0.0.1:local`), the public hostname/IP players will use in
   transfer packets, and — if you enable the `[admin]` API — its bearer token
   from a `0600` token file (required for any admin bind).
4. **Create the automation identity in Crafty** (one-time; do this **before**
   anyone flips a switch — enrollment aborts if the role is missing): a role
   granting the backend server(s) the `COMMANDS` permission, a dedicated user
   (e.g. `frontdoor`) in that role, and an API key for that user with
   `full_access: false`. (Why not just use your admin account? A scoped key on a
   superuser silently sees *zero* servers — verified live; see
   [docs/CRAFTY-API.md](docs/CRAFTY-API.md).) Or let the included provisioner do
   all of it idempotently:
   `python3 tools/provision-frontdoor-user.py --base-url <crafty-url> --admin-creds-file <creds.json> --server-id <uuid> --key-name frontdoor --token-out <token-file>`
   (prefer `uv run python …` where uv is installed, per [AGENTS.md](AGENTS.md);
   on Linux/Wyse plain `python3` works, in the Windows workspace `python`; add
   `--insecure` only for the self-signed dev cert; `--check` re-verifies role
   coverage, user/key existence and scoped-key shape afterwards).
5. **Enable each backend.** Keep at least one `[[backends]]` seed entry in the
   TOML (startup requires it — see [docs/INSTALL.md](docs/INSTALL.md) §4). With
   `[enroll] enabled = true`, flipping the Config-page switch **and clicking
   Save** auto-enrolls the server: it grants the automation role `COMMANDS`
   (existing grants preserved), allocates ports, journal-backs-up that server's
   `server.properties`, applies `server-ip` (127.0.0.1 for same-host
   `loopback_bind`, blank for Docker-published), `server-port` (its in-namespace
   bind port) and `accepts-transfers=true` while preserving its own
   `online-mode`/`white-list`, and starts listening on the public port. (Bedrock
   caveat: switch-enrolled backends are Java-shaped — add
   `public_udp_port`/`local_udp_port` per [docs/INSTALL.md](docs/INSTALL.md)
   §6.) Enabling does **not** restart or stop the Minecraft server. Disabling
   (flip off + Save) stops listening and restores the original properties from
   the journal, leaving any running Minecraft server untouched. Changing
   auto-shutdown/idle settings on a listening backend briefly restarts its
   listener so the new values take effect.
6. **Point players at the public ports** and forward *only those ports* (Front
   Door) at your router/firewall. Backends and the Crafty API stay off the
   public internet.

So the honest one-liner: **patch Crafty + create the scoped key + build Front
Door + flip the switch (and Save) per server** — after that first setup it runs
automatically (wake on join, sleep when idle), with no per-player or per-join
manual steps.

> Status today: the steps above are proven live on isolated Crafty instances
> (4.11.1 during development; the Config-page switch's full flip cycle also on
> 4.11.2, 2026-12-21), including the switch end-to-end
> (render/Save/Cancel/audit, auto-enroll, port-conflict alert) and a bot-player
> sweep of all 51 Java protocols through real Crafty. Until a release is
> published, clone this repo and build from source (Rust toolchain on Linux) —
> see [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md) for the exact dev setup used.

## Status

Implementation is complete through the 2026-12-21 audit round, the
Crafty-compatibility documentation set and M9/M10 (load test, packaging,
rollback drill; the GitHub release workflow awaits a token with `workflow`
scope): the Rust Front Door (status/hold/transfer/relay, admission, dynamic
admin API, journaled properties, Crafty Config-page switch with auto-enroll)
passes **73 unit tests** with clippy clean, a mock-only status load sweep passed
at 256 concurrency (0 errors, p99 88 ms, 11 MB RSS), and is live-verified
against real isolated Crafty (4.11.1 during development; `main` now tracks
4.11.2) — **all 51 Java protocol rows (47–778) bot-verified end-to-end through
real Crafty**, Bedrock RakNet-era relay tested (BDS 1.21.44.01), and a real
signed-in Bedrock client joined through the NetherNet-era path on BDS 1.26.71.1
(2026-12-21; the fake-client session remains gated at BDS's `37` response, so
that table row stays PARTIAL), online-mode Mojang Java login unit-tested only
(no real account available — the main Java path known to be unverified live; see
INSTALL.md §16 for the full list). Crafty patch compatibility is documented
across the supported Crafty 4.x range (4.0.0-beta–4.11.2; families A–D) in
[docs/crafty/INDEX.md](docs/crafty/INDEX.md), with per-family evidence levels in
[compatibility/FEATURE-PARITY.md](docs/crafty/compatibility/FEATURE-PARITY.md).
The environment is verified: real isolated Crafty, real Minecraft servers per
era, and the full Minecraft Wiki available offline for protocol research — see
the milestone plan and compatibility notes in the docs below. Nothing here is
deployed to production.

Dig deeper:

- [docs/INSTALL.md](docs/INSTALL.md) — install & operations guide: build, both
  deployment shapes, ports, enrollment, troubleshooting, and the full
  Crafty-patch repair/port manual
- [docs/INSTALL-SCREENSHOTS.md](docs/INSTALL-SCREENSHOTS.md) — screenshot
  walkthrough companion: patch Crafty first (Edge captures of login → server
  list → Config-page Front Door switch → credits card), then
  build/configure/enroll Front Door
- [docs/CRAFTY-API.md](docs/CRAFTY-API.md) — complete verified Crafty API
  reference (required endpoints, auth model, spec discrepancies)
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — design, verified Crafty API
  facts, risks
- [docs/DECISIONS.md](docs/DECISIONS.md) — decision log (D-001 real Crafty
  first, D-008 clean rewrite, D-009 UI route)
- [docs/MILESTONES.md](docs/MILESTONES.md) — milestone plan & gates (G-C1
  passed: real minimized 26.2 lifecycle)
- [docs/WIKI-RESEARCH.md](docs/WIKI-RESEARCH.md) — what the offline wiki
  does/doesn't prove for the protocol work
- [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md) — dev environment, versions,
  restart commands
- [docs/SMALL-MODEL-GUIDE.md](docs/SMALL-MODEL-GUIDE.md) — step-by-step
  maintenance recipes for small/local models (4B / 6 GB VRAM) and new humans;
  start with [AGENTS.md](AGENTS.md)
- [docs/PORTABLE-PROMPT.md](docs/PORTABLE-PROMPT.md) — the same small-model
  prompt pack as an infrastructure-neutral template for any project
- [CONTINUE.md](CONTINUE.md) — short project handoff: status, completed work,
  remaining items, exact commands, git state
- [docs/CONTINUATION.md](docs/CONTINUATION.md) — dated resume log: current
  resume point, done vs remaining work, live-state facts, audit sequence (read
  first after any break)
- [docs/crafty/INDEX.md](docs/crafty/INDEX.md) — Crafty compatibility docs
  entry: branch matrix, families A–D, per-family source mappings, feature
  parity, porting knowledge base
- [docs/UPDATING.md](docs/UPDATING.md) — for future agents: what to do when
  Crafty/Minecraft updates break this
- [crafty-patch/](crafty-patch/) — Crafty patch adding the Front Door switch to
  the server Config page (plus `version-manifest.json`; `BACKPORT.md` lives on
  the compatibility branches)
- [references/minecraft-wiki/](references/minecraft-wiki/) — how the offline
  Minecraft Wiki archive is searched/retrieved

## License

Original code and documentation in this repository: **MIT** — see
[LICENSE](LICENSE). The Crafty patch in [crafty-patch/](crafty-patch/) modifies
GPL-3.0 Crafty code and is therefore **GPL-3.0** (distributing a patched Crafty
must comply with the GPL — see that folder's README). The Front Door itself is a
separate clean-room service that only talks to Crafty over its API.

No secrets belong in this repository. Crafty credentials live only on the
development machine.
