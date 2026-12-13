# Decision Log

Format per task §18: ID, date, problem, options, selected option, reason, tradeoffs, revisit conditions.

## D-001 — Crafty is the primary integration target (real, isolated, from the start)
- **Date:** 2026-12-13
- **Status:** Accepted. **Supersedes** the initial plan proposal "Mock Crafty first, real later" (that proposal was never implemented as a primary target).
- **Problem:** Which Crafty does development/tests prove compatibility against?
- **Options:** (a) Mock Crafty API first, real Crafty later; (b) Real pinned upstream Crafty 4 in an isolated Docker environment on the Wyse from the beginning, mocks only as supplementary fixtures.
- **Selected:** (b)
- **Reason:** Mock success is not evidence of Crafty compatibility (auth shapes, permission masks, async command queue, self-signed TLS, server discovery all differ in ways mocks would invent). A real instance was feasible: measured idle RAM 88 MiB under a 1.5 GiB cap on the otherwise-quiet Wyse.
- **Tradeoffs:** Slower early iteration than a pure mock; real servers must run sequentially on 3.3 GiB RAM; concurrency/failure-sweep tests still need mocks (supplementary only, never as compatibility proof).
- **Revisit if:** the isolated instance proves unstable in a way that blocks Front Door work, or upstream changes the API in a breaking way (then re-pin and re-verify).

## D-002 — Pinned Crafty version and image
- **Date:** 2026-12-13
- **Selected:** Upstream **v4.11.1** (release 2026-11-18, commit `c5c08effa959d570075f951a364216ebd658ca22`), image `registry.gitlab.com/crafty-controller/crafty-4:4.11.1@sha256:e40accbeeb3e66dea0842c0673484e459eccf021825fb33ad1cd0ef6111ce365` (tags carry no `v` prefix; `:v4.11.1` does not exist — verified against the GitLab registry API).
- **Reason:** Latest stable release at setup time; pinned by tag **and** digest; source cloned at the same tag (`~/dev/crafty-4-v4.11.1` on the Wyse) for API/source verification and later UI patch development.
- **Revisit if:** a security fix (4.11.1 already contains CVE-2026-112367/114465/126603/126600/126602 fixes) or a breaking change forces an upgrade — then re-run the full API verification suite.

## D-003 — Transfer target loops back through the Front Door
- **Date:** 2026-12-13 (user-approved)
- **Selected:** Transfer packet sends `transfer_host:<that backend's public port>`; Front Door proxies the second login to `127.0.0.1:<local backend port>`.
- **Reason:** Backends bind to localhost only (§4.2/§13); a direct-to-backend transfer (Brett-D model) would expose backend ports.
- **Tradeoffs:** Front Door relays the post-transfer login transparently (extra hop, must never re-enter hold logic); per-backend `transfer_host` config required.
- **Revisit if:** a deployment topology legitimately wants direct transfer (then backend exposure must be re-justified).

## D-004 — Toolchain: rustup user-local on Wyse + Docker release builds
- **Date:** 2026-12-13 (user-approved)
- **Selected:** rustup (stable, minimal profile + `rustfmt`/`clippy`) installed in `/home/bobcat/.cargo` (no sudo); reproducible Linux releases via Docker. Windows workspace stays source/Git-only.
- **Installed:** rustc/cargo 1.100.1 (2026-11-25), rustup 1.29.3, rustfmt 1.11.0, clippy 0.1.100. Smoke-tested with a hello-world build on the Wyse.
- **Revisit if:** Docker-only builds become the sole path (then rustup is redundant but harmless).

## D-005 — Minecraft work on hold until the user supplies the Minecraft Wiki
- **Date:** 2026-12-13 (user instruction)
- **Selected:** No Minecraft protocol/version/server work until the wiki is provided. Applies even though Crafty supports an (unstarted) Java 25 JRE in its image.
- **Consequence:** Protocol milestones stay NOT STARTED; compatibility table rows remain UNTESTED. The 26.2-first target (initial spec §9.3) is recorded but **not** acted on yet.

## D-006 — Mocks are supplementary fixtures only
- **Date:** 2026-12-13 (consequence of D-001)
- **Selected:** Mock Crafty / mock Minecraft backends may be used for failure injection, concurrency sweeps, and CI-speed tests. A green mock test is never reported as Crafty or Minecraft compatibility evidence; compatibility claims require the real pinned Crafty (and, later, real Minecraft servers run sequentially).

