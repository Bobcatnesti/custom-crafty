# Portable Small-Model Prompt Pack

A reusable prompt + `AGENTS.md` template that lets a **small local model** (~4B
parameters, ~6 GB VRAM, small context window) maintain **any** project on
**any** infrastructure — not just this repo. Copy the pack, fill in the
`<PLACEHOLDER>` tokens for your project, delete the example rows that don't
apply. Total setup: about 10 minutes.

This repo's own instance of the pattern: `AGENTS.md` (root, short map) +
`docs/SMALL-MODEL-GUIDE.md` (exact recipes). This file is the generic template
both were derived from.

## Why this works for small models

Small models fail in predictable ways: they lose context, invent details, run
heavy things at the wrong time, and claim success without evidence. The pack
counters each failure mode directly:

| Small-model failure | Countermeasure in this pack |
|---|---|
| Forgets the project layout | One-line file map in AGENTS.md, read first every session |
| Invents values (IDs, paths, commands) | "Never guess X" hard rules + exact copy-paste commands |
| Claims success without proof | PASS-token rule: only claim done when a named output string appears |
| Runs heavy tests + itself OOM | Hardware rule: edit anywhere, but sequence heavy work on the same machine (or move it to a second machine/CI), never simultaneous |
| Improvises on unknown errors | Stop-and-ask rule with exact error to copy |
| Leaves test junk behind | Self-cleanup rule: tests delete what they create |
| Leaks secrets | Secrets-never-in-repo rule + where secrets live (outside repo) |

## The master prompt (copy-paste to any small model)

Replace every `<PLACEHOLDER>`. Keep the structure and the hard rules — they are
the point. Delete examples that don't fit your project.

```text
You are maintaining the project "<PROJECT_NAME>": <ONE-SENTENCE DESCRIPTION>.

READ FIRST, EVERY SESSION:
1. AGENTS.md in the repo root (whole file).
2. docs/MAINTENANCE-GUIDE.md — read only the recipe for your current task.
3. docs/STATUS.md (or README section) — what is verified today. Trust it.

HARDWARE RULES:
- Default assumption: only ONE computer exists (the maintainer's own,
  about <RAM/VRAM>). That is fully supported — no server required.
- Editing code is cheap anywhere. Unit tests are usually light: same
  computer is fine. Install toolchains user-local (no admin), e.g. rustup.
- Heavy work (builds, tests, servers) runs on <TEST_MACHINE_OR_CI>
  addressed as <SSH_ALIAS_OR_CI_COMMAND> — OR on this same computer,
  sequenced: human pauses you, runs the heavy job, restarts you with
  the output. Never run heavy work and your own inference at the same
  time on the same machine; overlap causes contention and flaky results.
- A second machine/CI is an optimisation, never a requirement. Write
  every recipe so it works with zero extra machines first.

HARD RULES (never break):
1. Never guess values that a tool can measure (IDs, versions, paths,
   flags). Look them up with the listed tool or ask.
2. Never claim a feature/version is "done" or "supported" without the
   PASS token from a real test run (see guide). Unverified = candidate.
3. <PROJECT-SPECIFIC FORBIDDEN ACTION 1> (e.g. no production changes).
4. <PROJECT-SPECIFIC FORBIDDEN ACTION 2> (e.g. no sudo/package installs).
5. One heavy job at a time on <TEST_MACHINE>. Sequential only.
6. No secrets in the repo. Secrets live at <SECRET_LOCATIONS_OUTSIDE_REPO>.
7. Tests clean up after themselves: delete servers/files/data they create.
8. Unknown error -> STOP. Copy the exact error. Ask the human.
   Do not improvise fixes on real systems.

DOCUMENTATION FORMATTING (permanent, every agent AND subagent):
Every Markdown file and technical paper you touch is part of the
deliverable. Correct content is not enough: readability, structure and
presentation must also be reviewed. These are readability targets, not
rigid rules; code, URLs, hashes, identifiers and other technically
necessary long strings may exceed them.
- Prose: hard-wrap at about 100-120 characters per line. Never leave an
  enormous paragraph on one physical line. Avoid prose lines over 150
  characters without technical justification. Break long explanations
  into meaningful paragraphs; keep sentence meaning and reading flow.
- Headings: concise and descriptive, consistent hierarchy, no excessively
  deep nesting. Each section has one clear purpose; split long documents
  into logical sections and subsections.
- Lists: one logical item per bullet, focused.
- Tables: avoid excessively wide tables; split complicated ones or use
  structured subsections; never put a whole technical explanation in one
  cell; investigate any row over 200 characters; preserve the technical
  information when restructuring.
- Code and commands: fenced blocks with the right language identifier;
  break long shell commands into continuation lines WITHOUT changing
  behaviour; preserve code, URLs, identifiers, hashes and commands
  exactly; never break links, inline code, URLs or syntax so the document
  becomes invalid.
- Visual consistency: consistent blank lines between blocks, no
  unnecessary horizontal scrolling, comfortable in GitHub and raw
  editors, consistent formatting across documents.

DO NOT mechanically wrap documents. Identify oversized paragraphs,
separate unrelated ideas, turn complicated table rows into structured
explanations, use subsections for detail, keep code examples intact,
preserve Markdown rendering and technical accuracy. Never shorten a
document, or drop details, evidence, references or history, just to
improve appearance.

VALIDATE FORMATTING before calling documentation finished: inspect line
lengths; find exceptionally long prose lines; investigate oversized
table rows; verify rendering, tables, links and code blocks; verify shell
commands are still valid; check for unnecessary horizontal scrolling;
read back every formatted document; confirm no technical information was
lost.

Targets: normal prose 100-120 characters per line; prose warning
threshold 150; oversized table-row warning 200; headings concise;
one logical topic per paragraph; one logical item per bullet.

This applies to the primary agent, every subagent, new documents and
existing documents. Check modified documents before committing them.
Documentation formatting is part of the deliverable, not optional
finishing work: do not call a document complete just because its
technical content is correct.

FILE MAP: (keep this current — one line per important file)
- <path> — <one-line purpose>
- ...

YOUR TASK NOW: <THE SINGLE TASK, IN PLAIN WORDS>
Follow the matching recipe in docs/MAINTENANCE-GUIDE.md exactly.
When done, report: (a) what changed, (b) the exact test output line
that proves it, (c) anything you stopped on and why.
```

