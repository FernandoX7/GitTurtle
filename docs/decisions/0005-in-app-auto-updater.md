# ADR 0005: In-App Auto-Updater Architecture (Phase 5)

- **Date:** 2026-12-05
- **Status:** Accepted (design locked; implementation pending before `v0.1.0`)
- **Research:** [2026-12-05-in-app-auto-updater-research.md](../development/2026-12-05-in-app-auto-updater-research.md)
- **Technical specification:** [docs/updater.md](../updater.md)

## Context

GitTurtle's product rule requires explicit user interaction for repository writes and network actions, leaving automatic updating on hold pending a dedicated Phase 5 design review and explicit owner authorization (originally recorded in `docs/development/security-review.md#auto-update-security-invariants`, now enforced in `crates/updater/` and [check_invariants.py](../../scripts/dev/check_invariants.py)).

The repository owner directed that:
- `v0.1.0` must **not** be published publicly until built-in auto-updating is implemented and verified working.
- macOS targets **Apple Silicon only** (`aarch64-apple-darwin`, no Intel support), alongside existing Linux targets (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`).
- macOS users should get a native, low-friction update experience after dragging `GitTurtle.app` from the notarized `.dmg` into `/Applications` (matching native macOS peers such as Ghostty, Raycast, and Bartender), with zero tracking or telemetry.
- Linux users installing via system package managers (AUR/pacman, `.deb`/dpkg, Flatpak) must never have managed binaries self-modified.

All five pre-registered security invariants (originally in `docs/development/security-review.md#auto-update-security-invariants`, enforced in `crates/updater/` and [check_invariants.py](../../scripts/dev/check_invariants.py)) apply before any updater code lands.

## Decision

1. **Split engine architecture (Option A):**
   - **macOS (`aarch64-apple-darwin`):** Embed **Sparkle `2.10.1`** (`Sparkle-2.10.1.tar.xz`, `MIT` + permissive `BSD-2-Clause`/`Zlib` external licenses, SHA-256 pinned), accessed via `objc2 = "=0.6.4"` with a custom `SPUUpdaterDelegate`. Because GitTurtle is a non-sandboxed Hardened Runtime app (`{}` empty entitlements), omit `SUEnableInstallerLauncherService` and `SUEnableDownloaderService` and strip the unused `XPCServices/` directory (`Installer.xpc`, `Downloader.xpc`) and symlink when bundling to reduce attack surface and prevent `SUSparkleErrorDomain` code `4005` (`SUInstallationError`).
   - **Linux (`x86_64` and `aarch64`):** Introduce a lean pure-Rust **`crates/updater`** (`#![forbid(unsafe_code)]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`) verified with **`minisign-verify` `0.3.0`** (`MIT`, zero transitive dependencies, Ed25519 + prehashed BLAKE2b with `allow_legacy = false`) and a fixed-arg HTTPS-only transport adapter (system `/usr/bin/curl` without auto-redirects; Rust validates every redirect hop against an explicit host allowlist). Package-managed installs notify the user with the package manager's update command; only writable user-local installs (`~/.local/bin/gitturtle`) self-update via `O_NOFOLLOW` private staging, atomic swap, and rollback.
2. **Narrow passive-network amendment & user consent:** Amend `AGENTS.md` (with explicit owner authorization) strictly for **consented in-app update checks** against GitTurtle's static feed URLs. Passive repository reads, local filesystem/focus refresh, and GitHub collaboration stay 100% unchanged. Default UX:
   - Zero background network calls before explicit user consent via a permission prompt (second launch by default; Sparkle `SUEnableAutomaticChecks` unset).
   - Once consented, check every **24 hours** (`86400` s), notify the user, and offer one-click **Install & Restart**.
   - Provide an optional Settings toggle for **silent background download & install on quit** (`SUAutomaticallyUpdate = false`, **default OFF**).
   - Provide manual **Check for Updates…** in the `GitTurtle` application menu (immediately after `About GitTurtle`, keeping `About GitTurtle` as item `0`) and in Settings.
   - Zero telemetry: `SUEnableSystemProfiling = false` in `Info.plist`, `sendsSystemProfile = NO` in code, and zero query parameters appended to feed requests.
3. **Feed and payload hosting:** Host tiny static signed feeds on **Cloudflare Pages** (`https://gitturtle.com/updates/macos/appcast.xml` and `https://gitturtle.com/updates/linux.json` + `.minisig`), decoupling periodic checks from GitHub API rate limits and enabling Homebrew Cask `:sparkle` livecheck compatibility. Host notarized/signed payload archives (`.zip`, `.delta`, `.tar.gz`, `.tar.gz.minisig`) on **GitHub Releases**.
4. **macOS binary deltas:** Enable Sparkle `.delta` binary patches (`BinaryDelta` / `generate_appcast`) starting with **`v0.1.1+`**, retaining the full notarized `.zip` as the mandatory signed fallback enclosure.
5. **Minimum macOS version:** Bump `LSMinimumSystemVersion` from `11.0` to **`12.0`** (Monterey) to match Sparkle `2.10.1`'s deployment target (required by Xcode 27), and emit `<sparkle:minimumSystemVersion>12.0</sparkle:minimumSystemVersion>` on every appcast item.
6. **Release channels:** Ship **`stable` only** at `v0.1.0` (default un-tagged channel in Sparkle XML; `"channel": "stable"` in `linux.json`), reserving the channel field for future opt-in `beta` support.
7. **Key custody, signed feeds, and rotation:** Maintain **separate** offline-backed EdDSA (macOS Sparkle) and Ed25519/minisign (Linux) signing keypairs. Store offline encrypted private key backups in the owner's password manager and isolate active release signing in **separate** protected GitHub release environments (`main`-only, required reviewer; never co-locating Sparkle EdDSA with Apple Developer ID `.p12`), passing keys via stdin (`--ed-key-file -`) rather than CLI arguments, and using disposable test keypairs for all rehearsals. Enable Sparkle's **`SUVerifyUpdateBeforeExtraction = YES`** (`2.7.3+`) and **`SURequireSignedFeed = YES`** (`2.9+`) with the default 20-day **`SUSignedFeedFailureExpirationInterval = 1728000`** s failsafe. Support planned and emergency key rotation (macOS Developer ID signed `.dmg` path under `SUVerifyUpdateBeforeExtraction = YES`; Linux dual-key `[current, next]` overlap array).
8. **Write draining & state isolation:** Never terminate mid-Git-write or lose unsaved drafts. Unconditionally latch a process-wide `UpdateShutdownGate` (`Draining`) inside `shouldPostponeRelaunchForUpdate:` (refusing new `SerialExecutor` writes across all windows and Linux helper spawns while keeping `shared_preferences_writer` open), drain active/queued write counters and non-destructively flushed debounced/`REFUSED_SAVE_RETRY` saves (session, commit, recovery, GitHub PR/review/reply drafts, activity, window geometry) without relying on GPUI's 200 ms `applicationWillTerminate:` grace, and advance `highest_seen_build` strictly on **clean startup** of the newly running binary in a dedicated fail-closed `updater-state.json` store (`crates/prefs`).

## Alternatives considered

| Option | Version / Status (2026-12-05) | License | Pros | Why rejected |
| --- | --- | --- | --- | --- |
| **Option A: Sparkle 2 (macOS) + `crates/updater` (Linux)** | Sparkle `2.10.1` + `minisign-verify` `0.3.0` | `MIT` (+ BSD-2-Clause / Zlib) | Battle-tested native macOS UI, silent install-on-quit, App Translocation handling, `/Applications` launchd elevation, signed feeds + `.delta` patches, Homebrew `:sparkle` compatibility, zero-dep Linux verifier, strict Linux package-manager deference. | **Accepted.** |
| **Option B: Unified pure-Rust Ed25519 updater (macOS + Linux)** | Custom | `MIT` | Single cross-platform codebase, no nested `.framework` or symlinks inside `GitTurtle.app`, simpler `sign-macos.py`. | Re-implements macOS App Translocation escape, privileged `/Applications` swap (`AuthorizationRef` / `launchd`), native update dialogs, Gatekeeper pre-scanning, and binary `.delta` patching — high security and maintenance risk compared to Sparkle 2. Retained as documented fallback if Sparkle fails live GPUI lifecycle checks. |
| **Velopack** | `1.2.161` (2026-09-29) | `MIT` | Rust core, cross-platform deltas. | Uses proprietary `.nupkg`/installer layout incompatible with GitTurtle's notarized `.dmg`/`.zip` pipeline and Homebrew `:sparkle`, non-native macOS UX, and AppleScript elevation. |
| **Squirrel.Mac** | `0.3.2` (2017-08-18) | `MIT` | Historic Cocoa updater. | Stagnant upstream since 2017; lacks modern EdDSA signed feeds, macOS 12–27 maintenance, and delta pipeline. |
| **`axoupdater` (`cargo-dist`)** | `0.10.3` (2026-10-21) | `MIT OR Apache-2.0` | Rust-native CLI updater. | Designed for `cargo-dist` CLI install receipts (`~/.config`); no macOS `.app` bundle UX, no elevation, no binary deltas, no offline EdDSA verification for custom static feeds. |
| **`ed25519-dalek` (Linux verifier alternative)** | `3.0.0` (2026-07-06) | `BSD-3-Clause` | Reuses workspace `sha2 = "0.11"`, provides strict RFC 8032 `verify_strict()`. | Pulls 4 crates and requires bespoke key-ID, prehash, and trusted-comment framing; `minisign-verify 0.3.0` (`MIT`) provides all three with zero external dependencies. |

## Consequences

- **Packaging, signing & vendor changes required in Phase 5:** All five packaging/CI/release scripts (`scripts/package-macos.py`, `scripts/release/sign-macos.py` incl. fixing `content_snapshot` symlink following, `scripts/release/build-dmg.py`, `scripts/ci/packages.py`, `scripts/release/workflow.py` incl. post-`build-info.json` `.zip` signing) must enforce an **exact** closed allowlist for `Sparkle.framework` internal relative symlinks (including ZIP target payload bytes), nested Mach-Os (`Autoupdate`, `Updater.app`, `Sparkle`), inside-out `codesign` ordering (never `--deep`), and monotonic integer `CFBundleVersion` validation; `scripts/release/identity.py:MEMBERS` must add `crates/updater`. Slice 2 also adds a minimal tracked `applicationShouldTerminate:` patch to `vendor/gpui-pre-macos` (per `vendor/AGENTS.md`) so Dock/AppleEvent quits can return `NSTerminateLater` while draining writes.
- **License notices:** Embedding `Sparkle.framework` adds MIT, BSD-2-Clause, and Zlib notices to `THIRD_PARTY_NOTICES.md` and `website/public/legal/notices/third-party-notices.txt`.
- **Policy clarity:** The narrow amendment in `AGENTS.md` explicitly isolates consented update-feed requests from Git operations, local watchers, focus refresh, and GitHub collaboration, preventing scope creep into background telemetry or unsolicited fetches.
- **Release sequencing:** Public `v0.1.0` tagging and distribution remain blocked until Phase 5 implementation and end-to-end macOS + Linux verification complete.
- **Zero Rust code in this ADR:** `Cargo.toml`, `Cargo.lock`, `crates/`, and release scripts are unchanged by this decision commit.
