# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-10
- **Latest published macOS release:** **`v0.1.4`** (build `5`, commit `cb04839e3fba`, `release.yml` run `48351547209`, `Quality` `48335013795` `21/21` green, `Dependency advisories` `48335013644` green) — [GitHub Releases (`Latest`)](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.4) & [Homebrew Cask tap](https://github.com/FernandoX7/homebrew-tap).
  - Governance live: protected environment `gitturtle-release` (`id: 29965987291`, `main`-only, reviewer `FernandoX7`) and active tag protection ruleset `Release tag protection (v*)` (`id: 29002577`). Pre-launch tags `v0.1.0`–`v0.1.3` remain immutable and unpublished.
  - Merged on `main`: Linux updater hardening (`a1a6adb5`), Pop!_OS 26.04 LTS COSMIC Wayland QA & `.deb` fixes (`57e32e65`), and Phase 5 Slice 5 Linux live updater rehearsal & explicit quit-mode fix. All `GITTURTLE_*_CONTEXT` variables cleared (`[]`).
- **Completed (`wt/linux-release-deb-aur` — `v0.1.5` prep, pipeline & tests only):**
  - Wired deterministic direct `.deb` (`amd64` + `arm64`) generation and verification into `scripts/release/workflow.py` (`prepare()` invokes `scripts/package-deb.sh` on the verified Linux bundle, runs `verify_deb_archive()` for `dpkg-deb -I`/`-c`, `desktop-file-validate`, and binary SHA-256 parity with `.tar.gz`, emits `.deb.sha256` + `.deb.manifest.json`, and records `receipt.json["deb"]`; `assemble()` re-verifies `.deb` sidecars + archive parity and includes `.deb*` in `SHA256SUMS`, `release-manifest.json`, `RELEASE_NOTES.md`, GitHub Release assets, and `actions/attest-build-provenance`; `scripts/release/github.py` asset bound raised to `40` for full 31-asset combined releases).
  - Added zero-network, fail-closed `scripts/release/update-aur-package.py` (`--version`, `--commit`, `--checksums`, `--pkgrel`, `--check`) plus `scripts/ci/tests/test_release_aur_package.py` and expanded `scripts/ci/tests/test_release_workflow.py`; synced `docs/releases.md`, `packaging/aur/README.md`, and `STATE.md` while keeping checked-in `not-released` AUR placeholders, `website/`, and tags untouched (no public Linux release cut).
- **Release guardrails:** Keep `HOSTED_UPLOAD_PLATFORMS = frozenset({"linux"})` and all `GITTURTLE_*_CONTEXT` variables unset outside an active owner-authorized gate; keep `sign-linux-updates` signing strictly `.tar.gz` + `linux.json` (never `.deb`); never mutate pushed `v*` tags; no `website/public/updates/linux.json*` until an owner-authorized public Linux release tag is cut.
- **Next wave (in order):**
  1. **Settings/a11y & packaging follow-up polish:** Address pre-existing Settings/a11y findings (`diff`/`terminal` icons in `settings.rs`, `static_text` for Updates summary/corrupt text, `accesskit_unix` disabled->enabled Action refresh, `Switch` `on_a11y_action(Click)` for partially scrolled switches) and tighten `scripts/package-deb.sh` empty `compiled_identity: {}` handling.
  2. **Public Linux release:** Cut the next immutable `v*` tag with `linux` (or `linux,macos`) + `sign_updates: true`, deploy `website/public/updates/linux.json{,.minisig}`, flip Linux download links, and publish AUR (`update-aur-package.py`) / Flatpak recipes.

## Deferred manual desktop checks (owner-driven)
- Clean-Mac download & true offline stapled Gatekeeper launch on `v0.1.4`.
- Live macOS VoiceOver speech synthesis, Linux `orca` speech synthesis, multi-character CJK IME checks, interactive COSMIC `FileChooser` space-path selection, and Ubuntu 24.04 x86-64 GNOME + Arch/Omarchy AUR physical desktop passes.
