# Website preview QA

The coordinator inspected the actual local static site at [http://127.0.0.1:4173](http://127.0.0.1:4173). This record distinguishes browser observations from source checks. The initial local review preceded publication; the later deployment checks are recorded below.

| Browser check | Observed result |
| --- | --- |
| Desktop widths 1440 and 1024 pixels | Layout inspected; no horizontal overflow. |
| Mobile widths 390 and 320 pixels | Layout inspected; no horizontal overflow. |
| Walkthrough keyboard navigation | Left, End and Tab retained the expected tab/panel focus. |
| Prepare a commit activation | Panel became selected; its images loaded. |
| Browser console | No warnings or errors reported. |

Actual `prefers-reduced-motion` emulation, 200% browser zoom and JavaScript-disabled runtime execution were unavailable through the current browser capability. They have **not** been marked passed. The source review confirms reduced-motion CSS removes smooth scrolling, animation, transitions and hover movement; without script enhancement, the tour buttons are hidden and all three screenshot panels remain available. These are implementation findings, not substitutes for runtime checks.

A final mobile screenshot exposed joined sentences where a desktop line break is hidden. An explicit space now separates the sentences; the 390-pixel browser check confirmed the hidden break, correct text and no overflow.

The local checks passed: JavaScript syntax, HTML local assets and same-page anchors, duplicate IDs, explicit button types, image alt attributes, and provenance hashes. A focused source audit also checked that the three screenshot PNG dimensions match the declared 1480 × 800 sizes, provenance byte lengths match, tour panel references resolve, and no panel starts hidden. `check.py` makes no external network requests and does not validate rendered accessibility or deployed headers.

The HTML, stylesheet and script inspected for this record have these SHA-256 hashes:

| File | SHA-256 |
| --- | --- |
| `public/index.html` | `56eb36f14ce57442c5ebdde3bc16c68e68e0ead15a2482ef7dbc7e78ffc4be54` |
| `public/styles.css` | `9958b801b50744b140a2f25720e067b67fcaa9cb1a8d9234937c5a979fe5fe40` |
| `public/site.js` | `13334bb59acf3a0c743da306974e20753bd46e34dcf6aa053df7933b9d5c35e3` |

The product screenshots retain native source `013e3348a29735617982bfd217551fdf91e4c694` and executable SHA-256 `164a93b7100ad9be311645f680bb6c7d76ebb6dde8cfea520a6c7e41d098e47c`. They were captured from real GPUI client windows in Ubuntu 24.04 virtual X11/Xvfb with Openbox, default Midnight, in a disposable Aurora repository. They are not physical-desktop or macOS captures. The final installed source `417b5e8d0c739ca3746d2cab379db58efa4d8ea9` adds a watcher sibling-event fix; these images have not been relabeled as that later build. Exact asset hashes and identities are in [asset-provenance.json](asset-provenance.json).

## Publication verification

On September 14, 2026, the owner approved publication. Wrangler 4.131.2 uploaded the exact `website/public/` files from source `0db617969b94c565ec1f89d94a03055e705c1efb` to production deployment `b39cf661-dde0-4d54-bfc1-347c9f62893e` in Cloudflare Pages project `gitturtle`. The deployment uses no Functions.

At `https://gitturtle.pages.dev`, the browser rendered the same reviewed composition. The desktop viewport reported 1440 CSS pixels; the mobile browser reported 354 CSS pixels (the requested outer viewport was 390 pixels). Neither had horizontal overflow. The loaded hero, self-hosted font, and activated walkthrough panel displayed correctly. Left and End selected the expected tabs and retained focus; the selected Prepare a commit image loaded. The browser reported no console warnings or errors.

HTTPS requests to the Pages hostname returned HTTP 200 and an `index.html` SHA-256 matching the table above. The deployed CSP, Permissions-Policy, Referrer-Policy and X-Content-Type-Options headers matched `_headers`. A missing path returned HTTP 404 and bytes identical to `public/404.html`. Cloudflare's first immutable-hostname TLS request failed during initial provisioning; the stable Pages hostname subsequently passed TLS and browser checks. Python's default HTTP client received 403 responses for some asset requests; the actual browser and curl checks are the evidence for the rendered site and headers.

The public screenshot-evidence link was verified after source publication: GitHub's contents endpoint returned the 43 evidence files. Public releases remained empty; source-preview buttons remain appropriate. Reduced-motion emulation, 200% zoom and JavaScript-disabled execution retain the limitations stated above.

The [deployment record](README.md#cloudflare-pages-deployment) contains the source/deployment identity, exact DNS change, explicit update procedure and rollback options.

### Custom domain

Cloudflare subsequently reported the domain, verification and certificate validation **active**. Authoritative DNS, `1.1.1.1` and `8.8.8.8` returned the proxied addresses. Curl requests for `https://gitturtle.com` using one of those publicly resolved addresses (TLS verification enabled, correct domain SNI) returned HTTP 200 with the exact local HTML and expected security headers; the custom missing path returned HTTP 404 with the correct file bytes. Styles, script, all three product screenshots and the self-hosted font were also checked against local bytes.

DNS propagation temporarily limited local browser navigation to the apex (`ERR_NAME_NOT_RESOLVED`). No resolver settings or hosts-file entries were changed to conceal that limitation. Actual browser layout/interaction checks used the same production files at `gitturtle.pages.dev`; a local browser check of the apex remains pending cache expiry. The Pages and canonical HTTPS checks are distinct observations.

## Production safeguards and marketing refinement

The owner requested a production-readiness audit and more prominent performance
and open-source positioning. The revised browser/social title is
`GitTurtle | Fast, Open Source Git Client`; the hero and screenshot-label dots
have been removed. The 60 GB statement is Fernando's reported origin story,
not a benchmark or supported-capacity guarantee. The existing composition and
real native screenshots remain intact.

Local browser checks of the revised copy at reported widths 1309 and 354 CSS
pixels found no horizontal overflow. The desktop hero and origin story and
mobile hero were visually inspected. The source-preview install state remains
visible. See [OPERATIONS.md](OPERATIONS.md) for the transport, certificate,
cache and validation responsibilities.

The revised assets are live in deployment `10a8ce6a-295e-44e4-a979-374420029a8b`,
from source `88b21e38f1282b0b228710bc0b240958f95cf21e`. The deployed browser
confirmed the new title/copy, zero status-dot elements, loaded fonts and working
walkthrough controls without console warnings or errors. The scoped [Website
CI run](https://github.com/FernandoX7/GitTurtle/actions/runs/34905275416) passed
on that revision. Native quality jobs are separate and were still pending.

The [live smoke output](evidence/2026-09-14-production-smoke.txt) records ten
successful HTTP checks and a verified TLS connection through the explicitly
resolved public address. It covers permanent HTTP redirects preserving paths
and queries, nested 404 status/content, HSTS/CSP/framing/MIME headers, asset
availability, expected cache policies, matching font fingerprint, and empty
304 responses for conditional stylesheet/font/image requests. The served
Google Trust Services certificate expires December 13, 2026, at 22:30:14 UTC.
Cloudflare remains responsible for renewal; a future renewal has not been
observed. [The manifest](evidence/2026-09-14-production.json) identifies the
exact deployed files and exercised smoke helper by SHA-256.

The initial cloud cache imposed four hours on browser caching. Its setting now
respects origin headers, the updated stylesheet URL breaks that earlier cache,
and only this site's cached URLs were purged. No unrelated DNS, cache, account
membership or paid service was changed. The custom-domain local-browser check
still depends on DNS propagation completing; the verified Pages
browser and explicit-address TLS checks are not presented as that check.

## Public artifact hygiene

A scoped review of the recent website changes and native validation artifacts
found no recognized credentials, private keys or nonpublic repository content.
Unnecessary account-resource identifiers were removed from deployment notes,
incident wording was generalized, and personal paths in retained installation
logs were replaced with placeholders while retaining explicit redaction and
hash provenance. Public deployment files are checked separately from local
authentication state and build/tool caches, which stay outside version control.
This is a review of the changed artifacts, not an assertion about every earlier
repository revision.

The deployment checker selects the resolved curl executable explicitly with no
shell and terminates option parsing before URL data. Its complete live HTTP/TLS
check passed again after this refinement; the evidence records the current
helper hash and unchanged deployed asset identity. Hosted security analysis is
tracked on the pull request separately from the live checks.

## November 16, 2026 content refresh

The page was brought up to date with the application the repository README describes: the same design, more of the app. It now runs hero, speed, a six-tab tour, themes, Omarchy, how it works, Get started and open source, with ten of the README's pictures copied byte for byte ([provenance](README.md#screenshot-provenance-and-replacement)). This revision is not deployed: publishing, the smoke check and the deployment record are the owner's steps.

Headless Chromium 153.0.8010.36 on Arch Linux ARM rendered the page from its local files over a DevTools pipe, with no window and with host resolution disabled. The page made sixteen requests, all for its own files, and none to another origin.

| Check | Observed result |
| --- | --- |
| Full page at 1440, 1000, 700 and 380 pixels | Every frame inspected: nothing cut, overlapping or misaligned; Manrope loaded; every rendered picture loaded at its declared aspect ratio. |
| Horizontal overflow at fourteen widths from 320 to 1920 pixels | None: the document and every element stayed inside the viewport. |
| Six tour tabs at 1440 and 380 pixels | Each tab's picture and caption inspected. The caption block keeps one height across the six tabs at 1440, 1000, 700 and 380. |
| Tabs by keyboard | Home, five presses of Right, a wrap in each direction and End selected and focused the expected tab, showed only its panel and kept one tab sequentially focusable; Tab then moved into the visible panel. |
| Reduced motion, emulated | Scroll behavior computed as `auto` and the button and link transitions as `0s`; without the emulation, `smooth` and `0.18s`. |
| Scripts disabled, at 1440 and 380 pixels | The tab buttons stay hidden and all six pictures, captions and full-size links appear in document order. |
| Custom 404 at 1440 and 380 pixels | Inspected from a copy with its root-relative URLs made relative, since a file cannot resolve them; no console message. |

From a file, Chromium refuses the font preload's `crossorigin` request and logs two errors and two warnings for each load of the page; the font itself loads through the stylesheet, and the 404 page, which has no preload, logs nothing. The page was not observed over HTTP in this round, so the console over HTTPS, the response headers and the content security policy against the new markup remain to be checked at deployment. The markup has no inline style or script. 200% browser zoom, a physical phone, a screen reader and forced colors were not exercised. The frames were reviewed locally and are not in the repository.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `public/index.html` | 28,861 | `ca59da727800ccba68700ef50d55c546d1f4d2afd751a1039c530173510b00af` |
| `public/styles.css` | 16,164 | `bf4c86520f896add7730e69f53f832be2ec0fcf59c5b1175883b884c2ac0fbeb` |
| `public/site.js` | 1,693 | `13334bb59acf3a0c743da306974e20753bd46e34dcf6aa053df7933b9d5c35e3` |
| `public/404.html` | 705 | `8825cb47ad0a13243824fb07a9c9cd2c293fed0c840d460b84896d703b684bb0` |

The script is unchanged from the September record. The first view requests 612,660 bytes: the page, stylesheet, script, font, icon and the History picture. Every other picture loads lazily, and a tab's picture only when the tab is first shown; with all of them the page weighs 5,778,296 bytes. The largest response is `omarchy-themes.png` at 948,008 bytes, under the 2 MiB that `smoke.py` allows.

## November 16, 2026 design and copy follow-up

A second pass the same day followed a design and copy review of the refresh. The speed figures now say what was measured and on what in one sentence each, with their labels inside their headings. The Omarchy section opens with the desktop picture beside its lead, carries four points instead of six, and shows its theme sheet on a mat in the site's deep green with the 23 themes named in the caption. The details heading stays in view beside its list, each picture link is named by its picture's alt text, and the turtle is a smaller file. This revision is not deployed either.

The desktop picture is the one app capture the site scales down ([the rule and its record](README.md#screenshot-provenance-and-replacement)). At 2,208 pixels wide it weighed 1.73 MB, over the 1.5 MB allowed for it, so the site carries it at 1,728 × 1,692 and 1,177,156 bytes. It was judged at full size in frames rendered at one and at two device pixels per pixel in a 1440-pixel window, where it is 703 pixels wide: the app's and the terminal's text is small and crisp in both, and the two half-size desktops stay legible as pictures rather than as text.

The same headless Chromium 153.0.8010.36 rendered the page from its local files over a DevTools pipe, with no window, host resolution disabled and the user's browser flags left out. Every request in the run, 458 across all loads, was for the site's own files.

| Check | Observed result |
| --- | --- |
| Full page at 1440, 1000, 700 and 380 pixels | Every frame inspected: nothing cut, overlapping or misaligned; Manrope loaded; every rendered picture loaded at its declared size. |
| Horizontal overflow at fourteen widths from 320 to 1920 pixels | None. |
| A single word alone on a last line, at 1440, 1000, 700 and 380 pixels | None in any headline, paragraph or caption, the six tab captions included. Two were found and fixed at 380: the tour's headline and the hero's caption. |
| Theme names at 380 pixels | Both sheets' captions are whole and name every theme in text. |
| Six tour tabs at 1440 and 380 pixels, by keyboard | As in the first pass: Home, five presses of Right, a wrap each way and End selected and focused the expected tab and showed only its panel; the caption block keeps one height. |
| Picture links | Chromium's accessibility tree names each of the eleven by its picture's alt text followed by "View full size", which is visually hidden text; no picture link has an `aria-label`. |
| Speed headings | Each is one heading in the accessibility tree, such as "WINDOW UP: 115 ms". The colon is in the text and drawn at no size. |
| Details heading at 1440 pixels | Stays 40 pixels from the top while its list scrolls past; ordinary at 700 pixels, where the columns stack. Emulated reduced motion leaves it in place, with scroll behavior `auto` and transitions `0s`. |
| Inline code | 11.44 pixels in 13-pixel text, 0.88 of its size. |
| The sheet's mat | Computes to `color-mix` of `--deep` at 70% with black, the same green as the section behind it, darker. |
| Scripts disabled, at 1440 and 380 pixels | The tab buttons stay hidden and all six pictures, captions and links appear in order. |
| Custom 404 at 1440 and 380 pixels | Inspected from a copy with its root-relative URLs made relative; no console message. |

Manrope's Latin subset has no non-breaking hyphen: Chromium drew U+2011 from a fallback font, so "ad-hoc" is kept on one line with `white-space: nowrap` instead. The limits of the first pass stand: the page was not observed over HTTP, so the console over HTTPS, the response headers and the content security policy against this markup remain to be checked at deployment, and from a file the font preload logs the same errors as before. The accessible names were read from Chromium's accessibility tree, not heard in a screen reader. 200% browser zoom, a physical phone, a screen reader and forced colors were not exercised. The frames were reviewed locally and are not in the repository.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `public/index.html` | 29,346 | `1c7963d56640a7e4582fbadde19a137b9f8aa7e6ce29f8b4ed960dd55751f279` |
| `public/styles.css` | 17,373 | `dbb524707416d81ef1c585561ca988d8c32afde3e7dd42391ac870391cf4462e` |
| `public/site.js` | 1,693 | `13334bb59acf3a0c743da306974e20753bd46e34dcf6aa053df7933b9d5c35e3` |
| `public/404.html` | 705 | `9c8136d61e8e2438c5ab9553dda1b5b0b5d2a2b03d76b59731cbbe91c7cf9ed8` |

The script is unchanged. The first view requests 614,354 bytes: the page, stylesheet, script, font, icon and the History picture. With every picture the page weighs 6,249,996 bytes in seventeen files: the desktop picture adds 1,177,156 bytes and the turtle falls from 942,906 to 235,756. The largest response is now `omarchy-desktop.png`, under the 2 MiB that `smoke.py` allows.

## November 16, 2026 production deployment

The owner asked for the refreshed site to be published on November 16, 2026, and signed the upload tool in to Cloudflare for it. The files uploaded are `website/public/` of `main` at `86ed3d8f04bb901fade372182df91546574b06af`, from a clean checkout of that commit, after `node --check website/public/site.js` and `python3 website/check.py` passed there.

- **Deployment:** Wrangler 4.131.2, `pages deploy public --project-name gitturtle --branch main` with that commit's hash: 21 files, 15 uploaded and 6 already present, then `_headers`. Production deployment `cdbe8670-ab65-4aa2-8f29-42fa433dbc65`, `https://cdbe8670.gitturtle.pages.dev`, completed at 23:26 UTC.
- **Smoke check:** `python3 smoke.py` against `https://gitturtle.com` passed: ten HTTP requests and one verified TLS connection (the certificate expires on February 11, 2027; the homepage, the redirect to HTTPS, the custom 404, the stylesheet, script, font and screenshot with their headers and cache rules, and three revalidations answered 304). [The output](evidence/2026-11-16-production-smoke.txt) and [the manifest](evidence/2026-11-16-production.json) of the 22 uploaded files with their SHA-256 values are kept.
- **Live bytes:** the homepage served at the canonical domain and at the deployment's own address equals the committed `index.html` byte for byte (29,356 bytes) when fetched without a browser's `Accept` header; the stylesheet, the script, the History picture and the Omarchy desktop picture equal the uploaded files.
- **Rendered:** the live page was drawn in a headless Chromium at 1,440 and 380 pixels wide: the font, the hero picture, the measured figures and the tour's heading as in the reviewed frames.
- **Before it:** the no-script page was looked at whole (the hero, the figures, all six tour panels stacked with their captions, the themes), as the design review asked.

**One observation, not caused by the upload:** for a request that asks for HTML as a browser does, the canonical domain's response carries one more tag before `</body>`, Cloudflare's Web Analytics beacon (`static.cloudflareinsights.com/beacon.min.js`), added by the zone and not present in the uploaded file or at the `pages.dev` address. The site's own policy (`script-src 'self'`, `connect-src 'none'`) refuses that script, so it does not run and nothing is collected, but a browser's console records the refusal on every visit. The site's documents say it carries no analytics script. Whether to switch the zone's injection off, or to adopt analytics deliberately (which would change the policy and those documents), is the owner's decision.

**Resolved on November 16, 2026:** the owner switched the zone's Web Analytics automatic setup to Disable in the Cloudflare dashboard. At 00:42 UTC on November 17, two requests that ask for HTML as a browser does returned the canonical domain's homepage byte for byte equal to the committed `index.html` (29,356 bytes), with no `cloudflareinsights` or `beacon.min.js` in it. The site carries no analytics script, as its documents say, and a browser's console no longer records a refused script.

The page still says that no download is published; the lines marked `data-release` change with the first release.

## November 17, 2026 local preview of the product tour and guides

The preview served the static files over local HTTP. It covers the homepage, seven product guides, the documentation index, installation overview, three platform guides, performance, releases, support and legal notices.

| Check | Observed result |
| --- | --- |
| Chromium 157.0.8103.79, all 17 indexable pages | Twelve viewport widths from 320 to 1920 CSS pixels showed no horizontal overflow or overlapping header links. Each page had one h1 and the expected production canonical. Under the site's configured content security policy, the tested pages logged no errors and issued only same-origin requests. |
| Tour, navigation and installation | Left, Right, Home and End selected and focused the expected tabs, including wraparound. The visible panel decoded its screenshot. The Compare link opened the comparison section of its guide. The Stage fragment, Arch/Omarchy install path, custom 404 home link and reduced-motion scrolling worked. |
| JavaScript disabled | All three screenshots, captions and guide links were visible. The macOS install commands were readable after following the homepage and platform links. |
| Copy controls | With the clipboard stubbed in Chromium, a click copied the complete command block. A rejected request produced selectable-text instructions. |
| Automated accessibility | axe-core's WCAG 2.0 and 2.1 A/AA rules reported zero violations across all 17 pages at 390 and 1440 CSS pixels. |
| WebKit 26.5 on macOS | At 390 × 844 and 1440 × 900, the tour, guide navigation, macOS installation path and Home breadcrumb worked. History, Compare and Stage decoded as 1200-pixel WebPs at phone width and 2960-pixel PNGs at desktop width. Every full-size link returned the original PNG. |
| Static publication checks | Guide regeneration matched the published HTML. Each indexable URL was reachable from the homepage within two ordinary links. The sitemap included all 17 canonical URLs. GitHub anchors resolved to the repository root. |

The three narrow-screen tour images total 543,648 bytes, compared with 1,360,788 bytes for their full-size PNGs. The homepage requests the selected view first. Those figures measure transfer size.

These are local browser and static-file checks. They cover emulated phone viewports. Physical devices, assistive-technology sessions, hosted responses for this revision and search inclusion were outside this preview.

### Full-size screenshots

The ten screenshot links on the homepage and four guides use a native modal dialog. Chromium 157 and WebKit 27.2 at 1440 × 900 and 390 × 844 returned to the original screenshot, selected tour tab and exact starting scroll offset after dismissal. Escape, Close and the backdrop dismissed the viewer. Tab and Shift+Tab cycled its controls. Actual size showed the 2960-pixel-wide original and supported two-axis panning via keyboard and emulated touch. The same images opened directly with scripts disabled. The Chromium checks also exercised a failed download and recovery and found zero axe WCAG 2.0/2.1 A/AA violations in the open viewer.

### Search crawlers and link previews

All 17 preview URLs returned HTTP 200 with their canonical URL and content in the original HTML when requested locally with Googlebot, bingbot, DuckDuckBot, Slurp and OAI-SearchBot user agents. Each page supplies a distinct sharing title and description. Open Graph and X point to a 1200 × 630 PNG (295,959 bytes), and the centered square and 2:1 crops at 300 pixels wide preserve the wordmark, headline and entire app window. This checks the responses and artwork supplied to link unfurlers. Search inclusion, provider caching and how individual apps display a live share are external to the local preview.

## November 17, 2026 production deployment

[PR #213](https://github.com/FernandoX7/GitTurtle/pull/213) passed its 22 checks and squash-merged as `d72dfab5d6da84557ecf8a63612ec2751a0dc3ad`. The merged public directory matched the reviewed Git tree. Wrangler 4.131.2 deployed it from a clean checkout to the production branch of Cloudflare Pages project `gitturtle`. It uploaded 34 new files, reused 16 and applied the response headers. The [production deployment](https://3932cdbc.gitturtle.pages.dev) has ID `3932cdbc-a435-49ba-8729-e62ed7f39ca9`. The [manifest](evidence/2026-11-17-production.json) records the deployed revision and all 51 input files.

- **Public site.** The homepage, docs and installation indexes, Arch and Omarchy guide, social PNG, sitemap, stylesheet and script matched the release files on both the deployment hostname and gitturtle.com. The canonical domain passed the HTTPS redirect, certificate, custom 404, headers and cache checks. [Production smoke output](evidence/2026-11-17-production-smoke.txt)
- **Share previews.** Bluesky’s card extractor and Microlink fetched the ordinary homepage URL and returned the new title, full description and branded image. Bluesky’s image proxy served the same 295,959-byte, 1200 × 630 PNG as the release, verified by SHA-256.
- **Crawlers.** All 17 sitemap pages returned HTTP 200. The eight documentation routes and four installation routes were reachable from the homepage within two ordinary HTML links. Requests using Googlebot, bingbot, DuckDuckBot, Yahoo Slurp, OAI-SearchBot and Twitterbot user-agent strings received the public sitemap, pages and card. Canonical URLs and indexing directives were checked in the actual responses. Search engine inclusion and rankings are separate observations. [Production crawl results](evidence/2026-11-17-production-crawl.json)
- **Browser.** In Chromium 157 at widths of 1440 and 390 pixels, the Compare screenshot opened at its original resolution, zoomed and returned keyboard focus on dismissal. Following the diff guide and the macOS install path reached the expected pages. After font and stylesheet loading there was no horizontal overflow, console error, failed HTTP response or external origin in either journey.

## December 1, 2026 production deployment

All local website checks (`build_guides.py --check`, `test_check.py`, `check.py`, `visual_qa.py`, `test_visual_qa.py`, and `node --check` on `site.js` and `guide.js`) passed on clean `main` at `046a6b0ad579abc7fb7634c82c59f48af33b3488` (which carries the November 23 screenshot refresh and November 24 Pre-1.0 Polish Wave guide/benchmark refresh from `a4771859` unchanged under `website/`). Wrangler `4.131.2` Direct Upload published `website/public/` to Cloudflare Pages project `gitturtle` (`--branch main --commit-dirty=false`), uploading 29 new files, reusing 19, and applying `_headers`. The [production deployment](https://80e7d694.gitturtle.pages.dev) has ID `80e7d694-da8b-4a7e-848e-9dadf04281c2`. The [manifest](evidence/2026-12-01-production.json) records the deployed revision and all 49 input files.

- **Smoke & TLS.** `python3 smoke.py` passed 10/10 HTTP checks and verified TLS on both `https://80e7d694.gitturtle.pages.dev` (certificate valid through February 11, 2027, 00:21 UTC) and canonical `https://gitturtle.com` (certificate valid through February 11, 2027, 03:23 UTC): HTTP-to-HTTPS redirect with path/query intact, custom nested 404 with `noindex` and security headers, HSTS/CSP/framing/MIME headers, cache policies, and empty 304 ETag revalidation responses. [Production smoke output](evidence/2026-12-01-production-smoke.txt)
- **Byte-for-byte parity.** Every served file (47 routes plus custom 404 across both origins, 96/96 responses) matched `website/public/` byte for byte with zero mismatches, including the November 24 performance records `/performance/records/pre10-release-summary.txt` (2,764 bytes, sha256 `b38cec82…`) and `/performance/records/pre10-linear-history-pages.csv` (12,564 bytes, sha256 `1fbc4cb1…`).
- **Live browser.** Verified live at `https://gitturtle.com` at desktop (`1440 × 900`) and mobile (`390 × 844`) viewports with zero horizontal overflow, Manrope font and images loaded, interactive tour tab clicks and keyboard navigation (`ArrowRight`, `ArrowLeft`, `End`, `Home`), full-size screenshot dialog open and `Escape` focus restoration, updated routes (`/performance/#pre10-refresh`, `/docs/history-and-diffs/`, `/docs/worktrees-and-recovery/`, `/releases/`), zero console errors, zero failed network requests, and zero third-party origins.
- **Not exercised in this pass:** JavaScript-disabled rendering, emulated `prefers-reduced-motion`, 200% browser zoom, physical mobile hardware, and screen-reader speech output remain outside this deployment check.

## December 9, 2026 production deployment (`v0.1.4` macOS launch & Sparkle feed)

[PR #277](https://github.com/FernandoX7/GitTurtle/pull/277) passed CI (`48362251443`) and squash-merged to `main` at `61a91d1a4fccaa17fe756a3132e75001539583db`. From a clean `main` checkout, Wrangler `4.131.2` Direct Upload published `website/public/` to Cloudflare Pages project `gitturtle` (`--branch main --commit-dirty=false`), uploading 23 new files, reusing 27 (50 total), and applying `_headers` (including `! Content-Security-Policy` detach on `/updates/macos/notes/*`). The [production deployment](https://b71f3dcb.gitturtle.pages.dev) has ID `b71f3dcb-b8cc-47f2-902f-a59d5a80c956`.

- **Smoke & TLS.** `python3 website/smoke.py` passed 10/10 HTTP checks and verified TLS on both `https://b71f3dcb.gitturtle.pages.dev` (valid through February 11, 2027, 00:21 UTC) and canonical `https://gitturtle.com` (valid through February 11, 2027, 03:23 UTC): HTTP-to-HTTPS redirect with path/query intact, custom nested 404 with `noindex` and security headers, HSTS/CSP/framing/MIME headers, cache rules, and 304 ETag revalidations.
- **Live Sparkle update feed & downloads.**
  - `https://gitturtle.com/updates/macos/appcast.xml` returned HTTP `200`, `content-type: application/xml; charset=utf-8`, `cache-control: public, max-age=300, must-revalidate`, and exact SHA-256 `0e1bf49aab350d33a1127112146ffc8609d19cdbf2fc67b9107915168f67854a`.
  - `https://gitturtle.com/updates/macos/notes/0.1.4.html` redirected `308` → `/updates/macos/notes/0.1.4` → HTTP `200`, `content-type: text/html; charset=utf-8`, `cache-control: public, max-age=3600, must-revalidate`, single detached `content-security-policy: default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`, and exact SHA-256 `b1664a0d41b2e9b782a0884269b83361c2965cee88357d294e0d3ead2a1fde31`.
  - Live `appcast.xml` and notes HTML passed `scripts/release/update_feed.py verify-macos` against the downloaded live `v0.1.4` `.zip` and committed `scripts/release/updater-config.json`. Live `/`, `/install/macos/`, and `/releases/` served the `v0.1.4` notarized `.dmg` download link and SHA-256.
- **Live in-app updater smoke.** Launched the freshly downloaded live `v0.1.4` `.dmg` `GitTurtle.app`, answered Sparkle's initial automatic-check permission prompt (`Don’t Check`), relaunched, and clicked **`GitTurtle → Check for Updates…`**: Sparkle reached live `https://gitturtle.com/updates/macos/appcast.xml` cleanly and displayed **"You’re up to date! GitTurtle 0.1.4 is currently the newest version available."** (`SULastCheckTime = 2026-12-09 17:44:19 +0000`, `SUSendProfileInfo = 0`, zero errors; host `Application Support` and `defaults` restored byte-for-byte afterward).

## December 9, 2026 production deployment (Homebrew Cask install docs)

[PR #279](https://github.com/FernandoX7/GitTurtle/pull/279) passed `Quality` CI (`48387048565`) and squash-merged to `main` at `300ebfaa26a0f689606a6cd26d7298da5c779855`. From clean `main`, Wrangler `4.131.2` Direct Upload published `website/public/` to Cloudflare Pages project `gitturtle` (`--branch main --commit-dirty=false`), uploading 4 updated files (`index.html`, `install/index.html`, `install/macos/index.html`, `releases/index.html`), reusing 46 (50 total), and applying `_headers`. The [production deployment](https://b0b37218.gitturtle.pages.dev) has ID `b0b37218-ba2b-4bcd-ac43-5e3aaf225975`.

- **Smoke & TLS.** `python3 website/smoke.py` passed 10/10 HTTP checks and verified TLS on both `https://b0b37218.gitturtle.pages.dev` (valid through February 11, 2027, 00:21 UTC) and canonical `https://gitturtle.com` (valid through February 11, 2027, 03:23 UTC).
- **Live byte-for-byte parity & Homebrew livecheck.** Confirmed exact SHA-256 parity across `/`, `/install/`, `/install/macos/` (serving `brew install --cask fernandox7/tap/gitturtle` and `https://github.com/FernandoX7/homebrew-tap`), `/releases/`, and `/updates/macos/appcast.xml` (`0e1bf49aab35...`) on both origins; `brew livecheck --cask --verbose fernandox7/tap/gitturtle` confirmed `0.1.4,cb04839e3fba ==> 0.1.4,cb04839e3fba`.

## December 10, 2026 production deployment (`v0.1.5` unified macOS + Linux downloads & signed update feeds)

[PR #287](https://github.com/FernandoX7/GitTurtle/pull/287) passed `21/21` active CI checks and squash-merged to `main` at `a06110b0b2edf154b62987a009662d6a127ed23b`. From clean `main`, Wrangler `4.131.2` Direct Upload published `website/public/` to Cloudflare Pages project `gitturtle` (`--branch main --commit-dirty=false`), uploading `10` new/updated files (`index.html`, `install/index.html`, `install/macos/index.html`, `install/ubuntu/index.html`, `install/arch-omarchy/index.html`, `releases/index.html`, `updates/linux.json`, `updates/linux.json.minisig`, `updates/macos/appcast.xml`, `updates/macos/notes/0.1.5.html`), reusing `43` (`53` total), and applying `_headers`. The [production deployment](https://71a62d8b.gitturtle.pages.dev) has ID `71a62d8b-d900-47e5-baf5-347d709fd44d`.

- **Smoke & TLS.** `python3 website/smoke.py` passed `10/10` HTTP checks and verified TLS on both `https://71a62d8b.gitturtle.pages.dev` and canonical `https://gitturtle.com` (certificate valid through `2027-02-11 03:23 UTC`, `62.3` days remaining).
- **Live byte-for-byte parity & signed update feeds.**
  - `https://gitturtle.com/updates/linux.json`: HTTP `200`, `application/json; charset=utf-8`, `public, max-age=300, must-revalidate`, SHA-256 `98934f5de4db2efd0dc6c63b4ea8eb6b5a0c4de6a9d9021e6a3a21828b61c96a`.
  - `https://gitturtle.com/updates/linux.json.minisig`: HTTP `200`, `text/plain; charset=utf-8`, `public, max-age=300, must-revalidate`, SHA-256 `dfca88d45f347375fffbb6bba125cae64f0025aac972cd00eaf000ba3b84cab5`.
  - `https://gitturtle.com/updates/macos/appcast.xml`: HTTP `200`, `application/xml; charset=utf-8`, `public, max-age=300, must-revalidate`, SHA-256 `adf94cb3fcd8fc2e4b1ea4fb42cd55bde71a7e0ba3eeaeb37d05c0f84fa749bc`.
  - `https://gitturtle.com/updates/macos/notes/0.1.5.html` (`308` → `/updates/macos/notes/0.1.5` HTTP `200`, detached inline-style CSP, `max-age=3600`, SHA-256 `d83fa82abdd9dbdf670a47d7550ae431ff1976b2e944c829669904dc285edd76`) and `0.1.4.html` (`b1664a0d...`).
  - Exact SHA-256 parity across `/`, `/install/`, `/install/macos/`, `/install/ubuntu/`, `/install/arch-omarchy/`, and `/releases/`. Both `scripts/release/update_feed.py verify-linux` and `verify-macos` passed directly on the live-served bytes.
- **Live Linux updater smoke.** Freshly downloaded `v0.1.5` Linux `x86_64` `.tar.gz` (user-local) and `amd64` `.deb` (`/usr/bin/gitturtle`, Tier-5 `dpkg`) both reached live `https://gitturtle.com/updates/linux.json` + `.minisig` on Pop!_OS 26.04 COSMIC Wayland and reported `GitTurtle 0.1.5 is up to date.` with `0` stderr bytes ([docs/validation/2026-12.md](../docs/validation/2026-12.md)).

## December 11, 2026 — Signed static APT repository (`v0.1.5` bootstrap)

Deployed from clean commit `38b4ef7bc63cfe1afda4d3b98f04ad0d2c2e3b34` using Wrangler `4.131.2` (`public/apt/`, `public/_redirects`, `public/_headers`, and updated `/`, `/install/`, `/install/ubuntu/`, and `/releases/` pages).

- **Local static & cryptographic gates.** `python3 website/build_guides.py --check`, `python3 website/check.py` (including full `gpgv` verification of `public/apt/dists/stable/InRelease` against `updater-config.json` and 1:1 `_redirects` parity), `website/test_check.py` (`12/12`), `website/visual_qa.py` (`18 pages, 34 local HTTP resources, 6 WCAG contrast pairs`), and `website/test_visual_qa.py` (`8/8`) all passed.
- **Preview deployment (`1aa5d2bf-32f6-462b-a975-03a932fe214e`, `https://1aa5d2bf.gitturtle.pages.dev`).** `python3 website/smoke.py` passed (`10/10`); live preview headers confirmed `max-age=3600, must-revalidate` on `/apt/gitturtle-archive-keyring.asc`, `max-age=300, must-revalidate` on `InRelease`/`Packages`, `max-age=31536000, immutable` on `by-hash/SHA512/*`, and `HTTP/2 302` redirect to canonical GitHub Releases `.deb`.
- **Production deployment (`daa6f1a0-369e-42e5-a832-56e019b5be27`, `https://daa6f1a0.gitturtle.pages.dev` → `https://gitturtle.com`).**
  - `python3 website/smoke.py https://gitturtle.com` passed (`10/10`, TLS cert valid 61.6 days).
  - Live `https://gitturtle.com/apt/gitturtle-archive-keyring.asc` SHA-256 `b2a18996a7eb675bf7ed037dd1505031df9e83c331a2777ddb4244e71f2c6ed5` (Ed25519 offline primary `8F5DB561E91B75E63D6A1A092433FBEB2C72681E`, 2-year signing subkey `6485105630EFEE72625C463AACD60ECD4358AA77`).
  - Live `https://gitturtle.com/apt/dists/stable/InRelease` SHA-256 `a0e32fe08948630bf241da4415a938288809744e5de35999cdb8f33ef92b3765` matched local bytes; both `amd64` and `arm64` `/apt/pool/main/g/gitturtle/*.deb` paths returned exact `302` redirects to GitHub Releases `v0.1.5`.
  - **Live Pop!_OS 26.04 (`apt 3.2.2`):** Isolated `apt-get update --audit` against `https://gitturtle.com/apt` passed with 0 warnings/audit errors; `apt-get download gitturtle` fetched the 24.6 MB `v0.1.5` `amd64` `.deb` in 1 s (`89ea254aadfa8fc9a9a63cea6b2db43d0188ec6ca5aa2a221595b5bacbaafccf`).
  - **Live Ubuntu 24.04 Docker container (`apt 2.8.4`):** Clean end-to-end `curl` keyring + SHA-256 verify + `deb822` `/etc/apt/sources.list.d/gitturtle.sources` + `apt-get update && apt-get install -y --no-install-recommends gitturtle` installed `gitturtle 0.1.5` and ran `/usr/bin/gitturtle --build-info` (`3e5c0be4919864a9fa2f954968258ae2be8a0ec0`).
  - **Live upgrade rehearsal (disposable key):** End-to-end `0.1.5 → 0.1.6` `apt-get update && apt-get upgrade -y` verified with zero 404s (`by-hash/SHA512` hits), `302` redirect resolution, tampered `InRelease` (`BADSIG`), and tampered `.deb` (`Hash Sum mismatch`) refusal on both Pop!_OS 26.04 and Ubuntu 24.04 Docker.

## December 11, 2026 — Documentation revamp, copy cards & AI/SEO plumbing

Deployed from clean `main` commit `b34ec843da262e7bae501ee631007c32f3cd0fef` (containing `9355f358` website documentation revamp and `b34ec843` Playwright lazy-image QA fix) using Wrangler `4.131.2` Direct Upload (`29` uploaded, `46` reused, plus `_headers` and `_redirects`) to production deployment `ff066636-32d3-4b89-b2b8-a7250f408ce1` (`https://ff066636.gitturtle.pages.dev` → `https://gitturtle.com`).

- **Local static, Playwright & `axe-core` gates.** `python3 website/build_guides.py --check` (`18` static pages, `3` legal notices, `2` `llms*.txt` files), `python3 website/check.py`, `python3 website/test_check.py` (`16/16`), `python3 -m unittest website/test_visual_qa.py` (`9/9`), `node --check` on `guide.js` and `site.js`, and `python3 website/visual_qa.py --browser --axe-script …` (`20` pages, `40` local HTTP resources, `6` WCAG contrast pairs, `76` Chromium `160.0.8195.19` views across `19` routes × desktop `1440×900` & mobile `390×844` × light/dark with zero overflow, zero broken images, zero console/network errors, zero outbound requests, and zero serious/critical `axe-core` WCAG 2.0/2.1 A/AA violations) all passed. Interactive Chromium checks also verified `/install/` copy-button clipboard output and `.is-copied` status toggle, `/docs/previews-and-keyboard/` 3D GLB lightbox open/`Escape` dismissal, and no-JS mobile (`390×844`) readability.
- **Smoke & TLS.** `python3 website/smoke.py` passed `10/10` HTTP checks and verified TLS on both `https://ff066636.gitturtle.pages.dev` (valid through `2027-02-11 00:21 UTC`, `61.2` days) and canonical `https://gitturtle.com` (valid through `2027-02-11 03:23 UTC`, `61.4` days).
- **Live byte-for-byte parity & headers.** `26/26` live responses on `https://gitturtle.com` matched `website/public/` byte for byte: `/`, `/docs/`, `/docs/updates/`, `/docs/accessibility/`, `/docs/previews-and-keyboard/`, `/install/`, `/install/{macos,ubuntu,arch-omarchy}/`, `/releases/`, `/support/`, `/legal/`, `/robots.txt`, `/sitemap.xml`, `/guide.js`, `/guides.css`, all four newly promoted screenshots (`3d-glb-compare.png`, `pdf-compare.png`, `markdown.png`, `structured-data.png`), `/llms.txt` (`4,904` bytes, `sha256: 8521bcb4b2fa…`, `text/plain; charset=utf-8`, `public, max-age=3600, must-revalidate`), `/llms-full.txt` (`101,263` bytes, `sha256: 36a90346cfc1…`, `text/plain; charset=utf-8`, `public, max-age=3600, must-revalidate`), and unchanged `/updates/*` + `/apt/dists/stable/InRelease`.
- **Live browser.** Headless Chromium `160.0.8195.19` verified `https://gitturtle.com` at desktop (`1440×900`) and mobile (`390×844`) across `/`, `/install/`, `/docs/updates/`, `/docs/accessibility/`, and `/docs/previews-and-keyboard/` with zero horizontal overflow, all scrolled lazy screenshots decoded, working `/install/` copy card, zero console/page/network errors, and zero third-party requests. Physical mobile hardware and live screen-reader speech synthesis remain outside this automated deployment check.

## December 11, 2026 — Homepage redesign (Quick-Install Dock, 6-tab tour, 3D/PDF bento, accessibility strip & updates bento)

Deployed from clean `main` commit `ff1f0fdebe844de5a8e88944d35af9d24305f351` using Wrangler `4.131.2` Direct Upload (`23` uploaded, `52` reused, plus `_headers` and `_redirects`) to production deployment `9602f56a-4816-4168-aa6e-255df26dcd3a` (`https://9602f56a.gitturtle.pages.dev` → `https://gitturtle.com`).

- **Local static, Playwright & `axe-core` gates.** `python3 website/build_guides.py --check` (`18` static pages, `3` legal notices, `2` `llms*.txt` files), `python3 website/check.py`, `python3 website/test_check.py` (`17/17`), `python3 -m unittest website/test_visual_qa.py` (`9/9`), `node --check` on `site.js` and `guide.js`, `python3 scripts/check-docs-sync.py`, `python3 scripts/check-agent-guidance.py` (`204` files), `typos --format brief`, and `python3 website/visual_qa.py --browser-if-available --axe-script …` (`20` pages, `40` local HTTP resources, `6` WCAG contrast pairs, `76` Chromium `160.0.8195.19` views with `wcag2a`/`wcag2aa`/`wcag21a`/`wcag21aa` axe checks) all passed.
- **Smoke & TLS.** `python3 website/smoke.py` passed `10/10` HTTP checks and verified TLS on both `https://9602f56a.gitturtle.pages.dev` (valid through `2027-02-11 00:21 UTC`, `61.2` days) and canonical `https://gitturtle.com` (valid through `2027-02-11 03:23 UTC`, `61.3` days).
- **Live byte-for-byte parity & headers.** `20/20` live responses on `https://gitturtle.com` matched `website/public/` byte for byte: `/` (`33,396` bytes, `sha256: fb573990229e…`, `public, max-age=0, must-revalidate`), `/styles.css?v=7` (`28,362` bytes, `sha256: 6fb1f8e49cfd…`), `/site.js` (`13,906` bytes, `sha256: 9ad950a104d4…`), `/docs/`, `/docs/updates/`, `/docs/accessibility/`, `/docs/previews-and-keyboard/`, `/install/`, `/install/{macos,ubuntu,arch-omarchy}/`, `/releases/`, `/support/`, `/legal/`, `/llms.txt` (`4,904` bytes, `sha256: 8521bcb4b2fa…`, `public, max-age=3600, must-revalidate`), `/llms-full.txt` (`107,114` bytes, `sha256: 31d1dd051971…`, `public, max-age=3600, must-revalidate`), and unchanged `/updates/*` + `/apt/dists/stable/InRelease`.
- **Live browser.** Headless Chromium `160.0.8195.19` verified `https://gitturtle.com` at desktop (`1440×900`) and mobile (`390×844`) across `/`, `/install/`, `/docs/updates/`, `/docs/accessibility/`, and `/docs/previews-and-keyboard/` with zero horizontal overflow, all scrolled screenshots decoded, working Quick-Install Dock OS switching, macOS clipboard copy (`.is-copied` state and exact command payload), Ubuntu `Show all` / `Show less` toggle, 6-tab Product Tour switching, full-size lightbox PNG load and `Escape` dismissal, zero console/page/network errors, and zero third-party requests. Safari/WebKit, Firefox, physical mobile hardware, and live VoiceOver/Orca speech synthesis remain outside this automated deployment check.

## December 11, 2026 — Live local visual & responsive polish pass (`http://127.0.0.1:4173/`)

Interactive desktop (`1440×900`) and mobile (`390×844`) browser QA over local HTTP across `/`, `/install/`, `/install/macos/`, `/install/ubuntu/`, `/install/arch-omarchy/`, `/docs/updates/`, `/docs/accessibility/`, `/docs/previews-and-keyboard/`, `/releases/`, and `/support/` surfaced and verified fixes for layout-shift, mobile table-wrapping, focus-ring, and touch-target issues before production deployment:

- **Quick-Install Dock copy stability & mobile ergonomics.** Replaced text-swap sizing on `.dock-copy` with pure-CSS grid-stacked idle/copied states (strict CSP compliant, zero inline styles) so clicking `Copy` / `Copy APT setup` produces `✓ Copied` feedback with `0 px` width/height shift across all three OS tabs (`macOS`, `Ubuntu & Pop!_OS`, `Arch & Omarchy`) on both desktop (`92×32`, `139.77×32`, `92×32`) and mobile (`281×44`, `139.77×44`, `281×44`), clean shell payloads with zero stray `$ ` prefix, and a full-width `44 px` mobile copy control on `macOS` and `Arch & Omarchy` plus `44 px` Ubuntu `Show all` / `Show less`.
- **Product Tour, lightbox & language pills.** Stabilized enhanced `.tour-caption` heights across all six tabs (`116 px` desktop, `198 px` mobile; `0 px` delta across all six panels), rounded `.tour-panel` focus rings, verified `Full size` lightbox `Actual size` / `Fit to window` (`112 px` fixed width, `aria-pressed` state, `Escape` dismissal and focus restoration) on code, 3D, and PDF panels, and aligned all `.lang-pill` items (including `+15 more`) to a uniform `28 px` height.
- **Responsive guide tables, sidebar & mobile touch targets.** Added accessible horizontal scrolling (`role="region"`, descriptive `aria-label`, `tabindex="0"`, `overflow-x: auto`, `container-type: inline-size`, and sticky `100cqi`-capped captions) to `.guide-table` across all table-bearing guides so `/releases/`, `/docs/updates/`, `/install/`, `/docs/accessibility/`, `/docs/previews-and-keyboard/`, and `/performance/` read cleanly on `390×844` without mid-word breaks or page-level horizontal overflow. Upgraded mobile touch targets to `>= 44 px` across header navigation, dock tabs/actions, tour tabs, footer links, mobile sidebar links (with inset focus rings and zero left protrusion), and docs `.command-copy` buttons (`92×44`, `0 px` delta).
- **Social share card review.** Visually compared `website/share-card.html` against `website/public/assets/gitturtle-social.png` (`1200×630`, `sha256: 23794cb09a13…`): the existing PNG matches the exact current template, bundled Manrope font, refreshed `0cd37524` History capture, and redesigned hero headline/palette, so it was retained unchanged.
- **Pre-deploy gate & console/network checks.** Zero browser console errors, zero failed HTTP responses, and zero outbound external requests during live interactive QA. All local gates passed after the polish edits (`styles.css?v=8`, `guides.css?v=2`): `python3 website/build_guides.py --check` (`18` static pages, `3` legal notices, `2` `llms*.txt`), `python3 website/test_check.py` (`17/17`), `python3 website/check.py`, `python3 website/visual_qa.py --browser-if-available` (`20` pages, `40` local HTTP resources, `6` WCAG contrast pairs, `76` Chromium views), `python3 -m unittest website/test_visual_qa.py` (`9/9`), `node --check` on `site.js` and `guide.js`, `python3 scripts/check-docs-sync.py`, `python3 scripts/check-agent-guidance.py` (`204` files), and `typos --format brief`. Safari/WebKit, Firefox, physical mobile hardware, `axe-core` CLI pass, and live VoiceOver/Orca speech synthesis remain outside this local polish pass.
- **Production deployment & live verification.** Deployed from clean `main` commit `561c1e72644dddc39008346ff95277eed9cd2926` via Wrangler `4.131.2` Direct Upload (`23` uploaded, `52` reused, plus `_headers` and `_redirects`) to production deployment `9b6da783-6ac0-4a24-8706-ba926f927b97` (`https://9b6da783.gitturtle.pages.dev` → `https://gitturtle.com`):
  - `python3 website/smoke.py` passed `10/10` HTTP checks and verified TLS on both `https://9b6da783.gitturtle.pages.dev` (expires `2027-02-11 00:21 UTC`, `61.2` days) and `https://gitturtle.com` (expires `2027-02-11 03:23 UTC`, `61.3` days): HTTP-to-HTTPS permanent redirect with path/query intact, nested custom `404` with `noindex`, HSTS/CSP/framing/MIME headers, cache rules, and `304` ETag revalidations.
  - Live `curl -fsSI` confirmed HTTP `200`, `Content-Type`, and `Cache-Control` on `/robots.txt` (`text/plain; charset=utf-8`, `public, max-age=0, must-revalidate`), `/sitemap.xml` (`application/xml`, `public, max-age=0, must-revalidate`), `/llms.txt` (`text/plain; charset=utf-8`, `public, max-age=3600, must-revalidate`), and `/llms-full.txt` (`text/plain; charset=utf-8`, `public, max-age=3600, must-revalidate`).
  - Verified `27/27` live responses byte-for-byte against `website/public/` on `https://gitturtle.com` — including `/` (`34,425` B, `sha256: a8c4c7b9d011…`), `/styles.css?v=8` (`29,434` B, `sha256: ba5839381c7f…`), `/guides.css?v=2` (`9,097` B, `sha256: 4af4ca4091ec…`), `/site.js` (`14,572` B, `sha256: a2504d42a677…`), `/install/*`, `/docs/{updates,accessibility,previews-and-keyboard}/`, `/releases/`, `/support/`, `/performance/`, `/assets/gitturtle-social.png` (`328,598` B, `sha256: 23794cb09a13…`), signed `/updates/{macos/appcast.xml,macos/notes/0.1.5.html,linux.json,linux.json.minisig}`, and `/apt/{gitturtle-archive-keyring.asc,dists/stable/InRelease,dists/stable/main/binary-amd64/Packages}` — plus both `amd64` and `arm64` `/apt/pool/main/g/gitturtle/*.deb` `302` redirects to canonical GitHub Releases `v0.1.5`.
