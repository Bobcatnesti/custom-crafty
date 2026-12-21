# Minecraft Wiki offline reference — how to use

On-demand search/retrieval over the local ZIM archive. **Never load the whole
archive into context** — search first, then fetch only the article/section
needed.

## Environment decision
- **Primary: Windows workspace** (archive lives here; Kiwix tools run locally,
  nothing copied).
- **Wyse: not copied** — a 2.39 GB (2.23 GiB) transfer is unnecessary while
  Windows tooling works instantly. If Wyse-side reading is ever needed:
  `sudo apt-get install -y kiwix-tools` (candidate 3.7.0-1.1build2) or
  `zim-tools` (3.5.0) / `python3-libzim` (3.6.0) — all verified available in
  Ubuntu 26.04 repos; then copy the archive or read it from a share. That
  install needs the user's interactive sudo and has **not** been done.

## Commands (run from workspace root)
All go through [scripts/wiki.py](scripts/wiki.py) (auto-detects the archive; set
`MCWIKI_ZIM` to override). The script is stdlib-only, so plain `python` works;
`uv run python` is equivalent when uv is installed:

```powershell
python references\minecraft-wiki\scripts\wiki.py meta --verify
python references\minecraft-wiki\scripts\wiki.py titles "Java Edition protocol" --limit 10
python references\minecraft-wiki\scripts\wiki.py search "white-list whitelist.json" --limit 10
python references\minecraft-wiki\scripts\wiki.py get "Java Edition protocol" --section Protocol
python references\minecraft-wiki\scripts\wiki.py get "Server Properties" --section Keys
python references\minecraft-wiki\scripts\wiki.py links "Java Edition protocol"
python references\minecraft-wiki\scripts\wiki.py selftest
```

- `titles` = title suggestion search (fast, exact-prefix style). `search` =
  full-text search; output is `Title<TAB>original URL` per line (kiwix-search
  CLI returns titles only, no snippets).
- `get` prints a header
  (`Title / Original URL / Retrieved <UTC> / archive sha256`, plus section when
  filtered) followed by text with Markdown headings (`#`…`######`), `- ` list
  items, `|`-joined table rows, `[image: alt]`, and internal links annotated
  `<target>`. `--section NAME` returns just that section (exact heading match
  preferred, else substring; unknown sections error listing available headings).
  `--raw` prints the article HTML. `--out FILE` writes instead of stdout.
- `links` lists internal article references of a page with their original URLs.
- Titles may be given with spaces or underscores; if the exact path 404s, top
  title suggestions are tried in order.

## How it works
- `kiwix-search.exe` (title suggestions `-s` / full-text via bundled Xapian
  index) for search.
- `kiwix-serve.exe` started **ephemerally per invocation** on a free `127.0.0.1`
  port for article fetch (`/<zimfilename>/<Article_Path>`), catalog metadata
  (`/catalog/v2/entries`), and canonical-URL extraction
  (`<link rel="canonical">`). Server is terminated afterwards; it never binds
  externally.
- HTML→text conversion is a stdlib `HTMLParser`
  ([scripts/wiki.py](scripts/wiki.py) `TextExtractor`); scripts/styles/assets
  stripped.

## Caching & automatic availability
- `cache/archive-state.json` records path+size+mtime+SHA-256+header. Re-runs
  with unchanged size/mtime **skip re-hashing** (no full scans); a changed file
  triggers re-verification automatically.
- Fetched articles cache under `cache/articles/<archive-sha12>-<slug>.md` (+
  `.json` sidecar with canonical URL/retrieval time). Cache keys include the
  archive SHA-256 prefix, so a replaced archive never serves stale articles.
  `--no-cache` bypasses.
- Nothing is downloaded or reinstalled per session; a missing archive produces
  an error telling you to download the ZIM from the [Kiwix library
  search](https://browse.library.kiwix.org/#lang=eng&q=Minecraft) (English,
  "full" flavour) and place it under `minecraft.wiki_en_all_full_2026-11/` at
  the workspace root (or set `MCWIKI_ZIM`) — instead of any silent download.

## Limitations
- Full-text search returns ranked titles only (no snippets/context lines from
  the CLI) — fetch the article to inspect content.
- Text conversion flattens tables/infoboxes and drops image content (alt text
  only); navigation-box headings (e.g. "Navigation") appear near article ends.
- The archive is a Nov 2026 snapshot (`updated 2026-11-19`); newer wiki edits
  are absent.
- Research reference only — see [SOURCE.md](SOURCE.md) verification hierarchy
  before treating any protocol detail as implemented fact.
