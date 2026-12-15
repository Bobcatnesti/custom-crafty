#!/usr/bin/env python3
"""On-demand search/retrieval for the offline Minecraft Wiki ZIM archive.

Stdlib-only wrapper around the official Kiwix tools (kiwix-search for
title/full-text search, kiwix-serve for article retrieval).
The archive itself is never modified; the server binds 127.0.0.1 only
and is started ephemerally per invocation.

Usage:
  wiki.py meta [--verify]
  wiki.py titles "Java Edition protocol" [--limit N]
  wiki.py search "transfer packet" [--limit N]
  wiki.py get "Java Edition protocol" [--section Protocol] [--raw] [--no-cache] [--out FILE]
  wiki.py links "Java Edition protocol"
  wiki.py selftest
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
import xml.etree.ElementTree as ET
from datetime import datetime, timezone
from html.parser import HTMLParser
from pathlib import Path

HERE = Path(__file__).resolve().parent            # references/minecraft-wiki/scripts
BASE = HERE.parent                                # references/minecraft-wiki
ROOT = BASE.parents[1]                            # workspace root (custom-crafty)
CACHE_DIR = BASE / "cache"
STATE_FILE = CACHE_DIR / "archive-state.json"
ARTICLES_DIR = CACHE_DIR / "articles"
EXPECTED_MAGIC = b"ZIM\x04"


def eprint(*a):
    print(*a, file=sys.stderr)


# ---------------------------------------------------------------- archive ----
def find_archive():
    env = os.environ.get("MCWIKI_ZIM")
    if env and Path(env).is_file():
        return Path(env)
    primary = ROOT / "minecraft.wiki_en_all_full_2026-11"
    cands = sorted(primary.glob("*.zim")) if primary.is_dir() else []
    if not cands:
        cands = [p for p in ROOT.rglob("*.zim")
                 if "tools" not in p.parts and "cache" not in p.parts]
    if not cands:
        raise SystemExit(
            "No .zim archive found. Download the Minecraft Wiki ZIM from "
            "https://browse.library.kiwix.org/#lang=eng&q=Minecraft "
            "(English, 'full' flavour, e.g. minecraft.wiki_en_all_full_*.zim), "
            f"then place it under {ROOT / 'minecraft.wiki_en_all_full_2026-11'} "
            "or set the MCWIKI_ZIM environment variable to its path. "
            "Background: https://minecraft.wiki/w/Minecraft_Wiki:Offline_use")
    named = [c for c in cands if "minecraft.wiki" in c.name.lower()]
    pool = named or cands
    if len(pool) > 1:
        eprint(f"warning: multiple candidates, choosing {pool[0].name}")
    return pool[0]


def parse_header(path):
    with open(path, "rb") as f:
        h = f.read(80)
    if len(h) < 80 or h[:4] != EXPECTED_MAGIC:
        raise SystemExit(f"invalid ZIM magic in {path}: {h[:4]!r}")
    u16 = lambda o: struct.unpack_from("<H", h, o)[0]
    u32 = lambda o: struct.unpack_from("<I", h, o)[0]
    u64 = lambda o: struct.unpack_from("<Q", h, o)[0]
    mime_pos = u64(56)
    if mime_pos != 80:
        raise SystemExit(f"unexpected mimeListPos={mime_pos} (expected 80)")
    return {
        "magic": h[:4].hex(),
        "zim_major": u16(4), "zim_minor": u16(6),
        "uuid": str(uuid.UUID(bytes=h[8:24])),
        "entry_count": u32(24), "cluster_count": u32(28),
        "url_list_pos": u64(32), "title_index_pos": u64(40),
        "cluster_ptr_pos": u64(48), "mime_list_pos": mime_pos,
        "main_page": u32(64), "layout_page": u32(68),
        "checksum_pos": u64(72),
    }


def sha256_file(path, limit=None):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while True:
            chunk = f.read(8 * 1024 * 1024)
            if not chunk:
                break
            h.update(chunk)
            if limit is not None and h.copy().digest() and f.tell() >= limit:
                break
    return h.hexdigest()


def verify_internal_checksum(path, header):
    """This archive stores a 16-byte MD5 of all preceding bytes at checksum_pos (pos+16 == file size)."""
    pos = header["checksum_pos"]
    size = path.stat().st_size
    if pos + 16 != size:
        return f"not-applicable (checksum_pos+16={pos + 16} != size={size})"
    h = hashlib.md5()
    with open(path, "rb") as f:
        remaining = pos
        while remaining > 0:
            chunk = f.read(min(8 * 1024 * 1024, remaining))
            if not chunk:
                break
            h.update(chunk)
            remaining -= len(chunk)
        stored = f.read(16)
    return "OK" if h.digest() == stored else "MISMATCH"


def archive_state(path, compute_hash=False, verify=False):
    st = path.stat()
    key = str(path.resolve())
    state = {}
    if STATE_FILE.is_file():
        try:
            state = json.loads(STATE_FILE.read_text(encoding="utf-8"))
        except Exception:
            state = {}
    ent = state.get(key, {})
    fresh = (ent.get("size") == st.st_size and ent.get("mtime_ns") == st.st_mtime_ns
             and ent.get("sha256") and ent.get("header"))
    if not fresh:
        ent = {"size": st.st_size, "mtime_ns": st.st_mtime_ns,
               "header": parse_header(path), "sha256": None, "internal_checksum": None}
    if compute_hash and not (fresh and ent.get("sha256")):
        ent["sha256"] = sha256_file(path)
    if verify and ent.get("internal_checksum") not in ("OK", "MISMATCH"):
        ent["internal_checksum"] = verify_internal_checksum(path, ent["header"])
    state[key] = ent
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    STATE_FILE.write_text(json.dumps(state, indent=2), encoding="utf-8")
    return ent


# ------------------------------------------------------------------ tools ----
def tool_path(name):
    env = os.environ.get(name.upper().replace("-", "_"))
    cands = []
    if env:
        cands.append(Path(env))
    cands.append(BASE / "tools" / "extracted" / f"{name}.exe")
    cands.append(BASE / "tools" / "extracted" / name)
    w = shutil.which(name) or shutil.which(name + ".exe")
    if w:
        cands.append(Path(w))
    for c in cands:
        if c.is_file():
            return c
    raise SystemExit(f"{name} not found (looked in {cands}); see README.md")


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class KiwixServe:
    def __init__(self, zim):
        self.zim = str(zim)
        self.book = Path(zim).stem
        self.port = free_port()
        self.base = f"http://127.0.0.1:{self.port}"
        self.proc = None

    def __enter__(self):
        exe = tool_path("kiwix-serve")
        self.proc = subprocess.Popen(
            [str(exe), "-i", "127.0.0.1", "-p", str(self.port), self.zim],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        deadline = time.time() + 60
        while time.time() < deadline:
            if self.proc.poll() is not None:
                raise SystemExit("kiwix-serve exited during startup")
            try:
                self.get("/", timeout=5)
                return self
            except Exception:
                time.sleep(0.5)
        # Audit M17: __exit__ does not run for a failed __enter__, so
        # terminate the orphaned server ourselves before raising.
        if self.proc and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=10)
        raise SystemExit("kiwix-serve did not become ready in 60s")

    def __exit__(self, *exc):
        if self.proc and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.proc.kill()

    def get(self, path, timeout=30):
        with urllib.request.urlopen(self.base + path, timeout=timeout) as r:
            return r.status, r.read()

    def get_article_html(self, title_path):
        quoted = "/".join(urllib.parse.quote(seg, safe="") for seg in title_path.split("/"))
        try:
            _s, body = self.get(f"/{self.book}/{quoted}")
            return body.decode("utf-8", "replace")
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            raise


def run_search(zim, query, titles_only, limit):
    exe = tool_path("kiwix-search")
    args = [str(exe)] + (["-s"] if titles_only else []) + [str(zim), query]
    r = subprocess.run(args, capture_output=True, text=True,
                       encoding="utf-8", errors="replace", timeout=300)
    lines = [ln.strip() for ln in r.stdout.splitlines() if ln.strip()]
    return lines[:limit] if limit else lines


# ------------------------------------------------------------------ html -----
BLOCK = {"p", "div", "section", "article", "header", "footer", "table", "ul", "ol", "blockquote", "figure"}
ASSET_HINTS = ("_mw_", "_res_", "/skin/", ".css", ".js", ".png", ".jpg", ".jpeg", ".gif", ".svg", ".ico", ".woff")


def is_asset(href):
    h = href.lower()
    return any(a in h for a in ASSET_HINTS)


class TextExtractor(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.out = []
        self.skip = 0
        self.heading = 0
        self.link_stack = []
        self.cells = []

    def _emit(self, s):
        self.out.append(s)

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag in ("script", "style", "noscript"):
            self.skip += 1
            return
        if self.skip:
            return
        if re.fullmatch(r"h[1-6]", tag):
            self.heading = int(tag[1])
            self._emit("\n" + "#" * self.heading + " ")
        elif tag in BLOCK:
            self._emit("\n")
        elif tag == "br":
            self._emit("\n")
        elif tag == "li":
            self._emit("\n- ")
        elif tag == "tr":
            self._emit("\n")
            self.cells = []
        elif tag in ("td", "th"):
            self._emit(" | " if self.cells else "")
            self.cells.append(1)
        elif tag == "a":
            self.link_stack.append(a.get("href", ""))
        elif tag == "img":
            alt = (a.get("alt") or "").strip()
            if alt:
                self._emit(f"[image: {alt}]")

    def handle_endtag(self, tag):
        if tag in ("script", "style", "noscript"):
            self.skip = max(0, self.skip - 1)
            return
        if self.skip:
            return
        if re.fullmatch(r"h[1-6]", tag):
            self._emit("\n")
            self.heading = 0
        elif tag == "a" and self.link_stack:
            href = self.link_stack.pop()
            if href and not is_asset(href) and not href.startswith("#"):
                self._emit(f" <{href}>")
        elif tag in BLOCK or tag == "li":
            self._emit("\n")

    def handle_data(self, data):
        if self.skip:
            return
        self._emit(re.sub(r"\s+", " ", data))

    def text(self):
        raw = "".join(self.out)
        lines = []
        for ln in raw.splitlines():
            ln = re.sub(r"[ \t]+", " ", ln).strip()
            ln = re.sub(r"^(\s*-\s*)+", "- ", ln) if ln.startswith("-") else ln
            if ln and not (ln == "-" ):
                lines.append(ln)
            elif ln == "":
                if lines and lines[-1] != "":
                    lines.append("")
        # collapse repeated blank lines
        out, prev_blank = [], False
        for ln in lines:
            if ln == "" and prev_blank:
                continue
            out.append(ln)
            prev_blank = (ln == "")
        return "\n".join(out).strip() + "\n"


def html_to_text(html):
    p = TextExtractor()
    p.feed(html)
    return p.text()


def extract_section(text, wanted):
    lines = text.splitlines()
    heads = []
    for i, ln in enumerate(lines):
        m = re.match(r"^(#{1,6})\s+(.*)$", ln)
        if m:
            heads.append((i, len(m.group(1)), m.group(2).strip()))
    target = None
    for idx, (i, lvl, title) in enumerate(heads):
        if title.casefold() == wanted.casefold():
            target = (idx, i, lvl, title)
            break
    if target is None:
        for idx, (i, lvl, title) in enumerate(heads):
            if wanted.casefold() in title.casefold():
                target = (idx, i, lvl, title)
                break
    if target is None:
        raise SystemExit(f"section not found: {wanted!r}; headings: "
                         + "; ".join(t for _i, _l, t in heads[:30]))
    idx, start, lvl, title = target
    end = len(lines)
    for (i, l2, _t) in heads[idx + 1:]:
        if l2 <= lvl:
            end = i
            break
    return title, "\n".join(lines[start:end]).strip() + "\n"


def canonical_url(html, title_path):
    m = re.search(r'<link[^>]+rel="canonical"[^>]+href="([^"]+)"', html)
    if m:
        return m.group(1)
    return "https://minecraft.wiki/w/" + urllib.parse.quote(title_path.replace(" ", "_"), safe="/")


def slug(title):
    return re.sub(r"[^A-Za-z0-9]+", "_", title).strip("_")[:120] or "article"


def fetch_article(zim, title, state):
    """Return (html, resolved_title_path). Tries the given title, then suggestions."""
    title_path = title.strip().replace(" ", "_")
    with KiwixServe(zim) as srv:
        html = srv.get_article_html(title_path)
        if html is not None:
            return html, title_path
        for sug in run_search(zim, title, True, 5):
            cand = sug.replace(" ", "_")
            html = srv.get_article_html(cand)
            if html is not None:
                eprint(f"resolved {title!r} -> {sug!r} via title suggestion")
                return html, cand
    raise SystemExit(f"article not found: {title!r}")


def article_text_and_meta(zim, title, state, no_cache=False):
    sha12 = (state.get("sha256") or "unknown")[:12]
    cache_file = ARTICLES_DIR / f"{sha12}-{slug(title)}.md"
    meta_file = ARTICLES_DIR / f"{sha12}-{slug(title)}.json"
    if not no_cache and cache_file.is_file() and meta_file.is_file():
        return (cache_file.read_text(encoding="utf-8"),
                json.loads(meta_file.read_text(encoding="utf-8")))
    html, resolved = fetch_article(zim, title, state)
    text = html_to_text(html)
    m = re.search(r"<title>([^<]*)</title>", html)
    meta = {
        "title": m.group(1).strip() if m else resolved.replace("_", " "),
        "path": resolved,
        "original_url": canonical_url(html, resolved),
        "retrieved_at": datetime.now(timezone.utc).isoformat(),
        "archive": str(zim), "archive_sha256": state.get("sha256"),
    }
    ARTICLES_DIR.mkdir(parents=True, exist_ok=True)
    cache_file.write_text(text, encoding="utf-8")
    meta_file.write_text(json.dumps(meta, indent=2), encoding="utf-8")
    return text, meta


# ----------------------------------------------------------------- commands --
def cmd_meta(args):
    zim = find_archive()
    state = archive_state(zim, compute_hash=args.verify or args.hash, verify=args.verify)
    info = {"path": str(zim), "size": state["size"],
            "mtime_ns": state["mtime_ns"], "header": state["header"],
            "sha256": state.get("sha256"),
            "internal_checksum": state.get("internal_checksum")}
    print(json.dumps(info, indent=2))
    with KiwixServe(zim) as srv:
        _s, body = srv.get("/catalog/v2/entries")
    root = ET.fromstring(body)
    for el in root.iter():
        tag = el.tag.rsplit("}", 1)[-1]
        if tag == "entry":
            fields = {c.tag.rsplit("}", 1)[-1]: (c.text or "") for c in el}
            keep = {k: fields.get(k) for k in
                    ("id", "title", "updated", "summary", "language", "name",
                     "flavour", "tags", "articleCount")}
            print("catalog:", json.dumps(keep, indent=2))


def cmd_titles(args):
    zim = find_archive()
    archive_state(zim)
    for ln in run_search(zim, args.query, True, args.limit):
        print(ln)


def cmd_search(args):
    zim = find_archive()
    archive_state(zim)
    for ln in run_search(zim, args.query, False, args.limit):
        print(f"{ln}\thttps://minecraft.wiki/w/{urllib.parse.quote(ln.replace(' ', '_'), safe='/')}")


def cmd_get(args):
    zim = find_archive()
    state = archive_state(zim, compute_hash=True)
    title = " ".join(args.title)
    if args.raw:
        html, resolved_path = fetch_article(zim, title, state)
        sys.stdout.write(html)
        return
    text, meta = article_text_and_meta(zim, title, state, no_cache=args.no_cache)
    section_title = None
    if args.section:
        section_title, text = extract_section(text, args.section)
    header = (f"# {meta['title']}\n"
              f"# Original URL: {meta['original_url']}\n"
              f"# Retrieved: {meta['retrieved_at']} from {zim.name} (sha256 {meta['archive_sha256']})\n")
    if section_title:
        header += f"# Section: {section_title}\n"
    out = header + "\n" + text
    if args.out:
        Path(args.out).write_text(out, encoding="utf-8")
        eprint(f"wrote {args.out} ({len(out)} chars)")
    else:
        sys.stdout.write(out)


def cmd_links(args):
    zim = find_archive()
    state = archive_state(zim, compute_hash=True)
    title = " ".join(args.title)
    _text, meta = article_text_and_meta(zim, title, state)
    html, resolved = fetch_article(zim, title, state)
    base = f"/{zim.stem}/{resolved}"
    seen, links = set(), []
    for href in re.findall(r'href="([^"]+)"', html):
        if is_asset(href) or href.startswith(("mailto:", "javascript:")):
            continue
        full = urllib.parse.urljoin("http://x" + base, href)
        path = urllib.parse.urlparse(full).path  # no leading base handling below
        cand = path.lstrip("/")
        if cand.startswith(zim.stem + "/"):
            cand = cand[len(zim.stem) + 1:]
        if href.startswith("https://minecraft.wiki/w/"):
            cand = urllib.parse.unquote(href.split("/w/", 1)[1].split("#")[0].split("?")[0])
        if not cand or cand in seen or "/" in cand and cand.split("/")[0] in ("_mw_", "_res_"):
            continue
        seen.add(cand)
        links.append((urllib.parse.unquote(cand).replace("_", " "),
                      "https://minecraft.wiki/w/" + cand))
    for t, u in links:
        print(f"{t}\t{u}")


def cmd_selftest(args):
    zim = find_archive()
    state = archive_state(zim, compute_hash=True, verify=True)
    hdr = state["header"]
    assert hdr["uuid"], "missing uuid"
    print(f"meta: {zim.name} size={state['size']} entries={hdr['entry_count']} "
          f"uuid={hdr['uuid']} sha256={state['sha256'][:16]}… internal={state['internal_checksum']}")
    titles = run_search(zim, "Java Edition protocol", True, 5)
    assert titles and titles[0] == "Java Edition protocol", titles
    print("titles[0]:", titles[0])
    text, meta = article_text_and_meta(zim, "Java Edition protocol", state, no_cache=True)
    assert meta["original_url"] == "https://minecraft.wiki/w/Java_Edition_protocol", meta
    print("article:", meta["title"], "| url:", meta["original_url"], f"| chars={len(text)}")
    sec_title, sec = extract_section(text, "Protocol")
    assert "protocol" in sec.lower()
    print(f"section: {sec_title!r} chars={len(sec)} first_line={sec.splitlines()[0] if sec.splitlines() else ''}")
    print("SELFTEST PASS")


def main(argv=None):
    ap = argparse.ArgumentParser(description="Minecraft Wiki ZIM search/retrieval")
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("meta"); p.add_argument("--verify", action="store_true")
    p.add_argument("--hash", action="store_true"); p.set_defaults(fn=cmd_meta)
    p = sub.add_parser("titles"); p.add_argument("query"); p.add_argument("--limit", type=int, default=20); p.set_defaults(fn=cmd_titles)
    p = sub.add_parser("search"); p.add_argument("query"); p.add_argument("--limit", type=int, default=20); p.set_defaults(fn=cmd_search)
    p = sub.add_parser("get"); p.add_argument("title", nargs="+"); p.add_argument("--section")
    p.add_argument("--raw", action="store_true", help="print raw HTML path (unused; kept for compat)")
    p.add_argument("--no-cache", action="store_true"); p.add_argument("--out"); p.set_defaults(fn=cmd_get)
    p = sub.add_parser("links"); p.add_argument("title", nargs="+"); p.set_defaults(fn=cmd_links)
    p = sub.add_parser("selftest"); p.set_defaults(fn=cmd_selftest)
    args = ap.parse_args(argv)
    args.fn(args)


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass
    main()