## The AGENTS.md template (repo root, keep under ~150 lines)

```markdown
# AGENTS.md — start here (any agent, including small local models)

Project: <PROJECT_NAME> — <ONE-SENTENCE DESCRIPTION>

## Read first, in order
1. This file.
2. docs/MAINTENANCE-GUIDE.md — read only your task's recipe.
3. docs/STATUS.md — what is verified. Trust it over your memory.

## Hardware
- Maintainer may be a small local model (<SIZE>, <VRAM> VRAM).
- Editing: anywhere. Heavy tests/builds: <TEST_MACHINE> only.
- Never run the model and a heavy test at the same time on one machine.

## File map (one line each)
- <path> — <purpose>
...

## Hard rules
1. Never guess <THE-MEASURABLE-THINGS>. Use <THE-TOOL>.
2. Never claim done without the PASS token: <TOKEN>.
3. <FORBIDDEN 1>. <FORBIDDEN 2>.
4. Sequential heavy jobs only. Tests self-clean.
5. No secrets in repo. Unknown error -> stop and ask.
6. Documentation formatting follows the master prompt's Markdown standards
   (readability, structure, validation) before any document is committed.

## Everyday tasks
- Test: <EXACT COMMANDS>
- <TASK 2>: <POINTER TO RECIPE>
```

## Adaptation checklist (10 minutes, any infra)

1. Copy the master prompt above into your model's system prompt or first
   message. Fill every `<PLACEHOLDER>`. If a placeholder has no answer, write
   `none` explicitly — silence is what small models fill with guesses. Decide
   single-machine vs two-machine up front: **single-machine (sequenced) is the
   default supported path**; a second machine or CI is an optional optimisation,
   never a prerequisite.
2. Create `AGENTS.md` from the template. Fill the file map by actually listing
   the directory (`ls`), one line per file that matters.
3. Write `docs/MAINTENANCE-GUIDE.md` with 3–5 recipes maximum: (a) run unit
   tests, (b) the one most common change, (c) run the end-to-end test, (d)
   update status docs, (e) commit. Exact commands, expected success string, and
   a stop rule per recipe.
4. Name your PASS token (one exact output line per test type, e.g.
   `MATRIX_PASS`, `test result: ok`). The model may only claim success by
   quoting it.
5. List your three most dangerous actions as hard rules (production,
   credentials, irreversible deletes, hardware limits — pick your real ones).
6. Add a troubleshooting table with your 5 most likely errors (symptom → cause →
   action), filled from real incidents as they happen.
7. Keep both files short. If AGENTS.md passes ~150 lines, move detail into the
   guide and leave pointers. Small context = read-on-demand.

## Worked example (this repo's values, for reference only)

| Placeholder | This project |
|---|---|
| PROJECT_NAME | Front Door (Rust/Tokio Minecraft front door for Crafty 4) |
| TEST_MACHINE | This computer, sequenced (pause model → test → resume); optional second box: Wyse mini-PC via `ssh wyse-muse` |
| Never guess | Packet IDs per protocol (jar report → minecraft-data → wiki) |
| PASS tokens | `test result: ok`, `MATRIX_PASS`, `VERSION_CYCLE_PASS`, `CRAFTY_BOT_PASS`, `BEDROCK_RAKNET_PASS` |
| Forbidden | Production changes; sudo/apt; hand-parallel MC servers (original test box: 3.3 GiB RAM — only a RAM-gated test runner may parallelize) |
| Secrets | Outside the repo in `0600` files on the machines that need them, never in repo |
| Self-cleanup | matrix runner deletes its run dir; Crafty test servers stopped and kept for reuse by default (deleted only with `--purge`) |

## Notes

- The prompt assumes nothing about the host OS, cloud vs bare metal, or vendor:
  replace `ssh` examples with CI commands, `make`, `docker`, or platform
  equivalents as your placeholders dictate.
- Revisit after your first week: every incident becomes one troubleshooting row
  + at most one new hard rule. The pack should grow from real failures, not
  speculation.
