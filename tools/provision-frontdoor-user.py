#!/usr/bin/env python3
"""Provision the dedicated Front Door automation identity in Crafty 4.

Creates (idempotently): role granting COMMANDS on the given server(s),
dedicated user (default `frontdoor`), and a scoped API key
(full_access=false). Writes the bearer token to --token-out (0600) and,
on first creation only, the generated user password next to it.
Never prints secrets.

Admin credentials: --admin-creds-file (JSON {username,password}, e.g. a
Crafty default-creds.txt) or env CRAFTY_ADMIN_USERNAME / CRAFTY_ADMIN_PASSWORD.
"""
import argparse
import json
import os
import secrets
import ssl
import sys
import urllib.error
import urllib.request


def write_secret(path, text):
    """Write a secret file created 0600 from the start (never briefly
    world-readable), tightening permissions before writing data."""
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    try:
        os.fchmod(fd, 0o600)
        with os.fdopen(fd, "w") as f:
            f.write(text)
    except BaseException:
        try:
            os.close(fd)
        except OSError:
            pass
        raise


def main():
    ap = argparse.ArgumentParser(description="Provision Front Door user/role/API key in Crafty")
    ap.add_argument("--base-url", default=os.environ.get("CRAFTY_BASE_URL", ""), required=False)
    ap.add_argument("--admin-creds-file", default="")
    ap.add_argument("--server-id", action="append", required=True, help="Crafty server UUID (repeatable)")
    ap.add_argument("--username", default="frontdoor")
    ap.add_argument("--role-name", default="Front Door Automation")
    ap.add_argument("--key-name", default="frontdoor")
    ap.add_argument("--token-out", default="")
    ap.add_argument("--insecure", action="store_true", help="skip TLS verification (dev/self-signed only)")
    ap.add_argument("--check", action="store_true", help="report-only: verify role/user/key exist and cover the servers")
    ap.add_argument("--overwrite-token", action="store_true", help="allow replacing an existing token file")
    args = ap.parse_args()
    if not args.base_url:
        ap.error("--base-url or CRAFTY_BASE_URL is required")
    if not args.check and not args.token_out:
        ap.error("--token-out is required unless --check")

    if args.admin_creds_file:
        creds = json.load(open(args.admin_creds_file))
        admin_user, admin_pass = creds["username"], creds["password"]
    else:
        admin_user = os.environ.get("CRAFTY_ADMIN_USERNAME", "")
        admin_pass = os.environ.get("CRAFTY_ADMIN_PASSWORD", "")
        if not admin_user or not admin_pass:
            ap.error("provide --admin-creds-file or CRAFTY_ADMIN_USERNAME/PASSWORD")

    ctx = ssl._create_unverified_context() if args.insecure else ssl.create_default_context()
    base = args.base_url.rstrip("/")

    def call(method, path, body=None, token=None):
        data = json.dumps(body).encode() if body is not None else None
        req = urllib.request.Request(base + path, data=data, method=method)
        req.add_header("Content-Type", "application/json")
        if token:
            req.add_header("Authorization", "Bearer " + token)
        try:
            with urllib.request.urlopen(req, context=ctx, timeout=60) as r:
                raw = r.read().decode()
                return r.status, (json.loads(raw) if raw else {})
        except urllib.error.HTTPError as e:
            raw = e.read().decode()
            try:
                return e.code, json.loads(raw or "{}")
            except Exception:
                return e.code, {"raw": raw[:200]}

    s, login = call("POST", "/api/v2/auth/login/", {"username": admin_user, "password": admin_pass})
    admin = (login.get("data") or {}).get("token")
    if not admin:
        print(f"admin login failed: HTTP {s} {login.get('error')}", file=sys.stderr)
        return 1
    print("admin login: ok")

    def get_or_fail(path):
        s_, r_ = call("GET", path, token=admin)
        if s_ != 200:
            print(f"GET {path} failed: HTTP {s_} {r_}", file=sys.stderr)
            sys.exit(1)
        return r_

    # Role
    s, roles = call("GET", "/api/v2/roles/", token=admin)
    if s != 200:
        print(f"GET /roles/ failed: HTTP {s} {roles}", file=sys.stderr)
        return 1
    role = next((r for r in (roles.get("data") or [])
                 if (r.get("role_name") or "").casefold() == args.role_name.casefold()), None)
    role_id = role.get("role_id") if role else None
    granted = []
    if role_id is not None:
        rs = get_or_fail(f"/api/v2/roles/{role_id}/servers/")
        granted = [x.get("server_id") for x in (rs.get("data") or [])]
        print(f"role exists: id={role_id} servers={granted}")
    if args.check:
        missing = [sid for sid in args.server_id if sid not in granted]
        if missing:
            print(f"CHECK FAIL: role does not cover servers {missing}")
            return 2
    elif role_id is None:
        body = {
            "name": args.role_name,
            "servers": [{"server_id": sid, "permissions": "10000000"} for sid in args.server_id],
            "manager": None, "mfa_required": False,
        }
        s, r = call("POST", "/api/v2/roles/", body, token=admin)
        if s == 400:
            # Older Crafty role schema (<=4.3) has no mfa_required field.
            body.pop("mfa_required", None)
            s, r = call("POST", "/api/v2/roles/", body, token=admin)
            print("create role retried without mfa_required (older Crafty schema):", s)
        role_id = (r.get("data") or {}).get("role_id")
        print("create role:", s, "id:", role_id)
        if role_id is None:
            print("role creation failed:", r, file=sys.stderr)
            return 1
    else:
        # Merge any missing servers into the existing role (preserve existing grants).
        missing = [sid for sid in args.server_id if sid not in granted]
        if missing:
            cur = get_or_fail(f"/api/v2/roles/{role_id}/servers/")
            servers = list(cur.get("data") or [])
            servers += [{"server_id": sid, "permissions": "10000000"} for sid in missing]
            # Preserve the role's existing manager/MFA settings — only the
            # server grants change.
            role_obj = get_or_fail(f"/api/v2/roles/{role_id}").get("data") or {}
            manager = role_obj.get("manager", role.get("manager"))
            mfa_required = role_obj.get("mfa_required", role.get("mfa_required", False))
            body = {
                "name": args.role_name, "servers": servers,
                "manager": manager, "mfa_required": mfa_required,
            }
            s, r = call("PATCH", f"/api/v2/roles/{role_id}", body, token=admin)
            if s == 400:
                body.pop("mfa_required", None)
                s, r = call("PATCH", f"/api/v2/roles/{role_id}", body, token=admin)
                print("merge retried without mfa_required (older Crafty schema):", s)
            print("merge role servers:", s, [x.get("server_id") for x in servers])
            if s != 200:
                print("role merge failed:", r, file=sys.stderr)
                return 1

    # User
    s, users = call("GET", "/api/v2/users/", token=admin)
    if s != 200:
        print(f"GET /users/ failed: HTTP {s} {users}", file=sys.stderr)
        return 1
    user = next((u for u in (users.get("data") or []) if u.get("username") == args.username), None)
    fd_uid = user.get("user_id") if user else None
    fd_password = None
    if fd_uid is not None:
        print(f"user exists: {args.username} uid={fd_uid}")
        if args.check and user.get("enabled") is False:
            print(f"CHECK FAIL: user {args.username} is disabled")
            return 2
    elif args.check:
        print(f"CHECK FAIL: user {args.username} missing")
        return 2
    else:
        pw_path_early = args.token_out + ".user-password"
        if os.path.exists(pw_path_early):
            print(
                f"refusing to overwrite existing password file {pw_path_early}; "
                "remove/rename it first (a stale sidecar must not be clobbered silently)",
                file=sys.stderr,
            )
            return 1
        fd_password = secrets.token_urlsafe(32)
        s, r = call("POST", "/api/v2/users/", {
            "username": args.username, "password": fd_password,
            "email": "frontdoor@invalid.local", "enabled": True,
            "roles": [int(role_id)],
        }, token=admin)
        fd_uid = (r.get("data") or {}).get("user_id")
        print("create user:", s, "uid:", fd_uid)
        if fd_uid is None:
            print("user creation failed:", r, file=sys.stderr)
            return 1
        pw_path = args.token_out + ".user-password"
        write_secret(pw_path, fd_password)
        print(f"generated user password saved (0600, not printed): {pw_path}")

    # API key owned by the dedicated user (minted by admin session — allowed for superuser)
    s, keys = call("GET", f"/api/v2/users/{fd_uid}/key/", token=admin)
    if s != 200:
        print(f"GET keys for user {fd_uid} failed: HTTP {s} {keys}", file=sys.stderr)
        return 1
    key = next((k for k in (keys.get("data") or []) if k.get("name") == args.key_name), None)
    if args.check:
        if not key:
            print(f"CHECK FAIL: API key {args.key_name!r} missing for user {fd_uid}")
            return 2
        print(f"key exists: name={key.get('name')} id={key.get('id')} "
              f"server_permissions={key.get('server_permissions')} full_access={key.get('full_access')}")
        if key.get("full_access") is not False:
            print("CHECK FAIL: key full_access is not False (must be a scoped key)")
            return 2
        if key.get("server_permissions") != "10000000":
            print("CHECK FAIL: key server_permissions is not 10000000 (COMMANDS only)")
            return 2
        print("CHECK OK")
        return 0
    if key is None:
        body = {
            "name": args.key_name, "server_permissions_mask": "10000000",
            "crafty_permissions_mask": "000", "full_access": False,
        }
        s, r = call("PATCH", f"/api/v2/users/{fd_uid}/key/", body, token=admin)
        if s == 400:
            # Older Crafty (<=4.3) key schema has `superuser`, not `full_access`.
            body.pop("full_access", None)
            body["superuser"] = False
            s, r = call("PATCH", f"/api/v2/users/{fd_uid}/key/", body, token=admin)
            print("create key retried with superuser (older Crafty schema):", s)
        print("create key:", s, (r.get("data") or {}).get("id"))
        if s != 200:
            print("key creation failed:", r, file=sys.stderr)
            return 1
        key_id = (r.get("data") or {}).get("id")
        if not key_id:
            print("key creation returned no id:", r, file=sys.stderr)
            return 1
    else:
        key_id = key.get("id")
        print(f"key exists: name={key.get('name')} id={key_id}")

    if os.path.exists(args.token_out) and not args.overwrite_token:
        # Verify the existing file holds a *working* bearer for this
        # deployment instead of reporting success for a stale leftover.
        # (Crafty mints a fresh JWT on each retrieval, so byte-equality
        # against a re-fetched bearer is expected to differ — validate by
        # using the file token against the API instead.)
        try:
            existing = open(args.token_out).read().strip()
        except OSError as e:
            print(f"cannot read existing token file: {e}", file=sys.stderr)
            return 1
        if not existing:
            print(f"CHECK FAIL: token file {args.token_out} is empty", file=sys.stderr)
            return 3
        s2, r2 = call("GET", "/api/v2/servers/", token=existing)
        visible = (
            {str(x.get("server_id")) for x in (r2.get("data") or [])}
            if s2 == 200
            else set()
        )
        if s2 == 200 and visible.intersection(args.server_id):
            print(
                f"token file validated against API (len {len(existing)}; "
                f"sees {sorted(visible)[:3]}...) — left unchanged: {args.token_out}"
            )
            return 0
        print(
            f"CHECK FAIL: token file {args.token_out} is not a working bearer for "
            f"{args.server_id} (HTTP {s2}, visible={sorted(visible)}); "
            "re-run with --overwrite-token to replace it",
            file=sys.stderr,
        )
        return 3
    s, r = call("GET", f"/api/v2/users/{fd_uid}/key/{key_id}/", token=admin)
    bearer = r.get("data")
    if not bearer:
        print("bearer retrieval failed:", s, r, file=sys.stderr)
        return 1
    write_secret(args.token_out, bearer)
    print(f"token written (0600, value not printed): {args.token_out}")
    print("PROVISION_OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
