## Front Door {{TAG}}

A shared Rust/Tokio front door for Minecraft servers managed by Crafty Controller 4:

- sleeping servers answer server-list pings with their own last-known status at 0 players (pings never wake
  them);
- a real login wakes the backend through Crafty, holds the player, then transfers them in;
- idle-stop, a dynamic per-server registry, and an optional Crafty Config-page switch;
- Java (all release protocols) plus Bedrock (RakNet and NetherNet transports).

## Install

- **Binary:** `frontdoor-{{TAG}}-x86_64.tar.gz` (attached). It contains `frontdoor`, `profiles.json`,
  `examples/`, `LICENSE`, `README.md` and `BUILD-INFO.txt`.
- **Container:** `docker pull {{IMAGE}}:{{TAG}}`
- Follow the install guide: patch Crafty first, then install Front Door (binary + systemd or the container
  alternative). The guide is in the repository at `docs/INSTALL.md`.

## Verify

Download `SHA256SUMS` and the tarball into the same directory, then run `sha256sum -c SHA256SUMS`.

## Compatibility

- Crafty Controller 4.11.2 is the baseline (4.11.1 also trusted); older 4.x families are covered by the
  compatibility patch branches.
- Java 1.8-26.4 backends; Bedrock RakNet and NetherNet eras.
- The binary is Linux x86_64; Windows is development-only.

## Known limits

- Bedrock NIC tail fields are unverified, and the fake-client NetherNet session is gated by BDS.
- Online-mode Java login is unit-tested only (it needs a real Mojang account).
