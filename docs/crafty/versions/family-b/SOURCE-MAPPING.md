# Family B source mapping (reference tag v4.9.0, `ae80dabb`)

Notation as in [`../family-a/SOURCE-MAPPING.md`](../family-a/SOURCE-MAPPING.md): "patch Lnn" = line in
`crafty-patch/front_door_config_switch.patch`, "reapply Lnn" = `crafty-patch/reapply.py` (both on the
compatibility branches, verified against `compat/crafty-4.x`). Upstream line numbers are exact for v4.9.0.

### API handler base

- **Upstream:** `app/classes/web/base_api_handler.py` - `class BaseApiHandler(BaseHandler)` L14
  (`check_xsrf_cookie` L16, `_unimplemented_method` L22, `options` L40).
- **Ours:** `ApiServersServerFrontDoorHandler(BaseApiHandler)` (patch L291); script handler L607.
- **Notes:** No `load_and_validate`; the handler's `_fd_parse_body` shim (patch L77) is always used here.

### Route registration

- **Upstream:** `app/classes/web/routes/api/api_handlers.py` - `def api_handlers(handler_args)` L109; logs
  tuple L431 `r"/api/v2/servers/([a-z0-9-]+)/logs/?"`.
- **Ours:** `API_IMPORT` after the `stdin` import (reapply L126); `API_ROUTES` before the logs tuple (reapply
  L136).
- **Notes:** Same tuple shape and indentation as family A.

### Config page template — switch anchor

- **Upstream:** `app/frontend/templates/panel/server_config.html` - Save row `<div class="text-center">` L235
  (14-space indent).
- **Ours:** `LEGACY_SWITCH_ANCHOR` (reapply L154); `LEGACY_SWITCH_HTML` via `switch_html_for` (L160).
- **Notes:** Pre-redesign indentation; the family-A anchor does not match.

### Config page template — save hook

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) - AJAX branch
  `if (responseData.status === "ok") {` L590.
- **Ours:** `SAVE_HOOK` (reapply L67) at `SAVEHOOK_ANCHOR` (L180).
- **Notes:** AJAX flow still present (unlike family D).

### Config page template — script include

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) - End of `js` block:
  `</script>` L601 + `{% end %}` L603.
- **Ours:** `SCRIPT_INCLUDE` (reapply L90); `INCLUDE_ANCHOR` L181.
- **Notes:** `server_id.server_id` present (L20), so the default include is used.

### Server id / type keys

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) -
  `data['server_stats']['server_type']` (L64, L78, L121);
  `data['server_stats']['server_id']['server_id']` (L20).
- **Ours:** `switch_html_for` (reapply L160); `script_include_for` (L173).
- **Notes:** No `server_id['type']` in the template → `server_type` gate selected.

### Permissions check

- **Upstream:** `app/classes/controllers/server_perms_controller.py` - `ServerPermsController` L15:
  `get_permissions` L21, `get_lowest_api_perm_mask` L69, `get_user_id_permissions_list` L93,
  `get_user_permissions_mask` L106.
- **Ours:** `_authorize` mask branch (patch L309–314).
- **Notes:** Mask API exists from 4.4, so the list shim is inactive.

### Audit log

- **Upstream:** `app/classes/controllers/management_controller.py` - `add_to_audit_log` L105
  `(self, user_id, log_msg, server_id=None, source_ip=None)`.
- **Ours:** Keyword calls (patch L376 etc.).
- **Notes:** No `notify` parameter; our keyword arguments still match.

### Role update

- **Upstream:** `app/classes/controllers/roles_controller.py` - `update_role` L33
  `(role_id: str, role_data=None, permissions_mask: str = "00000000")`.
- **Ours:** `_grant_frontdoor_role` (patch L180): 4.11-shaped call at L225
  (`role_id, None, servers, manager, mfa`); legacy-signature branch at L238 uses
  `PermissionsServers.get_or_create(role_id, server_id, "10000000")`.
- **Notes:** **Signature mismatch** for the 4.11-shaped call: the legacy signature applies one mask to every
  server of the role. The signature-adaptive shim detects it and grants only this server; no isolated live
  test.

### Server object lookup

- **Upstream:** `app/classes/controllers/servers_controller.py` - `get_server_obj` L108; `update_server` L112;
  `get_server_obj_optional` L422.
- **Ours:** `_sync_record_port` (patch L263); lookup at L420.
- **Notes:** Same API shape as family A.

### Record-port sync

- **Upstream:** same as above (`app/classes/controllers/servers_controller.py`) - `get_server_obj` L108 +
  `update_server` L112.
- **Ours:** `_sync_record_port` (patch L263).
- **Notes:** Reached only after a successful role grant (see above).

### JSON body parsing

- **Upstream:** era handlers, e.g. `app/classes/web/routes/api/auth/login.py` - inline
  `json.loads(self.request.body)` (login.py L93).
- **Ours:** `_fd_parse_body` (patch L77).
- **Notes:** No `load_and_validate`; the shim mirrors its contract with stdlib `json`.

### Error mapping PORT_IN_USE / UNAVAILABLE

- **Upstream:** n/a (new endpoint) - n/a.
- **Ours:** `post` (patch L358): 409 at L473–486, 503 at L487–494.
- **Notes:** Same code as family A; runtime behavior untested here.
