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

Until the Rust admin/proxy endpoint lands (M5/M7 — the Rust core service exists since M1–M4 but
has no admin API yet), the handler honestly reports `FRONTDOOR_UNAVAILABLE` (HTTP 503 on save;
GET reports `available: false`) — Save shows an alert instead of pretending success, and Cancel
reverts the switch to the last loaded state. State truth will live in the Rust service; this
handler will proxy to it. See [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md) ("Crafty UI integration")
and decision D-009 in [docs/DECISIONS.md](../docs/DECISIONS.md).

Apply: in a Crafty 4.11.1 checkout, `git apply front_door_config_switch.patch`, rebuild/redeploy
Crafty (template/handler changes need a Crafty restart; there is no autoreload). Scope note:
Minecraft Java and Bedrock only — this project does not touch other game types.
