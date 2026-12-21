# Family D source mapping (reference tag v4.0.22, `c431a42f`)

Notation as in [`../family-a/SOURCE-MAPPING.md`](../family-a/SOURCE-MAPPING.md).
Line numbers are exact for v4.0.22; the boot smoke was on v4.0.0-beta, where
template details differ as noted.

| Purpose | Upstream file | Upstream function/class (exact, from that tag) | Our implementation (patch line/function or reapply.py variant) | Notes (why it differs in this family) |
|---|---|---|---|---|
| API handler base | `app/classes/web/base_api_handler.py` | `class BaseApiHandler(BaseHandler)` L5 | `ApiServersServerFrontDoorHandler(BaseApiHandler)` (patch L265) | No `load_and_validate` → `_fd_parse_body` (patch L77). The alphas have no `BaseApiHandler` at all. |
| Route registration | `app/classes/web/routes/api/api_handlers.py` | `def api_handlers(handler_args)` L45; logs tuple L141 `r"/api/v2/servers/([0-9]+)/logs/?"` | `API_IMPORT` after `stdin` import (reapply L126); logs-route pattern fallback in `anchor_mode` (reapply L187 `LOGS_ROUTE_LINE` is the 4.11 spelling); `API_ROUTES` (L136) | Numeric-id logs line and sometimes 4-space tuple indentation; `reapply.py` searches `r"/api/v2/servers/\([^"]*/logs/\?",` then the tuple start. Our registered `([a-z0-9-]+)` pattern still matches numeric ids. |
| Config page template — switch anchor | `app/frontend/templates/panel/server_config.html` | Save row `<div class="text-center">` L265 (14-space indent) | `LEGACY_SWITCH_ANCHOR` (reapply L154); `switch_html_for` (L160) | Same legacy anchor as B/C. |
| Config page template — save hook | same | Classic form L46 `<form class="forms-sample" method="post" id="config_form" action="/panel/server_detail">`; no `responseData.status` branch | `LEGACY_SAVE_HOOK` (reapply L77) at `LEGACY_FORM_ANCHOR` (L88) | Intercepts submit, awaits `__fdSave()`, then submits natively. Early ≤4.0.3-beta forms have no `id`, so the hook falls back to `form.forms-sample`. |
| Config page template — script include | same | End of `js` block: `</script>` L559 + `{% end %}` | `SCRIPT_INCLUDE`/`script_include_for` (reapply L90/L173); `INCLUDE_ANCHOR` L181 | `server_id.server_id` exists at this tag (hidden input L48), so the default include is used; the UUID display line uses `server_uuid` (L20). |
| Server id / type keys | same | `data['server_stats']['server_type']` (L71, L91); `server_id.server_uuid` L20; `server_id.server_id` L48 | `switch_html_for` (reapply L160) | No `server_id['type']`; ≤4.0.3-beta has no type key at all → ungated switch variant (handler still rejects non-Minecraft types). |
| Permissions check | `app/classes/controllers/server_perms_controller.py` | `ServerPermsController` L15: `get_permissions_mask` L61, `get_user_id_permissions_list` L73 (no mask helpers) | `_authorize` list branch (patch L289–294) | Same list-permissions shim as family C. |
| Audit log | `app/classes/controllers/management_controller.py` | `add_to_audit_log` L85 `(self, user_id, log_msg, server_id=None, source_ip=None)` | Keyword calls (patch L334 etc.) | Compatible. |
| Role update | `app/classes/controllers/roles_controller.py` | `update_role` L33 `(role_id, role_data=None, permissions_mask="00000000")` | `_grant_frontdoor_role` call at patch L206 | **Signature mismatch** (5 positional args vs 3): fails closed; auto-enroll skipped unless the role already holds the server. |
| Server object lookup | `app/classes/controllers/servers_controller.py` | `get_server_obj` L95; `update_server` L99; `get_server_obj_optional` L374 | `_sync_record_port` (patch L237); lookup L378 | Same API shape. |
| Record-port sync | same | `get_server_obj` L95 + `update_server` L99 | `_sync_record_port` (patch L237) | Gated behind the role grant. |
| JSON body parsing | era handlers, e.g. `app/classes/web/routes/api/auth/login.py` L30 (`json.loads`), `app/classes/web/routes/api/roles/index.py` L82 (`orjson.loads`) | inline parsing | `_fd_parse_body` (patch L77) | No `load_and_validate`; stdlib `json` is sufficient for the schema. |
| Error mapping PORT_IN_USE / UNAVAILABLE | n/a (new endpoint) | n/a | `post` L431–452 | Runtime untested here. |
