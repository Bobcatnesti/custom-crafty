# Family C source mapping (reference tag v4.3.2, `66525418`)

Notation as in [`../family-a/SOURCE-MAPPING.md`](../family-a/SOURCE-MAPPING.md)
(our line numbers verified against `compat/crafty-4.x`). Upstream line numbers
are exact for v4.3.2; the 4.1–4.2 id-key difference is noted where it applies.

| Purpose | Upstream file | Upstream function/class (exact, from that tag) | Our implementation (patch line/function or reapply.py variant) | Notes (why it differs in this family) |
|---|---|---|---|---|
| API handler base | `app/classes/web/base_api_handler.py` | `class BaseApiHandler(BaseHandler)` L5 | `ApiServersServerFrontDoorHandler(BaseApiHandler)` (patch L291) | No `load_and_validate` → `_fd_parse_body` shim (patch L77). |
| Route registration | `app/classes/web/routes/api/api_handlers.py` | `def api_handlers(handler_args)` L85; logs tuple L281 `r"/api/v2/servers/([a-z0-9-]+)/logs/?"` | `API_IMPORT` after `stdin` import (reapply L126); `API_ROUTES` before logs (reapply L136) | Same logs tuple shape as A/B at this tag. |
| Config page template — switch anchor | `app/frontend/templates/panel/server_config.html` | Save row `<div class="text-center">` L235 (14-space indent) | `LEGACY_SWITCH_ANCHOR` (reapply L154); `switch_html_for` (L160) | Pre-redesign template. |
| Config page template — save hook | same | AJAX branch `if (responseData.status === "ok") {` L590 | `SAVE_HOOK` (reapply L67) | AJAX flow present. |
| Config page template — script include | same | End of `js` block: `</script>` L601 + `{% end %}` L603 | `SCRIPT_INCLUDE` via `script_include_for` (reapply L90/L173) | At 4.3.2 `server_id.server_id` exists (L20); on 4.1–4.2 the template exposes `server_uuid` instead, so `script_include_for` substitutes `['server_id']['server_uuid']`. |
| Server id / type keys | same | `data['server_stats']['server_type']` (L64, L78, L121); `server_id.server_id` (L20) | `switch_html_for` (L160); `script_include_for` (L173) | No `server_id['type']` → `server_type` gate. |
| Permissions check | `app/classes/controllers/server_perms_controller.py` | `ServerPermsController` L15: `get_permissions_mask` L61, `get_user_id_permissions_list` L73 (no mask helpers) | `_authorize` list branch (patch L319–326; superuser bypass L315–318): `EnumPermissionsServer.CONFIG in perms.get_user_id_permissions_list(auth_data[4]["user_id"], server_id)` | ≤4.3 has no `get_lowest_api_perm_mask`/`get_user_permissions_mask`; the shim mirrors that era's own CONFIG-gated handlers (e.g. webhooks). Era-faithful: these handlers do not narrow by API-key mask either. |
| Audit log | `app/classes/controllers/management_controller.py` | `add_to_audit_log` L102 `(self, user_id, log_msg, server_id=None, source_ip=None)` | Keyword calls (patch L376 etc.) | Same as family B. |
| Role update | `app/classes/controllers/roles_controller.py` | `update_role` L33 `(role_id, role_data=None, permissions_mask="00000000")` | `_grant_frontdoor_role` (patch L180): 4.11-shaped call at L225; legacy-signature branch at L238 (`PermissionsServers.get_or_create`) | **Signature mismatch** for the 4.11-shaped call (5 positional args vs 3). The signature-adaptive shim handles the legacy signature; no isolated live test. |
| Server object lookup | `app/classes/controllers/servers_controller.py` | `get_server_obj` L98; `update_server` L102; `get_server_obj_optional` L386 | `_sync_record_port` (patch L263); lookup L420 | Same API shape. |
| Record-port sync | same | `get_server_obj` L98 + `update_server` L102 | `_sync_record_port` (patch L263) | Gated behind the role grant. |
| JSON body parsing | era handlers, e.g. `app/classes/web/routes/api/auth/login.py` | inline `json.loads(self.request.body)` (login.py L30) | `_fd_parse_body` (patch L77) | No `load_and_validate`; shim mirrors its 400 responses. |
| Error mapping PORT_IN_USE / UNAVAILABLE | n/a (new endpoint) | n/a | `post` (patch L358): 409 at L473–486, 503 at L487–494 | Runtime untested here. |
