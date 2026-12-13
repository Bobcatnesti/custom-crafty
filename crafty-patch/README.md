# Crafty patch — Front Door switch (Config page)

Trial patch against **Crafty Controller 4.11.1** (`c5c08eff…`), tested only on the isolated
development instance. It adds:

- a **Front Door** switch on each Minecraft Java/Bedrock server's **Config** page
  (`panel/server_config.html`, after the config form — immediate toggle, never part of Save),
- a dedicated API handler `front_door.py` at `POST/GET /api/v2/servers/{id}/front-door/`
  (CONFIG permission, Minecraft Java/Bedrock types only, explicit audit log),
- route registration in `api_handlers.py`.

Until the Rust Front Door service exists (M1+), the handler honestly reports
`FRONTDOOR_UNAVAILABLE` (HTTP 503 on toggle; GET reports `available: false`) — the switch
reverts and shows an alert instead of pretending success. State truth will live in the Rust
service; this handler will proxy to it. See `docs/ARCHITECTURE.md` ("Crafty UI integration")
and decision D-009 in `docs/DECISIONS.md`.

Apply: in a Crafty 4.11.1 checkout, `git apply front_door_config_switch.patch`, rebuild/redeploy
Crafty (template/handler changes need a Crafty restart; there is no autoreload). Scope note:
Minecraft Java and Bedrock only — this project does not touch other game types.
