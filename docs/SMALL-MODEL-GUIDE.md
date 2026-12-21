# Small-Model Guide — maintain Front Door step by step

Written for a small local model (~4B parameters, 6 GB VRAM) or a new human.
Simple words. One task at a time. Copy the commands exactly.
If a command gives an error you do not recognise: **stop. Copy the error.
Ask the human.** Do not guess fixes.

This guide is specific to this repo's machines. For the same prompt pack
adapted to *any* project/infrastructure, see
[PORTABLE-PROMPT.md](PORTABLE-PROMPT.md).

## Read this like a machine (literal-reader rules)

You are a small model. These rules beat anything that looks convenient:

1. **Examples are examples.** `1.20.6`, `766`, `v4.11.2`, `jdk21` and
   `<placeholders>` are not values to copy unchanged. Replace every `<...>`
   and every example with the real value for your task.
2. **Change current state, never history.** A version string inside a dated
   log entry, a "verified on ..." record, or a "renamed from ..." note is
   history. Leave it alone. Change only statements about *what is true now*.
3. **One source of truth per thing.** Crafty version:
   `crafty-patch/version-manifest.json`. Minecraft protocol:
   `profiles.json`. Rust dependencies: `Cargo.toml`. If a document disagrees
   with its source of truth, stop and ask the human.
4. **Never push `main`.** Work on a branch and push that branch.
5. **Stop instead of guessing.** If a step needs a value that is not written
   down, or an error is not in the troubleshooting table: stop, copy the exact
   error, ask the human.

## Ground rules (read first)

- Assume **only this one computer exists**. That is enough — everything
  below works on a single machine. (This project's original test box, a
  Wyse mini-PC reachable by `ssh wyse-muse`, is optional; ignore it unless
  you have one. The same commands run in both places.)
- Install tools **user-local, no admin rights**: Rust via rustup (recipe 1),
  Java via a portable JDK folder (recipes 2–3). Docker is **not** needed for
  unit tests or the stub-Crafty matrix (recipes 1 and 3) — only the
  real-Crafty bot sweep needs an isolated Crafty + Docker.
- **Sequence heavy jobs on this computer:** edit → unit tests → pause the
  model → one live Minecraft test → restart the model. Never run the model
  and a Minecraft server at the same time (CPU/RAM contention, flaky tests).
  GPU VRAM and system RAM are separate pools, but both jobs are heavy.
- **One Minecraft server at a time.** The test scripts already do this.
  Never start two by hand. Only exception: `tools/crafty_bot_run.py
  --parallel` (heap-budget + MemAvailable gates bound summed `mem_max`
  and check free RAM before each start — risk reduction, not proof: a
  failed MemAvailable read fails open; see UPDATING §5.3).
- **Never touch production.** Only the test scripts in `tools/` + `tests/`
  (and an isolated test Crafty, if you run one) are safe to use.
- **Never put passwords or tokens in any file in this repo.**
- **Never invent packet IDs.** Packet numbers change between Minecraft
  versions. Wrong numbers = broken game connections. Only use the tools below.
- A version is only "supported" after a live test prints `MATRIX_PASS`,
  `VERSION_CYCLE_PASS`, or `CRAFTY_BOT_PASS` (Bedrock RakNet:
  `BEDROCK_RAKNET_PASS`). Until then it is a candidate, nothing more.

## Words (30-second glossary)

- **Front Door** — our Rust program. Players connect to it first.
- **Backend** — the real Minecraft server behind Front Door (run by Crafty).
- **Crafty** — the panel program that starts/stops backends.
- **Protocol number** — Minecraft's version number for the network format
  (26.3 = 777, 1.20.6 = 766, 1.8.9 = 47). A status ping reports it.
- **Profile** — one row in `profiles.json`: the packet numbers Front Door
  must use for one protocol number.
- **Hold** — while the backend starts, Front Door keeps the player inside
  the login/configuration state with keep-alive packets.
- **Transfer** — a packet telling the client "reconnect to this address"
  (exists from 1.20.5 / protocol 766). Older versions get "reconnect
  please" instead.
- **Relay** — Front Door copies bytes both ways between player and backend.

## Recipe 1 — Run the unit tests (after any code change)

On **this computer**, in the repo root. First time only: if `cargo --version`
fails, install Rust user-local (no admin rights, ~1 GB free disk):

- Windows: download `rustup-init.exe` from <https://rustup.rs>, run it,
  choose the default install, then open a **new** terminal. The default
  MSVC toolchain also needs the Visual Studio C++ build tools (`link.exe`)
  — without them the build stops at link time.
