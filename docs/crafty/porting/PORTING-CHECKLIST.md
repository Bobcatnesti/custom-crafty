# Porting checklist

Copy this into the port record or PR description and tick as you go.
Procedure and rationale: [PORTING-GUIDE.md](PORTING-GUIDE.md). Known failures:
[PATCH-CONFLICTS.md](PATCH-CONFLICTS.md). Evidence template:
[templates/PORT-RECORD.md](templates/PORT-RECORD.md).

## Before

- [ ] Read `AGENTS.md`, this directory's guide, `crafty-patch/BACKPORT.md` and
      [`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md).
- [ ] Target tag chosen and its commit SHA recorded:
      `git -C <crafty-clone> rev-parse '<tag>^{commit}'`.
- [ ] Pristine worktree created at the tag
      (`git -C <crafty-clone> worktree add /tmp/crafty-port '<tag>'`).
- [ ] Own branch/worktree for the change; nothing written on `main` or another
      agent's branch.
- [ ] Family guess recorded (A/B/C/D from the branch matrix and
      `crafty-patch/version-manifest.json` ranges) — a guess only, the apply
      result decides.

## Apply

- [ ] `python3 crafty-patch/reapply.py /tmp/crafty-port --allow-untested`
      run from the porting branch.
- [ ] Full output saved (mode, exit code, every `FAIL`/`WARN`/`inserted` line).
- [ ] Fast path? Re-ran `--force-anchors` on a fresh tree and diffed the two
      results (must be byte-identical).
- [ ] Gate refusal? Target fixed, or the override is deliberate and recorded;
      never bypassed silently.
- [ ] Anchor failure? Mapped label → file → logical spot, then adapted
      (anchor / snippet / shim) per the guide's decision tree.
- [ ] Re-ran on a fresh tree after every adaptation (no retries on a dirty tree).
- [ ] `python3 -m py_compile` passes for `front_door.py` and
      `api_handlers.py`.
- [ ] Route order confirmed: `/front-door/script` tuple before `/front-door/?`.

## Runtime

- [ ] Boot smoke: image builds, container healthy, unauthenticated
      front-door route returns 403 (handler loaded, auth path executed).
- [ ] Install checklist below run on **this exact version**.

## INSTALL §14.6 verification checklist (all must pass)

Endpoints require CONFIG authorization — a bare unauthenticated `curl`
correctly gets 401/403. Use the logged-in browser session, or send your
Crafty session credentials. Source: [`../../INSTALL.md`](../../INSTALL.md) §14.6.

- [ ] `GET /api/v2/servers/{id}/front-door/script.js` → 200, JavaScript containing `__fdSave`.
- [ ] `GET /api/v2/servers/{id}/front-door/` → 200 JSON state (`available` honest about FD reachability; stop FD → it must report unavailable, never fake success).
- [ ] Server Config page renders the Front Door switch, auto-shutdown switch, and idle-minutes input; status line leaves "Loading…".
- [ ] Non-Minecraft server type shows **no** switch; COMMANDS-only user gets 403 on save (negative tests).
- [ ] Flip on a throwaway server → auto-enroll logs in both Crafty audit log and Front Door; ports allocated; `server.properties` journaled.
- [ ] Flip off → properties restored, listener stops.
- [ ] Credits page shows the Front Door Patch card.

## Record evidence

- [ ] [templates/PORT-RECORD.md](templates/PORT-RECORD.md) filled (all seven sections).
- [ ] `crafty-patch/BACKPORT.md` updated: band, versions, mode (`git apply` /
      anchor), notes, honest limits.
- [ ] [`../BRANCH-STRATEGY.md`](../BRANCH-STRATEGY.md) matrix updated if the
      branch status or verified range changed.
- [ ] `crafty-patch/version-manifest.json` updated if the trusted range
      changed; [`../releases/RELEASE-INVENTORY.md`](../releases/RELEASE-INVENTORY.md)
      regenerated if a new tag exists.
- [ ] Evidence level stated explicitly: applied+verified / boot smoke /
      live §14.6 pass. No TESTED claim without a live PASS.
- [ ] Worktree removed, branch pushed (`git push -u origin <branch>`).
