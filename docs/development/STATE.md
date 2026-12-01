# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-01
- **Latest `main`:** `046a6b0a` — Omarchy 4.5 native Wayland QA completed (caught and fixed Hyprland 0.56.2 boolean `animations:enabled` reduced-motion bug in PR `#258`), installed release binary updated (`046a6b0a`, sha256 `409ed452…`), and updated static website deployed live to Cloudflare Pages (`https://gitturtle.com`, deployment `80e7d694-da8b-4a7e-848e-9dadf04281c2`, `https://80e7d694.gitturtle.pages.dev`).
- **Active branch / PR:** `wt/omarchy-qa-and-site-deploy` — Records December 1 Omarchy 4.5 native Wayland verification (`docs/validation/2026-12.md`, `docs/validation.md`) and Cloudflare Pages production deployment provenance (`website/README.md`, `website/QA.md`, `website/evidence/2026-12-01-production.json`, `website/evidence/2026-12-01-production-smoke.txt`).
- **Verified locally (Omarchy 4.5 ARM64, Hyprland 0.56.2 native Wayland, scale 2):**
  - Core launch (`"theme": "omarchy"`, `system_code_font: true`, no light flash), wide (`1456 × 949`) & narrow (`436 × 456`) tiled layouts, `Ctrl+Q` clean exit, single-instance handoff (`2 ms`), `PRIMARY` mouse-drag vs masked password privacy, passive-vs-write readiness (`40` passive calls / `0` writes; exact `add` + `commit`), and Hyprland `animations:enabled` reduced-motion toggle on `046a6b0a`.
  - PR `#255` Shift-click & `Shift+Down` History range compare (`Comparing <old>..<new>`, `Swap`, `Clear`, Compare/Back retention) and Interactive Rebase pointer drag-to-reorder (`Alt+Up`/`Alt+Down`, Squash position-0 guardrail, executed reordered rebase verified against `git log`).
  - PR `#256` live AT-SPI `audit_tree()` across History, PopupMenus, Command Palette, Settings, Interactive Rebase, and Git Auth (`0` unnamed controls, `0` defunct, `0` zero-extent focused, non-empty root bounds, `Expandable`/`Expanded`, `level`, `labelled-by`, 1-based `posinset`/`setsize`, menu section labels), live `zwp_text_input_v3` wire trace (`set_content_type(192, 8)` on password fields), and confined PDF/AVIF/JP2 + 3D GLB previews.
  - `gitturtle.com` live deployment: `smoke.py` passed on both immutable and canonical origins, 96/96 byte-for-byte file parity (including Nov 24 performance records), and live desktop/mobile browser verification passed with zero console or network errors.
- **Not exercised locally:** live `orca` speech synthesis (`orca` not installed), active multi-character CJK/preedit IME composition (`fcitx5` has `keyboard-us` only), live desktop `omarchy-theme-set` switching, Ubuntu 24.04 GNOME desktop pass, and physical Apple Silicon macOS UI/VoiceOver pass.
- **Next wave (in order):**
  1. **macOS Apple Silicon native verification:** AppKit/Metal rendering, traffic lights, Dock, Finder drop, `gitturtle://open`, Quick Look, Shift-click range compare, Interactive Rebase drag-reorder, `QA-146` passive/write sanity, and VoiceOver.
  2. **macOS signing & auto-update:** configure Developer ID signing & Apple notarization (`gitturtle-macos-signing`, `HOSTED_UPLOAD_PLATFORMS`), and design/implement opt-in auto-updates.
  3. **Public release & Linux packages:** configure `gitturtle-release` environment & `v*` tag protection, tag/publish GitHub Releases, and push AUR / Flatpak / `.deb` packages.

## Deferred manual desktop checks (owner-driven)
- Physical macOS Apple Silicon desktop + VoiceOver pass (next wave step 1).
- Live `orca` speech output and multi-character CJK/preedit `fcitx5`/`IBus` typing check on Linux.
- Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held for later waves: macOS Developer ID signing/notarization, opt-in auto-update, `v0.1.0`/`v1.0.0` GitHub Release tagging, and AUR/Flatpak/`.deb` publication.
