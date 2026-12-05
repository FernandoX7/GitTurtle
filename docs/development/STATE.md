# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-05
- **Latest `main`:** `997e4198` — Apple Silicon macOS 27.2.1 native QA (PR `#260` `103d381b`, Quality `47454977634` 18/18 green) and CloakShell LLC (`MPVXFK9R85`) Developer ID signing, Apple notarization, stapling, and Gatekeeper / Hardened Runtime verification completed (caught and fixed executable `100755` license asset bug in PR `#262` `997e4198`, Quality `47544305789` 21/21 green; notarization `8256f5f8-b498-47f1-bfcd-3bfa0182bc1d` `Accepted`, `0` errors/warnings; `5/5` secrets provisioned in `gitturtle-macos-signing`).
- **Active branch / PR:** `wt/macos-signing-evidence` — Records December 5 macOS Developer ID signing, notarization, and Gatekeeper verification in `docs/validation/2026-12.md`, `docs/validation.md`, and `docs/development/STATE.md`.
- **Verified locally — macOS Developer ID signing & Gatekeeper (`997e4198`, macOS 27.2.1 ARM64, Xcode 27.2, `notarytool 1.1.4`):**
  - `scripts/release/sign-macos.py` (`30/30` steps passed): `Developer ID Application: CloakShell LLC (MPVXFK9R85)` (`6A70614189B9685A807E50A904F3100A51E8ABAD`), Hardened Runtime, empty entitlements (`{}`), secure timestamp, stapled `DeveloperIDTicket`, final archive `GitTurtle-0.1.0-aarch64-apple-darwin-997e4198e770-notarized.zip` (`27,013,434 B`, sha256 `9d7f9a68…`), signed/post-staple executable sha256 `88bcc64a…`, Mach-O UUID `889CCFB1-DAAC-313C-BBCE-52A8C2711740`, keychain & credential workspace cleanup passed, temporary `/private/tmp/gt-signing-input/` shredded.
  - Extracted-archive checks: strict `codesign --verify --deep --strict`, `xcrun stapler validate`, `spctl` (`source=Notarized Developer ID`), `syspolicy_check distribution` (`ready for distribution`), Safari-quarantined `ditto` extraction + `gktool scan` passed, live isolated & LaunchServices launches verified kernel `csops` `0x22011311` (`CS_RUNTIME | CS_VALID | CS_FORCED_LV`, `adhoc=False`), window `1480×981`, `AXUIElement` `gt-gk-demo — main`, clean exit `0`, zero crash reports, user app support restored byte-for-byte.
  - GitHub `gitturtle-macos-signing`: `required_reviewers: FernandoX7`, `main`-only branch policy, `5/5` signing secrets provisioned, `GITTURTLE_SIGNING_CONTEXT` and `GITTURTLE_RELEASE_CONTEXT` intentionally unset; no tags or releases created.
- **Verified locally — Native desktop QA:**
  - **Apple Silicon macOS 27.2.1 (`103d381b`):** dark/light/follow-system launch without white flash, wide/narrow layouts, densities, `18 pt` text, menus/shortcuts, `NSOpenPanel`, LaunchServices drop & `gitturtle://open`, `objc2` PDFKit, Quick Look, PNG/AVIF/JP2, Markdown+Mermaid, Metal 3D GLB, PR `#255` range compare & rebase drag-reorder, `QA-146` (`46` passive / `0` writes), live `AXUIElement` audits, `U.S.` dead-key IME (`caféñ`), masked `AXSecureTextField` privacy.
  - **Omarchy 4.5 ARM64 Wayland (`046a6b0a`):** Hyprland 0.56.2 reduced-motion fix (PR `#258`), PR `#255` range compare & rebase drag-reorder, PR `#256` AT-SPI & `zwp_text_input_v3`, confined helpers, and live `gitturtle.com` deploy (`80e7d694-da8b-4a7e-848e-9dadf04281c2`).
- **Next wave (in order):**
  1. **Public `v0.1.0` release & Linux packages:** configure `gitturtle-release` environment & `v*` tag protection, set `GITTURTLE_SIGNING_CONTEXT` / `GITTURTLE_RELEASE_CONTEXT` when authorized, rehearse & publish `release.yml`, push AUR / Flatpak / `.deb` recipes, and flip `gitturtle.com` download links.
  2. **Post-`v0.1.0` (held):** opt-in auto-update design/implementation after explicit owner approval of the passive-network policy amendment.

## Deferred manual desktop checks (owner-driven)
- Interactive Finder first-launch quarantine approval, true offline (network-disabled) stapled Gatekeeper launch, and separate clean-Mac download test (non-blocking note: `umask 077` sets `0700`/`0600` on non-icon bundle files and `ditto` includes `._*` provenance sidecars inside the ZIP).
- Live macOS VoiceOver speech synthesis and multi-character CJK/Pinyin IME check (`AXUIElement` tree and `U.S.` dead-key IME verified).
- Live Linux `orca` speech synthesis, multi-character CJK/preedit `fcitx5`/`IBus` typing, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held for release wave: `v0.1.0`/`v1.0.0` GitHub Release tagging, `GITTURTLE_SIGNING_CONTEXT`, `GITTURTLE_RELEASE_CONTEXT`, `HOSTED_UPLOAD_PLATFORMS` decision, and AUR/Flatpak/`.deb` publication.
