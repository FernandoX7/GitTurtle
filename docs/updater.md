# In-App Auto-Updater Specification (Phase 5)

- **Status:** Design accepted ([ADR 0005](decisions/0005-in-app-auto-updater.md)); **live in production on both Apple Silicon macOS and Linux (`v0.1.5`, build `6`, `release.yml` `48607241832`)** with signed Sparkle `appcast.xml` + `notes/0.1.5.html` and signed Linux `linux.json` + `linux.json.minisig` served on `https://gitturtle.com/updates/` ([December 2026 log](validation/2026-12.md)).
- **Primary-source research:** [2026-12-05-in-app-auto-updater-research.md](development/2026-12-05-in-app-auto-updater-research.md)
- **Security authority:** [security-review.md](development/security-review.md#auto-update-security-invariants)

## 1. Scope and Platform Split

GitTurtle ships **one** coherent user experience across two platform-native backends:

| Platform / Target | Backend | Payload format | Self-update eligibility |
| --- | --- | --- | --- |
| macOS Apple Silicon (`aarch64-apple-darwin`, macOS `12.0+`) | **Sparkle `2.10.1`** (`Sparkle.framework`, bridged via `objc2 = "=0.6.4"`) | EdDSA-signed notarized `.zip` (`.delta` binary diffs from `v0.1.1+`; `.dmg` reserved for manual install & emergency key rotation) | Writable `.app` bundles and `/Applications` (via Sparkle launchd authorization). Read-only / translocated volumes fall back to clear guidance. |
| Linux (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) | Pure-Rust **`crates/updater`** (`#![forbid(unsafe_code)]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`) + **`minisign-verify 0.3.0`** | Minisign Ed25519-signed `.tar.gz` | Writable user-local installs (`~/.local/bin/gitturtle`). Package-managed installs (AUR/pacman, `.deb`/dpkg, Flatpak, Snap, Nix, system read-only paths) **notify only**. |

Intel macOS (`x86_64-apple-darwin`) and Windows are out of scope.

## 2. Policy Boundary, Consent, and UX Contract

### Passive-network amendment scope
Under the narrow amendment in `AGENTS.md` (owner-authorized 2026-12-05), **only** explicitly consented in-app update-feed checks against `https://gitturtle.com/updates/` — plus, **only** when the user separately enables the optional default-OFF silent install-on-quit setting, background downloads of signed update payloads from allowlisted GitHub Releases hosts (`github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com`) and signed macOS release notes under `gitturtle.com/updates/macos/notes/` — may initiate background network requests. Repository passive reads (`GIT_NO_LAZY_FETCH=1`, `GIT_OPTIONAL_LOCKS=0`), local filesystem/focus refresh, previews, GitHub collaboration, and all other network actions remain strictly explicit. Any further widening requires explicit owner authorization.

### Consent and default UX state machine
1. **Before consent (fresh install):** Zero background network requests occur. Automatic checks remain disabled until the user explicitly chooses **Check Automatically** in the consent prompt or enables the setting.
   - **macOS:** Leave `SUEnableAutomaticChecks` **unset** in `Info.plist` and `SUPromptUserOnFirstLaunch = false` (Sparkle prompts once on second launch so first launch is uninterrupted; manual checks work immediately).
   - **Linux:** Mirror the same second-launch non-blocking prompt backed by a dedicated `updater-state.json` store in `crates/prefs` (Section 2.1).
2. **Consented automatic checks:** Poll at most once every **24 hours** (`86400` s; minimum enforced clamp `3600` s). Never poll on window focus, repository open, or filesystem watcher events.
3. **Default update action (notify):** Show the available version, signed release notes/summary, and one-click **Install & Restart** (plus Skip / Remind Later). On package-managed Linux installs, show **Update Available** with the exact package-manager command and copy button instead of an install button.
4. **Optional silent install-on-quit:** Controlled by an explicit Settings toggle, **default OFF** (`SUAutomaticallyUpdate = false` on macOS; `auto_install_on_quit = false` on Linux). When enabled alongside automatic checks, eligible installs download and cryptographically verify in the background and install cleanly on the next normal quit (with `SUScheduledImpatientCheckInterval = 604800` s / 7 days on macOS if the app stays open continuously). On macOS startup (`SparkleBridge::try_load`), any stale `SUAutomaticallyUpdate = YES` persisted alongside `automaticallyChecksForUpdates = NO` is scrubbed to `NO` (leaving `SUEnableAutomaticChecks` untouched to preserve `unasked` consent).
5. **Manual check & menu ordering:**
   - macOS `GitTurtle` application menu (`crates/app/src/platform_polish.rs:617-629`): insert `Check for Updates…` **immediately after** `About GitTurtle`. `About GitTurtle` **must remain item index `0`** to preserve `platform_polish::tests::show_about_action_opens_about_dialog_and_macos_menu_exposes_it` (`platform_polish.rs:2905-2932`).
   - Settings (`Updates` section) on both macOS and Linux: **Check for Updates…** button, last-checked status, **Check for updates automatically (every 24 h)** toggle, **Download and install updates automatically on quit** toggle (hidden or disabled with explanation on package-managed Linux installs), and channel badge (`Stable`).
   - Command palette: register `Check for Updates…`.
   - Zero telemetry: `SUEnableSystemProfiling = false` (macOS), `sendsSystemProfile = NO` enforced in code, empty `feedParametersForUpdater:sendingSystemProfile:`, and a static generic `User-Agent` (`GitTurtle/<version>`) with **zero** hardware model, CPU, RAM, OS serial, locale, repository, or user identifiers in URLs, query strings, or headers.

### 2.1 Persisted updater state (`updater-state.json` in `crates/prefs`)
Store durable updater state in a **dedicated** `updater-state.json` file in the app data directory (following `recovery-drafts.json` at `crates/prefs/src/recovery_drafts.rs:92-94`), separate from `settings.json` (`STORE_VERSION = 6`, `crates/prefs/src/preferences.rs:40`), serialized through `shared_preferences_writer` (`crates/app/src/lib.rs:5173-5184`). Keeping it separate ensures:
- Stale `save_settings_at` snapshots (`preferences.rs:1300-1307`) cannot overwrite or lower `highest_seen_build`.
- Unrelated malformed user-authored sections (`project_names`, `project_library`, `custom_themes`) cannot block recording consent or advancing `highest_seen_build`.
- A missing file on first launch preserves read-only `Preferences::load_at_launch()` (`preferences.rs:1008-1035`). After the first interactive window settles, record `first_launch_recorded = true` via `shared_preferences_writer` so Linux reliably detects the **second launch** before showing the consent prompt.
- **Fail-closed recovery on malformed store:** Unlike `settings.json` default fallback, an unreadable or malformed `updater-state.json` is **preserved intact on disk** for user inspection/recovery and **never** silently resets `highest_seen_build` to `0`. Automatic background checks and self-updates are refused with a clear notice in Settings and the Software Updates modal (rendering the file path once via `File: <path>`, disabling the reset button while in flight, and surfacing any sanitized reset failure inline inside the corrupt-store notice without clearing fail-closed state) until the user repairs or resets the file.

Fields (`schema_version: 1`, unknown fields rejected on read, atomic temp-file + `fsync` + `rename` write):
- `first_launch_recorded: bool` (Linux second-launch detection; default `false`)
- `update_consent: "unasked" | "declined" | "allowed"` (Linux; default `"unasked"`)
- `auto_check_updates: bool` (Linux; default `false`)
- `auto_install_on_quit: bool` (Linux; default `false`)
- `highest_seen_build: u64` (**both platforms**; write-merged strictly with `max(stored, incoming)` and advanced **only** on clean startup of a newly running binary — Section 5)
- `last_checked_unix: Option<i64>` (Linux UI last-checked label)
- `skipped_build: Option<u64>` (Linux Skip action; cleared or bypassed on manual check)

On **macOS**, Sparkle's `NSUserDefaults` owns `SUEnableAutomaticChecks`, `SUAutomaticallyUpdate`, `SULastCheckTime`, and skipped version, while `updater-state.json` owns the monotonic `highest_seen_build` anti-rollback floor.

### Release channels
- `v0.1.0` ships **`stable` only**.
- On macOS, omit `<sparkle:channel>` on stable items (Sparkle's default channel); delegate `allowedChannelsForUpdater:` returns an empty `NSSet`. Reserve `<sparkle:channel>beta</sparkle:channel>` for a future opt-in channel.
- On Linux, `linux.json` carries `"channel": "stable"`; clients reject unknown or non-matching channels until opt-in `beta` is implemented.

## 3. Feed URLs, Hosting, and Schemas

Static feeds live under `website/public/updates/` and deploy to **Cloudflare Pages** (`gitturtle.com`, TLS 1.2+, Always Use HTTPS, HSTS `max-age=15552000`, Web Analytics disabled — see [website/OPERATIONS.md](../website/OPERATIONS.md)). Add matching `/updates/*` `Cache-Control` rules to `website/public/_headers` in Slice 4. Payload archives stay on **GitHub Releases** (`https://github.com/FernandoX7/GitTurtle/releases/download/v<VERSION>/...`).

| Resource | Canonical HTTPS URL | Cache header (`website/public/_headers`) |
| --- | --- | --- |
| macOS signed appcast | `https://gitturtle.com/updates/macos/appcast.xml` | `Cache-Control: public, max-age=300, must-revalidate` |
| macOS signed release notes | `https://gitturtle.com/updates/macos/notes/<VERSION>.html` | `Cache-Control: public, max-age=3600, must-revalidate` |
| Linux manifest | `https://gitturtle.com/updates/linux.json` | `Cache-Control: public, max-age=300, must-revalidate` |
| Linux manifest signature | `https://gitturtle.com/updates/linux.json.minisig` | `Cache-Control: public, max-age=300, must-revalidate` |
| Release payloads & `.minisig` | `https://github.com/FernandoX7/GitTurtle/releases/download/v<VERSION>/<ASSET>` | Immutable per tagged release |

### 3.1 macOS Signed Appcast (`appcast.xml`)
Sparkle `2.10.1` (`SPUExtractSignedFeed.m`) signs `appcast.xml` via `sign_update --ed-key-file -` by appending a trailing XML comment covering all preceding bytes verbatim. External HTML release notes are signed independently with `sparkle:edSignature` and `sparkle:length`. Because Sparkle renders verified release-notes HTML locally inside `WKWebView` (where Cloudflare HTTP headers may not apply), every notes HTML document **must** embed `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">` and pass a release validator rejecting `<script>`, `<iframe>`, `<form>`, `<meta http-equiv="refresh">`, and remote subresource URLs (`src=` / `url()`). This layout is directly compatible with Homebrew Cask `livecheck { strategy :sparkle }`.

```xml
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>GitTurtle Updates</title>
    <link>https://gitturtle.com</link>
    <description>Signed release feed for GitTurtle on Apple Silicon macOS.</description>
    <language>en</language>
    <!-- Reserved for Sparkle 2.11 stable SURequireFeedBundleIdentifier:
         <sparkle:bundleIdentifier>com.gitturtle.GitTurtle</sparkle:bundleIdentifier> -->
    <item>
      <title>GitTurtle 0.1.1</title>
      <pubDate>Tue, 15 Dec 2026 18:00:00 +0000</pubDate>
      <sparkle:version>2</sparkle:version>
      <sparkle:shortVersionString>0.1.1</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>12.0</sparkle:minimumSystemVersion>
      <sparkle:releaseNotesLink
        sparkle:edSignature="<base64-ed25519>"
        sparkle:length="1842">https://gitturtle.com/updates/macos/notes/0.1.1.html</sparkle:releaseNotesLink>
      <enclosure
        url="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-aarch64-apple-darwin-<SOURCE12>-notarized.zip"
        length="26429804"
        type="application/octet-stream"
        sparkle:edSignature="<base64-ed25519>" />
      <sparkle:deltas>
        <enclosure
          url="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-from-0.1.0-aarch64-apple-darwin.delta"
          sparkle:deltaFrom="1"
          sparkle:deltaFromSparkleExecutableSize="<bytes>"
          sparkle:deltaFromSparkleLocales="en,..."
          length="3145728"
          type="application/octet-stream"
          sparkle:edSignature="<base64-ed25519>" />
      </sparkle:deltas>
    </item>
  </channel>
</rss>
<!-- sparkle-signatures:
edSignature: <base64-ed25519>
length: <exact-byte-count-before-comment>
-->
```

**Post-append signing rule:** `scripts/release/workflow.py:557-563` currently appends a top-level `build-info.json` to the notarized `.zip` *after* `sign-macos.py` finishes. Sparkle's `sign_update` **must** run on the final published `.zip` *after* that step (and Slice 5 must verify Sparkle `2.10.1` + `generate_appcast` handle a sibling `build-info.json` cleanly, or emit an app-only Sparkle `.zip` if Sparkle warns on translocation/top-level entries).

**Delta policy:** Generate `.delta` patches starting with **`v0.1.1+`** against up to the **3 most recent** prior stable releases using Sparkle's `BinaryDelta` / `generate_appcast` (including `sparkle:deltaFromSparkleExecutableSize` and `sparkle:deltaFromSparkleLocales`). Keep the full notarized `.zip` as the top-level `<enclosure>` fallback. Any `.app` slice thinning (Section 6.2) must remain identical between the `.app` shipped to users and the `.app` inputs fed to `BinaryDelta`.

### 3.2 Linux Signed Manifest (`linux.json` + `linux.json.minisig`)
Strict JSON (`schema_version == 1`, `deny_unknown_fields` on all objects). Because `serde_json` permits duplicate object keys (last-wins) by default, `crates/updater` **must** use a recursive custom `serde::de::Visitor` (`MapAccess`) rejecting duplicate keys across the root object, `targets`, and each target entry. Signed offline as a **prehashed BLAKE2b minisign signature** (`minisign -S -H`, header prefix `ED`; reject legacy non-prehashed `Ed` signatures with `allow_legacy = false`).

```json
{
  "schema_version": 1,
  "application": "com.gitturtle.GitTurtle",
  "channel": "stable",
  "published_at": "2026-12-15T18:00:00Z",
  "version": "0.1.1",
  "build": 2,
  "source_revision": "<40-lowercase-hex-git-commit>",
  "release_notes_url": "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1",
  "summary": "Short plain-text release summary (<= 1024 bytes).",
  "targets": {
    "x86_64-unknown-linux-gnu": {
      "url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-<SOURCE12>-linux-x86_64-release.tar.gz",
      "signature_url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-<SOURCE12>-linux-x86_64-release.tar.gz.minisig",
      "size": 24117248,
      "sha256": "<64-lowercase-hex>"
    },
    "aarch64-unknown-linux-gnu": {
      "url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-<SOURCE12>-linux-aarch64-release.tar.gz",
      "signature_url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-<SOURCE12>-linux-aarch64-release.tar.gz.minisig",
      "size": 23592960,
      "sha256": "<64-lowercase-hex>"
    }
  }
}
```

*(Note: release archives built by `scripts/release/workflow.py:200-205,230` use `GitTurtle-<version>-<commit[:12]>-linux-<arch>-release.tar.gz`, whereas standalone local `scripts/package-linux.sh:38` defaults to `dist/gitturtle-linux-<arch>.tar.gz`.)*

**Text & field sanitization:**
- `summary`: UTF-8 `<= 1,024` bytes; reject C0 controls (`U+0000..=U+001F`), DEL (`U+007F`), C1 controls (`U+0080..=U+009F`), and Unicode bidirectional override/isolate/mark characters (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E`, `U+200F`, `U+061C`).
- `release_notes_url`: must equal the exact canonical string `https://github.com/FernandoX7/GitTurtle/releases/tag/v<version>` (never opened in a browser without passing this check).

**Canonical trusted comment binding (verified strictly *after* Ed25519 verification succeeds):**
- Always ignore `Signature::untrusted_comment()` (never parsed, logged, or displayed).
- Construct the exact expected single-space-delimited ASCII comment string from validated fields and require **exact byte equality** (`sig.trusted_comment().as_bytes() == expected.as_bytes()`), eliminating duplicate-key, extra-key, Unicode-whitespace, and control-character parser differentials:
  - `linux.json.minisig`: `app=com.gitturtle.GitTurtle kind=manifest channel=stable version=<X.Y.Z> build=<N> rev=<40-hex>`
  - `<archive>.tar.gz.minisig`: `app=com.gitturtle.GitTurtle kind=archive channel=stable target=<TRIPLE> version=<X.Y.Z> build=<N> rev=<40-hex> sha256=<64-hex> size=<BYTES>`
- Require `linux.json.minisig` and `<archive>.tar.gz.minisig` to verify under the **same `keynum`** within a single update attempt, and enforce distinct `keynum` values across `TRUSTED_PUBLIC_KEYS`.

## 4. Transport, Byte Caps, and Timeouts

| Artifact / Parameter | Cap / Limit | Enforced where |
| --- | --- | --- |
| Feed manifest (`appcast.xml` / `linux.json`) | `256 KiB` (`262,144` B) | Linux streaming transport reader (hard stop at cap + 1); macOS release validator (Sparkle parses `appcast.xml` inside `SPUDownloaderSession` before delegate callbacks) |
| Detached `.minisig` signature file | `4 KiB` (`4,096` B) | Linux streaming transport reader |
| HTTP response header dump (`-D`) | `32 KiB` (`32,768` B) | Linux transport reader |
| macOS external release notes HTML | `128 KiB` (`131,072` B) | Release validator (`sparkle:length`) |
| Delta patch (`.delta`) | `64 MiB` (`67,108,864` B) | macOS `shouldProceedWithUpdate:` (checked on **every** `item.deltaUpdates` entry and direct `item.isDeltaUpdate == YES` candidates, cross-checked against `didFinishLoadingAppcast:`) + release validator |
| Full update archive (`.zip` / `.tar.gz`) | `128 MiB` (`134,217,728` B) | Linux streaming downloader (exact match to signed `size <= 128 MiB`); macOS `shouldProceedWithUpdate:` checks `item.contentLength <= 128 MiB` (and validates the unique parent fallback `.zip` for delta candidates) |
| Expanded Linux archive total bytes | `512 MiB` (`536,870,912` B) | Linux streaming extractor |
| Expanded Linux archive entry count | `4,000` entries | Linux streaming extractor |
| Connect timeout | `15 s` | Linux `curl` `--connect-timeout 15`; macOS `NSURLRequest` |
| Manifest request total timeout | `30 s` | Linux `curl` `--max-time 30` |
| Payload download total timeout | `300 s` | Linux `curl` `--max-time 300`; macOS `willDownloadUpdate:withRequest:` sets `timeoutInterval = 300.0` |
| Maximum HTTP redirects | `3` hops | Linux Rust redirect loop (no `-L`); macOS handled internally by Sparkle `SPUDownloaderSession` under strict ATS |
| Maximum URL length | `4,096` bytes | Linux URL validator & redirect loop |
| Minimum TLS version | TLS `1.2` | ATS (macOS); `--tlsv1.2` (Linux); Cloudflare Pages (`1.2+`) |

### HTTPS-only and per-request-kind URL allowlists
Common URL rules (enforced across Linux feeds, payloads, redirects, and macOS initial URLs in `shouldProceedWithUpdate:`):
- Exact `https://` scheme only; total length `<= 4,096` bytes.
- Lowercase ASCII hostname only, no trailing dot, no IP literals, default port `443` only (reject non-443, empty `:`, or leading-zero `:0443` ports), **no** `userinfo@` in authority.
- Reject `#fragment`, backslash `\`, NUL/control bytes, `.` or `..` path segments, and case-insensitive percent-encoded `%2e`, `%2f`, `%5c`.

Separate allowlists by request kind (a feed request may never redirect to a payload host):
- **Feeds:** exact `https://gitturtle.com/updates/macos/appcast.xml`, `https://gitturtle.com/updates/linux.json`, or `https://gitturtle.com/updates/linux.json.minisig`; **zero** query parameters, **zero** cross-host redirects.
- **macOS release notes:** `https://gitturtle.com/updates/macos/notes/<X.Y.Z>.html`; zero query parameters.
- **Initial payload & `.minisig` URLs:** `https://github.com/FernandoX7/GitTurtle/releases/download/v<X.Y.Z>/<ASSET>` (single safe filename segment matching `^[A-Za-z0-9._-]+$`); zero query parameters.
- **Linux payload redirect targets (hops 1–3 only):** exact host `objects.githubusercontent.com` or `release-assets.githubusercontent.com` (absolute `https://` `Location` only; reject relative and scheme-relative `//` `Location` values; signed query tokens permitted solely on GitHub Releases CDN redirect targets).
- **Browser release-notes link (`release_notes_url`):** exact `https://github.com/FernandoX7/GitTurtle/releases/tag/v<X.Y.Z>`.

### Linux fixed-arg `curl` contract
Unlike `crates/github/src/transport.rs:642-652` (which uses `std::fs::metadata` and skips owner/mode checks for system paths), `crates/updater` checks `/usr/bin/curl` via `O_NOFOLLOW` directory walk and opening the regular-file leaf (`O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK`, never `O_PATH`) verifying `uid == 0` with `mode & 0o7022 == 0` and executable bits on the host (`in_flatpak == false`). Inside Flatpak (`in_flatpak == true`), UID `65534` (`nobody`) is permitted, and for `--user` Flatpak sandboxes `st_uid == euid` is additionally permitted on `/` (when `(mode & 0o022) == 0`) and on `/usr`, `/usr/bin`, and the opened regular-file leaf solely when `fstatvfs` confirms `StatVfsMountFlags::RDONLY` (still rejecting symlinks and `mode & 0o7022 != 0`). Host checks are never relaxed. `curl` is listed under `optdepends` (`packaging/aur/gitturtle-bin/PKGBUILD`) and `Recommends` (`scripts/package-deb.sh`).

Spawn with:
- **`env_clear()` + strict allowlist only:** `LC_ALL=C`, `TZ=UTC`, plus at most one normalized, validated `HTTPS_PROXY`/`https_proxy` (`https://` or `http://` scheme, no control/whitespace bytes, never logged or passed via CLI arguments) and validated `NO_PROXY`/`no_proxy`. Everything else (`LD_PRELOAD`, `LD_LIBRARY_PATH`, `LD_AUDIT`, `OPENSSL_*`, `SSLKEYLOGFILE`, `CURL_*`, `XDG_CONFIG_HOME`, `HOME`, `HOSTALIASES`, `HTTP_PROXY`, `ALL_PROXY`, `GITHUB_TOKEN`, `GH_TOKEN`, `NETRC`, `SSH_AUTH_SOCK`, etc.) is dropped.
- `stdin(Stdio::null())`, safe read-only `current_dir("/")` (or private staging dir), `CommandExt::process_group(0)` with full process-group kill on timeout/cancel.
- Exact argument list starting with `-q` (**must** be first arg to disable `~/.curlrc`): `-q`, `-g` (`--globoff`), `--proto`, `=https`, `--proto-redir`, `=https`, `--proto-default`, `https`, `--tlsv1.2`, `--no-netrc`, `--max-redirs`, `0`, `--path-as-is`, `--suppress-connect-headers`, `--silent`, `--show-error`, `--connect-timeout`, `15`, `--max-time`, `<30|300>`, `--user-agent`, `GitTurtle/<VERSION>`, `-D`, `<private-0600-header-path>`, optional `--proxy-tlsv1.2` (when `HTTPS_PROXY` is `https://`), `--`, `<URL>`. **Never** pass `-L`/`--location` or `--compressed` (stream bytes must match signed `size` verbatim).
- Parse the dumped header file (`<= 32 KiB`, skipping any `1xx` interim blocks). On `301`/`302`/`303`/`307`/`308`, reject duplicate `Location` headers, validate the single `Location` against the per-request-kind allowlist, and retry up to 3 hops. On terminal response, require exact HTTP `200` and read body bytes through a hard-capped reader (`cap + 1`) so an untruthful `Content-Length` cannot exceed the cap.
- If `/usr/bin/curl` is unavailable on a minimal system, fail closed with a clear message linking to `https://gitturtle.com` (`ureq 3.6.0`, `MIT OR Apache-2.0`, remains the documented fallback if zero external tools becomes necessary).

### macOS transport contract
- Strict default **App Transport Security (ATS)** — zero `NSAllowsArbitraryLoads` or domain HTTP exceptions, so every `NSURLSession` hop inside Sparkle requires HTTPS + TLS 1.2+.
- In `updater:didFinishLoadingAppcast:`, snapshot the top-level `SUAppcastItem` entries (`<= 256` items, `<= 64` deltas per item) so parent fallback enclosures remain available when Sparkle selects a delta update (`isDeltaUpdate == YES`).
- In `updater:shouldProceedWithUpdate:updateCheck:error:`, validate initial URLs (`item.fileURL`, every entry in `item.deltaUpdates`, `item.releaseNotesURL`, `item.infoURL`, and `item.fullReleaseNotesURL`) against the per-request-kind allowlists above, plus payload metadata caps (`<= 128 MiB` full, `<= 64 MiB` per delta — including when `item.isDeltaUpdate == YES` directly). For delta candidates, fail closed unless the unique matching non-delta parent item from `updater:didFinishLoadingAppcast:` declares that exact `(fileURL, contentLength)` delta and itself passes full validation. Return `NO` with populated `NSError` on any mismatch.
- In `updater:willDownloadUpdate:withRequest:` (returns `void`, cannot reject), set `timeoutInterval = 300.0` and static `User-Agent: GitTurtle/<VERSION>`. Note honestly: Sparkle's internal `SPUDownloaderSession` does not forward HTTP redirects to `SPUUpdaterDelegate`, so macOS relies on ATS + EdDSA verification across redirects rather than per-hop delegate filtering.
- Keep `SUEnableJavaScript = false` and default `SUAllowedURLSchemes` (`https` only).

## 5. Versioning and Anti-Rollback Rules

- **Display version (`CFBundleShortVersionString` / `linux.json` `version`):** Three-component SemVer `MAJOR.MINOR.PATCH` (`0.1.0`, `0.1.1`, …) matching `Cargo.toml` `workspace.package.version`.
- **Machine build number (`CFBundleVersion` / `sparkle:version` / `linux.json` `build`):** Strictly monotonic positive decimal integer (`1` for `0.1.0`, `2` for `0.1.1`, `3` for `0.2.0`, …), sourced from a single checked-in release metadata constant compiled into `build_info::BUILD_NUMBER` and emitted as an integer `"build"` field in `--build-info` JSON (`crates/app/src/build_info.rs:19-30`; update field count test at `build_info.rs:229` and `scripts/package-identity.py:161-181`). Decoupling `CFBundleVersion` from SemVer allows future hotfix or prerelease builds without custom Sparkle comparators (deprecated in Sparkle `2.7+`).
- **Required packaging update (Phase 5):** Update `scripts/package-macos.py` (plist write at lines `530-531` and assertion at lines `227-229`) and `scripts/release/sign-macos.py:219` to require `CFBundleShortVersionString == args.version` and `CFBundleVersion == str(args.build_number)` (`^[1-9][0-9]*$`). Also note `scripts/release/identity.py:360-361` forbids `-`/`+` version suffixes when `aarch64-apple-darwin` is promised, so macOS rehearsal builds use three-component numeric versions (e.g., `0.1.0` build `1` -> `0.1.1` build `2`) with disposable test keys.
- **Anti-rollback checks:**
  - **Candidate acceptance rule (unconditional on `stable`):** Accept an update **only if** `candidate.build > max(installed.build, highest_seen_build)` **and** `semver(candidate.version) > semver(installed.version)`.
  - **Post-startup `highest_seen_build` advancement (prevents lockout):** **Never** persist `candidate.build` prior to swap or inside `updaterWillRelaunchApplication:` / pre-exec Linux swap (a failed stage-2 swap or canceled `/Applications` admin prompt would otherwise lock the old binary out of retrying that build). Instead, advance `highest_seen_build = max(stored, installed.build)` **once on clean startup of the newly running binary** (and prune Linux `.gitturtle-prev-*` backups at that exact verified-startup boundary).
  - **Freshness / freeze-attack visibility:** On Linux, parse `build_unix_seconds` (`crates/app/src/build_info.rs:28`, emitted as a JSON **string**) and surface an informational staleness note in manual check details if `published_at` predates `build_unix_seconds`. Because neither static `appcast.xml` nor `linux.json` carries a short-lived expiry timestamp, a compromised CDN freezing the *current* version's signed manifest indefinitely is an explicit residual risk documented in Section 9 (mitigated only by manual release check or future short-lived re-signed timestamp metadata).
  - **Target and revision binding:** Linux requires exact match of `application == "com.gitturtle.GitTurtle"`, `channel == "stable"`, `target == installed.target`, and post-extraction `<staged-binary> --build-info` matching signed `version`, `build`, `source_revision` (40 lowercase hex), `target`, `source_tree == "clean"`, and `profile == "release"`.

## 6. macOS Sparkle `2.10.1` Integration Contract

### 6.1 Pinned dependency & notices
- Archive: `Sparkle-2.10.1.tar.xz` (`16,346,336` B, GitHub tag `2.10.1`, commit `ab7d71291238df6e0492143b120c9b696a35f603`).
- SHA-256: `1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27`.
- Add full upstream notices from `Sparkle/LICENSE` (MIT core, BSD-2-Clause `bsdiff 4.3` and `SUSignatureVerifier.m`, MIT Yuta Mori induced-sorting suffix-array helper `2010/08/07`, Zlib `orlp/ed25519`) to `THIRD_PARTY_NOTICES.md` and `website/public/legal/notices/third-party-notices.txt`.
- Link `Sparkle.framework` with `LC_RPATH = @executable_path/../Frameworks` (via `crates/app/build.rs` on `cfg(target_os = "macos")` for app-bundle builds; headless `cargo test` builds must keep running without launching Sparkle network timers).

### 6.2 Non-sandboxed Hardened Runtime layout & `XPCServices/` removal
GitTurtle ships with empty entitlements (`{}`) and Hardened Runtime (`-o runtime`, preserving Library Validation), **without** App Sandbox.
1. Do **not** set `SUEnableInstallerLauncherService` or `SUEnableDownloaderService` in `Info.plist`. Enabling `SUEnableInstallerLauncherService` without sandbox Mach-lookup entitlements causes `SPUInstallerDriver.m:386-424` to fail with `SUSparkleErrorDomain` code `4005` (`SUInstallationError`).
2. Strip unused XPC services when copying `Sparkle.framework` into `GitTurtle.app/Contents/Frameworks/Sparkle.framework` (officially supported upstream and eliminates historical `Installer.xpc`/`Downloader.xpc` vulnerability surface):
   - Remove `Sparkle.framework/Versions/B/XPCServices`
   - Remove `Sparkle.framework/XPCServices`
   - `sign-macos.py` must **reject** any bundle where `XPCServices` is present.
3. **Architecture slice handling (finalized):** Prebuilt `Sparkle-2.10.1.tar.xz` contains universal (`arm64` + `x86_64`) binaries (`ARCHS = $(ARCHS_STANDARD)`). Packaging thins all three Mach-O binaries strictly to `arm64` via `lipo -thin arm64` (saving ~`1.46 MiB` alongside `XPCServices/` removal) and verifies the exact pinned `arm64` byte sizes (`Sparkle`: `468,336` B, `Autoupdate`: `331,456` B, `Updater`: `159,504` B; enforced in `scripts/release/macos_bundle.py`). `sign-macos.py` checks `lipo -archs == ["arm64"]` on all four Mach-Os; feed identical thinned bundles to `BinaryDelta` so `sparkle:deltaFromSparkleExecutableSize` matches installed apps.

### 6.3 Required `Info.plist` keys
| Key | Type | Value | Rationale |
| --- | --- | --- | --- |
| `LSMinimumSystemVersion` | String | `12.0` | Required by Sparkle `2.10.1` / Xcode 27 (bumped from `11.0`; also update `minimum_deployment_target="12.0"` at `scripts/package-macos.py:574`). |
| `CFBundleShortVersionString` | String | `<X.Y.Z>` | Human-readable SemVer version. |
| `CFBundleVersion` | String | `<N>` | Strictly monotonic positive integer build number. |
| `SUFeedURL` | String | `https://gitturtle.com/updates/macos/appcast.xml` | Static Cloudflare Pages feed. |
| `SUPublicEDKey` | String | `<base64-32-byte-ed25519-pub>` | Compiled into signed bundle `Info.plist`. |
| `SUEnableAutomaticChecks` | *(omitted)* | *(unset)* | Keeps auto-checks OFF until user approves Sparkle's consent prompt. |
| `SUPromptUserOnFirstLaunch` | Boolean | `false` | Prompts on second launch (uninterrupted first run). |
| `SUScheduledCheckInterval` | Integer | `86400` | Check at most once every 24 hours. |
| `SUAutomaticallyUpdate` | Boolean | `false` | Silent download & install-on-quit defaults OFF. |
| `SUAllowsAutomaticUpdates` | Boolean | `true` | Exposes optional silent install-on-quit checkbox/toggle. |
| `SUScheduledImpatientCheckInterval` | Integer | `604800` | 7-day reminder if a downloaded install-on-quit waits too long. |
| `SUEnableSystemProfiling` | Boolean | `false` | Explicit zero telemetry; no hardware/OS query parameters. |
| `SUVerifyUpdateBeforeExtraction` | Boolean | `true` | Verify EdDSA before extracting `.zip`/`.delta` (Sparkle `2.7.3+`). |
| `SURequireSignedFeed` | Boolean | `true` | Verify EdDSA on `appcast.xml` and release notes (Sparkle `2.9+`). |
| `SUSignedFeedFailureExpirationInterval` | Integer | `1728000` | 20-day failsafe allowing emergency Developer ID `.dmg` rotation. |
| `SUShowReleaseNotes` | Boolean | `true` | Display signed static HTML release notes. |
| `SUEnableJavaScript` | Boolean | `false` | Disable JavaScript in release-notes WKWebView. |

### 6.4 Exact nested bundle, symlink allowlist, affected scripts, and inside-out `codesign` order
All five packaging/signing/CI scripts currently reject nested bundles, extra `0755` executables, and symlinks; Phase 5 replaces those blanket rejections with one shared **closed, exact allowlist** across:
- `scripts/package-macos.py`: `_chmod_nofollow` (`35-39`, explicitly skip symlinks), `normalize_bundle_modes` (`42-76`), `verify_bundle_modes` (`79-107`), `tree_digest` (`169-194`), `verify_bundle` (`205-237`; add `"Frameworks"` to `allowed`, update `CFBundleVersion` assertion at `227-229`), `inspect_zip` (`287-325`), plist keys (`530-531,551`), ad-hoc `codesign` (`560`), `minimum_deployment_target` (`574`).
- `scripts/release/sign-macos.py`: `validate_bundle` (`190-224`), `_chmod_nofollow` (`227-231`, skip symlinks), `normalize_bundle_modes` / `verify_bundle_modes` (`234-286`), `verify_archive_hygiene` (`289-333`), **`content_snapshot` (`336-340` — fix latent symlink-following bug by switching from `rglob`/`stat`/`is_file`/`digest` to `os.walk(..., followlinks=False)` + `lstat()` + `("symlink", os.readlink(path))`)**, and inside-out `codesign` (`841`).
- `scripts/release/build-dmg.py`: `app_snapshot` (`272-297`), `normalize_app_modes` (`300-327`), `verify_app_modes` (`330-354`).
- `scripts/ci/packages.py`: `extract` (`290-305`) and `verify_macos_zip` (`306-338`).
- `scripts/release/workflow.py`: `receipt` (`260-277`), `app_snapshot` (`375-389`), `verify_restored_modes` (`392-420`), `assemble` (`644-657`, adding `.minisig`/`.delta` outputs), and post-`build-info.json` signing (`557-563`).
- `scripts/release/identity.py`: add `"crates/updater": "gitturtle-updater"` to `MEMBERS` (`36-44`) in Slice 3.

Closed allowlist (all paths relative to `GitTurtle.app/`; reject every other nested bundle, Mach-O, executable bit, absolute symlink, or symlink containing `..`):
- **Allowed nested bundle directories:**
  - `Contents/Frameworks/Sparkle.framework`
  - `Contents/Frameworks/Sparkle.framework/Versions/B/Updater.app`
- **Allowed executable / Mach-O files (mode `0755`):**
  - `Contents/MacOS/gitturtle`
  - `Contents/Frameworks/Sparkle.framework/Versions/B/Sparkle`
  - `Contents/Frameworks/Sparkle.framework/Versions/B/Autoupdate`
  - `Contents/Frameworks/Sparkle.framework/Versions/B/Updater.app/Contents/MacOS/Updater`
- **Allowed relative symlinks (exact `(path, target)` pairs):**
  - `Contents/Frameworks/Sparkle.framework/Versions/Current` -> `B`
  - `Contents/Frameworks/Sparkle.framework/Sparkle` -> `Versions/Current/Sparkle`
  - `Contents/Frameworks/Sparkle.framework/Resources` -> `Versions/Current/Resources`
  - `Contents/Frameworks/Sparkle.framework/Autoupdate` -> `Versions/Current/Autoupdate`
  - `Contents/Frameworks/Sparkle.framework/Updater.app` -> `Versions/Current/Updater.app`
  - On disk: verify via `lstat` + `os.readlink` without following; never invoke `chmod` on a symlink.
  - Inside ZIP archives (`inspect_zip`, `verify_archive_hygiene`, `verify_macos_zip`): read each symlink entry's stored payload bytes (`zipped.read(entry)`) and require **exact** equality with the allowlisted UTF-8 relative target string (blocking crafted symlink payloads pointing outside the bundle).
  - *(Verify exact symlink list and strip development `Headers`/`Modules`/`PrivateHeaders` against extracted `Sparkle-2.10.1.tar.xz` in Slice 1.)*
- **All other regular files:** mode `0644`, no Mach-O magic, no `07000` special bits. All directories: mode `0755`.

**Inside-out `codesign` order (NEVER use `--deep` when signing):**
1. `codesign --force --sign <ID> --keychain <KC> --timestamp --options runtime --entitlements empty.plist --identifier org.sparkle-project.Sparkle.Autoupdate Contents/Frameworks/Sparkle.framework/Versions/B/Autoupdate` *(explicit `--identifier` because bare Mach-O `Autoupdate` has no `Info.plist`)*
2. `codesign --force --sign <ID> --keychain <KC> --timestamp --options runtime --entitlements empty.plist Contents/Frameworks/Sparkle.framework/Versions/B/Updater.app/Contents/MacOS/Updater`
3. `codesign --force --sign <ID> --keychain <KC> --timestamp --options runtime --entitlements empty.plist Contents/Frameworks/Sparkle.framework/Versions/B/Updater.app`
4. `codesign --force --sign <ID> --keychain <KC> --timestamp --options runtime --entitlements empty.plist Contents/Frameworks/Sparkle.framework`
5. `codesign --force --sign <ID> --keychain <KC> --timestamp --options runtime --entitlements empty.plist GitTurtle.app`

**Post-sign verification:** Run `codesign --verify --deep --strict --verbose=2 GitTurtle.app` **and** run individual `codesign --verify --strict` + `codesign --display --verbose=4` inspecting expected `Identifier`, matching `TeamIdentifier`, `Authority`, `Timestamp`, `flags=...runtime`, and empty entitlements `{}` on `GitTurtle.app`, `Sparkle.framework`, `Autoupdate`, and `Updater.app` so no helper retains Sparkle's upstream ad-hoc signature (which triggers error `4005`).

### 6.5 `SPUUpdaterDelegate` and `UpdateShutdownGate` Write-Draining Contract
Because Sparkle sets `_postponedOnce = YES` in `SPUInstallerDriver.m` and invokes `updater:shouldPostponeRelaunchForUpdate:untilInvokingBlock:` **at most once** per install attempt, and because GPUI allows only a **200 ms** `applicationWillTerminate:` grace (`crates/app/docs/writes-and-persistence.md:45`), GitTurtle coordinates termination via a **process-wide `UpdateShutdownGate`** (`Open | Draining`):

- **Executor scoping & production tracking:** `SerialExecutor::drain()`/`drain_within()` (`crates/app/src/operations.rs:288-320`) are `#[cfg(test)]`-only, and queuing a barrier on a full `sync_channel(8)` (`operations.rs:201`) fails with `Busy`. Add a production `active + queued` counter + `Condvar`/async wakeup to `SerialExecutor` without consuming a channel slot. Register all repository operation write executors (`crates/app/src/lib.rs:1086`) in a process-wide weak/strong registry (so accepted writes surviving a closed window are still awaited). Enforce `UpdateShutdownGate::Draining` **inside** `SerialExecutor::submit` / `submit_controlled` for write executors only — **keep `shared_preferences_writer` (`lib.rs:5173-5184`) open** so drafts, sessions, activity, and geometry can flush during drain.
- **Complete, non-destructive draft flush:** Before completing drain, flush every un-queued debounce timer and `REFUSED_SAVE_RETRY`-pending `CoalescingSaver` job (`writes-and-persistence.md:53`) across: repository tab sessions (`repository_tabs.rs:2992,3036`), commit drafts (`commit_drafts.rs`), recovery drafts (`recovery_drafts.rs`), GitHub PR creation/review drafts (`draft_to_save`) and reply drafts (`reply_snapshot`, `github_view.rs:3585-3617`), `activity` (`lib.rs:5554`), and `window_geometry` (`lib.rs:1242`). Use **non-destructive** flush helpers while restart can still abort — do **not** flip destructive `closing = true` (`repository_tabs.rs:2989`) or `closed = true` (`github_view.rs:3600`) until termination is irreversible.
- **Required `vendor/gpui-pre-macos` patch:** `GPUIApplicationDelegate` (`vendor/gpui-pre-macos/src/platform.rs:75-160`) registers `applicationWillTerminate:` (`line 91`) and does **not** currently implement `applicationShouldTerminate:`. Slice 2 adds a minimal tracked patch to `vendor/gpui-pre-macos` (per `vendor/AGENTS.md`) exposing an `applicationShouldTerminate:` callback that returns `NSTerminateLater` while `UpdateShutdownGate` drains `SerialExecutor` + drafts, then invokes `replyToApplicationShouldTerminate:YES` (covering Dock quit, AppleEvents, and Sparkle install-on-quit).

| `SPUUpdaterDelegate` selector | Required GitTurtle behavior |
| --- | --- |
| `updater:mayPerformUpdateCheck:error:` | Allow explicit user checks (`SPUUpdateCheckUpdates`) unless already `Draining`. For background checks, require explicit consent, non-test/non-headless mode, healthy `updater-state.json`, and `UpdateShutdownGate::Open`. |
| `allowedChannelsForUpdater:` | Return empty `NSSet` (`stable` default channel only at `v0.1.0`). |
| `feedURLStringForUpdater:` | Pin `https://gitturtle.com/updates/macos/appcast.xml` (`MACOS_FEED_URL`) in code (paired with `clearFeedURLFromUserDefaults` and `Info.plist` validation) so `NSUserDefaults` / `-SUFeedURL` arguments cannot redirect feed requests. |
| `feedParametersForUpdater:sendingSystemProfile:` | Return empty `NSArray` (zero query parameters). |
| `allowedSystemProfileKeysForUpdater:` | Return empty `NSArray` (belt-and-suspenders zero telemetry alongside `sendsSystemProfile = NO`). |
| `updater:didFinishLoadingAppcast:` | Snapshot top-level `SUAppcastItem` entries (bounded at `256` items / `64` deltas per item; cleared on cycle start/end/abort) so delta candidates can cross-check their unique parent fallback `.zip` enclosure. |
| `updater:shouldProceedWithUpdate:updateCheck:error:` | Enforce Section 4 allowlists on `item.fileURL`, **every** entry in `item.deltaUpdates`, `item.releaseNotesURL`, `item.infoURL`, and `item.fullReleaseNotesURL`; enforce `<= 128 MiB` full / `<= 64 MiB` per delta (including direct `isDeltaUpdate == YES` items); for delta items, also require and fully validate the unique matching parent item from `updater:didFinishLoadingAppcast:`; enforce positive integer `sparkle:version > max(installed.build, highest_seen_build)` and `semver > installed.version`. Return `NO` + `NSError` on failure. |
| `updater:willDownloadUpdate:withRequest:` | Returns `void` (cannot reject). Set `timeoutInterval = 300.0` and static `User-Agent: GitTurtle/<VERSION>`. |
| `updater:shouldPostponeRelaunchForUpdate:untilInvokingBlock:` | **Unconditionally latch `UpdateShutdownGate::Draining` on entry** (even if currently idle, eliminating the race between returning `NO` and `NSApp terminate:`). Refuse new writes across all existing and newly opened windows (`"Finishing active work before restarting to update…"`). Trigger non-destructive flush of all debounce timers and `REFUSED_SAVE_RETRY` savers. If everything is already idle and flushed, return `NO`. Otherwise clone `installHandler`, return `YES`, await all registered `SerialExecutor` active+queued counters reaching `0` plus all accepted flush completions off the UI thread, and dispatch `installHandler()` on the main queue. |
| `updaterShouldRelaunchApplication:` | Controls post-install relaunch (and aborts before Stage 2 in `installWithToolAndRelaunch:`). Verify Sparkle's exact postpone-cancel/abort behavior in Slice 2/5; if user cancels a postponed restart, return `NO` when safe and reset `UpdateShutdownGate` to `Open`. |
| `updater:didAbortWithError:` / `didFinishUpdateCycleForUpdateCheck:error:` | Reset `UpdateShutdownGate` `Draining -> Open` if an update attempt aborts or finishes without terminating, preventing permanent write lockout. |
| `updaterWillRelaunchApplication:` | Assert `UpdateShutdownGate::Draining`. Do **not** persist `highest_seen_build` here (Section 5). |
| `updater:willInstallUpdateOnQuit:immediateInstallationBlock:` | Record "Update ready to install on quit" status in Settings/menu and return `NO` so Sparkle's normal install-on-quit scheduler runs. On user `Quit` (`Cmd+Q` / menu wired at `crates/app/src/lib.rs:5617`), `quit_if_idle(cx)` (`lib.rs:5960`) currently checks `any_window_operation_busy(cx)` (`platform_polish.rs:628`); extend quit handling and the `vendor/gpui-pre-macos` `applicationShouldTerminate:` hook to drain both active writes and pending drafts before termination. |

## 7. Linux `crates/updater` Technical Contract

Workspace member `crates/updater` (`package.name = "gitturtle-updater"`): `#![forbid(unsafe_code)]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`, **zero `gpui*` dependencies**, and **zero dependency on `crates/app`** (`crates/app` passes an `InstalledIdentity` struct carrying `version`, `build`, `source_revision`, `target`, `build_unix_seconds`). Add `../updater/src` and `../updater/Cargo.toml` to `crates/app/build.rs`'s watch list and register `crates/updater` in `scripts/release/identity.py:MEMBERS`.

Verification uses `minisign-verify = "=0.3.0"` (`MIT`, zero transitive deps) with `allow_legacy = false`. For `.tar.gz` extraction, `Cargo.lock` already pins `flate2` (`1.1.10`) with no `tar` crate — Slice 3 either adds a vetted permissive `tar` crate or implements a small bounded pure-Rust ustar reader.

### 7.1 Package-manager detection matrix
Read canonical running executable bytes via `/proc/self/exe` (`rustix::fs::readlinkat`, keeping byte-safe `OsStr` handling; refuse self-update if suffix ends with ` (deleted)`). Before running `pacman` or `dpkg-query`, verify `/usr/bin/pacman` / `/usr/bin/dpkg-query` is a root-owned, non-`0o022` regular file (`lstat`); spawn with `env_clear()` + `LC_ALL=C`, `stdin(Stdio::null())`, `--` before the path, `stdout + stderr <= 4 KiB`, and `CommandExt::process_group(0)` kill on a `2 s` timeout.

| Priority | Signal | Classification | Action on update available |
| --- | --- | --- | --- |
| 1 | `/.flatpak-info` exists, or non-empty `FLATPAK_ID`, or exe under `/app/` | Flatpak (`com.gitturtle.GitTurtle`) | Notify only: `flatpak update com.gitturtle.GitTurtle` |
| 2 | Non-empty `SNAP` env or exe under `/snap/` | Snap | Notify only: update via Snap |
| 3 | Exe under `/nix/store/` | Nix | Notify only: update via Nix / flake |
| 4 | `/usr/bin/pacman -Qoq -- <exe>` returns any valid package name (`^[a-z0-9@._+-]+$`, covering `gitturtle-bin`, `gitturtle`, `gitturtle-git`, etc.) | Arch / Omarchy (`pacman` / AUR) | Notify only: update via AUR helper (e.g. `paru -Syu` / `yay -Syu`) |
| 5 | `/usr/bin/dpkg-query -S -- <escaped-exe>` (escaping `*`, `?`, `[`, `]` and `\` glob chars) returns `<pkg>[:<arch>]: <path>` where `<pkg>` matches `^[a-z0-9@._+-]+$`, paired with a bounded root-owned `O_NOFOLLOW` scan of `/etc/apt/sources.list.d/*.{sources,list}` and `/etc/apt/sources.list` for an active `https://gitturtle.com/apt` URI | Debian / Ubuntu (`.deb`) | Notify only: `sudo apt update && sudo apt upgrade` when GitTurtle's APT repo is configured, or APT setup / GitHub Releases `.deb` guidance otherwise |
| 6 | Exe under `/usr/`, `/opt/`, `/bin/`, `/sbin/`, `/lib/`, **or** `euid == 0`, **or** `getuid() != geteuid()` / `getgid() != getegid()`, **or** parent dir not owned by `geteuid()` or not writable | System / privileged / read-only install | Notify only: direct user to release page or system administrator |
| 7 | Exe matches `~/.local/bin/gitturtle` (`scripts/install-linux.py:357`), regular file owned by `geteuid()` with `mode & 0o7022 == 0`, `$HOME`, `~/.local`, and `~/.local/bin` owned by `geteuid()` passing the `O_NOFOLLOW` confinement/UPG/ACL policy (ancestors above `$HOME` root- or `euid`-owned, non-`0o022`), `fstatvfs` lacks `ST_RDONLY \| ST_NOEXEC`, and `(st_dev, st_ino)` matches `/proc/self/exe` | Eligible user-local install | Allow one-click **Install & Restart** (and optional install-on-quit) |
| 8 | Any other path (e.g. `target/debug/gitturtle`, dev checkout, AppImage, symlinked target outside `~/.local/bin`) | Custom / development binary | Notify only: never self-modify arbitrary paths |

Never invoke `sudo`, `pkexec`, `doas`, or a package manager to install updates automatically.

### 7.2 `O_NOFOLLOW` staging, verification, atomic swap, and rollback
1. **Path walk & inode lock:** Walk from `/` through every ancestor of `$HOME`, then `.local`, then `bin` via `openat(..., O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)` (`rustix`). Verify ancestors above `$HOME` are `root`- or `euid`-owned with `mode & 0o022 == 0` (root ancestors always require `mode & 0o022 == 0`), and `$HOME`, `.local`, `bin` are `euid`-owned. Reject symlinks at any segment. Propagate `confined_to_euid: bool` along `walk_dir_nofollow` and `open_or_create_xdg_root` (stored as `xdg_root_confined` on `StagedUpdate` and `AppliedSwap` so both swap and rollback honor it): once an `euid`-owned ancestor has `(mode & 0o077) == 0` (`0700`, e.g. `~/.local/share`) or `(mode & 0o007) == 0` with a proven strict single-user private group and no extended POSIX ACL (`fgetxattr_query("system.posix_acl_access")`), `euid`-owned non-symlink child directories beneath it are permitted (for example `~/.local/share/icons` `0777` or `~/.local/share/gitturtle` `0775`). Outside a confined ancestor, world-write (`0o002`) is always rejected and `0o020` (`0775`) on `euid`-owned directories is permitted solely when bounded `O_NOFOLLOW` root-owned regular-file reads of `/etc/nsswitch.conf` (local-only `passwd`/`group`/`initgroups`), `/etc/passwd`, and `/etc/group` prove a strict single-user private group with no extended POSIX ACL. Verify `fstat` `(st_dev, st_ino)` and `(mode & 0o7022) == 0` of `openat(bin_dir_fd, "gitturtle", O_RDONLY | O_NOFOLLOW | O_CLOEXEC)` matches `stat("/proc/self/exe")`. Acquire a non-blocking exclusive **`flock`** on `0600` `O_NOFOLLOW` lockfile `.gitturtle-update.lock` inside `bin_dir_fd` so concurrent instances cannot race updates or backup cleanup.
2. **Private staging dir (same filesystem):** Create `.gitturtle-update-<16-hex-rand>` inside `bin_dir_fd` with mode `0700` via `mkdirat` (guarantees same-mount atomic `renameat`; fail closed on `EXDEV`).
3. **Manifest verification first:** Fetch `linux.json` (`<= 256 KiB`) and `linux.json.minisig` (`<= 4 KiB`). Verify Ed25519 signature (`allow_legacy = false`) against compiled-in `TRUSTED_PUBLIC_KEYS` first; record matched `keynum`; then verify exact canonical trusted-comment byte equality (Section 3.2). Parse JSON with duplicate-key rejection (`schema_version == 1`). Enforce anti-rollback (`build > max(installed.build, highest_seen_build)` and `semver > installed.version`).
4. **Archive streaming verification:** Download `<archive>.tar.gz.minisig` (`<= 4 KiB`) and stream `<archive>.tar.gz` into a `0600` regular file fd created with `O_CREAT | O_EXCL | O_NOFOLLOW` inside the staging dir, rejecting if bytes differ from manifest `size` or exceed `128 MiB`. Verify `SHA-256 == manifest.sha256` **and** `<archive>.tar.gz.minisig` via `PublicKey::verify_stream` (`allow_legacy = false`, same `keynum` as manifest) followed by exact canonical trusted-comment byte equality. Keep the **verified file descriptor open** and rewind it (`lseek(0)`) for extraction — never reopen the archive by path.
5. **Safe extraction (`<bundle_stem>/` layout):** `scripts/package-linux.sh:197` archives under a single top-level directory (`GitTurtle-<version>-<rev12>-linux-<arch>-release/...`). Enforce bounded limits (`<= 512 MiB` expanded, `<= 4,000` entries). Reject missing/mismatched top-level dir, PAX global/path overrides, GNU sparse entries, absolute paths, `..`, NUL bytes, backslashes, duplicate/case-colliding names, symlinks, hardlinks, FIFOs, devices, setuid/setgid/sticky bits (`0o7000`), and execute bits on any file except `<bundle_stem>/bin/gitturtle`. Extract allowlisted runtime members (`bin/gitturtle`, `build-info.json`, `README.md`, `licenses/**`, `icons/**`; note no `.desktop` file lives inside the tarball — `install-linux.py:361-370` generates it). Explicitly skip non-runtime bundle helpers (`install.py`, `package_identity.py`, `SHA256SUMS`); reject any unknown member.
6. **ELF & binary identity probe:** Verify staged `bin/gitturtle` is a regular file (`nlink == 1`), chmod `0755`, inspect ELF header (`EI_CLASS = ELFCLASS64`, `EI_DATA = ELFDATA2LSB`, `e_type` executable/PIE, `e_machine` matching `EM_X86_64` or `EM_AARCH64`, valid `PT_INTERP`, and absent `DT_RPATH`/`DT_RUNPATH` matching `scripts/package-linux.sh:119,161`). Run `<staged>/bin/gitturtle --build-info` with `env_clear()`, `stdin(Stdio::null())`, `stdout + stderr <= 16 KiB` total cap, `5 s` timeout, and `CommandExt::process_group(0)` kill. Assert `application == "GitTurtle"`, `version`, **`build`**, `source_revision`, `target`, `source_tree == "clean"`, and `profile == "release"` match the signed manifest verbatim.
7. **Drain, flush, and stop confined helpers:** Latch `UpdateShutdownGate::Draining` (blocking new `SerialExecutor` writes **and** new Linux helper spawns across all windows — apply on every quit path including last-window close when install-on-quit is staged). Wait for all registered `SerialExecutor` write counters to reach `0`, flush all pending/debounced/`REFUSED_SAVE_RETRY` savers, and shut down active confined seccomp helpers (`pdf_helper`, `image_helper`, and **`mesh_helper`** at `crates/app/src/mesh_helper.rs`), checking the boolean returned by `stop_confined_helpers_within(5 s)`: on restart-install timeout (`false`), discard the non-quit staged update, reopen the drain gate, and surface an error instead of swapping under a live helper; on graceful quit timeout (`false`), skip any staged install-on-quit swap (awaiting staging cleanup) and still exit cleanly.
8. **Transactional atomic swap with rollback:**
   - Resolve `$XDG_DATA_HOME` strictly matching `scripts/install-linux.py:59-63` (validated absolute path, default `$HOME/.local/share`, walked with `O_NOFOLLOW`). Stage updated `build-info.json`, `README.md`, `licenses/**`, and `icons/**` inside a **same-filesystem `0700` staging directory** under `$XDG_DATA_HOME/gitturtle/` (avoiding `EXDEV` when `$XDG_DATA_HOME` and `~/.local/bin` sit on different mounts).
   - Recheck `(st_dev, st_ino)` and regular-file mode of `bin_dir_fd/"gitturtle"` via `fstatat(..., AT_SYMLINK_NOFOLLOW)`.
   - Create unique backup `bin_dir_fd/".gitturtle-prev-<installed-build>-<8-hex>"` via `linkat` with explicit **`flags = 0`** (no symlink following; fail closed on `EOPNOTSUPP`/`EXDEV`/`EPERM`) + `fsync(bin_dir_fd)`.
   - Atomically replace `bin_dir_fd/"gitturtle"` via `renameat(stage_bin_dir_fd, "gitturtle", bin_dir_fd, "gitturtle")` + `fsync(bin_dir_fd)`.
   - Swap `licenses/` (pruning removed license files via backup directory + `renameat`), `build-info.json`, `README.md`, and `icons/` atomically inside `$XDG_DATA_HOME` + `fsync`.
   - On **any** failure during binary or metadata swap, roll back **both** `gitturtle` (from `.gitturtle-prev-*`) and any swapped `$XDG_DATA_HOME` metadata/licenses + `fsync`, clean up staging, surface a clear recovery error, and leave the prior version intact.
   - Do **not** advance `highest_seen_build` here (advanced only on clean startup of the new binary, which also prunes `.gitturtle-prev-*` under the exclusive lock).
9. **Cleanup & relaunch:** Keep `AppliedSwap`'s `O_CLOEXEC` exclusive `flock` held through `spawn_relaunch()`, `rollback()`, and `cleanup_staging()`, and explicitly remove all staging directories **before** exiting (never rely on `Drop` across `std::process::exit(0)`). On clean startup of the relaunched build, `spawn_backup_prune()` retries `prune_previous_backups` with bounded backoff (~2 s total) strictly on `UpdaterError::AlreadyLocked` so transient lock overlap with the exiting process never strands `.gitturtle-prev-*`. For **Install & Restart**, reject new single-instance handoffs via `SINGLE_INSTANCE_REJECT_FLAG` once draining starts, call **`single_instance::ListenerGuard::shutdown()`** (`crates/app/src/single_instance.rs:73-80`) strictly after `apply()` and *before* spawning `~/.local/bin/gitturtle` (otherwise `try_hand_off_cli_launch()` at `crates/app/src/lib.rs:5592` connects to the dying socket and exits silently!), and guard `spawn_single_instance_consumer` with `AppUpdater::is_shutting_down(cx)`. Drop **all** original CLI arguments on relaunch (saved repository session restores tabs). If `spawn()` returns `Err`, roll back `gitturtle` and metadata from backups, restore the single-instance listener and clear handoff rejection on the UI thread if it had been active and a window remains open, and report failure. For **Install on Quit**, configure `gpui::QuitMode::Explicit` (`crates/app/src/lib.rs`) so Linux last-window close runs `begin_graceful_quit()` rather than stopping the GPUI event loop synchronously, cancel any active worker job / discard non-quit staged updates and reject concurrent CLI handoffs as soon as `begin_graceful_quit()` latches, shut down the single-instance listener right after `apply()` inside `execute_linux_swap_on_quit`, clean up staging, and exit without relaunching.

## 8. Key Custody and Rotation Procedures

### Custody model (strictly separated keys and signing environments)
- **macOS Sparkle EdDSA keypair** (32-byte raw Ed25519 seed, compatible with Sparkle `2.10.1` `bin/sign_update --ed-key-file -`):
  - Offline encrypted backup stored in the owner's password manager.
  - Active release signing secret (`SPARKLE_EDDSA_PRIVATE_KEY`) stored in its **own dedicated protected GitHub Actions environment** (`gitturtle-sparkle-signing`, restricted to `main` + required reviewer `FernandoX7`, gated by `GITTURTLE_SPARKLE_SIGNING_CONTEXT`) and executed in a **separate runner job** (`sign-sparkle`) — **never** co-located with `GITTURTLE_SIGNING_P12_BASE64` (`gitturtle-macos-signing`), preserving dual-control isolation so a single job/environment compromise cannot steal both Apple Developer ID and Sparkle EdDSA keys simultaneously.
  - Public key committed in `scripts/release/updater-config.json` (`SUPublicEDKey = ldamx0FsY3OaZxMIaKDoR5En/svdTGeh222pGGECpxM=`, raw pubkey SHA-256 `5e3d683a4db4bc75b41536b3f5607ff8fbe944e82061bea6320e1372dfc9a5e4`) and embedded into `GitTurtle.app/Contents/Info.plist`.
  - Always pre-validate canonical 32-byte base64 seeds before spawning `sign_update` (upstream `sign_update/main.swift:216` prints the raw input string on base64 decode error), feed the private key via stdin (`--ed-key-file - --disable-signing-warning`), suppress child stdout/stderr on failure, and never pass deprecated `-s`.
- **Linux minisign Ed25519 keypair** (**`minisign -G -E`** — **`-E` is mandatory** in `minisign 2.0.0` because `-G` defaults to SLH-DSA otherwise):
  - Distinct keypair from macOS, stored in a **separate** protected GitHub environment (`gitturtle-linux-signing`, `main`-only + required reviewer `FernandoX7`, gated by `GITTURTLE_LINUX_SIGNING_CONTEXT`, secrets `LINUX_MINISIGN_PRIVATE_KEY` + `LINUX_MINISIGN_KEY_PASSWORD`) with offline encrypted backup in the owner's password manager. Always sign with **`minisign -S -H`** (prehashed BLAKE2b `ED` mode, scrypt-encrypted key unlocked via stdin pipe).
  - Public key committed in `scripts/release/updater-config.json` (`RWTaFxgwAEGYkYEEQeDZvo3JUbRt+OiARkLojOx/31a40fmyQ6UXWZmK`, key ID `91984100301817DA`, raw pubkey SHA-256 `77443864dbffa824ccdca17bdef91e12be705df53a103bd5e0c2f58bf28f19b5`) and compiled into `crates/updater/src/keys.rs` (`TRUSTED_PUBLIC_KEYS: &[&str]`, distinct `keynum`s asserted by unit test) in Slice 3.
- **Debian/Ubuntu APT OpenPGP keypair** ([ADR 0006](decisions/0006-apt-repository-and-sparkle-deltas.md)):
  - Offline Certify-only Ed25519 primary key kept strictly in the owner's password manager (never uploaded to GitHub) plus a passphrase-encrypted 2-year Ed25519 signing subkey (`--export-secret-subkeys`) isolated in its own 4th protected GitHub environment (`gitturtle-apt-signing`, `main`-only + required reviewer `FernandoX7`, gated by `GITTURTLE_APT_SIGNING_CONTEXT`, secrets `APT_GPG_PRIVATE_KEY` + `APT_GPG_KEY_PASSPHRASE`). `scripts/release/apt_repo.py` mechanically refuses any live primary secret key import (`sec` without `#` stub).
- **Disposable rehearsal keys:** All CI fixtures and Slice 5 local rehearsal builds **must** use dedicated ephemeral test keypairs — never sign test or prerelease artifacts with production keys, and never reuse GitTurtle signing keys across other applications.

### Key rotation runbooks

| Scenario | macOS (Sparkle `2.10.1` w/ `SUVerifyUpdateBeforeExtraction = YES` & `SURequireSignedFeed = YES`) | Linux (`crates/updater` w/ `minisign-verify 0.3.0`) |
| --- | --- | --- |
| **Planned rotation** (old key still held) | 1. Generate new EdDSA keypair `K2`. 2. Ship bridge release `vN` containing `SUPublicEDKey = pub(K2)`, signed with **old** key `K1` in `appcast.xml` (enclosure + `appcast.xml` signed with `K1`). 3. After soak period (with Developer ID `.dmg` fallback for stragglers), switch `appcast.xml` signing to `K2` and retire `K1`. Never rotate Developer ID cert and EdDSA key in the same release. | 1. Generate new minisign keypair `L2`. 2. Ship bridge release `vN` compiling `TRUSTED_PUBLIC_KEYS = [pub(L1), pub(L2)]`, signed with `L1`. 3. Allow an explicit soak window so active clients adopt `vN` (note: because `linux.json` is single-version, any `vN-1` straggler that skips `vN` before `L1` is dropped requires a one-time manual reinstall unless a companion `linux.json.legacy.minisig` is served). 4. In `vN+1`, sign manifest and archive with `L2` (same `keynum`). 5. In `vN+2`, remove `pub(L1)`. |
| **Lost key (uncompromised)** | Publish transitional release as a **Developer ID code-signed, notarized `.dmg`** embedding `SUPublicEDKey = pub(K2)`, signed with `K2`. Under `SUVerifyUpdateBeforeExtraction = YES`, Sparkle accepts the key change using matching Apple Developer ID signature (`TeamIdentifier = MPVXFK9R85`). After `SUSignedFeedFailureExpirationInterval` (`1728000` s / 20 days from each client's first failed check), existing clients enter safe-mode rotation (stripping release notes) and update to `K2`. Users who prefer not to wait can reinstall directly from `gitturtle.com`. | Existing user-local installs cannot verify `L2` without `pub(L2)` compiled in. Publish notice on `gitturtle.com` and GitHub Releases; user-local installs run a one-time manual download using `install.py` + verified `SHA256SUMS` / new public key; package-managed installs update normally via AUR / `.deb` / Flatpak. |
| **Compromised private key** | Immediately revoke GitHub secret and audit `appcast.xml` / GitHub Releases history. Bump `build` strictly above any unauthorized release. If `K1` is compromised **but still held**, first consider shipping a `K1`-signed bridge update embedding `pub(K2)` (notarized with clean Developer ID) so online clients rotate immediately without waiting 20 days; otherwise switch directly to `K2` via Developer ID `.dmg` (20-day expiration delay for clients that do not manually reinstall). If Developer ID cert is *also* compromised, revoke it with Apple first; all users must manually reinstall. | Immediately revoke GitHub secret, publish advisory on `gitturtle.com` and GitHub Security Advisories, audit Cloudflare Pages deploy history + GitHub Releases, ship new release compiled with `[pub(L2)]` only, bump `build` above any unauthorized artifact, and instruct user-local installs to manually verify and reinstall. |

## 9. Threat Model vs. Pre-Registered Invariants

| Invariant (`security-review.md`) | Threat | Primary controls & honest limits | Verification |
| --- | --- | --- | --- |
| **1. Passive-network amendment & user consent** | Unsolicited phone-home on launch, repository open, focus change, or telemetry leakage. | Narrow `AGENTS.md` amendment; zero background requests before explicit consent prompt; `SUEnableAutomaticChecks` unset; Linux `auto_check_updates = false` / `auto_install_on_quit = false` defaults; `SUEnableSystemProfiling = false`; `sendsSystemProfile = NO`; empty `feedParametersForUpdater:`; 24 h timer never triggered by focus/watcher events. | `#[gpui::test]` asserting zero requests when unconsented/declined; live loopback TLS inspection on macOS (`61e1d7eb`) and Linux (`Pop!_OS 26.04`) verifying zero query params, static `GitTurtle/<ver>` `User-Agent`, and zero pre-consent requests. |
| **2. Offline-key cryptographic verification** | Compromised Cloudflare Pages CDN (`gitturtle.com`), MITM CA compromise, unprivileged CI/PR tampering, or direct release asset swap without environment approval. | Separate EdDSA (macOS) + minisign Ed25519 (Linux) keys backed up offline and held in separate protected GitHub environments (never on Cloudflare Pages, never co-located with Developer ID `.p12`); `SUVerifyUpdateBeforeExtraction = true` + `SURequireSignedFeed = true` + WKWebView `<meta>` CSP (macOS); `minisign-verify` `allow_legacy = false` + exact canonical trusted-comment byte equality + same `keynum` (Linux). **Honest limits:** (1) while active signing keys live in GitHub environment secrets reviewed by one owner account, a compromise of that GitHub account itself is not mitigated unless signing is moved strictly offline; (2) when an update archive carries a *valid* offline EdDSA signature, Sparkle `2.10.1` rejects corrupted Developer ID signatures (`OSStatus -67061`) and completely unsigned apps, but intentionally allows Apple code-signing identity rotation (including to ad-hoc signatures) and does not enforce an `arm64`-only Mach-O check at install time — archives lacking a valid EdDSA signature are rejected before unarchiving (`SUSparkleErrorDomain Code=3002`, `OSStatus -67062`), and `sign-macos.py` + `update_feed.py sign-macos` enforce `TeamIdentifier = MPVXFK9R85`, notarization, and `lipo -archs == ["arm64"]` prior to EdDSA signing. | Negative unit tests and live macOS `2.10.1` (`61e1d7eb`) and Linux (`Pop!_OS 26.04`) rehearsal matrices ([December 2026 log](validation/2026-12.md)) covering tampered manifest/archive/notes, wrong/retired key, forged sig, unsigned/corrupt codesign, `minisign` `keynum`/legacy `Ed`/trusted-comment rejection, and `K1 → K2` rotation. |
| **3. Anti-rollback, transport & target binding** | Downgrade/replay of older signed release; HTTP downgrade; SSRF/open redirect; zip-bomb/OOM DoS; wrong-arch binary swap. | Monotonic integer `CFBundleVersion` / `build` + post-startup `highest_seen_build` floor in fail-closed `updater-state.json` + strict SemVer check; strict default ATS on macOS; Linux fixed-arg `curl` with `env_clear()` + per-request-kind allowlist (`<= 3` hops, `--max-redirs 0`, `--path-as-is`, `-g`, `--suppress-connect-headers`); strict byte & entry caps (Section 4); ELF + `--build-info` identity (`version`, `build`, `rev`, `target`, `clean`, `release`). **Residual risk:** static feeds lack short-lived expiry timestamps, so indefinite CDN freeze of the *current* version's manifest is not auto-detected offline. | Unit tests and live Linux loopback TLS 1.3 matrix for replay/downgrade, `highest_seen_build` floor, corrupt `updater-state.json` preservation & recovery, feed redirect, off-allowlist host redirect, `>3` redirect hops, truncated/oversized payloads, tar zip-slip/bomb, wrong-arch ELF, and `--build-info` mismatches. |
| **4. Safe swap & write draining** | Killing Git mid-write corrupting `.git/index` or losing user drafts; TOCTOU symlink swap in `~/.local/bin`; failed partial swap bricking install; silent relaunch handoff failure. | Process-wide `UpdateShutdownGate` latched unconditionally to `Draining` (write executors + Linux helper spawner only; `shared_preferences_writer` stays open); production `SerialExecutor` active+queued counter; non-destructive flush of all debounce timers + `REFUSED_SAVE_RETRY` drafts; `vendor/gpui-pre-macos` `applicationShouldTerminate:` patch (`NSTerminateLater`); Linux `QuitMode::Explicit`, `flock`, ancestor `O_NOFOLLOW` walk, `/proc/self/exe` `(st_dev, st_ino)` check, rewound verified fd, `0700` same-FS staging, `$XDG_DATA_HOME` transactional swap + rollback, stop `pdf_helper`/`image_helper`/`mesh_helper`, `ListenerGuard::shutdown()` before relaunch or quit swap. | Unit tests with held `SerialExecutor`, refused `CoalescingSaver`, `Draining -> Open` abort reset, symlinked components, concurrent `flock`, `SwapFailPoint` rollback, plus live macOS & Linux 4 s `pre-commit` write-drain, confined PDF helper teardown, live symlink rollback, zero-arg relaunch, and install-on-quit verification. |
| **4b. macOS nested signing & XPC surface *(extends #4)*** | Unsigned/ad-hoc nested Sparkle helper causing error `4005`; unused `XPCServices/` exposure; hidden symlink escaping `.app`. | Strip `XPCServices/` entirely; forbid `SUEnableInstallerLauncherService` / `SUEnableDownloaderService`; closed exact allowlist across all 5 macOS/CI/release scripts (`package-macos.py`, `sign-macos.py`, `build-dmg.py`, `ci/packages.py`, `release/workflow.py`), fixing `sign-macos.py:content_snapshot` symlink following and checking ZIP symlink target payload bytes; inside-out `codesign` (never `--deep`); per-binary `Identifier` / `TeamIdentifier` / `Timestamp` / `runtime` / `{}` verification. | Python unit tests in `test_sign_macos.py`, `test-package-macos.py`, and CI package tests for re-introduced `XPCServices`, extra Mach-Os, escaping disk/ZIP symlinks, and missing inner signatures; live notarization + Gatekeeper check. |
| **5. Linux package-manager deference** | Self-modifying `/usr/bin/gitturtle` owned by `pacman`/`dpkg` or running inside Flatpak, breaking package DB integrity or escalating privilege. | 8-tier detection matrix (Section 7.1) with hardened `env_clear()` `pacman`/`dpkg-query` probes (glob-escaped `dpkg-query -S`, any owning package name), `FLATPAK_ID`/`SNAP` non-empty checks, `getuid()==geteuid()`, `fstatvfs` `ST_RDONLY \| ST_NOEXEC`, binary/dir `0o022` check; zero `sudo`/`pkexec`/`doas`; notify-only UI with exact package-manager command. | Unit tests for every detection branch with scripted probe boundaries (including `gitturtle:amd64:` and `gitturtle-git`); live Pop!_OS 26.04 checks on `.deb` (`dpkg`, `70705749`), `SystemReadOnly`, `CustomOrDev`, `Flatpak`, and `Snap` (Arch/Omarchy AUR remains covered by unit tests until Arch host pass). |

## 10. Phase 5 Implementation Slices (Tracked Work)

1. **Slice 1 — macOS Sparkle packaging & signing plumbing *(implemented)*:** Pinned & SHA-256-verified `Sparkle-2.10.1.tar.xz` (`scripts/release/macos_bundle.py`), stripped `XPCServices/` + `Headers/`/`Modules/`/`PrivateHeaders/`, thinned all 3 Mach-Os to `arm64` (`468,336` / `331,456` / `159,504` B), bumped `LSMinimumSystemVersion` and `minimum_deployment_target` to `12.0` (synced with `scripts/render-app-icon.sh`), added monotonic `BUILD_NUMBER` (`scripts/release/updater-config.json` -> `crates/app/build.rs` + `build_info::BUILD_NUMBER` + `CFBundleVersion` + `package-identity.py`) and macOS-only `LC_RPATH @executable_path/../Frameworks`, updated all 5 packaging/CI/release scripts (`package-macos.py`, `sign-macos.py` incl. non-following `content_snapshot`, `build-dmg.py`, `ci/packages.py`, `release/workflow.py`) with exact disk & ZIP symlink payload allowlists + 5-step inside-out `codesign`, and added verbatim `docs/licenses/assets/sparkle-LICENSE` (`0644`) to `THIRD_PARTY_NOTICES.md` + `website/public/legal/notices/third-party-notices.txt`.
2. **Slice 2 — `updater-state.json`, `UpdateShutdownGate`, vendor hook & macOS `objc2` Sparkle bridge *(implemented)*:** Added dedicated fail-closed `updater-state.json` store (`crates/prefs/src/updater_state.rs`, custom duplicate-key/unknown-field/truncated-object visitor, `O_NOFOLLOW`, monotonic `highest_seen_build`, explicit `reset_corrupt`), production `SerialExecutor` active+queued counters + process-wide `UpdateShutdownGate` (`crates/app/src/operations.rs`) + non-destructive flush helpers across tab sessions, commit drafts, recovery drafts, activity, window geometry, settings, recent projects, and open/warm GitHub PR/review/reply drafts, minimal tracked `applicationShouldTerminate:` (`NSTerminateLater`) patch in `vendor/gpui-pre-macos`, dynamically loaded `SPUStandardUpdaterController` + `MainThreadOnly` `SPUUpdaterDelegate` wrapper (`crates/app/src/updater/macos.rs`) delegating candidate checks to `gitturtle_updater::validate_macos_update_candidate`, post-startup `highest_seen_build` advancement, `Check for Updates…` menu item immediately after `About GitTurtle` (preserving item index `0`), Command Palette entry, and **Settings → Updates** UI.
3. **Slice 3 — Linux `crates/updater` core & UI *(implemented)*:** Added headless `crates/updater` (`gitturtle-updater`, `#![forbid(unsafe_code)]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`, registered in `scripts/release/identity.py:MEMBERS`, `scripts/gate.py:FALLBACK_CRATES`, `scripts/dev/check_invariants.py`, and `crates/app/build.rs`) with `minisign-verify = "=0.3.0"` (`allow_legacy = false`, strict LF-only 4-line `.minisig`, verify-before-parse, canonical trusted-comment byte equality, same `keynum`), bounded pure-Rust `.tar.gz` extractor over `flate2` (ustar + single bounded GNU `'L'` longname, rejecting PAX/sparse/links/specials/`0o7000`/unknown members), hardened fixed-arg `curl` (`-q` first, `env_clear()`, per-request-kind allowlist `<= 3` hops, zero feed redirects, `cap + 1` streaming abort), 8-tier package-manager detector, `flock` + ancestor `O_NOFOLLOW` walk + single rewound verified fd + ELF64/`--build-info` verification + `$XDG_DATA_HOME` transactional swap & rollback + centralized `pdf_helper::HELPERS` stop (`pdf_helper`/`image_helper`/`mesh_helper`) + `ListenerGuard::shutdown()` before zero-arg relaunch + explicit staging cleanup before `exit(0)`, wired through `crates/app/src/updater/{mod,worker,ui}.rs` (second-launch consent prompt, non-modal `Role::Status` banners, accessible Update Review dialog, copyable package-manager commands, and **Settings → Updates**).
4. **Slice 4 — Release pipeline & static feed tooling *(implemented; no live feeds published yet)*:** Provisioned separate offline-backed macOS EdDSA & Linux minisign Ed25519 (`minisign -G -E`) keypairs in owner password manager + **separate** protected GitHub environments (`gitturtle-sparkle-signing`, `gitturtle-linux-signing`, `main`-only, `FernandoX7` reviewer), committed public keys into `scripts/release/updater-config.json`, implemented `scripts/release/update_feed.py` + pure-stdlib prime-order RFC 8032 verifier `scripts/release/_ed25519.py` (mandatory post-staple/post-`build-info.json` `--signing-result`, `.delta` support + `--bundle-public-key` bridge rotation, strict HTML5 `<meta>` CSP validator, prehashed `ED` minisign), wired protected jobs in `.github/workflows/release.yml` covering feeds in `SHA256SUMS` / `release-manifest.json`, and updated `website/check.py` + `website/public/_headers` (no `website/public/updates/` files deployed yet).
5. **Slice 5 — End-to-end native rehearsal & independent security review *(verified on both macOS Apple Silicon at `61e1d7eb` and Linux Pop!_OS 26.04 LTS COSMIC Wayland on `wt/slice5-linux-rehearsal`)*:**
   - **macOS Apple Silicon (`61e1d7eb`, PRs `#269`–`#270`):** passed with CloakShell Developer ID–signed, dual-notarized, stapled `0.1.0` b1 → `0.1.1` b2 bundles using disposable `K1`/`K2` EdDSA keys ([December 2026 log](validation/2026-12.md)): verified default silence, adversarial rejections, `4.05 s` `pre-commit` write-drain + tab-2 draft durability, full `.zip` with sibling `build-info.json` (no stray files written next to `.app`), `1,329,558 B` `BinaryDelta` `.delta` (`4.88%` of `.zip`), `K1 → K2` bridge rotation, install-on-quit, read-only `.dmg` / `0555` handling, and zero telemetry, fixing 5 live findings across PRs `#269` and `#270`. Operational notes confirmed live: pass `--disable-signing-warning` to `sign_update` when signing `.html`/`.xml` (already set in `update_feed.py`); set `sparkle:deltaFromSparkleExecutableSize` to the **post-sign** Developer ID `Sparkle` Mach-O byte size (`468,528` B, vs `468,336` B pre-sign thinned `arm64`) and `sparkle:deltaFromSparkleLocales` to the sorted `*.lproj` directory stems.
   - **Linux Pop!_OS 26.04 LTS COSMIC Wayland (`wt/slice5-linux-rehearsal`, [December 2026 log](validation/2026-12.md)):** passed with strictly disposable ephemeral `K1`/`K2` minisign Ed25519 keys (`minisign 2.0.0`, `-G -E`, `-S -H` prehashed `ED`) and zero-root local TLS 1.3 (`--connect-to` + ephemeral `--cacert`, leaving `url.rs` and `update_feed.py` unmodified) across `0.1.4` b5 `[K1]` → `0.1.5` b6 `[K1, K2]` → `0.1.6` b7 `[K2]`: verified `test-install-linux.py` (`27/27`), `umask 0002` + pre-existing `0775`/`0700`/`0777` modes, default silence + second-launch consent + zero-query `GitTurtle/<ver>` headers, all 12 adversarial/corrupt-store fail-closed rejections, live `4.006 s` `pre-commit` write-drain + tab-2 unsaved draft survival + active confined `--gitturtle-pdf-helper` teardown (`3.160 s`) + atomic binary/`$XDG_DATA_HOME`/icon swap + `ListenerGuard::shutdown()` zero-arg COSMIC Wayland relaunch + post-startup `highest_seen_build` bump & backup prune, `K1 → K2` rotation + opt-in install-on-quit without relaunch + retired-`K1` rejection, live mid-swap symlink rollback, and package-manager deference (`CustomOrDev`, `SystemReadOnly`, `Flatpak`, `Snap`, `.deb`). Fixed 1 live defect caught during install-on-quit (`QuitMode::Explicit` + single-instance shutdown during quit swap + windowless fallback quit), re-verified live on COSMIC Wayland, and shredded all disposable keys and rehearsal artifacts.