- Linux/macOS: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`

Then, every time:

```
cargo test
cargo clippy --all-targets
```

Good result: `test result: ok.` (73 tests at 2026-12-21) and clippy
finishes with **no warnings**.
If tests fail: read the first failure only, fix that one thing, re-run.
If the same test fails 3 times, stop and ask the human.

`cargo: command not found` = Rust not installed yet (steps above), or the
terminal was open before installing — open a new terminal and retry.

Optional second machine: if you have one (this project's original box is
a Wyse mini-PC, `ssh wyse-muse`), you may copy changed files there with
`scp <file> wyse-muse:/home/bobcat/dev/custom-crafty/<same-path>` and run
the same two cargo commands there (there, first run
`export PATH="$HOME/.cargo/bin:$PATH"`). Same result either way.

## Recipe 2 — Add an exact profile row for a new Minecraft version

Mostly this is automatic (Front Door learns the protocol from a ping and
creates a row). Do this recipe only when you want the exact row *before*
the first live test, or to fix a wrong row.

Pick the Java version for this Minecraft version (era table):

| Minecraft versions | Protocol | Java folder |
|---|---|---|
| 26.1 and newer | 775+ | `jdk25` |
| 1.20.5 – 1.21.x | 766–774 | `jdk21` |
| 1.17 – 1.20.4 | 755–765 | `jdk17` |
| 1.16.5 and older | 754 and below | `jdk8` |

Command (example: 1.20.6, protocol 766, Java 21) — run on **this computer**
from the repo folder (needs internet once, for the data/jar download).
The `--source md` form needs no Java; `--source jar` uses the version's
own data report (best evidence, needs the Java from the table — any
local JDK folder works, e.g. a Temurin zip unpacked under `~/dev/mc-matrix/jdks/`):

```
cd <repo-folder>    # the folder containing profiles.json
uv run python tools/extract_profile.py 1.20.6 --protocol 766 --source md \
  --workdir ~/dev/mc-matrix/md-1.20.6 --append-to profiles.json
```

- Change `1.20.6` to the version name and `766` to its protocol number.
  For `--source jar`, also pass `--java <era-jdk-binary>` (era table above).
- If it says the protocol is already in the file: stop. The row exists —
  do not overwrite it. Fixing a WRONG row means editing/removing that row
  by hand **only with evidence** (jar report / minecraft-data), then
  restart + live-test; without evidence, ask the human. Full procedure:
  `docs/UPDATING.md` §5.2.
- The tool prints the row it added. Appended rows are exact
  (`"auto_generated": false`) unless core packet IDs are missing and you
  pass `--force` (without `--force` the tool refuses; forced rows are
  `true` candidates). Rows Front Door creates by itself at runtime also
  say `true` until a live test passes.

## Recipe 3 — Live-test one version (the real proof)

On **this computer** (pause the model and close heavy apps first; or on a
second machine if you have one — same commands). Build the debug binary the
runner launches by default first: `cargo build` (it uses
`target/debug/frontdoor`; `--bin` overrides). You need a Java binary
of the era from the table above: check `java -version`, or unpack a
portable Temurin JDK zip into `~/dev/mc-matrix/jdks/jdk21/` (the layout
`tools/setup_matrix_jdks.sh` and `matrix_batch.py` expect; no admin
rights needed; delete the folder to uninstall). On Linux (or the Wyse),
`bash tools/setup_matrix_jdks.sh` downloads jdk8/17/21/25 into that
layout; on Windows those Linux JDKs do not run — use an installed
Windows JDK and its `java.exe`. Example (1.20.6 / 766 / Java 21), from
the repo folder — adjust the `--java` path to yours:

```
uv run python tools/matrix_run.py --version 1.20.6 --protocol 766 \
  --java ~/dev/mc-matrix/jdks/jdk21/bin/java
