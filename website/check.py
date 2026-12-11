#!/usr/bin/env python3
"""Check local HTML/CSS references, asset provenance and Pages inputs; no network."""
from fnmatch import fnmatchcase
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import quote, unquote, urlsplit
from urllib.robotparser import RobotFileParser
from xml.sax.saxutils import escape
import argparse
import hashlib
import importlib.util
import json
import os
import re
import sys
import unicodedata

ROOT = Path(__file__).resolve().parent
ORIGIN = "https://gitturtle.com"
REPOSITORY = "https://github.com/FernandoX7/GitTurtle"
HOMEBREW_TAP_REPOSITORY = "https://github.com/FernandoX7/homebrew-tap"
GITHUB_DOMAINS = ("github.com", "githubusercontent.com", "github.io", "github.dev", "githubassets.com", "git.io")
CRAWLER_USER_AGENTS = (
    "*",
    "Googlebot",
    "bingbot",
    "DuckDuckBot",
    "DuckAssistBot",
    "Slurp",
    "OAI-SearchBot",
    "Claude-SearchBot",
    "PerplexityBot",
    "Applebot",
    "ChatGPT-User",
)
MAX_LLMS_BYTES = 2 * 1024 * 1024
FENCED_CODE_RE = re.compile(r"(?ms)^(`{3,}).*?^\1\s*$")
INLINE_CODE_RE = re.compile(r"`+[^`\n]*?`+")
MD_LINK_RE = re.compile(r"(?<!\!)\[[^\]]+\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
RELEASE_PATH_RE = re.compile(
    r"^/FernandoX7/GitTurtle/releases"
    r"(?:/latest"
    r"|/tag/v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
    r"|/download/v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?/[A-Za-z0-9][A-Za-z0-9._-]*)?$",
    re.ASCII,
)
IDEOGRAPHIC_DOTS = str.maketrans({"\u3002": ".", "\uff0e": ".", "\uff61": "."})


def _normalized_host(ref):
    """Extract a browser-equivalent lowercased ASCII/NFKC hostname to prevent parser-mismatch bypasses."""
    normalized = unicodedata.normalize("NFKC", ref).translate(IDEOGRAPHIC_DOTS).replace("\\", "/")
    url = urlsplit(normalized)
    host = (url.hostname or "").lower().rstrip(".")
    if not host and url.scheme in ("http", "https") and url.path:
        # Browsers treat slashless `http:github.com/x` on an HTTPS page as `http://github.com/x`.
        candidate = url.path.lstrip("/").split("/", 1)[0]
        if "@" in candidate:
            candidate = candidate.rsplit("@", 1)[1]
        if ":" in candidate:
            candidate = candidate.split(":", 1)[0]
        host = candidate.lower().rstrip(".")
    return host


def allowed_github_url(ref):
    """Allow only the canonical repository, official Homebrew tap, or canonical GitHub Release URLs."""
    if ref in (REPOSITORY, HOMEBREW_TAP_REPOSITORY):
        return True
    if not ref or not ref.isascii() or "?" in ref or "#" in ref or "\\" in ref or any(ch.isspace() or ord(ch) < 32 for ch in ref):
        return False
    url = urlsplit(ref)
    if url.scheme != "https" or url.netloc != "github.com":
        return False
    if url.query or url.fragment:
        return False
    path = url.path
    if path != unquote(path) or ".." in path or "//" in path:
        return False
    if ref != f"https://github.com{path}":
        return False
    return bool(RELEASE_PATH_RE.fullmatch(path))
NONPUBLIC_SUFFIXES = {
    ".pem", ".key", ".p12", ".pfx", ".jks", ".keystore",
    ".map", ".log", ".bak", ".backup", ".swp", ".swo", ".tmp",
    ".sql", ".sqlite", ".sqlite3", ".db", ".dump",
}
UPDATE_NOTE_RE = re.compile(r"^updates/macos/notes/(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.html$", re.ASCII)
ALLOWED_UPDATE_STATIC_FILES = frozenset({
    "updates/macos/appcast.xml",
    "updates/linux.json",
    "updates/linux.json.minisig",
})


def _load_update_feed(repo_root):
    script = Path(repo_root) / "scripts/release/update_feed.py"
    if not script.is_file() or script.is_symlink():
        script = ROOT.parent / "scripts/release/update_feed.py"
    if not script.is_file() or script.is_symlink():
        return None
    name = "gitturtle_website_update_feed"
    if name in sys.modules:
        return sys.modules[name]
    spec = importlib.util.spec_from_file_location(name, script)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def _load_apt_repo(repo_root):
    script = Path(repo_root) / "scripts/release/apt_repo.py"
    if not script.is_file() or script.is_symlink():
        script = ROOT.parent / "scripts/release/apt_repo.py"
    if not script.is_file() or script.is_symlink():
        return None
    name = "gitturtle_website_apt_repo"
    if name in sys.modules:
        return sys.modules[name]
    spec = importlib.util.spec_from_file_location(name, script)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


APT_MUTABLE_MAX_AGE = {
    "/apt/gitturtle-archive-keyring.asc": 3600,
    "/apt/dists/stable/InRelease": 300,
    "/apt/dists/stable/main/binary-amd64/Packages": 300,
    "/apt/dists/stable/main/binary-amd64/Packages.gz": 300,
    "/apt/dists/stable/main/binary-arm64/Packages": 300,
    "/apt/dists/stable/main/binary-arm64/Packages.gz": 300,
}
APT_IMMUTABLE_PATTERNS = frozenset({
    "/apt/dists/stable/main/binary-amd64/by-hash/SHA256/*",
    "/apt/dists/stable/main/binary-amd64/by-hash/SHA512/*",
    "/apt/dists/stable/main/binary-arm64/by-hash/SHA256/*",
    "/apt/dists/stable/main/binary-arm64/by-hash/SHA512/*",
})
REQUIRED_APT_HEADER_PATTERNS = frozenset(APT_MUTABLE_MAX_AGE) | APT_IMMUTABLE_PATTERNS


def _parse_headers_cache_control(headers_path):
    rules = {}
    current = None
    for raw in headers_path.read_text(encoding="utf-8").splitlines():
        stripped = raw.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if not raw[0].isspace():
            current = stripped
            rules.setdefault(current, [])
        elif current is not None and ":" in stripped and not stripped.startswith("!"):
            name, value = stripped.split(":", 1)
            if name.strip().lower() == "cache-control":
                rules[current].append(value.strip())
    return rules


def _check_apt_cache_headers(headers_path):
    errors = []
    rules = _parse_headers_cache_control(headers_path)
    for pattern in sorted(REQUIRED_APT_HEADER_PATTERNS):
        if pattern not in rules:
            errors.append(f"_headers: missing required APT cache rule for {pattern}")
            continue
        cc_values = rules[pattern]
        if len(cc_values) != 1:
            errors.append(f"_headers: {pattern} must declare exactly one Cache-Control header")
            continue
        directives = [part.strip().lower() for part in cc_values[0].split(",") if part.strip()]
        if pattern in APT_IMMUTABLE_PATTERNS:
            if "immutable" not in directives:
                errors.append(f"_headers: {pattern} must declare immutable Cache-Control")
            continue
        max_limit = APT_MUTABLE_MAX_AGE[pattern]
        if "immutable" in directives:
            errors.append(f"_headers: mutable APT path {pattern} must not declare immutable")
        if "must-revalidate" not in directives:
            errors.append(f"_headers: mutable APT path {pattern} must declare must-revalidate")
        max_ages = [d for d in directives if d.startswith("max-age=")]
        if len(max_ages) != 1 or not max_ages[0][8:].isdigit():
            errors.append(f"_headers: mutable APT path {pattern} must declare numeric max-age")
        elif int(max_ages[0][8:]) > max_limit:
            errors.append(
                f"_headers: mutable APT path {pattern} max-age={max_ages[0][8:]} exceeds {max_limit}s bound"
            )
    return errors


def check_apt_dir(public, root):
    """Strictly validate optional `public/apt/` static APT repo and `public/_redirects`."""
    apt_dir = public / "apt"
    redirects = public / "_redirects"
    has_apt = os.path.lexists(apt_dir)
    has_redirects = os.path.lexists(redirects)
    if not has_apt and not has_redirects:
        return []
    if has_redirects and not has_apt:
        return ["public/_redirects: unexpected redirect rules without public/apt/"]
    if apt_dir.is_symlink() or not apt_dir.is_dir():
        return ["public/apt: must be a regular directory"]
    if not has_redirects or redirects.is_symlink() or not redirects.is_file():
        return ["public/_redirects: signed public/apt/ requires regular static _redirects file"]

    apt_mod = _load_apt_repo(root.parent)
    if apt_mod is None:
        return ["public/apt: apt_repo.py validator is unavailable"]
    config_path = root.parent / "scripts/release/updater-config.json"
    if not config_path.is_file():
        config_path = ROOT.parent / "scripts/release/updater-config.json"
    try:
        cfg = apt_mod.load_apt_config(config_path, require_keys=True)
    except apt_mod.AptRepoError as error:
        return [f"public/apt: {error}"]

    errors = []
    try:
        apt_mod.verify_apt_repo(
            apt_dir,
            primary_fingerprint=cfg["primary_fingerprint"],
            signing_subkey_fingerprints=cfg["signing_subkey_fingerprints"],
            expected_public_key_sha256=cfg["public_key_sha256"],
            redirects_path=redirects,
            retain_versions=cfg["retain_versions"],
        )
    except apt_mod.AptRepoError as error:
        errors.append(f"public/apt: {error}")

    headers_path = public / "_headers"
    if headers_path.is_file() and not headers_path.is_symlink():
        errors.extend(_check_apt_cache_headers(headers_path))
    return errors


def check_updates_dir(public, root):
    """Strictly validate optional `public/updates/` static signed feeds without relaxing site rules."""
    updates = public / "updates"
    if not os.path.lexists(updates):
        return []
    if updates.is_symlink() or not updates.is_dir():
        return ["public/updates: must be a regular directory"]
    errors = []
    rel_files = set()
    for directory, folders, files in os.walk(updates, followlinks=False):
        folders.sort()
        for dname in list(folders):
            dpath = Path(directory) / dname
            drel = dpath.relative_to(public).as_posix()
            if dpath.is_symlink() or drel not in {"updates/macos", "updates/macos/notes"}:
                errors.append(f"public/{drel}: unexpected directory inside updates/ allowlist")
                folders.remove(dname)
        for name in sorted(files):
            path = Path(directory) / name
            rel = path.relative_to(public).as_posix()
            if path.is_symlink() or not path.is_file():
                errors.append(f"public/{rel}: only regular files are deployable under updates/")
                continue
            if rel not in ALLOWED_UPDATE_STATIC_FILES and not UPDATE_NOTE_RE.fullmatch(rel):
                errors.append(f"public/{rel}: unexpected file inside updates/ allowlist")
                continue
            rel_files.add(rel)
    if errors or not rel_files:
        return errors

    feed = _load_update_feed(root.parent)
    if feed is None:
        return ["public/updates: update_feed.py validator is unavailable"]
    config_path = root.parent / "scripts/release/updater-config.json"
    if not config_path.is_file():
        config_path = ROOT.parent / "scripts/release/updater-config.json"
    try:
        cfg = feed.load_config(config_path, require_keys=False)
    except feed.FeedError as error:
        return [f"public/updates: {error}"]

    has_lin_json = "updates/linux.json" in rel_files
    has_lin_sig = "updates/linux.json.minisig" in rel_files
    if has_lin_json != has_lin_sig:
        errors.append("public/updates: linux.json and linux.json.minisig must be deployed together")
    elif has_lin_json and has_lin_sig:
        linux_keys = cfg.get("linux", {}).get("minisign_public_keys", [])
        if not linux_keys:
            errors.append("public/updates/linux.json: cannot verify without configured minisign_public_keys")
        else:
            try:
                feed.verify_linux_feed(
                    public / "updates/linux.json",
                    public / "updates/linux.json.minisig",
                    linux_keys,
                )
            except feed.FeedError as error:
                errors.append(f"public/updates/linux.json: {error}")

    note_files = sorted(rel for rel in rel_files if UPDATE_NOTE_RE.fullmatch(rel))
    if "updates/macos/appcast.xml" in rel_files:
        sparkle_key = cfg.get("macos", {}).get("sparkle_public_ed_key", "")
        if not sparkle_key:
            errors.append("public/updates/macos/appcast.xml: cannot verify without configured sparkle_public_ed_key")
        else:
            try:
                verified = feed.verify_macos_feed(
                    public / "updates/macos/appcast.xml",
                    [sparkle_key],
                    notes_dir=public / "updates/macos/notes",
                )
                expected_notes = {f"updates/macos/notes/{item.version}.html" for item in verified["items"]}
                for rel in note_files:
                    if rel not in expected_notes:
                        errors.append(f"public/{rel}: orphaned release notes HTML not referenced by appcast.xml")
                for expected in sorted(expected_notes):
                    if expected not in rel_files:
                        errors.append(f"public/{expected}: missing signed release notes HTML referenced by appcast.xml")
            except feed.FeedError as error:
                errors.append(f"public/updates/macos/appcast.xml: {error}")
    elif note_files:
        errors.append("public/updates/macos/notes: release notes HTML requires signed appcast.xml")
    return errors


def check_public_files(public):
    """Reject accidental private outputs before reading any deployment content."""
    if public.is_symlink():
        return ["public/: symlinks are not deployable"]
    if not public.is_dir():
        return ["public/: deployment directory is missing"]
    errors = []

    def unreadable(_error):
        errors.append("public/: could not inspect a deployment directory")

    for directory, folders, files in os.walk(public, topdown=True, followlinks=False,
                                              onerror=unreadable):
        for name in sorted(folders + files):
            path = Path(directory) / name
            label = repr(path.relative_to(public).as_posix())
            problem = None
            if path.is_symlink():
                problem = "symlinks are not deployable"
            elif name.startswith("."):
                problem = "hidden files and directories are not deployable"
            elif name in files and path.suffix.lower() in NONPUBLIC_SUFFIXES:
                problem = "private or development output is not deployable"
            elif name in files and not path.is_file():
                problem = "only regular files are deployable"
            if problem:
                errors.append(f"public/{label}: {problem}")
                if name in folders:
                    folders.remove(name)
        folders.sort()
    return errors


class FaqExtractor(HTMLParser):
    """Extract normalized (question, answer) pairs from `<dl class="guide-faq">`."""

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.faq_depth = 0
        self.active = None
        self.chunks = []
        self.pending_question = None
        self.items = []

    def _flush(self):
        if self.active is None:
            return
        text = " ".join("".join(self.chunks).split())
        if self.active == "dt":
            self.pending_question = text or None
        elif self.active == "dd":
            if self.pending_question and text:
                self.items.append((self.pending_question, text))
            self.pending_question = None
        self.active = None
        self.chunks = []

    def handle_starttag(self, tag, attrs):
        tag = tag.lower()
        attr_map = dict(attrs)
        if tag == "dl":
            if self.faq_depth > 0:
                self.faq_depth += 1
            elif "guide-faq" in (attr_map.get("class") or "").split():
                self.faq_depth = 1
            return
        if self.faq_depth == 1 and tag in ("dt", "dd"):
            self._flush()
            self.active = tag
            self.chunks = []

    def handle_endtag(self, tag):
        tag = tag.lower()
        if self.faq_depth == 1 and tag == self.active:
            self._flush()
        if tag == "dl" and self.faq_depth > 0:
            if self.faq_depth == 1:
                self._flush()
                self.pending_question = None
            self.faq_depth -= 1

    def handle_data(self, data):
        if self.active is not None:
            self.chunks.append(data)


def extract_faq_items(html_text):
    parser = FaqExtractor()
    parser.feed(html_text)
    parser.close()
    return parser.items


class References(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.ids = set()
        self.refs = []
        self.errors = []
        self.links = []
        self.titles = []
        self.descriptions = []
        self.canonicals = []
        self.statements = []
        self.faq_items = []
        self.noindex = False
        self.capture = None
        self.parts = []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            if attrs["id"] in self.ids:
                self.errors.append(f"duplicate id: {attrs['id']}")
            self.ids.add(attrs["id"])
        if tag == "img" and "alt" not in attrs:
            self.errors.append("image missing alt text")
        for key in ("href", "src"):
            if attrs.get(key):
                self.refs.append(attrs[key])
        if tag in ("img", "source") and attrs.get("srcset"):
            for candidate in attrs["srcset"].split(","):
                fields = candidate.split()
                if fields:
                    self.refs.append(fields[0])
        if tag == "meta" and (attrs.get("property") == "og:image" or attrs.get("name") == "twitter:image"):
            image_url = attrs.get("content") or ""
            if image_url.startswith(ORIGIN + "/"):
                self.refs.append(image_url)
            else:
                self.errors.append("sharing image needs an absolute first-party HTTPS URL")
        if tag == "a" and attrs.get("href"):
            self.links.append(attrs["href"])
        if tag == "title" or (tag == "script" and attrs.get("type") == "application/ld+json"):
            self.capture = tag
            self.parts = []
        if tag == "link" and "canonical" in (attrs.get("rel") or "").lower().split():
            self.canonicals.append(attrs.get("href"))
        if tag == "meta" and (attrs.get("name") or "").lower() == "description":
            self.descriptions.append((attrs.get("content") or "").strip())
        if tag == "button" and attrs.get("type") != "button":
            self.errors.append("button requires explicit type=button")
        if tag == "meta" and (attrs.get("name") or "").lower() == "robots":
            directives = set(re.split(r"[,\s]+", (attrs.get("content") or "").lower()))
            self.noindex |= bool({"noindex", "none"} & directives)

    def handle_data(self, data):
        if self.capture:
            self.parts.append(data)

    def handle_endtag(self, tag):
        if tag != self.capture:
            return
        content = "".join(self.parts).strip()
        self.capture = None
        if tag == "title":
            self.titles.append(content)
        else:
            try:
                value = json.loads(content)
                self.statements.extend(value if isinstance(value, list) else [value])
            except ValueError as error:
                self.errors.append(f"invalid JSON-LD: {error}")


def local_target(public, source, ref):
    url = urlsplit(ref)
    if (url.scheme or url.netloc) and url.hostname != urlsplit(ORIGIN).hostname:
        return None
    path = unquote(url.path) or ("/" if url.netloc else "")
    target = (public / path.lstrip("/") if path.startswith("/")
              else source.parent / path) if path else source
    target = target.resolve()
    if not target.is_relative_to(public.resolve()):
        raise ValueError(f"{source.name}: reference leaves the public directory: {ref}")
    if target.is_dir():
        target /= "index.html"
    elif not target.suffix and target.with_suffix(".html").is_file():
        target = target.with_suffix(".html")
    return target


def page_url(public, source):
    path = source.relative_to(public).as_posix()
    if source.name == "index.html":
        path = path.removesuffix("index.html")
    else:
        path = path.removesuffix(".html")
    return f"{ORIGIN}/{quote(path)}"


def _statement_types(statement):
    types = statement.get("@type", [])
    return types if isinstance(types, list) else [types]


def matches_application(statement):
    if not isinstance(statement, dict):
        return False
    types = _statement_types(statement)
    if ("SoftwareApplication" in types and statement.get("name") == "GitTurtle"
            and statement.get("url") == ORIGIN + "/"):
        return True
    graph = statement.get("@graph", [])
    return isinstance(graph, list) and any(matches_application(node) for node in graph)


def matches_tech_article(statement, expected_url):
    if not isinstance(statement, dict):
        return False
    types = _statement_types(statement)
    is_part_of = statement.get("isPartOf")
    about = statement.get("about")
    if (
        "TechArticle" in types
        and statement.get("url") == expected_url
        and statement.get("@id") == f"{expected_url}#article"
        and isinstance(statement.get("headline"), str)
        and bool(statement.get("headline").strip())
        and isinstance(statement.get("description"), str)
        and bool(statement.get("description").strip())
        and isinstance(is_part_of, dict)
        and is_part_of.get("@id") == f"{ORIGIN}/#website"
        and isinstance(about, dict)
        and about.get("@id") == f"{ORIGIN}/#software"
    ):
        return True
    graph = statement.get("@graph", [])
    return isinstance(graph, list) and any(matches_tech_article(node, expected_url) for node in graph)


def find_faq_pages(statements):
    found = []
    for statement in statements:
        if not isinstance(statement, dict):
            continue
        if "FAQPage" in _statement_types(statement):
            found.append(statement)
        graph = statement.get("@graph", [])
        if isinstance(graph, list):
            found.extend(find_faq_pages(graph))
    return found


def extract_jsonld_faq_items(statement):
    entities = statement.get("mainEntity")
    if not isinstance(entities, list):
        return None
    pairs = []
    for entry in entities:
        if not isinstance(entry, dict) or "Question" not in _statement_types(entry):
            return None
        name = entry.get("name")
        answer = entry.get("acceptedAnswer")
        if (
            not isinstance(name, str)
            or not isinstance(answer, dict)
            or "Answer" not in _statement_types(answer)
            or not isinstance(answer.get("text"), str)
        ):
            return None
        q = " ".join(name.split())
        a = " ".join(answer["text"].split())
        if not q or not a:
            return None
        pairs.append((q, a))
    return pairs


def check_llms_files(public, searchable_urls, documents):
    errors = []
    llms_links = set()
    for name in ("llms.txt", "llms-full.txt"):
        path = public / name
        if not os.path.lexists(path):
            errors.append(f"{name}: missing file")
            continue
        if path.is_symlink() or not path.is_file():
            errors.append(f"{name}: must be a regular non-symlink file")
            continue
        raw = path.read_bytes()
        if not raw:
            errors.append(f"{name}: file must not be empty")
            continue
        if len(raw) > MAX_LLMS_BYTES:
            errors.append(f"{name}: exceeds {MAX_LLMS_BYTES} byte limit ({len(raw)} bytes)")
            continue
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError as error:
            errors.append(f"{name}: invalid UTF-8: {error}")
            continue
        if ORIGIN + "/" not in text:
            errors.append(f"{name}: must reference canonical {ORIGIN}/ URLs")

        prose = INLINE_CODE_RE.sub("", FENCED_CODE_RE.sub("", text))
        for target in MD_LINK_RE.findall(prose):
            if name == "llms.txt":
                llms_links.add(target)
            if target.startswith(f"http://{urlsplit(ORIGIN).hostname}"):
                errors.append(f"{name}: non-HTTPS origin URL: {target}")
                continue
            parsed = urlsplit(target)
            if not parsed.scheme and not parsed.netloc and not target.startswith("mailto:"):
                errors.append(f"{name}: local link must use canonical {ORIGIN} URL: {target}")
                continue
            if parsed.hostname == urlsplit(ORIGIN).hostname:
                try:
                    resolved = local_target(public, path, target)
                except ValueError as error:
                    errors.append(f"{name}: {error}")
                    continue
                if resolved is None or not resolved.is_file():
                    errors.append(f"{name}: broken canonical URL {target}")
                    continue
                fragment = unquote(parsed.fragment)
                if fragment and resolved in documents and fragment not in documents[resolved].ids:
                    errors.append(f"{name}: missing anchor {target}")

    if not any(err.startswith("llms.txt:") for err in errors):
        for url in searchable_urls:
            if url not in llms_links:
                errors.append(f"llms.txt: missing indexable route {url}")
    return errors


def check_pages(public, documents, write_sitemap):
    errors = []
    homepage = public / "index.html"
    searchable = {source for source, doc in documents.items() if not doc.noindex and source != public / "404.html"}
    for source, doc in documents.items():
        if source.name == "index.html" and doc.noindex:
            errors.append(f"{source.relative_to(public)}: public index page declares noindex")

    seen = {"title": {}, "description": {}}
    edges = {}
    for source, doc in documents.items():
        label = source.relative_to(public)
        rel_posix = label.as_posix()
        if source in searchable:
            if doc.canonicals != [page_url(public, source)]:
                errors.append(f"{label}: expected one canonical URL {page_url(public, source)}")
            for key, values in (("title", doc.titles), ("description", doc.descriptions)):
                if len(values) != 1 or not values[0]:
                    errors.append(f"{label}: expected one nonempty {key}")
                    continue
                value = " ".join(values[0].split()).casefold()
                if value in seen[key]:
                    errors.append(f"{label}: same {key} as {seen[key][value]}")
                seen[key][value] = label
            if rel_posix.startswith(("docs/", "install/")):
                expected_url = page_url(public, source)
                if not any(matches_tech_article(item, expected_url) for item in doc.statements):
                    errors.append(f"{label}: expected TechArticle JSON-LD for {expected_url}")
            requires_faq = source in (public / "docs/updates/index.html", public / "install/index.html")
            faq_pages = find_faq_pages(doc.statements)
            if requires_faq and not doc.faq_items:
                errors.append(f'{label}: expected non-empty <dl class="guide-faq"> FAQ section')
            if doc.faq_items or faq_pages or requires_faq:
                if len(faq_pages) != 1:
                    errors.append(f'{label}: expected one FAQPage JSON-LD matching <dl class="guide-faq">')
                else:
                    jsonld_pairs = extract_jsonld_faq_items(faq_pages[0])
                    if not jsonld_pairs or jsonld_pairs != doc.faq_items:
                        errors.append(f'{label}: FAQPage JSON-LD mainEntity does not match <dl class="guide-faq">')
        edges[source] = set()
        for ref in doc.links:
            host = _normalized_host(ref)
            if any(host == domain or host.endswith("." + domain) for domain in GITHUB_DOMAINS) and not allowed_github_url(ref):
                errors.append(f"{label}: GitHub link must point to the project repository or its canonical releases: {ref}")
            target = local_target(public, source, ref)
            if target in searchable:
                edges[source].add(target)

    # A canonical, script or sitemap entry cannot make an orphan page browsable.
    reached = set()
    todo = [homepage]
    while todo:
        source = todo.pop()
        if source not in reached:
            reached.add(source)
            todo.extend(edges.get(source, ()))
    for source in sorted(searchable - reached):
        errors.append(f"{source.relative_to(public)}: no hyperlink path from homepage")

    if homepage in documents and not any(matches_application(item) for item in documents[homepage].statements):
        errors.append("index.html: expected SoftwareApplication JSON-LD for GitTurtle at its canonical URL")

    urls = sorted(page_url(public, source) for source in searchable)
    errors.extend(check_llms_files(public, urls, documents))
    robots = RobotFileParser()
    robots.parse((public / "robots.txt").read_text().splitlines())
    if ORIGIN + "/sitemap.xml" not in (robots.site_maps() or []):
        errors.append("robots.txt: missing canonical sitemap")
    for url in urls:
        for agent in CRAWLER_USER_AGENTS:
            if not robots.can_fetch(agent, url):
                errors.append(f"robots.txt: blocks {agent} from indexable page {url}")

    lines = ['<?xml version="1.0" encoding="UTF-8"?>',
             '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">']
    lines.extend(f"  <url><loc>{escape(url)}</loc></url>" for url in urls)
    sitemap = "\n".join([*lines, "</urlset>", ""])
    path = public / "sitemap.xml"
    if not path.is_file() or path.read_text() != sitemap:
        if write_sitemap and not errors:
            path.write_text(sitemap)
        else:
            errors.append("sitemap.xml: regenerate current page URLs with python3 website/check.py --write-sitemap")
    return errors


def check_headers(public):
    """Lint the used Pages syntax and content-addressed immutable URLs.

    Actual response status, routing and effective headers belong to smoke.py.
    """
    rules = {}
    detached = {}
    current = None
    errors = []
    for number, line in enumerate((public / "_headers").read_text().splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if not line[0].isspace():
            current = line.strip()
            if not current.startswith("/") or current in rules:
                errors.append(f"_headers:{number}: expected a unique local path rule")
            rules[current] = {}
            detached[current] = set()
        elif current is None:
            errors.append(f"_headers:{number}: header must follow a path rule")
        elif line.strip().startswith("!"):
            header = line.strip()[1:].strip().lower()
            if not re.fullmatch(r"[a-z0-9-]+", header) or header in detached[current]:
                errors.append(f"_headers:{number}: invalid or duplicate detach directive")
            detached[current].add(header)
        elif ":" not in line:
            errors.append(f"_headers:{number}: header must follow a path rule")
        else:
            name, value = line.strip().split(":", 1)
            name = name.lower()
            if not re.fullmatch(r"[a-z0-9-]+", name) or not value.strip() or name in rules[current]:
                errors.append(f"_headers:{number}: invalid or duplicate header")
            rules[current][name] = value.strip()
    for pattern, headers in rules.items():
        directives = {item.strip().lower() for item in headers.get("cache-control", "").split(",")}
        if "immutable" not in directives:
            continue
        by_hash_match = re.fullmatch(
            r"/apt/dists/stable/main/binary-(?:amd64|arm64)/by-hash/(SHA256|SHA512)/\*",
            pattern,
        )
        assets = [path for path in public.rglob("*")
                  if path.is_file() and fnmatchcase("/" + path.relative_to(public).as_posix(), pattern)]
        if not assets:
            if by_hash_match and not os.path.lexists(public / "apt"):
                continue
            errors.append(f"_headers: immutable rule matches no files: {pattern}")
        for asset in assets:
            raw = asset.read_bytes()
            if by_hash_match:
                algo = by_hash_match.group(1)
                expected_hex = hashlib.sha256(raw).hexdigest() if algo == "SHA256" else hashlib.sha512(raw).hexdigest()
                if asset.name != expected_hex:
                    errors.append(f"{asset.name}: APT by-hash immutable URL must equal its exact {algo} digest")
            else:
                digest = hashlib.sha256(raw).hexdigest()
                if not any(part == digest[:12] for part in asset.name.split(".")):
                    errors.append(f"{asset.name}: immutable URL needs its current 12-character SHA-256 prefix")
    return errors


def check_site(root=ROOT, write_sitemap=False):
    public = root / "public"
    errors = check_public_files(public)
    if errors:
        return errors
    public = public.resolve()
    documents = {}
    for source in sorted(public.rglob("*.html")):
        rel_posix = source.relative_to(public).as_posix()
        if UPDATE_NOTE_RE.fullmatch(rel_posix):
            # Signed Sparkle release-notes fragments are validated strictly by check_updates_dir
            # (embedded CSP meta tag + EdDSA signature) and excluded from the website sitemap.
            continue
        html_text = source.read_text()
        doc = References()
        doc.feed(html_text)
        doc.close()
        doc.faq_items = extract_faq_items(html_text)
        documents[source] = doc
        errors.extend(f"{source.relative_to(public)}: {message}" for message in doc.errors)
    for required in ("index.html", "404.html"):
        if public / required not in documents:
            errors.append(f"missing {required}")
    referenced_assets = set()
    for source, doc in documents.items():
        for ref in doc.refs:
            target = local_target(public, source, ref)
            if target is None:
                continue
            referenced_assets.add(target)
            if not target.is_file():
                errors.append(f"{source.relative_to(public)}: missing target {ref}")
            fragment = unquote(urlsplit(ref).fragment)
            if fragment and target in documents and fragment not in documents[target].ids:
                errors.append(f"{source.relative_to(public)}: missing anchor {ref}")
            if source.name == "404.html" and urlsplit(ref).path and not ref.startswith("/"):
                errors.append(f"404.html: local URL must work at nested missing paths: {ref}")
    missing_page = documents.get(public / "404.html")
    if missing_page and (not missing_page.noindex or "/" not in missing_page.links):
        errors.append("404.html: requires robots noindex and a root home link")
    for source in sorted(public.rglob("*.css")):
        css = re.sub(r"/\*.*?\*/", "", source.read_text(), flags=re.S)
        # The site uses ordinary url() references, with optional quotes. This
        # intentionally is not a complete CSS parser or a browser substitute.
        for _, ref in re.findall(r"url\(\s*(['\"]?)(.*?)\1\s*\)", css, flags=re.I):
            target = local_target(public, source, ref.strip())
            if target is not None:
                referenced_assets.add(target)
                if not target.is_file():
                    errors.append(f"{source.name}: missing CSS asset {ref}")
    assets_dir = public / "assets"
    if assets_dir.is_dir():
        js_texts = [p.read_text(encoding="utf-8", errors="ignore") for p in sorted(public.rglob("*.js"))]
        for asset in sorted(assets_dir.rglob("*")):
            if not asset.is_file():
                continue
            resolved_asset = asset.resolve()
            rel_url = "/" + asset.relative_to(public).as_posix()
            if resolved_asset not in referenced_assets and not any(rel_url in txt for txt in js_texts):
                errors.append(f"orphaned public asset unreferenced by HTML/CSS/JS: {asset.relative_to(public)}")
    notices_dir = public / "legal" / "notices"
    if notices_dir.is_dir():
        for notice in sorted(notices_dir.glob("*.txt")):
            if notice.is_file() and notice.resolve() not in referenced_assets:
                errors.append(f"orphaned legal notice unreferenced by HTML: {notice.relative_to(public)}")
    for item in json.loads((root / "asset-provenance.json").read_text())["assets"]:
        target = (root / item["site_path"]).resolve()
        if not target.is_relative_to(public):
            errors.append("provenance asset must be inside public/")
            continue
        digest = hashlib.sha256(target.read_bytes()).hexdigest()
        if digest != item["sha256"]:
            errors.append(f"{target.name}: provenance hash needs updating")
        # A picture scaled down as a whole names its source's hash and the method.
        # A picture taken from the repository's own captures is either that
        # capture byte for byte or such a derivative: one that differs from its
        # source without saying how is refused, and so is one whose source is gone.
        derivative = "source_sha256" in item or "method" in item
        source = root.parent / item["source"]
        from_capture = str(item["source"]).startswith("docs/")
        if derivative and (not item.get("source_sha256") or not item.get("method")):
            errors.append(f"{target.name}: a derivative needs source_sha256 and method")
        elif (derivative or from_capture) and not source.is_file():
            errors.append(f"{target.name}: its source {item['source']} is missing")
        elif derivative or from_capture:
            source_digest = hashlib.sha256(source.read_bytes()).hexdigest()
            if derivative and source_digest != item["source_sha256"]:
                errors.append(f"{target.name}: derivative source hash needs updating")
            elif not derivative and source_digest != digest:
                errors.append(f"{target.name}: differs from its source, so it needs source_sha256 and method")
    errors.extend(check_headers(public))
    errors.extend(check_updates_dir(public, root))
    errors.extend(check_apt_dir(public, root))
    errors.extend(check_pages(public, documents, write_sitemap and not errors))
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write-sitemap", action="store_true", help="regenerate sitemap.xml from indexable pages")
    args = parser.parse_args()
    try:
        errors = check_site(write_sitemap=args.write_sitemap)
    except (OSError, ValueError, KeyError) as error:
        errors = [str(error)]
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print("Static links, crawl paths, page metadata, sitemap, asset hashes, headers and 404 inputs passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
