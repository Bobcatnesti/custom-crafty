# Minecraft Front Door for Crafty Controller 4

## Start here — the projects this one builds on

- **Base platform: [Crafty Controller 4](https://gitlab.com/crafty-controller/crafty-4)** — <https://gitlab.com/crafty-controller/crafty-4>
  Go to the Crafty project for the server manager this Front Door plugs into. This repository is a companion service *for* Crafty; it does not replace it.
- **Reference studied: [Brett-D/mc-frontdoor](https://github.com/Brett-D/mc-frontdoor)** — <https://github.com/Brett-D/mc-frontdoor>
  An existing wake-on-join front door for a single Minecraft server. We studied its protocol handling, edge cases, and test approach as research material. Per our decision D-008 this project is a **clean rewrite developed from scratch** — Brett-D's code is **not** copied as the foundation of this implementation.

## What this is, and why

Minecraft servers usually run 24/7 and burn CPU/RAM (and cloud money) even when nobody is playing.
This project adds a small always-on **Front Door** in front of your Crafty-managed Minecraft
servers (Java and Bedrock) so that:

- a stopped server still shows a **"sleeping — join to start"** status in the server list,
- an authorized player joining **wakes the right backend through Crafty** (and only that one),
- unauthorized players are turned away **without waking anything**,
- players wait through startup and are transferred in automatically when the backend is ready,
- backends **stop again when idle**, so you only pay for uptime while someone is actually playing.

One shared Front Door process serves many backends: each backend gets its own public port that
maps to a private localhost port, its own lifecycle, its own `online-mode` / `white-list` rules,
and its own Crafty server ID. No hostname tricks required — the port you connect to *is* the
routing.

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

**No — and it's important to understand why before you install anything.** The Front Door is
**not** a Crafty plugin you drop into Crafty (Crafty has no plugin system for this), and there is
**no downloadable release yet** — the Rust core service (M1–M4) is implemented and tested, with
packaging/admin endpoint still to come (M5+). What you
*will* do, once M1+ lands, is connect three pieces that already exist around each other:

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

1. **Keep your Crafty install as-is** (the base platform — link at the top of this page).
   The Front Door talks to it through its official v2 API; it never replaces Crafty.
2. **Create the automation identity in Crafty** (one-time, ~2 minutes):
   a role granting the backend server(s) the `COMMANDS` permission, a dedicated user
   (e.g. `frontdoor`) in that role, and an API key for that user with `full_access: false`.
   (Why not just use your admin account? A scoped key on a superuser silently sees *zero*
   servers — verified live; see [docs/CRAFTY-API.md](docs/CRAFTY-API.md).)
   Or let the included provisioner do all of it idempotently:
   `python3 tools/provision-frontdoor-user.py --base-url <crafty-url> --admin-creds-file <creds.json> --server-id <uuid> --token-out <token-file>`
   (add `--insecure` only for the self-signed dev cert; `--check` verifies an existing setup).
3. **Install the Front Door binary next to Crafty** — same host or same LAN, Linux binary or
   Docker image (both planned delivery forms). Give it: Crafty base URL (localhost/LAN only —
   the Crafty API must **not** be exposed to the public internet for this), the key from a
   protected `0600` file, one port mapping per backend (`public → 127.0.0.1:local`), and the
   public hostname/IP players will use in transfer packets.
4. **Apply the small Crafty patch** ([crafty-patch/](crafty-patch/) in this repo) and restart Crafty once.
   That adds the **Front Door switch on each Minecraft (Java/Bedrock) server's Config page**.
   It is a 3-file patch against Crafty 4.11.1 — rebuild/redeploy Crafty with it; there is no
   plugin install button. (The patch was trial-verified on an isolated Crafty; until the Rust
   service exists the switch honestly reports "unavailable".)
5. **Flip the switch per server.** Enabling backs up that server's `server.properties`, sets it
   to `server-ip=127.0.0.1` + its assigned local port + `accepts-transfers=true` (preserving its
   own `online-mode`/`white-list`), registers the public→local mapping, and restarts the backend
   through Crafty. Disabling reverses it. Nothing else about your servers changes.
6. **Point players at the public ports** and forward *only those ports* (Front Door) at your
   router/firewall. Backends and the Crafty API stay off the public internet.

So the honest one-liner: **download the Front Door binary + apply the tiny Crafty patch +
create the scoped key + flip the switch per server** — after that first setup it runs
automatically (wake on join, sleep when idle), with no per-player or per-join manual steps.

> Status today: steps 2 and 4 are proven on an isolated Crafty (G-C1); steps 3/5 are built
> by milestones M1–M7. Until a release is published, clone this repo and build from source
> (Rust toolchain on Linux) — see [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md) for the exact dev setup used.

## Status

Implementation is underway (M1–M4, 2026-12-13): the Rust Front Door skeleton, status handling,
26.2 lifecycle/hold/transfer, and admission (offline + online-mode paths) pass unit tests and a
live end-to-end run against a real Minecraft 26.2 server (two wake cycles + idle-stop regressions
green; online-mode Mojang verification unit-tested, live-account test pending). The environment is fully verified
first: real isolated Crafty 4.11.1, a minimized real Minecraft 26.2 test server (lifecycle
proven through the Crafty API and UI), and the full Minecraft Wiki available offline for
protocol research — see the milestone plan and compatibility notes in the docs below.
Nothing here is deployed to production.

Dig deeper:

- [docs/CRAFTY-API.md](docs/CRAFTY-API.md) — complete verified Crafty API reference (required endpoints, auth model, spec discrepancies)
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — design, verified Crafty API facts, risks
- [docs/DECISIONS.md](docs/DECISIONS.md) — decision log (D-001 real Crafty first, D-008 clean rewrite, D-009 UI route)
- [docs/MILESTONES.md](docs/MILESTONES.md) — milestone plan & gates (G-C1 passed: real minimized 26.2 lifecycle)
- [docs/WIKI-RESEARCH.md](docs/WIKI-RESEARCH.md) — what the offline wiki does/doesn't prove for the protocol work
- [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md) — dev environment, versions, restart commands
- [docs/UPDATING.md](docs/UPDATING.md) — for future agents: what to do when Crafty/Minecraft updates break this
- [crafty-patch/](crafty-patch/) — trial Crafty patch adding the Front Door switch to the server Config page
- [references/minecraft-wiki/](references/minecraft-wiki/) — how the offline Minecraft Wiki archive is searched/retrieved

## License

Original code and documentation in this repository: **MIT** — see [LICENSE](LICENSE).
The Crafty patch in [crafty-patch/](crafty-patch/) modifies GPL-3.0 Crafty code and is therefore
**GPL-3.0** (distributing a patched Crafty must comply with the GPL — see that folder's README).
The Front Door itself is a separate clean-room service that only talks to Crafty over its API.

No secrets belong in this repository. Crafty credentials live only on the development machine.
