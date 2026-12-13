# Minecraft Front Door for Crafty Controller 4

## Start here — the projects this one builds on

- **Base platform: [Crafty Controller 4](https://gitlab.com/crafty-controller/crafty-4)** — https://gitlab.com/crafty-controller/crafty-4
  Go to the Crafty project for the server manager this Front Door plugs into. This repository is a companion service *for* Crafty; it does not replace it.
- **Reference studied: [Brett-D/mc-frontdoor](https://github.com/Brett-D/mc-frontdoor)** — https://github.com/Brett-D/mc-frontdoor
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

## Status

Design/research phase, environment verified (2026-12-13): real isolated Crafty 4.11.1 on the
development machine, a minimized real Minecraft 26.2 test server (lifecycle proven through the
Crafty API and the Crafty UI), and the full Minecraft Wiki available offline for protocol
research. The Rust Front Door itself is next (milestone M1); Minecraft protocol behaviour is
implemented version-by-version against real servers — see the milestone plan and compatibility
notes in the docs below. Nothing here is deployed to production.

Dig deeper:

- `docs/CRAFTY-API.md` — complete verified Crafty API reference (required endpoints, auth model, spec discrepancies)
- `docs/ARCHITECTURE.md` — design, verified Crafty API facts, risks
- `docs/DECISIONS.md` — decision log (D-001 real Crafty first, D-008 clean rewrite, D-009 UI route)
- `docs/MILESTONES.md` — milestone plan & gates (G-C1 passed: real minimized 26.2 lifecycle)
- `docs/WIKI-RESEARCH.md` — what the offline wiki does/doesn't prove for the protocol work
- `docs/ENVIRONMENT.md` — dev environment, versions, restart commands
- `crafty-patch/` — trial Crafty patch adding the Front Door switch to the server Config page
- `references/minecraft-wiki/` — how the offline Minecraft Wiki archive is searched/retrieved

No secrets belong in this repository. Crafty credentials live only on the development machine.
