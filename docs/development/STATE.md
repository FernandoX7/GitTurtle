# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-04
- **Latest `main`:** `103d381b` — Apple Silicon macOS 27.2.1 native QA completed (caught and fixed macOS `Return`-key navigation labels and singular selected-file staging wording in PR `#260`, Quality run `47454977634` 18/18 green; rebuilt and re-verified clean release bundle `D200504E-23A9-3E0F-AF7B-75F6BF8E0861`), and protected `gitturtle-macos-signing` GitHub environment created (`main`-only branch policy, `FernandoX7` reviewer gate, secrets/context unset).
- **Active branch / PR:** `wt/macos-qa-evidence` — Records December 4 Apple Silicon macOS native verification in `docs/validation/2026-12.md`, `docs/validation.md`, and `docs/development/STATE.md`.
- **Verified locally (Apple Silicon macOS 27.2.1 ARM64, Xcode 27.2, `rustc 1.100.0`, AppKit/Metal `2×`):**
  - Clean release package (`103d381b`, `arm64`, complete `licenses/` with `0` `REVIEW_REQUIRED.md`, compiled `Assets.car` + `AppIcon.icns`), Dark/Light/Follow-system launch without white flash, wide (`1,480 × 981`) & narrow (`460 × 480`) layouts, both densities, `18 pt` text, native menus/shortcuts, `NSOpenPanel`, LaunchServices Finder drop & `gitturtle://open` single-instance tab handoff, Dock presence, Finder & external editor handoff, clean `Cmd+Q` exit, zero crashes.
  - Native `objc2` PDFKit (multi-page, page 9, zoom, extracted text), Quick Look (`QLPreviewPanel` on captured bytes), PNG/AVIF/JP2 via macOS codec, Rendered Markdown + Mermaid, Metal 3D GLB comparison (`assembly-before.glb` → `assembly-after.glb`), PR `#255` range compare & Interactive Rebase drag-to-reorder, and `QA-146` passive-vs-write audit (`46` passive / `0` writes; exact `add` + `commit`).
  - Live `AXUIElement` audits across History, PopupMenu, Command Palette, Settings, Interactive Rebase, and Git Authentication (`0` unnamed interactive controls, `0` zero-frame focused), macOS dead-key IME preedit/commit/blur (`Option+e`/`Option+n` → `caféñ`), and loopback HTTP `401 Basic` masked `AXSecureTextField` privacy (no AX or clipboard leak).
- **Verified locally (Omarchy 4.5 ARM64, Hyprland 0.56.2 native Wayland, `046a6b0a`):**
  - Core Wayland QA, PR `#258` Hyprland reduced-motion fix, PR `#255` range compare & rebase drag-reorder, PR `#256` AT-SPI & `zwp_text_input_v3`, confined helpers, and live `gitturtle.com` deploy (`80e7d694-da8b-4a7e-848e-9dadf04281c2`).
- **Next wave (in order):**
  1. **macOS Developer ID signing & notarization:** export CloakShell LLC (`MPVXFK9R85`) Developer ID Application `.p12` and App Store Connect team API `.p8`, run `scripts/release/sign-macos.py` end-to-end on clean `main` (`103d381b`+), verify Hardened Runtime + stapling + quarantined/offline Gatekeeper launch, and provision the 5 signing secrets into `gitturtle-macos-signing`.
  2. **Public `v0.1.0` release & Linux packages:** configure `gitturtle-release` environment & `v*` tag protection, rehearse & publish `release.yml`, push AUR / Flatpak / `.deb` recipes, and flip `gitturtle.com` download links.
  3. **Post-`v0.1.0` (held):** opt-in auto-update design/implementation after explicit owner approval of the passive-network policy amendment.

## Deferred manual desktop checks (owner-driven)
- CloakShell Developer ID Application signing, Apple notarization, and quarantined/offline Gatekeeper launch check (next wave step 1).
- Live macOS VoiceOver speech synthesis and multi-character CJK/Pinyin IME check (`AXUIElement` tree and `U.S.` dead-key IME verified).
- Live Linux `orca` speech synthesis, multi-character CJK/preedit `fcitx5`/`IBus` typing, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held for release wave: `v0.1.0`/`v1.0.0` GitHub Release tagging, `GITTURTLE_RELEASE_CONTEXT`, `HOSTED_UPLOAD_PLATFORMS` macOS decision, and AUR/Flatpak/`.deb` publication.
