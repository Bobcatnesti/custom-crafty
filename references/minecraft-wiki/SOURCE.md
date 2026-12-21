# Minecraft Wiki ZIM — Source & Integrity Record

| Item | Value |
|---|---|
| Archive file | `minecraft.wiki_en_all_full_2026-11/minecraft.wiki_en_all_full_2026-11.zim` (workspace root; never moved/modified by tooling) |
| Size | 2,391,167,713 bytes |
| Filesystem mtime | 2026-12-13 17:33 (download completion, local) |
| SHA-256 (whole file) | `108094d7586780e836e8df2d4394adf805e5df19ce73ecaeaeb7c3a0957242a4` |
| ZIM internal checksum | 16-byte MD5 trailing checksum `e9128def05adbd2c44950e5a222f88e6` — **verified OK** against all preceding bytes |
| Official download source | <https://minecraft.wiki/w/Minecraft_Wiki:Offline_use> |
| Download page (Kiwix library, search "Minecraft") | <https://browse.library.kiwix.org/#lang=eng&q=Minecraft> |

## Identity (from archive contents, not filename)
Verified via ZIM header parse + Kiwix catalog entry (`wiki.py meta --verify`,
2026-12-13):

- Title: **Minecraft Wiki**; catalog name `minecraft.wiki_en_all`; flavour
  `full`
- Catalog updated: `2026-11-19T00:00:00Z`; language `eng`; summary "Minecraft is
  a sandbox construction video game."
- Tags: `gaming;minecraft;_details:yes;_ftindex:yes;_pictures:yes;_videos:yes`
  (full-text index present and functional)
- Article count (catalog): **66,269**
- ZIM UUID: `2cf84539-7430-47eb-d3d1-9dd97e1facaf` (header UUID matches catalog
  `urn:uuid:` id)
- Format: ZIM major 6 / minor 3 (magic `5a494d04`); entries 219,848; clusters
  2,417; mime list at offset 80; main page entry 219,844
- Example article revision seen during setup: "Java Edition protocol" page
  `oldid=3785068` (per-article; canonical URL
  <https://minecraft.wiki/w/Java_Edition_protocol>)

Re-verified 2026-12-21: `wiki.py meta --verify` re-hashed the whole archive
(SHA-256 above matches), the ZIM internal MD5 checksum verified OK, and the
catalog identity above was re-read from the archive; `wiki.py selftest` printed
`SELFTEST PASS`.

## Reader
- **Kiwix tools 3.8.1** (official Windows x86_64 build),
  `kiwix-tools_win-x86_64-3.8.1.zip`
  - MD5 (official `.md5` file): `95f953f726aac8f320c7038f85785df9` — **matched**
    downloaded file
  - Download:
    <https://download.kiwix.org/release/kiwix-tools/kiwix-tools_win-x86_64-3.8.1.zip>
  - Bundles: kiwix-tools 3.8.1, libkiwix 14.1.1, libzim 9.4.0, libxapian 1.4.23,
    libzstd 1.5.5, liblzma 5.2.11
  - Installed user-locally (extracted, no installer/admin) under
    `references/minecraft-wiki/tools/extracted/` (gitignored)
- Wrapper: [scripts/wiki.py](scripts/wiki.py) (Python stdlib only; Python 3.12.5
  on this machine — any Python 3 works)

## Usage notes
- The wiki is a **research reference, not protocol proof** (verification
  hierarchy): protocol facts must be cross-checked against the target version's
  jar `version.json`/data reports, PrismarineJS `minecraft-data` secondarily,
  and real client/server tests. Never copy packet IDs across versions
  unverified.
- Re-verify identity after any archive replacement:
  `python references/minecraft-wiki/scripts/wiki.py meta --verify` (`--verify`
  always re-hashes the whole file and re-checks the internal checksum; other
  commands re-verify automatically only when size/mtime changed — see README
  caching).
