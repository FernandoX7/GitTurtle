"""Regression fixtures for nested static pages, llms files, structured data, and the generated sitemap."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.robotparser import RobotFileParser

from check import (
    CRAWLER_USER_AGENTS,
    HOMEBREW_TAP_REPOSITORY,
    MAX_LLMS_BYTES,
    ORIGIN,
    REPOSITORY,
    allowed_github_url,
    check_site,
)


class PageChecks(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.public = self.root / "public"
        self.public.mkdir()
        (self.root / "asset-provenance.json").write_text('{"assets": []}')
        (self.public / "_headers").write_text("/*\n  X-Content-Type-Options: nosniff\n")
        (self.public / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {ORIGIN}/sitemap.xml\n")
        (self.public / "404.html").write_text('<meta name="robots" content="noindex"><a href="/">Home</a>')
        self.home = self.page("/", "Home", '<a href="/docs/">Guides</a>')
        self.guides = self.page("/docs/", "Guides", '<a href="install/#mac">Mac</a>')
        self.install = self.page("/docs/install/", "Install", f'<h1 id="mac">Mac</h1><a href="{REPOSITORY}">Source</a>')
        self._write_llms(["/", "/docs/", "/docs/install/"])
        self.assertEqual(check_site(self.root, write_sitemap=True), [])

    def _write_llms(self, routes):
        links = "\n".join(f"- [Page]({ORIGIN}{route})" for route in routes)
        (self.public / "llms.txt").write_text(f"# GitTurtle\n\n{links}\n", encoding="utf-8")
        (self.public / "llms-full.txt").write_text(
            f"# GitTurtle\n\nCanonical origin: {ORIGIN}/\n\n{links}\n",
            encoding="utf-8",
        )

    def page(self, route, title, body, *, extra_scripts=""):
        path = self.public / route.strip("/") / "index.html"
        path.parent.mkdir(parents=True, exist_ok=True)
        schemas = []
        if route == "/":
            schemas.append({
                "@context": "https://schema.org",
                "@type": "SoftwareApplication",
                "name": "GitTurtle",
                "url": f"{ORIGIN}/",
            })
        elif route.startswith(("/docs/", "/install/")):
            schemas.append({
                "@context": "https://schema.org",
                "@type": "TechArticle",
                "@id": f"{ORIGIN}{route}#article",
                "headline": title,
                "description": f"{title} information",
                "url": f"{ORIGIN}{route}",
                "inLanguage": "en",
                "mainEntityOfPage": {"@type": "WebPage", "@id": f"{ORIGIN}{route}"},
                "isPartOf": {"@id": f"{ORIGIN}/#website"},
                "about": {"@id": f"{ORIGIN}/#software"},
                "author": {"@type": "Organization", "name": "GitTurtle"},
            })
        schema_html = "".join(
            f'<script type="application/ld+json">{json.dumps(item)}</script>'
            for item in schemas
        )
        path.write_text(
            f'<title>{title}</title><meta name="description" content="{title} information">'
            f'<link rel="canonical" href="{ORIGIN}{route}">{schema_html}{extra_scripts}{body}',
            encoding="utf-8",
        )
        return path

    def test_sitemap_tracks_added_and_removed_pages(self):
        sitemap = self.public / "sitemap.xml"
        self.assertIn(f"<loc>{ORIGIN}/docs/install/</loc>", sitemap.read_text())
        self.assertNotIn("404", sitemap.read_text())
        self.install.unlink()
        errors = check_site(self.root)
        self.assertTrue(any("docs/index.html: missing target install/#mac" in issue for issue in errors))
        self.assertTrue(any("sitemap.xml" in issue for issue in errors))
        self.guides.write_text(self.guides.read_text().replace('href="install/#mac"', 'href="/"'))
        self._write_llms(["/", "/docs/"])
        self.assertEqual(check_site(self.root, write_sitemap=True), [])
        self.assertNotIn("/docs/install/", sitemap.read_text())

    def test_sitemap_and_canonicals_do_not_make_orphans_reachable(self):
        self.home.write_text(self.home.read_text().replace('<a href="/docs/">Guides</a>', '<link href="/docs/">'))
        self.install.write_text(self.install.read_text() + '<a href="../">Guides</a>')
        errors = check_site(self.root)
        self.assertEqual(sum("no hyperlink path" in issue for issue in errors), 2)

    def test_homepage_schema_and_nested_page_metadata(self):
        self.home.write_text(self.home.read_text().replace('"@type":', '"@type"'))
        self.install.write_text(self.install.read_text().replace("/docs/install/", "/docs/")
                                .replace("Install information", "Guides information"))
        errors = check_site(self.root)
        self.assertTrue(any("invalid JSON-LD" in issue for issue in errors))
        self.assertTrue(any("expected one canonical URL" in issue for issue in errors))
        self.assertTrue(any("same description" in issue for issue in errors))

    def test_search_bot_override_blocks_guides(self):
        robots = self.public / "robots.txt"
        robots.write_text(robots.read_text() + "\nUser-agent: OAI-SearchBot\nDisallow: /docs/\n")
        errors = check_site(self.root)
        self.assertCountEqual(errors, [
            f"robots.txt: blocks OAI-SearchBot from indexable page {ORIGIN}/docs/",
            f"robots.txt: blocks OAI-SearchBot from indexable page {ORIGIN}/docs/install/",
        ])

    def test_robots_txt_checks_all_eleven_crawlers_and_live_config(self):
        self.assertEqual(len(CRAWLER_USER_AGENTS), 11)
        robots = self.public / "robots.txt"
        base_robots = robots.read_text()
        for bot in ("Claude-SearchBot", "PerplexityBot", "Applebot", "ChatGPT-User"):
            with self.subTest(bot=bot):
                robots.write_text(base_robots + f"\nUser-agent: {bot}\nDisallow: /docs/\n")
                errors = check_site(self.root)
                self.assertTrue(any(f"robots.txt: blocks {bot} from indexable page {ORIGIN}/docs/" in e for e in errors), errors)
        robots.write_text(base_robots)

        real_public = Path(__file__).resolve().parent / "public"
        rp = RobotFileParser()
        rp.parse((real_public / "robots.txt").read_text(encoding="utf-8").splitlines())
        self.assertIn(f"{ORIGIN}/sitemap.xml", rp.site_maps() or [])
        for agent in CRAWLER_USER_AGENTS:
            self.assertTrue(rp.can_fetch(agent, f"{ORIGIN}/docs/updates/"), agent)

        headers_text = (real_public / "_headers").read_text(encoding="utf-8")
        self.assertIn("/llms.txt\n  Cache-Control: public, max-age=3600, must-revalidate", headers_text)
        self.assertIn("/llms-full.txt\n  Cache-Control: public, max-age=3600, must-revalidate", headers_text)

    def test_llms_files_validation(self):
        llms = self.public / "llms.txt"
        llms_full = self.public / "llms-full.txt"
        orig_llms = llms.read_text(encoding="utf-8")
        orig_full = llms_full.read_text(encoding="utf-8")

        # Missing llms.txt & llms-full.txt rejected.
        llms.unlink()
        self.assertTrue(any("llms.txt: missing file" in e for e in check_site(self.root)))
        llms.write_text(orig_llms, encoding="utf-8")

        # Missing route in llms.txt rejected.
        llms.write_text(f"# GitTurtle\n\n- [Home]({ORIGIN}/)\n- [Guides]({ORIGIN}/docs/)\n", encoding="utf-8")
        self.assertTrue(any(f"llms.txt: missing indexable route {ORIGIN}/docs/install/" in e for e in check_site(self.root)))

        # Broken canonical link in llms.txt rejected.
        llms.write_text(orig_llms + f"- [Missing]({ORIGIN}/nope/)\n", encoding="utf-8")
        self.assertTrue(any(f"llms.txt: broken canonical URL {ORIGIN}/nope/" in e for e in check_site(self.root)))
        llms.write_text(orig_llms, encoding="utf-8")

        # Code blocks with non-HTML URLs in llms-full.txt do not trigger broken-link errors.
        llms_full.write_text(
            orig_full + f"\n```sh\ncurl -fsSL {ORIGIN}/apt/gitturtle-archive-keyring.asc\n```\n",
            encoding="utf-8",
        )
        self.assertEqual(check_site(self.root), [])

        # Oversized llms-full.txt (> 2 MiB) rejected.
        llms_full.write_bytes(b"a" * (MAX_LLMS_BYTES + 1))
        self.assertTrue(any("llms-full.txt: exceeds" in e for e in check_site(self.root)))
        llms_full.write_text(orig_full, encoding="utf-8")

    def test_tech_article_and_faq_jsonld_parity(self):
        # Removing TechArticle from /docs/ fails validation.
        saved_guides = self.guides.read_text(encoding="utf-8")
        self.guides.write_text(
            f'<title>Guides</title><meta name="description" content="Guides information">'
            f'<link rel="canonical" href="{ORIGIN}/docs/"><a href="install/#mac">Mac</a>',
            encoding="utf-8",
        )
        self.assertTrue(any("TechArticle JSON-LD" in e for e in check_site(self.root)))
        self.guides.write_text(saved_guides, encoding="utf-8")

        # Exact FAQPage <-> <dl class="guide-faq"> parity including inline <code> tags.
        faq_html = (
            '<h2 id="faq">FAQ</h2>'
            '<dl class="guide-faq">'
            '<dt>How do I run <code>install.py</code>?</dt>'
            '<dd>Run <code>python3 install.py</code> from the archive.</dd>'
            '</dl>'
        )
        faq_schema = json.dumps({
            "@context": "https://schema.org",
            "@type": "FAQPage",
            "mainEntity": [{
                "@type": "Question",
                "name": "How do I run install.py?",
                "acceptedAnswer": {"@type": "Answer", "text": "Run python3 install.py from the archive."},
            }],
        })
        self.home.write_text(self.home.read_text() + '<a href="/docs/updates/">Updates</a>', encoding="utf-8")
        updates = self.page(
            "/docs/updates/",
            "Updates",
            faq_html,
            extra_scripts=f'<script type="application/ld+json">{faq_schema}</script>',
        )
        self._write_llms(["/", "/docs/", "/docs/install/", "/docs/updates/"])
        self.assertEqual(check_site(self.root, write_sitemap=True), [])

        # Mismatched FAQPage text is rejected.
        updates.write_text(
            updates.read_text(encoding="utf-8").replace("from the archive.</dd>", "from a tarball.</dd>"),
            encoding="utf-8",
        )
        self.assertTrue(any("FAQPage JSON-LD mainEntity does not match" in e for e in check_site(self.root)))

        # Missing <dl class="guide-faq"> on /docs/updates/ is rejected.
        self.page("/docs/updates/", "Updates", "<p>No FAQ here.</p>")
        errs = check_site(self.root)
        self.assertTrue(any('expected non-empty <dl class="guide-faq">' in e for e in errs), errs)

    def test_html_to_markdown_suppresses_nested_bold_in_dt(self):
        from build_guides import html_to_markdown

        md = html_to_markdown('<dl><dt><strong>Bold term</strong></dt><dd>Answer.</dd></dl>')
        self.assertIn('- **Bold term**', md)
        self.assertNotIn('****', md)

    def test_html_to_markdown_omits_dock_ui_chrome(self):
        from build_guides import html_to_markdown

        md = html_to_markdown(
            '<div class="dock-cmd-bar"><span class="dock-cmd-title">APT setup</span></div>'
            '<pre data-label="Ubuntu APT"><code>sudo apt install gitturtle</code></pre>'
            '<div class="dock-cmd-foot"><p class="dock-cmd-hint">14 lines · scroll or copy</p>'
            '<button type="button" class="dock-expand">Show all</button></div>'
        )
        self.assertIn('**Ubuntu APT**', md)
        self.assertIn('sudo apt install gitturtle', md)
        self.assertNotIn('APT setup', md)
        self.assertNotIn('14 lines', md)
        self.assertNotIn('Show all', md)

    def test_sharing_image_is_first_party_and_exists(self):
        self.home.write_text(self.home.read_text() + '<meta property="og:image" content="/social.png">'
                             + f'<meta name="twitter:image" content="{ORIGIN}/missing.png">')
        errors = check_site(self.root)
        self.assertTrue(any("absolute first-party HTTPS URL" in issue for issue in errors))
        self.assertTrue(any(f"missing target {ORIGIN}/missing.png" in issue for issue in errors))

    def test_missing_responsive_image(self):
        self.guides.write_text(self.guides.read_text() + '<picture><source srcset="/missing.webp"></picture>')
        self.assertTrue(any("missing target /missing.webp" in issue for issue in check_site(self.root)))

    def test_same_site_absolute_fragments_and_github_asset_links(self):
        self.guides.write_text(self.guides.read_text().replace("install/#mac", f"{ORIGIN}/docs/install/#missing")
                               + '<a href="https://raw.githubusercontent.com/FernandoX7/GitTurtle/main/README.md">Read</a>')
        errors = check_site(self.root)
        self.assertTrue(any("missing anchor" in issue for issue in errors))
        self.assertTrue(any("GitHub link" in issue for issue in errors))

    def test_orphaned_public_asset_is_rejected(self):
        assets = self.public / "assets"
        assets.mkdir()
        (assets / "unused.png").write_bytes(b"\x89PNG\r\n\x1a\n")
        errors = check_site(self.root)
        self.assertTrue(any("orphaned public asset" in issue and "unused.png" in issue for issue in errors))

    def test_canonical_github_release_urls_allowed_and_smuggling_rejected(self):
        allowed = (
            REPOSITORY,
            HOMEBREW_TAP_REPOSITORY,
            f"{REPOSITORY}/releases",
            f"{REPOSITORY}/releases/latest",
            f"{REPOSITORY}/releases/tag/v0.1.0",
            f"{REPOSITORY}/releases/tag/v0.1.0-rc.1",
            f"{REPOSITORY}/releases/download/v0.1.0/GitTurtle-0.1.0-abc123def456-linux-x86_64-release.tar.gz",
            f"{REPOSITORY}/releases/download/v0.1.0/GitTurtle-0.1.0-aarch64-apple-darwin-abc123def456-notarized.dmg",
            f"{REPOSITORY}/releases/download/v0.1.0/GitTurtle-0.1.0-aarch64-apple-darwin-abc123def456-notarized.dmg.sha256",
            f"{REPOSITORY}/releases/download/v0.1.0/GitTurtle-0.1.0-aarch64-apple-darwin-abc123def456-notarized.dmg.manifest.json",
            f"{REPOSITORY}/releases/download/v0.1.0/GitTurtle-0.1.0-aarch64-apple-darwin-abc123def456-notarized.zip",
            f"{REPOSITORY}/releases/download/v0.1.0-beta.2/SHA256SUMS",
        )
        for url in allowed:
            with self.subTest(allowed=url):
                self.assertTrue(allowed_github_url(url))

        rejected = (
            f"{REPOSITORY}/issues",
            f"{HOMEBREW_TAP_REPOSITORY}/issues",
            f"{HOMEBREW_TAP_REPOSITORY}/blob/main/Casks/gitturtle.rb",
            f"{HOMEBREW_TAP_REPOSITORY}?ref=1",
            "https://github.com/OtherOwner/homebrew-tap",
            f"{REPOSITORY}/blob/main/README.md",
            f"{REPOSITORY}/releases/",
            f"{REPOSITORY}/releases/tag/latest",
            f"{REPOSITORY}/releases/tag/v0.1.0-rc..1",
            f"{REPOSITORY}/releases/download/v0.1.0/sub/file.tar.gz",
            f"{REPOSITORY}/releases/download/v0.1.0/..%2Fsecret",
            f"{REPOSITORY}/releases/download/v0.1.0/file..tar.gz",
            f"{REPOSITORY}/releases/download/v0.1.0/.hidden",
            f"{REPOSITORY}/releases/download/v0.1.0/file.tar.gz?download=1",
            f"{REPOSITORY}/releases?",
            f"{REPOSITORY}/releases#top",
            f"http://github.com/FernandoX7/GitTurtle/releases",
            f"https://github.com:443/FernandoX7/GitTurtle/releases",
            f"https://user@github.com/FernandoX7/GitTurtle/releases",
            f"https://github.com./FernandoX7/GitTurtle/releases",
            f"https://raw.githubusercontent.com/FernandoX7/GitTurtle/main/README.md",
            f"https://github.com/OtherOwner/GitTurtle/releases/latest",
            f"https://github.com/FernandoX7/GitTurtle/releases\\latest",
            f"https://github.com/FernandoX7/GitTurtle//releases",
            f"https://github.com/FernandoX7/GitTurtle/releases/%6catest",
            "https://github.com/FernandoX7/GitTurtle/releases/tag/v\uff10.\uff11.\uff10",
            "https://github.com/FernandoX7/GitTurtle/releases/tag/v\u0660.\u0661.\u0660",
            "https://github.com\\OtherOwner/Evil",
            "http:github.com/OtherOwner/Evil",
            "https://github\u3002com/OtherOwner/Evil",
            "https://\uff47ithub.com/OtherOwner/Evil",
        )
        for url in rejected:
            with self.subTest(rejected=url):
                self.assertFalse(allowed_github_url(url))

        # Integration through check_site: canonical release links pass; arbitrary and parser-bypass GitHub links fail.
        self.install.write_text(
            self.install.read_text()
            + f'<a href="{REPOSITORY}/releases/tag/v0.1.0">Release</a>'
            + f'<a href="{REPOSITORY}/releases/download/v0.1.0/SHA256SUMS">Checksums</a>'
        )
        self.assertEqual(check_site(self.root), [])
        for bad_href in (
            f"{REPOSITORY}/releases/tag/v0.1.0?ref=1",
            "https://github.com\\OtherOwner/Evil",
            "http:github.com/OtherOwner/Evil",
            "https://github\u3002com/OtherOwner/Evil",
            "https://\uff47ithub.com/OtherOwner/Evil",
        ):
            with self.subTest(bad_href=bad_href):
                original = self.install.read_text()
                self.install.write_text(original + f'<a href="{bad_href}">Bad</a>')
                errors = check_site(self.root)
                self.install.write_text(original)
                self.assertTrue(any("GitHub link" in issue for issue in errors), errors)

    def test_updates_directory_strict_allowlist_and_signature_verification(self):
        import importlib.util

        repo_root = Path(__file__).resolve().parents[1]
        helper_spec = importlib.util.spec_from_file_location(
            "gt_web_test_feed_helpers", repo_root / "scripts/ci/tests/test_update_feed.py",
        )
        helpers = importlib.util.module_from_spec(helper_spec)
        helper_spec.loader.exec_module(helpers)
        uf = helpers.update_feed

        site_parent = self.root / "repo"
        site_root = site_parent / "website"
        pub = site_root / "public"
        pub.mkdir(parents=True)
        (site_root / "asset-provenance.json").write_text('{"assets": []}')
        (pub / "_headers").write_text("/*\n  X-Content-Type-Options: nosniff\n")
        (pub / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {ORIGIN}/sitemap.xml\n")
        (pub / "404.html").write_text('<meta name="robots" content="noindex"><a href="/">Home</a>')
        (pub / "index.html").write_text(
            '<title>Home</title><meta name="description" content="Home information">'
            f'<link rel="canonical" href="{ORIGIN}/">'
            '<script type="application/ld+json">{"@context":"https://schema.org",'
            '"@type":"SoftwareApplication","name":"GitTurtle","url":"https://gitturtle.com/"}</script>'
        )
        (pub / "llms.txt").write_text(f"# GitTurtle\n\n- [Home]({ORIGIN}/)\n", encoding="utf-8")
        (pub / "llms-full.txt").write_text(f"# GitTurtle\n\nCanonical: {ORIGIN}/\n", encoding="utf-8")

        mac_seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        mac_priv, mac_pub = helpers._make_sparkle_keypair(mac_seed)
        lin_seed = bytes.fromhex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")
        lin_key_text, lin_pub = helpers._make_minisign_keypair(lin_seed, b"\xaa\xbb\xcc\xdd\xee\xff\x01\x02", encrypted=True)
        fake_sign = helpers._write_fake_sign_update(self.root)
        fake_mini = helpers._write_fake_minisign(self.root, expected_password="pw")
        commit = "a" * 40
        zpath = helpers._make_macos_zip(self.root, "0.1.0", 1, commit, mac_pub)
        sres = helpers._make_signing_result(self.root, "0.1.0", commit, zpath, build=1, public_key=mac_pub)
        notes_src = self.root / "notes.html"
        notes_src.write_bytes(uf.render_release_notes_html("0.1.0", "Signed web fixture.", []))
        mac_out = self.root / "mac-out"
        uf.sign_macos(
            version="0.1.0", build=1, commit=commit, published_at="2026-12-05T18:00:00Z",
            zip_path=zpath, dmg_path=None, signing_result_path=sres, notes_html_path=notes_src,
            output_dir=mac_out, public_key=mac_pub, private_key_env_value=mac_priv, sign_update_bin=fake_sign,
        )
        tx = helpers._make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.0", commit)
        ta = helpers._make_linux_tarball(self.root, "aarch64-unknown-linux-gnu", "0.1.0", commit)
        lin_out = self.root / "lin-out"
        uf.sign_linux(
            version="0.1.0", build=1, commit=commit, published_at="2026-12-05T18:00:00Z",
            x86_64_path=tx, aarch64_path=ta, summary="Linux release.",
            output_dir=lin_out, public_keys=[lin_pub],
            private_key_env_value=lin_key_text, password_env_value="pw", minisign_bin=fake_mini,
        )
        cfg_path = site_parent / "scripts/release/updater-config.json"
        cfg_path.parent.mkdir(parents=True)
        cfg_obj = json.loads((repo_root / "scripts/release/updater-config.json").read_text(encoding="utf-8"))
        cfg_obj["macos"]["sparkle_public_ed_key"] = mac_pub
        cfg_obj["linux"]["minisign_public_keys"] = [lin_pub]
        cfg_path.write_text(json.dumps(cfg_obj), encoding="utf-8")

        (pub / "updates/macos/notes").mkdir(parents=True)
        (pub / "updates/macos/appcast.xml").write_bytes((mac_out / "appcast.xml").read_bytes())
        (pub / "updates/macos/notes/0.1.0.html").write_bytes((mac_out / "notes/0.1.0.html").read_bytes())
        (pub / "updates/linux.json").write_bytes((lin_out / "linux.json").read_bytes())
        (pub / "updates/linux.json.minisig").write_bytes((lin_out / "linux.json.minisig").read_bytes())
        self.assertEqual(check_site(site_root, write_sitemap=True), [])
        self.assertNotIn("/updates/", (pub / "sitemap.xml").read_text())

        # Stray file & secret suffix refused.
        stray = pub / "updates/secret.key"
        stray.write_text("nope")
        self.assertTrue(check_site(site_root))
        stray.unlink()

        # Orphaned notes file refused.
        orphan = pub / "updates/macos/notes/0.0.9.html"
        orphan.write_bytes((pub / "updates/macos/notes/0.1.0.html").read_bytes())
        self.assertTrue(check_site(site_root))
        orphan.unlink()

        # Unpaired linux.json (missing .minisig) refused.
        saved_sig = (pub / "updates/linux.json.minisig").read_bytes()
        (pub / "updates/linux.json.minisig").unlink()
        self.assertTrue(check_site(site_root))
        (pub / "updates/linux.json.minisig").write_bytes(saved_sig)

        # 1-bit tamper in appcast.xml refused.
        saved_xml = (pub / "updates/macos/appcast.xml").read_bytes()
        tampered = bytearray(saved_xml)
        tampered[5] ^= 0x01
        (pub / "updates/macos/appcast.xml").write_bytes(bytes(tampered))
        self.assertTrue(check_site(site_root))
        (pub / "updates/macos/appcast.xml").write_bytes(saved_xml)
        self.assertEqual(check_site(site_root), [])

    def test_headers_supports_cloudflare_detach_directive_and_rejects_malformed(self):
        from check import check_headers

        real_public = Path(__file__).resolve().parent / "public"
        self.assertIn("! Content-Security-Policy", (real_public / "_headers").read_text())
        self.assertEqual(check_headers(real_public), [])

        pub = self.root / "headers-pub"
        pub.mkdir()
        (pub / "_headers").write_text(
            "/*\n"
            "  Content-Security-Policy: default-src 'none'; style-src 'self'\n\n"
            "/updates/macos/notes/*\n"
            "  ! Content-Security-Policy\n"
            "  Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\n"
        )
        self.assertEqual(check_headers(pub), [])

        # Duplicate detach directive refused.
        (pub / "_headers").write_text("/extra/*\n  ! X-Frame-Options\n  ! X-Frame-Options\n")
        self.assertTrue(check_headers(pub))

        # Detach with value/colon refused.
        (pub / "_headers").write_text("/extra/*\n  ! X-Frame-Options: DENY\n")
        self.assertTrue(check_headers(pub))

        # Detach outside a path rule refused.
        (pub / "_headers").write_text("  ! X-Frame-Options\n")
        self.assertTrue(check_headers(pub))

    def test_apt_directory_strict_allowlist_redirects_headers_and_signature_verification(self):
        import importlib.util
        import shutil
        import sys

        if not (shutil.which("gpg", path="/usr/bin:/bin") and shutil.which("gpgv", path="/usr/bin:/bin")):
            if sys.platform.startswith("linux"):
                self.fail("gpg and gpgv are required on Linux hosts")
            self.skipTest("gpg/gpgv not installed on non-Linux host")

        repo_root = Path(__file__).resolve().parents[1]
        apt_test_spec = importlib.util.spec_from_file_location(
            "gt_web_test_apt_helpers", repo_root / "scripts/ci/tests/test_apt_repo.py",
        )
        apt_helpers = importlib.util.module_from_spec(apt_test_spec)
        apt_test_spec.loader.exec_module(apt_helpers)
        apt_mod = apt_helpers.apt_repo

        site_parent = self.root / "apt-repo-site"
        site_root = site_parent / "website"
        pub = site_root / "public"
        pub.mkdir(parents=True)
        (site_root / "asset-provenance.json").write_text('{"assets": []}')
        (pub / "_headers").write_text((repo_root / "website/public/_headers").read_text(encoding="utf-8"))
        # Drop the font immutable rule from the minimal fixture so only APT rules apply here.
        (pub / "_headers").write_text(
            (pub / "_headers").read_text(encoding="utf-8").replace(
                "/fonts/*.woff2\n  Cache-Control: public, max-age=31536000, immutable\n\n", ""
            )
        )
        (pub / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {ORIGIN}/sitemap.xml\n")
        (pub / "404.html").write_text('<meta name="robots" content="noindex"><a href="/">Home</a>')
        (pub / "index.html").write_text(
            '<title>Home</title><meta name="description" content="Home information">'
            f'<link rel="canonical" href="{ORIGIN}/">'
            '<script type="application/ld+json">{"@context":"https://schema.org",'
            '"@type":"SoftwareApplication","name":"GitTurtle","url":"https://gitturtle.com/"}</script>'
        )
        (pub / "llms.txt").write_text(f"# GitTurtle\n\n- [Home]({ORIGIN}/)\n", encoding="utf-8")
        (pub / "llms-full.txt").write_text(f"# GitTurtle\n\nCanonical: {ORIGIN}/\n", encoding="utf-8")
        # Pre-registered APT by-hash immutable rules pass cleanly before public/apt/ exists.
        self.assertEqual(check_site(site_root, write_sitemap=True), [])

        # Orphan _redirects without public/apt/ is refused.
        (pub / "_redirects").write_text("/foo /bar 302\n")
        self.assertTrue(any("_redirects" in err for err in check_site(site_root)))
        (pub / "_redirects").unlink()

        keys = apt_helpers.generate_ephemeral_gpg_keypair(self.root)
        keyring = self.root / "gitturtle-archive-keyring.asc"
        keyring.write_bytes(keys["pub_asc"])
        commit = "a" * 40
        amd = apt_helpers.make_synthetic_deb(self.root, version="0.1.5", commit=commit, arch="amd64")
        arm = apt_helpers.make_synthetic_deb(self.root, version="0.1.5", commit=commit, arch="arm64")
        signed_out = self.root / "apt-signed"
        apt_mod.sign_apt_repo(
            version="0.1.5", commit=commit, published_at="2026-12-10T18:00:00Z",
            amd64_deb=amd, arm64_deb=arm, keyring_asc_path=keyring,
            output_dir=signed_out,
            primary_fingerprint=keys["primary_fingerprint"],
            signing_subkey_fingerprints=[keys["subkey_fingerprint"]],
            expected_public_key_sha256=keys["pub_sha256"],
            private_key_env_value=keys["sub_sec_asc"],
            passphrase_env_value=keys["passphrase"],
        )

        cfg_path = site_parent / "scripts/release/updater-config.json"
        cfg_path.parent.mkdir(parents=True)
        cfg_obj = json.loads((repo_root / "scripts/release/updater-config.json").read_text(encoding="utf-8"))
        cfg_obj["apt"]["primary_fingerprint"] = keys["primary_fingerprint"]
        cfg_obj["apt"]["signing_subkey_fingerprints"] = [keys["subkey_fingerprint"]]
        cfg_obj["apt"]["public_key_sha256"] = keys["pub_sha256"]
        cfg_path.write_text(json.dumps(cfg_obj), encoding="utf-8")

        shutil.copytree(signed_out / "apt", pub / "apt")
        (pub / "_redirects").write_bytes((signed_out / "_redirects.apt").read_bytes())
        self.assertEqual(check_site(site_root), [])
        self.assertNotIn("/apt/", (pub / "sitemap.xml").read_text())

        # Wildcard redirect rule refused.
        orig_red = (pub / "_redirects").read_bytes()
        (pub / "_redirects").write_text("/apt/pool/* https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/:splat 302\n")
        self.assertTrue(any("wildcards" in err for err in check_site(site_root)))
        (pub / "_redirects").write_bytes(orig_red)

        # Stray .deb inside public/apt/ refused.
        stray_deb = pub / "apt/pool.deb"
        stray_deb.write_bytes(b"deb")
        self.assertTrue(check_site(site_root))
        stray_deb.unlink()

        # Tampered InRelease refused.
        inrel = pub / "apt/dists/stable/InRelease"
        orig_inrel = inrel.read_bytes()
        flipped = bytearray(orig_inrel)
        flipped[orig_inrel.index(b"Origin: GitTurtle") + 8] ^= 0x01
        inrel.write_bytes(bytes(flipped))
        self.assertTrue(any("gpgv rejected" in err for err in check_site(site_root)))
        inrel.write_bytes(orig_inrel)

        # Excessive max-age or missing must-revalidate on mutable InRelease refused (M4).
        orig_headers = (pub / "_headers").read_text(encoding="utf-8")
        (pub / "_headers").write_text(
            orig_headers.replace(
                "/apt/dists/stable/InRelease\n  Cache-Control: public, max-age=300, must-revalidate",
                "/apt/dists/stable/InRelease\n  Cache-Control: public, max-age=86400",
            ),
            encoding="utf-8",
        )
        hdr_errs = check_site(site_root)
        self.assertTrue(any("must-revalidate" in err for err in hdr_errs), hdr_errs)
        self.assertTrue(any("exceeds 300s bound" in err for err in hdr_errs), hdr_errs)
        (pub / "_headers").write_text(orig_headers, encoding="utf-8")
        self.assertEqual(check_site(site_root), [])


if __name__ == "__main__":
    unittest.main()
