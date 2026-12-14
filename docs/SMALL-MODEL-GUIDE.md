# Small-Model Guide — maintain Front Door step by step

Written for a small local model (~4B parameters, 6 GB VRAM) or a new human.
Simple words. One task at a time. Copy the commands exactly.
If a command gives an error you do not recognise: **stop. Copy the error.
Ask the human.** Do not guess fixes.

This guide is specific to this repo's machines. For the same prompt pack
adapted to *any* project/infrastructure, see
[PORTABLE-PROMPT.md](PORTABLE-PROMPT.md).

## Ground rules (read first)

- This project is a Rust program. The Windows laptop has **no Rust and no
  Docker** — never try to build there. Build and test on the Wyse computer:
  `ssh wyse-muse`.
- **Never run a Minecraft server on the same machine as the model** at the
  same time (6 GB VRAM total). Live tests always run on the Wyse.
- **One Minecraft server at a time** on the Wyse. The test scripts already
  do this. Never start two by hand.
- **Never touch production.** Only the isolated test Crafty on the Wyse and
  the test scripts in `tools/` + `tests/` are safe to use.
- **Never put passwords or tokens in any file in this repo.**
- **Never invent packet IDs.** Packet numbers change between Minecraft
  versions. Wrong numbers = broken game connections. Only use the tools below.
- A version is only "supported" after a live test prints `MATRIX_PASS` or
  `VERSION_CYCLE_PASS`. Until then it is a candidate, nothing more.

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

On the Windows laptop, copy the files you changed to the Wyse. Example for
one file (repeat per file, or copy whole folders):

```
scp src/listener.rs wyse-muse:/home/bobcat/dev/custom-crafty/src/listener.rs
```

Then run tests on the Wyse:

```
ssh wyse-muse
export PATH="$HOME/.cargo/bin:$PATH"
cd ~/dev/custom-crafty
cargo test
cargo clippy --all-targets
```

Good result: `test result: ok.` and clippy finishes with **no warnings**.
If tests fail: read the first failure only, fix that one thing, re-run.
If the same test fails 3 times, stop and ask the human.

Note: `cargo: command not found` means you forgot the `export PATH=...` line.

## Recipe 2 — Add an exact profile row for a new Minecraft version

Mostly this is automatic (Front Door learns the protocol from a ping and
creates a row). Do this recipe only when you want the exact row *before*
the first live test, or to fix a wrong row.

Pick the Java version for this Minecraft version (era table):

| Minecraft versions | Protocol | Java folder |
|---|---|---|
| 26.1 and newer | 775+ | `jdk25` |
| 1.20.5 – 1.21.x | 766–774 | `jdk21` |
| 1.17 – 1.20.4 | 764–765, 755–756, 757–763 | `jdk17` |
| 1.16.5 and older | 754 and below | `jdk8` |

Command (example: 1.20.6, protocol 766, Java 21) — run on the Wyse from
the repo folder. The `--source md` form needs no jar; `--source jar`
uses the version's own data report (best evidence, needs the Java above):

```
cd ~/dev/custom-crafty
python3 tools/extract_profile.py 1.20.6 --protocol 766 --source md \
  --workdir ~/dev/mc-matrix/md-1.20.6 --append-to profiles.json
```

- Change `1.20.6` to the version name, `766` to its protocol number,
  `jdk21` path only for `--source jar`.
- If it says the protocol is already in the file: stop. The row exists.
  Do not edit numbers by hand — ask the human (the correct fix is in
  `docs/UPDATING.md` §5).
- The tool prints the row it added. New rows from `--append-to` are exact
  (`"auto_generated": false`); rows Front Door creates by itself at
  runtime say `true` until a live test passes.

## Recipe 3 — Live-test one version (the real proof)

On the Wyse (example: 1.20.6 / protocol 766 / Java 21):

```
cd ~/dev/custom-crafty
python3 tools/matrix_run.py --version 1.20.6 --protocol 766 \
  --java ~/dev/mc-matrix/jdks/jdk21/bin/java
```

What happens: the script downloads the real server jar (cached + SHA-1
checked), starts it via a fake Crafty stub, starts Front Door, runs the
fake client through sleeping → wake → hold/reconnect → idle-stop, prints
`MATRIX_PASS`, then **deletes the test server it created**. Logs are
printed before deletion; use `--keep` only to debug a failure.

- Pass = you may mark the version TESTED (recipe 4).
- Fail = copy the last ~20 lines of output and ask the human. Do not
  change packet numbers to make it pass unless `docs/WIKI-RESEARCH.md`
  or a jar report proves the row wrong (then recipe 2 again).
- Ports 26057/26058/26059 must be free. If "Address already in use",
  stop all Front Door processes first (`pkill -x frontdoor` on Wyse)
  or pick different `--public-port/--local-port/--stub-port` values.

Test many versions at once (still one server at a time; the next jar
downloads while the current test runs):

```
python3 tools/matrix_batch.py --protocols 498,393,340
```

## Recipe 4 — Update the docs after a passing test

Only after `MATRIX_PASS` / `VERSION_CYCLE_PASS` in the output:

1. In `docs/ARCHITECTURE.md`, compatibility table: move that protocol to a
   `TESTED (fake client)` row. Never write TESTED from memory — only from
   PASS output you actually saw.
2. In `docs/MILESTONES.md` (M8 section): add it to the passed list.
3. In `profiles.json`: if the row says `"auto_generated": true`, set it to
   `false` only after the live pass (use `tools/merge_profiles.py --verified`).
4. Check every Markdown link you touched — open each target path and
   confirm the file really exists there.

## Recipe 5 — Commit your work

1. Unit tests pass (recipe 1). Clippy has no warnings.
2. `git status --short` — only your intended files are listed. No tokens,
   no downloaded jars, no logs. If you see those, stop and remove them.
3. `git add -A`
4. `git commit -m "short plain summary of what changed"`
5. `git push`
6. Write one plain sentence in the commit/answer: what changed, and how
   it was verified (test name or `MATRIX_PASS` line).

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
| `cargo: command not found` (ssh) | PATH line skipped | Run the `export PATH=...` line from recipe 1 |
| `Address already in use` | Old Front Door or server still running | `pkill -x frontdoor` on Wyse; check ports 26057–26059 |
| Sleeping status shows protocol `0`, name `Front Door` | Backend never pinged successfully yet | Normal before first start; run the live test once |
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
- Do not run two Minecraft servers at once to "save time".
- Do not run the model and a Minecraft server on the 6 GB machine together.
- Do not commit downloaded jars, logs, tokens, or `target/` build output.
- Do not claim "supported" for Bedrock — it is design-only so far
  (see ARCHITECTURE.md Bedrock section). Java rows without a live PASS
  are candidates, not support.

## Where the deep answers live

- Why decisions were made: `docs/DECISIONS.md`
- What is verified today: `docs/ARCHITECTURE.md` (compatibility table)
- Protocol evidence (wiki/jar/minecraft-data): `docs/WIKI-RESEARCH.md`
- When Minecraft or Crafty updates break things: `docs/UPDATING.md`
- Machines, accounts, exact restart commands: `docs/ENVIRONMENT.md`
