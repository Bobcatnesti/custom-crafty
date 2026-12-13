# Crafty patch — Front Door switch (Config page)

Trial patch against **Crafty Controller 4.11.1** (`c5c08eff…`), tested only on the isolated
development instance. It adds:

- a **Front Door** switch on each Minecraft Java/Bedrock server's **Config** page
  (`panel/server_config.html`, inside the form above the Save buttons with no `name` attribute —
  saved by the existing Save submit handler via a separate POST after the config PATCH succeeds;
  if that POST fails the config stays saved and an alert explains the Front Door state was not saved),
- a dedicated API handler `front_door.py` at `POST/GET /api/v2/servers/{id}/front-door/`
  (CONFIG permission, Minecraft Java/Bedrock types only, explicit audit log),
- route registration in `api_handlers.py`.

The Rust admin API exists since M5 (D-016), but this handler does not proxy to it yet — that
wiring is M7. Until then the handler honestly reports `FRONTDOOR_UNAVAILABLE` (HTTP 503 on save;
GET reports `available: false`) — Save shows an alert instead of pretending success, and Cancel
reverts the switch to the last loaded state. State truth lives in the Rust service; this
handler will proxy to it. See [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md) ("Crafty UI integration")
and decision D-009 in [docs/DECISIONS.md](../docs/DECISIONS.md).

Apply: in a Crafty 4.11.1 checkout, `git -C <crafty-clone> apply <abs-path-to-this-repo>/crafty-patch/front_door_config_switch.patch`,
rebuild/redeploy Crafty (template/handler changes need a Crafty restart; there is no autoreload).
Scope note: Minecraft Java and Bedrock only — this project does not touch other game types.

## License

This patch modifies GPL-3.0 Crafty code, so the patch — and any Crafty build containing it —
is **GPL-3.0**: distributing a patched Crafty requires GPL compliance (include upstream's
LICENSE, mark your changes, and provide corresponding source). The Rust Front Door in the parent
repository is a separate clean-room MIT process that only interoperates with Crafty over its
HTTP API (no Crafty code copied or linked), so it remains an independent MIT work; private,
unpublished use of either triggers no obligations. Not legal advice — see D-014 in
[docs/DECISIONS.md](../docs/DECISIONS.md).
