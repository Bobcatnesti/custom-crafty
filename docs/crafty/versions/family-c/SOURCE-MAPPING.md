# Family C source mapping (reference tag v4.3.2, `66525418`)

Notation as in [`../family-a/SOURCE-MAPPING.md`](../family-a/SOURCE-MAPPING.md) (our line numbers verified
against `compat/crafty-4.x`). Upstream line numbers are exact for v4.3.2; the 4.1–4.2 id-key difference is
noted where it applies.

### API handler base

- **Upstream:** `app/classes/web/base_api_handler.py` - `class BaseApiHandler(BaseHandler)` L5.
- **Ours:** `ApiServersServerFrontDoorHandler(BaseApiHandler)` (patch L291).
- **Notes:** No `load_and_validate` → `_fd_parse_body` shim (patch L77).

### Route registration

- **Upstream:** `app/classes/web/routes/api/api_handlers.py` - `def api_handlers(handler_args)` L85; logs
  tuple L281 `r"/api/v2/servers/([a-z0-9-]+)/logs/?"`.
- **Ours:** `API_IMPORT` after `stdin` import (reapply L126); `API_ROUTES` before logs (reapply L136).
- **Notes:** Same logs tuple shape as A/B at this tag.

### Config page template — switch anchor

- **Upstream:** `app/frontend/templates/panel/server_config.html` - Save row `<div class="text-center">` L235
  (14-space indent).
- **Ours:** `LEGACY_SWITCH_ANCHOR` (reapply L154); `switch_html_for` (L160).
- **Notes:** Pre-redesign template.

### Config page template — save hook

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) - AJAX branch
  `if (responseData.status === "ok") {` L590.
- **Ours:** `SAVE_HOOK` (reapply L67).
- **Notes:** AJAX flow present.

### Config page template — script include

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) - End of `js` block:
  `</script>` L601 + `{% end %}` L603.
- **Ours:** `SCRIPT_INCLUDE` via `script_include_for` (reapply L90/L173).
- **Notes:** At 4.3.2 `server_id.server_id` exists (L20); on 4.1–4.2 the template exposes `server_uuid`
  instead, so `script_include_for` substitutes `['server_id']['server_uuid']`.

### Server id / type keys

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) -
  `data['server_stats']['server_type']` (L64, L78, L121); `server_id.server_id` (L20).
- **Ours:** `switch_html_for` (L160); `script_include_for` (L173).
- **Notes:** No `server_id['type']` → `server_type` gate.

### Permissions check

- **Upstream:** `app/classes/controllers/server_perms_controller.py` - `ServerPermsController` L15:
  `get_permissions_mask` L61, `get_user_id_permissions_list` L73 (no mask helpers).
- **Ours:** `_authorize` list branch (patch L319–326; superuser bypass L315–318):
  `EnumPermissionsServer.CONFIG in perms.get_user_id_permissions_list(auth_data[4]["user_id"], server_id)`.
- **Notes:** ≤4.3 has no `get_lowest_api_perm_mask`/`get_user_permissions_mask`; the shim mirrors that era's
  own CONFIG-gated handlers (e.g. webhooks). Era-faithful: these handlers do not narrow by API-key mask
  either.

### Audit log

- **Upstream:** `app/classes/controllers/management_controller.py` - `add_to_audit_log` L102
  `(self, user_id, log_msg, server_id=None, source_ip=None)`.
- **Ours:** Keyword calls (patch L376 etc.).
- **Notes:** Same as family B.

### Role update

- **Upstream:** `app/classes/controllers/roles_controller.py` - `update_role` L33
  `(role_id, role_data=None, permissions_mask="00000000")`.
- **Ours:** `_grant_frontdoor_role` (patch L180): 4.11-shaped call at L225; legacy-signature branch at L238
  (`PermissionsServers.get_or_create`).
- **Notes:** **Signature mismatch** for the 4.11-shaped call (5 positional args vs 3). The
  signature-adaptive shim handles the legacy signature; no isolated live test.

### Server object lookup

- **Upstream:** `app/classes/controllers/servers_controller.py` - `get_server_obj` L98; `update_server` L102;
  `get_server_obj_optional` L386.
- **Ours:** `_sync_record_port` (patch L263); lookup L420.
- **Notes:** Same API shape.

### Record-port sync

- **Upstream:** same as above (`app/classes/controllers/servers_controller.py`) - `get_server_obj` L98 +
  `update_server` L102.
- **Ours:** `_sync_record_port` (patch L263).
- **Notes:** Gated behind the role grant.

### JSON body parsing

- **Upstream:** era handlers, e.g. `app/classes/web/routes/api/auth/login.py` - inline
  `json.loads(self.request.body)` (login.py L30).
- **Ours:** `_fd_parse_body` (patch L77).
- **Notes:** No `load_and_validate`; shim mirrors its 400 responses.

### Error mapping PORT_IN_USE / UNAVAILABLE

- **Upstream:** n/a (new endpoint) - n/a.
- **Ours:** `post` (patch L358): 409 at L473–486, 503 at L487–494.
- **Notes:** Runtime untested here.
