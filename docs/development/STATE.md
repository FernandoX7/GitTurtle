# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-09
- **Latest published macOS release:** **`v0.1.4`** (build `5`, commit `cb04839e3fba`, `release.yml` run `48351547209`, `Quality` `48335013795` `21/21` green, `Dependency advisories` `48335013644` green) — [GitHub Releases (`Latest`)](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.4) & [Homebrew Cask tap](https://github.com/FernandoX7/homebrew-tap).
  - Governance live: protected environment `gitturtle-release` (`id: 29965987291`, `main`-only, reviewer `FernandoX7`) and active tag protection ruleset `Release tag protection (v*)` (`id: 29002577`). Pre-launch tags `v0.1.0`–`v0.1.3` remain immutable and unpublished.
  - Linux updater hardening (Slice 1) merged on `main`: PR `#281` (`a1a6adb5`, `Quality` `48427037666` green). All `GITTURTLE_*_CONTEXT` variables cleared (`[]`).
- **Active branch (`wt/linux-cosmic-qa`):** Pop!_OS 26.04 LTS COSMIC 1.12.0 Wayland live desktop QA, Ubuntu 24.04 (`glibc 2.39`) forward-compat check, owner-confirmed `.deb` install/purge verification, and 7 real defects fixed (no public releases, website uploads, or AUR/Flathub pushes):
  - Fixed `scripts/package-deb.sh` format-2 `build-info.json` (`compiled_identity`) validation, dynamic `libc6` `GLIBC_*` floor detection (`>= 2.39` / `>= 2.43` on Pop!_OS 26.04), and `umask 022` `0755` directory modes, plus AppStream `<developer>` metadata (`com.gitturtle.GitTurtle.metainfo.xml`).
  - Fixed `vendor/gpui-pre-linux` live COSMIC `accent-color` `ad` array `SettingChanged` parsing (`xdg_desktop_portal.rs`) and `wl_compositor` v5 `wl_surface::Event::Enter`/`Leave` fractional-scale overwrite (`wayland/window.rs`).
  - Wired `gpui_linux::active_window_identifier()` (250 ms bounded wait) into `OpenURI.OpenFile` (`crates/app/src/system_preview.rs`, `launch.rs`).
  - Fixed `crates/git-core` `work_tree_git_reads` `core.repositoryformatversion < -1` parity across Git <= 2.55 (Pop!_OS 26.04 `git 2.53.0`) and Git >= 2.56, plus `updater::ui_tests::open_app_window` `allow_parking()` determinism.
  - Completed owner-confirmed local `.deb` install (`dist/gitturtle_0.1.4_amd64.deb`, `70705749`), live `/usr/bin/gitturtle` Tier-5 `Debian / Ubuntu (dpkg)` (notify-only) check, and clean `sudo apt purge gitturtle` verification; 3 pre-existing Settings/a11y polish findings kept for a separate follow-up PR.
- **Release guardrails:** Keep `HOSTED_UPLOAD_PLATFORMS = frozenset({"linux"})` and all `GITTURTLE_*_CONTEXT` variables unset outside an active owner-authorized gate; never mutate pushed `v*` tags; no `website/public/updates/linux.json*` until Linux Slice 5 & Linux release complete.
- **Next wave (in order):**
  1. **Phase 5 Slice 5 — Linux live rehearsal:** Disposable-key minisign upgrade on `~/.local/bin/gitturtle` verifying atomic swap, `single_instance` relaunch, rollback, dual-key rotation, and AUR/`.deb`/Flatpak package-manager deference.
  2. **Settings/a11y follow-up polish:** Address the 3 pre-existing Settings/a11y polish findings noted during Pop!_OS 26.04 live verification in a dedicated PR.
  3. **Public Linux release:** Cut the next immutable `v*` tag with `linux` (or `linux,macos`) + `sign_updates: true`, deploy `website/public/updates/linux.json{,.minisig}`, flip Linux download links, and publish AUR / Flatpak / `.deb` recipes.

## Deferred manual desktop checks (owner-driven)
- Clean-Mac download & true offline stapled Gatekeeper launch on `v0.1.4`.
- Live macOS VoiceOver speech synthesis, Linux `orca` speech synthesis, multi-character CJK IME checks, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held until Linux Slice 5 completes: public Linux binary release, `website/public/updates/linux.json*`, and AUR/Flatpak/`.deb` publication.