## D-007 — Minecraft Wiki ZIM reference: Windows-local Kiwix tools, on-demand only
- **Date:** 2026-12-13 (user supplied the archive)
- **Selected:** Official Kiwix tools 3.8.1 (Windows x86_64, MD5-verified) extracted user-locally under `references/minecraft-wiki/tools/`; stdlib-only wrapper `references/minecraft-wiki/scripts/wiki.py` (title/full-text search via `kiwix-search`, article retrieval via ephemeral localhost-only `kiwix-serve`). Archive stays in place at `minecraft.wiki_en_all_full_2026-11/`; **not** copied to the Wyse (2.39 GiB transfer unnecessary while local tooling works; Wyse apt candidates `kiwix-tools 3.7.0`/`zim-tools 3.5.0`/`python3-libzim 3.6.0` recorded as fallback). Archive identity verified from contents (catalog title/name/flavour/count, header UUID `2cf84539-…`, format 6.3, 219,848 entries) plus whole-file SHA-256 and internal MD5 checksum == OK — see `references/minecraft-wiki/SOURCE.md`.
- **Consequence for D-005:** the "no Minecraft work until wiki supplied" hold is **lifted for research/consultation**; implementation milestones still require explicit progression per `docs/MILESTONES.md`. Wiki facts remain a research reference, never protocol proof (§6 hierarchy: jar metadata/data reports → minecraft-data → real client/server tests).
- **Revisit if:** Windows tooling breaks on a future archive format, or Wyse-side offline reading becomes necessary.

## D-008 — Adopt upstream mc-frontdoor by vendored fork-and-extend — PROPOSED (pending user approval)
- **Date:** 2026-12-13 (subagent audit; key claims spot-validated by main agent — see ARCHITECTURE.md "Reference implementation")
- **Status:** Proposed. Implementation (vendoring) waits for user approval + M1 go-ahead.
- **Problem:** Reuse Brett-D/mc-frontdoor (MIT) how?
- **Options:** (a) Clean rewrite informed by upstream; (b) Vendor a pinned upstream snapshot (HEAD `d4fccd1` at audit), refactor aggressively to per-backend actors, fix the 3 adoption blockers (transfer loop, singleton/`panic=abort` blast radius, version fragility), defer Bedrock modules.
- **Proposed:** (b)
- **Reason:** The high-value parts (proto framing with bounded reads, NBT dialog encoding, config-state hold cadence, single-flight `watch` wake, status-cache logic, e2e fakes) are ~1.9k LOC already embodied in tested, unsafe-free code; re-deriving them costs more than refactoring them. Upstream is **not** tracked long-term after vendoring.
- **Tradeoffs:** Inheriting upstream quirks/habits requires the fixes listed in ARCHITECTURE.md before any user-facing behavior depends on them; Bedrock code excluded initially (feature-deferred, cherry-pick later).
- **Revisit if:** user prefers a clean-room build, or the actor refactor proves more invasive than a rewrite at M1/M3.

## D-009 — Crafty UI: dedicated Front Door route + Terminal-page control (no new permission, no action string)
- **Date:** 2026-12-13 (subagent-mapped; critical claims spot-validated by main agent on the Wyse clone)
- **Status:** Accepted as M7 design direction. Implementation in M7 only.
- **Problem:** How to add per-server Front Door Enable/Disable to Crafty with minimal, safe surface?
- **Options:** (a) New lifecycle action string (`front_door_enable`) via existing action endpoint; (b) Dedicated `front_door.py` API handler + button on the Terminal subpage (`server_term.html`); (c) New subpage/tab.
- **Selected:** (b), with (a)-intercepted-in-`action.py` as fallback.
- **Reason:** (a) unintercepted would fall through `send_command` to the server console (`tasks.py` default case — verified); (c) needs `SUBPAGE_PERMS` + template + tab edits in two control lists for no benefit. (b) follows the established `stdin.py` dedicated-handler pattern, allows idempotent `{"enabled": bool}` + state `GET`, and reuses an existing permission bit (`COMMANDS` default) — adding a 9th enum member would break hardcoded 8-char masks (verified). No plugin mechanism exists, so this is a documented isolated fork patch on pinned v4.11.1.
- **Tradeoffs:** Carrying a small fork patch across upstream updates; button lives on the Terminal page (viewers need `TERMINAL` + `COMMANDS`); `/api/v2/` XSRF exemption inherited from platform behavior.
- **Revisit if:** upstream adds a real plugin/extension API, or the audience for the control turns out to be CONFIG-only dashboard operators (then move the button to the config page, handler unchanged).
