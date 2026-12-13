# Minecraft Front Door for Crafty Controller 4

A single shared Rust/Tokio front-door process for multiple Minecraft servers managed by Crafty Controller 4: players connect to per-backend public ports, can see sleeping-server status, and authorized players wake the right backend through Crafty.

**Current status (2026-12-13):** environment setup + real isolated Crafty 4.11.1 bring-up/verification (M0). Minecraft protocol work is on hold until the user supplies the Minecraft Wiki.

Start here:
- `docs/ARCHITECTURE.md` — design, verified Crafty API facts, risks
- `docs/DECISIONS.md` — decision log (D-001: real Crafty is the primary target)
- `docs/MILESTONES.md` — milestone plan & gates
- `docs/ENVIRONMENT.md` — Wyse/Windows setup, versions, restart commands

No secrets belong in this repository. Crafty credentials live only on the Wyse test instance.
