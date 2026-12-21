# Family A source mapping (reference tag v4.11.2, `a2005c3e`)

Upstream paths are relative to the Crafty checkout at the reference tag. "Patch Lnn" = line in
`crafty-patch/front_door_config_switch.patch` on the compatibility branches (verified against
`compat/crafty-4.x`; the handler section starts at patch L38). "reapply Lnn" = `crafty-patch/reapply.py` on
the same branch. Upstream line numbers were read at the reference tag with `git show <tag>:<file>`; our line
numbers drift between branches and releases, symbols do not.

### API handler base

- **Upstream:** `app/classes/web/base_api_handler.py` - `class BaseApiHandler(BaseHandler)` L59;
  `parse_json_body` L242; `load_and_validate` L271.
- **Ours:** `front_door.py` `class ApiServersServerFrontDoorHandler(BaseApiHandler)` (patch L291); script
  handler subclasses it (patch L607).
- **Notes:** `load_and_validate` exists only on 4.11+; 4.10 in the same family falls back to `_fd_parse_body`
  (patch L77; call site L372).

### Route registration

- **Upstream:** `app/classes/web/routes/api/api_handlers.py` - `def api_handlers(handler_args)` L133; logs
  tuple L505 `r"/api/v2/servers/([a-z0-9-]+)/logs/?"`.
- **Ours:** `API_IMPORT` (reapply L126) after the `stdin` import; `API_ROUTES` (reapply L136) inserted before
  the logs tuple; patch L16–32.
- **Notes:** Script.js tuple is registered **before** the generic front-door tuple.

### Config page template — switch anchor

- **Upstream:** `app/frontend/templates/panel/server_config.html` - Save row `<div class="text-center">` L249
  (20-space indent, preceded by `</div>`).
- **Ours:** `SWITCH_ANCHOR` (reapply L150); switch snippet from `SWITCH_HTML`/`switch_html_for` (reapply
  L47/L160).
- **Notes:** Modern indentation; pre-redesign families use the shallower anchor.

### Config page template — save hook

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) - AJAX branch
  `if (responseData.status === "ok") {` L590.
- **Ours:** `SAVE_HOOK` (reapply L67), `SAVEHOOK_ANCHOR` (reapply L180).
- **Notes:** AJAX save flow exists here; family D needs the submit interceptor instead.

### Config page template — script include

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) - End of the `js` block:
  `</script>` L601 followed by `{% end %}` L603.
- **Ours:** `SCRIPT_INCLUDE` (reapply L90); `INCLUDE_ANCHOR` (reapply L181).
- **Notes:** One-line `<script src>` include.

### Server id / type keys

- **Upstream:** same as above (`app/frontend/templates/panel/server_config.html`) -
  `data['server_stats']['server_type']` (L69, L80); `data['server_stats']['server_id']['server_id']` (L20).
- **Ours:** `switch_html_for` (reapply L160); `script_include_for` (reapply L173).
- **Notes:** Verified: the template contains no `server_id['type']` at this tag, so anchor mode selects the
  `server_type` gate; the shipped patch default gates on `server_id.type` (rendered runtime data).

### Permissions check

- **Upstream:** `app/classes/controllers/server_perms_controller.py` - `class ServerPermsController` L15:
  `get_permissions` L21, `get_lowest_api_perm_mask` L69, `get_user_id_permissions_list` L93,
  `get_user_permissions_mask` L106.
- **Ours:** `_authorize` (patch L292–331): mask branch L309–314 when
  `hasattr(perms, "get_lowest_api_perm_mask")`.
- **Notes:** Family A has the mask API, so the ≤4.3 list shim is inactive. `EnumPermissionsServer.CONFIG` from
  `app/classes/models/server_permissions.py`.

### Audit log

- **Upstream:** `app/classes/controllers/management_controller.py` - `add_to_audit_log` L123
  `(self, user_id, log_msg, server_id=None, source_ip=None, notify=True)`.
- **Ours:** Called with keyword args `server_id=`, `source_ip=` (patch L376, L392, L407, L459, L478, L487).
- **Notes:** Extra `notify` parameter has a default; keyword call is compatible.

### Role update

- **Upstream:** `app/classes/controllers/roles_controller.py` - `RolesController.update_role` L109
  `(role_id, role_name, servers, manager, mfa_required)`.
- **Ours:** `_grant_frontdoor_role` (patch L180); 4.11-shaped call at L225 passes 5 positional args.
- **Notes:** Matches the 4.11 signature; older families have a 3-argument signature handled by the
  signature-adaptive shim (see their mappings).

### Server object lookup

- **Upstream:** `app/classes/controllers/servers_controller.py` - `get_server_obj` L112; `update_server` L116;
  `get_server_obj_optional` L446.
- **Ours:** `_sync_record_port` (patch L263); `post` lookup at L420.
- **Notes:** Same API shape in all four families.

### Record-port sync

- **Upstream:** same as above (`app/classes/controllers/servers_controller.py`) - `get_server_obj` L112 +
  `update_server` L116.
- **Ours:** `_sync_record_port` (patch L263), called after auto-register (L458).
- **Notes:** Best-effort: failures log, never fail enroll. Reached only after a successful role grant.

### JSON body parsing

- **Upstream:** `app/classes/web/base_api_handler.py` - `BaseApiHandler.load_and_validate` L271.
- **Ours:** `self.load_and_validate(FRONT_DOOR_SCHEMA) if hasattr(...) else _fd_parse_body(self)` (patch L372).
- **Notes:** 4.11 keeps upstream behavior; 4.10 uses the shim, which mirrors the same 400 `INVALID_JSON` /
  `INVALID_JSON_SCHEMA` responses.

### Error mapping PORT_IN_USE / UNAVAILABLE

- **Upstream:** n/a (new endpoint) - n/a.
- **Ours:** `post` (patch L358): 409 at L473–486 → `FRONTDOOR_PORT_IN_USE`; other failures at L487–494 → 503
  `FRONTDOOR_UNAVAILABLE`.
- **Notes:** No upstream equivalent; maps Rust admin API results honestly.
