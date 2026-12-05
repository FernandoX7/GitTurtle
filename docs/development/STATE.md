# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-05
- **Latest `main`:** `12a6c873` (PR `#264`) — Normalized macOS inner `.app` and ZIP `build-info.json` modes (`0755`/`0644`) under `umask 077`, stripped `._*`/`__MACOSX` AppleDouble sidecars via `ditto --norsrc --noextattr --noqtn --noacl`, and recorded owner Finder install + launch confirmation on notarized `997e4198`.
- **Active branch / PR:** `wt/macos-dmg-installer` — Adds a deterministic, headless Apple Silicon (`aarch64-apple-darwin`) custom-window `ULFO` `.dmg` drag-to-Applications installer alongside the notarized `.zip` across `build-dmg.py`, `render-dmg-background.py`, `sign-macos.py`, `workflow.py`, `package-macos.py` (`--dmg`), and `release.yml`, with SHA-256-pinned MIT wheels (`ds-store==1.3.4`, `mac-alias==2.2.4`).
- **Verified locally — macOS DMG installer & live dual notarization (`7c5bbbb5` / `240a72ee`, macOS `27.2.1` ARM64, Xcode `27.2`):**
  - Background artwork `assets/dmg/background.tiff` (`492,582 B`, sha256 `1f725d0f…`, 1-byte IFD tag `270` `ImageDescription` `@`→`-` scrub after `376cbcf8…` live notarization; identical 1× `660×400` @ 72 DPI + 2× `1320×800` @ 144 DPI pixels): Braden `#F4F6FA` canvas + Midnight `#171E2B` cue capsule (works around Finder's black-label bug on `backgroundType = 2` DMG backgrounds). Verified mounted in Finder in both Dark and Light modes at `2×` Retina (no toolbar/sidebar/statusbar, no `.app` suffix, custom volume icon).
  - Caught & fixed two live macOS issues: `7c5bbbb5` removed `SetFile -a E` (QA1940 `com.apple.FinderInfo` codesign failure) and added a Darwin `libc.listxattr` guard; `240a72ee` renamed `.final.dmg.partial` to `.final.partial.dmg` (fixed `xcrun stapler` exit `66` `Document` UTI refusal after attempt 1's accepted `9e0dec50…` / `b8549657…` submissions).
  - Clean `sign-macos.py` pass (`45/45` steps, `signed-notarized-stapled`, `CloakShell LLC` `MPVXFK9R85`, cert `6A706141…`, Hardened Runtime, empty entitlements `{}`):
    - App `.zip` (`38e6b866-da1a-4b5f-90d8-b3c0940a8150` `Accepted`, `0` errors/`0` warnings): `26,429,804 B` (sha256 `750a1826…`, `1,621` entries, `0` `._*`/`__MACOSX`, `create_system == 3`, `0755`/`0644`).
    - `ULFO` `.dmg` (`b7f4e81b-0a6f-452c-99df-750cce5741c8` `Accepted`, `0` errors/`0` warnings, `com.gitturtle.GitTurtle.dmg`): `24,732,707 B` (sha256 `0c65f906…`; `6.4%` smaller than `.zip`, `11.6%` smaller than default `UDZO` `27,965,660 B`, `1.5%` smaller than `UDZO` level-9 `25,106,333 B`).
    - Exact `1,621`-entry parity between mounted `.dmg` and extracted `.zip` (executable `66067541…`, UUID `657B9DFA-8B59-37A4-B547-601BE62C8394`, stapled `Contents/CodeResources` `59d8c68c…`); clean `.DS_Store` `/Volumes/GitTurtle` alias.
    - Passed `SHA256SUMS`, `codesign`, `stapler validate` (outer `.dmg`, mounted `.app`, extracted `.app`), `spctl`, `syspolicy_check distribution`, Safari-quarantined `gktool scan` (`96,919,552 B`), `workflow.verify_restored_modes`, and `workflow.verify_signed_dmg_native`.
    - Temporary `/private/tmp/gt-signing-input/` overwritten (random + zeros, `fsync`, `unlink`) and deleted; keychain search list unchanged; `/Applications/GitTurtle.app` and `~/Library/Application Support/GitTurtle` untouched.
  - Independent read-only security review passed on `494ef80e` (`0` blockers, `0` majors after fixes); unit suites + `actionlint` + guidance/doc-sync/invariant/typos checks passed.
- **Release guardrails (unchanged):** `gitturtle-macos-signing` has `5/5` secrets (`main`-only, `FernandoX7` reviewer); `HOSTED_UPLOAD_PLATFORMS` stays `frozenset({"linux"})`; `GITTURTLE_SIGNING_CONTEXT` and `GITTURTLE_RELEASE_CONTEXT` stay unset; no `v*` tags, GitHub Releases, or `website/public/` changes.
- **Prior native desktop QA (on `main`):**
  - **Apple Silicon macOS `27.2.1` (`103d381b`, `997e4198`):** full desktop craft, native previews, PR `#255`, `QA-146`, live `AXUIElement`, dead-key IME, masked `AXSecureTextField`, owner Finder install + launch (`997e4198`).
  - **Omarchy 4.5 ARM64 Wayland (`046a6b0a`):** Hyprland `0.56.2` reduced-motion fix (PR `#258`), PR `#255`, PR `#256` AT-SPI & `zwp_text_input_v3`, confined helpers, `gitturtle.com` deploy (`80e7d694-da8b-4a7e-848e-9dadf04281c2`).
- **Next wave (in order):**
  1. **Public `v0.1.0` release & Linux packages:** configure `gitturtle-release` environment & `v*` tag protection, set `GITTURTLE_SIGNING_CONTEXT` / `GITTURTLE_RELEASE_CONTEXT` when authorized, rehearse & publish `release.yml`, push AUR / Flatpak / `.deb` recipes, and flip `gitturtle.com` download links.
  2. **Post-`v0.1.0` (held):** opt-in auto-update design/implementation (Slices 3–6, reusing notarized `.zip`) after explicit owner approval of the passive-network policy amendment.

## Deferred manual desktop checks (owner-driven)
- Owner interactive double-click inspection of `/private/tmp/gt-macos-dmg-signed/GitTurtle-0.1.0-aarch64-apple-darwin-7c5bbbb5b04b-notarized.dmg` (staged locally, pending visual confirmation).
- True offline (network-disabled) stapled Gatekeeper launch and separate clean-Mac download test.
- Live macOS VoiceOver speech synthesis and multi-character CJK/Pinyin IME check (`AXUIElement` tree and `U.S.` dead-key IME verified).
- Live Linux `orca` speech synthesis, multi-character CJK/preedit `fcitx5`/`IBus` typing, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held for release wave: `v0.1.0`/`v1.0.0` GitHub Release tagging, `GITTURTLE_SIGNING_CONTEXT`, `GITTURTLE_RELEASE_CONTEXT`, `HOSTED_UPLOAD_PLATFORMS` decision, and AUR/Flatpak/`.deb` publication.