```

No Docker and no Crafty install are needed for this test: the script
includes a tiny stub that only starts/stops the real server jar.
(Windows note: use the `java.exe` path under your JDK folder instead.)

What happens: the script downloads the real server jar (cached + SHA-1
checked), starts it via a fake Crafty stub, starts Front Door, runs the
fake client through sleeping → wake → hold/reconnect → idle-stop, prints
`MATRIX_PASS`, then **deletes the test server it created**. Logs are
printed before deletion; use `--keep` only to debug a failure.

- Pass = you may mark the version TESTED (recipe 4).
- Fail = copy the last ~20 lines of output and ask the human. Do not
  change packet numbers to make it pass unless `docs/WIKI-RESEARCH.md`
  or a jar report proves the row wrong (then recipe 2 again).
- Ports 26057/26058/26059 must be free. Check first:
  Windows `netstat -ano | findstr "26057 26058 26059"`;
  Linux/macOS `ss -ltnup | grep -E '26057|26058|26059'` (or
  `lsof -i :26057`). If "Address already in use", stop leftover Front
  Door/Java test processes first (Task Manager on Windows,
  `pkill -x frontdoor` on Linux/macOS) or pass different
  `--public-port/--local-port/--stub-port` values.

Test many versions at once (still one server at a time; the next jar
downloads while the current test runs):

```
uv run python tools/matrix_batch.py --protocols 498,393,340
```

Real-Crafty bot sweep (the current standard; needs an isolated Crafty like
the Wyse one plus pre-cached jars — details in `docs/UPDATING.md` §5.3):

```
uv run python tools/crafty_bot_run.py --version 1.20.6 --protocol 766
```

Prints `CRAFTY_BOT_PASS`; each server is stopped and **kept for reuse**
(`--purge` deletes it). `--parallel N` runs slots concurrently under
heap-budget + MemAvailable gates — the only allowed exception to the
one-server-at-a-time rule.

## Recipe 4 — Update the docs after a passing test

Only after `MATRIX_PASS` / `VERSION_CYCLE_PASS` / `CRAFTY_BOT_PASS` in the output:

1. In `docs/ARCHITECTURE.md`, compatibility table: find the row whose
   Minecraft-version cell contains your version (or the nearest grouped
   row) and move that protocol to the matching `TESTED` row
   (`TESTED (fake client)` for matrix runs, `TESTED (bot player, real
   Crafty)` for the bot sweep). If no row fits, add one in the same
   format. Never write TESTED from memory — only from PASS output you
   actually saw.
2. In `docs/MILESTONES.md` (M8 section): append one line to the M8
   evidence text: `<version> (<protocol>): <PASS token> on <date>`.
3. In `profiles.json`: if the row says `"auto_generated": true`, set it to
   `false` only after the live pass (use `tools/merge_profiles.py
   --candidates <candidate-file> --verified <protocol>` — `--candidates`
   is required and is the candidate table produced by
   `tools/gen_all_profiles.py` or your own extracted row file; see
   UPDATING §5.1).
4. Run `git diff` and read it: only the lines you intended changed. No
   history lines, no other versions' rows.
5. Check every Markdown link you touched — open each target path and
   confirm the file really exists there.

## Recipe 5 — Commit your work

0. Be on a branch, never `main`: `git branch --show-current` prints the
   branch name. If it says `main`, create one first:
   `git switch -c docs/<short-name>`.
1. Unit tests pass (recipe 1). Clippy has no warnings.
2. `git status --short` — only your intended files are listed. No tokens,
   no downloaded jars, no logs. If you see those, stop and remove them.
3. `git add -A`
4. `git commit -m "short plain summary of what changed"`
5. `git push -u origin <your-branch>` — replace `<your-branch>` with the
   branch you are on (`git branch --show-current`). **Never
   `git push origin main`.**
6. Write one plain sentence in the commit/answer: what changed, and how
   it was verified (test name or `MATRIX_PASS` line).

## Recipe 6 — Update a version number (e.g. a tool goes 3.10 → 3.11)

Use this when any tool, dependency or documented version changes. Do the
steps in order; do not skip step 2.

1. **Find every mention.** From the repo root:
   ```
   git grep -n "3\.10"
   ```
   (In PowerShell single quotes also work: `git grep -n '3\.10'`.)
   If this finds nothing, the version is not pinned here: **stop and ask
   the human which file or tool they mean.** Do not invent a place to edit.
2. **Classify each hit before editing.** For every line decide:
   - **current pin** — a live requirement, "baseline", "trusted", or a
     command you would run today → update it;
   - **history** — a dated log entry, `verified on`, `was`, `renamed
     from`, a past test result → leave it unchanged.
   If you cannot tell which one it is: stop and ask the human.
3. **Update the source of truth first**, then every document that quotes
   it:
   - Crafty version → `crafty-patch/version-manifest.json`
     (`pinned_baseline`, `trusted_versions`, family `max`) and
     `crafty-patch/reapply.py` `SUPPORTED_VERSIONS`;
   - Minecraft protocol → `profiles.json` (Recipe 2);
   - Rust crate → `Cargo.toml`, then `cargo update -p <crate>`.
4. **Re-run the gates:** `cargo test` and `cargo clippy --all-targets`
   (Recipe 1). For the Crafty patch also
   `uv run python crafty-patch/reapply.py <crafty-checkout> --check`.
5. **Prove nothing current is stale.** Run step 1 again. Every remaining
   hit must be one you classified as history in step 2 — write down why
   for each.
6. **Commit on a branch** (Recipe 5), never on `main`.

If the version is a **Crafty release**, do not improvise:
[`crafty/porting/FORWARD-PORTING.md`](crafty/porting/FORWARD-PORTING.md)
is the full procedure and lists every document to update.

## Recipe 7 — Run the load test (M9)

On a **Linux** host (it reads `/proc`; it does not run on Windows) with a
release build:

```
cargo build --release
uv run python tools/load_test.py --binary target/release/frontdoor
```

Good result: `LOAD_PASS` with `0 errors`. A bigger sweep:

```
uv run python tools/load_test.py --binary target/release/frontdoor \
  --backends 16 --concurrency 128 --rounds 50
```

If it prints `LOAD_FAIL`, read the reason after the colon (request errors,
p99, RSS, fd count, or log errors), copy the `METRICS` line, and ask the
human. The harness starts its own Front Door with a temporary config and
deletes it afterwards (`--keep` keeps it for debugging).

## Login Start formats by era (needed for packet work)

How a client starts login differs by era. This is already encoded in
`profiles.json` flags; the table is here so you understand *why*:

| Versions | Login Start packet |
|---|---|
| ≤1.18.2 | Name only |
| 1.19 (759) | Name + optional signature (1 presence byte) |
| 1.19.2 (760) | Name + optional signature + optional UUID (2 presence bytes) |
| 1.19.3–1.20.1 (761–763) | Name + optional UUID (1 presence byte) |
| ≥1.20.2 (764+) | Name + mandatory UUID |

Sending the wrong form crashes the real backend connection (proven live).
Never change these flags without jar/minecraft-data evidence + a live test.

## Troubleshooting (symptom → cause → action)

| Symptom | Likely cause | Action |
|---|---|---|
| `cargo: command not found` | Rust not installed, or terminal predates install | Install rustup (recipe 1), open a new terminal |
| `Address already in use` | Old Front Door or server still running | Stop leftovers (Task Manager / `pkill -x frontdoor`); check ports 26057–26059 |
| Sleeping status shows protocol `0` (minimal synthesized name/version) | Backend never pinged yet — no last-seen cache (the name is the backend's own, never "Front Door") | Normal before first start; run the live test once |
| Backend "running" but status never sleeps | A previous test left it running | Stop it (Crafty panel or test cleanup), then retest |
| `OutOfMemoryError` in server log | Java heap too small for that era | matrix_run already scales heap by era — do not lower it; stop other servers |
| Download stalls / SSL timeout | Network hiccup | Downloader retries 3× automatically; just re-run the command |
| Backend disconnects instantly (Netty IndexOutOfBounds) | LoginStart format wrong for that era | Check the era table above; fix flags only with evidence, then retest |
| Test passes but docs table disagrees | Docs not updated | Recipe 4 — docs follow test output, never the other way |
| Anything else | Unknown | Stop. Copy exact error. Ask the human |

## What not to do (common small-model traps)

- Do not invent packet IDs, version numbers, or file paths. If unsure,
  open the file and look; if still unsure, ask.
- Do not "fix" a failing live test by editing `profiles.json` numbers
  until the test passes — that hides real bugs. Get evidence first
  (jar report / minecraft-data / wiki), then change, then retest.
- Do not run two Minecraft servers at once to "save time" (only exception:
  the RAM-gated `crafty_bot_run.py --parallel` slots, ground rules above).
- Do not run the model and a Minecraft server at the same time on the same
  machine — sequence them (pause model → test → resume). Same machine is
  fine; simultaneous is not.
- Do not commit downloaded jars, logs, tokens, or `target/` build output.
- Do not claim Bedrock support beyond the verified table: RakNet-era is
  TESTED (fake + library client), NetherNet-era is PARTIAL (status/signaling
  proven and a real signed-in client join VERIFIED 2026-12-21; the automated
  fake-client session is still gated) — see ARCHITECTURE.md Bedrock section.
  Java rows without a live PASS are candidates, not support.

## Where the deep answers live

- Why decisions were made: `docs/DECISIONS.md`
- What is verified today: `docs/ARCHITECTURE.md` (compatibility table)
- Protocol evidence (wiki/jar/minecraft-data): `docs/WIKI-RESEARCH.md`
- When Minecraft or Crafty updates break things: `docs/UPDATING.md`
- Machines, accounts, exact restart commands: `docs/ENVIRONMENT.md`
