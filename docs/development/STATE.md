# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-09
- **Latest published macOS release:** **`v0.1.4`** (build `5`, commit `cb04839e3fba`, `release.yml` run `48351547209`, `Quality` `48335013795` `21/21` green, `Dependency advisories` `48335013644` green) — [GitHub Releases (`Latest`)](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.4) & [Homebrew Cask tap](https://github.com/FernandoX7/homebrew-tap).
  - Governance live: protected environment `gitturtle-release` (`id: 29965987291`, `main`-only, reviewer `FernandoX7`) and active tag protection ruleset `Release tag protection (v*)` (`id: 29002577`). Pre-launch tags `v0.1.0`–`v0.1.3` remain immutable and unpublished.
  - Release hardening merged on `main`: PR `#272` (`23edf17e`), `#273` (`961074a3`), `#274` (`0ce483da`), `#275` (`0bfe1b58`), `#276` (`cb04839e`), `#277` (`61a91d1a`), `#278` (`73ed95b5`), `#279` (`300ebfaa`). All `GITTURTLE_*_CONTEXT` variables cleared (`[]`).
  - Live `v0.1.4` verification complete: `14/14` GitHub Release asset parity vs assembly (`6bb3eb4c...`), `12/12` `SHA256SUMS`, dual Apple notarization, `5/5` Sigstore SLSA v1 attestations, CycloneDX 1.5 SBOM, quarantined `.dmg` Gatekeeper & isolated launch, official Homebrew Cask tap (`FernandoX7/homebrew-tap`), and live Cloudflare Pages website & Sparkle feed.
- **Active branch (`linux-updater-hardening`):** Pre-release Linux updater, fail-closed UX, confined-helper, macOS manual-check, and `.deb`/AUR packaging-metadata hardening (code, tests, and synced docs only; no tags, releases, or feed/store uploads):
  - `umask 0002` / `0700`-confined `0777` & strict UPG + POSIX ACL directory hardening (`scripts/install-linux.py`, `crates/updater/src/install.rs`, `crates/updater/src/origin.rs`).
  - `--user` Flatpak `verify_system_tool` (`ST_RDONLY` `/usr/bin/*` leaf opened `O_RDONLY | O_NOFOLLOW | O_CLOEXEC`, host checks unrelaxed).
  - Post-relaunch `flock` bounded retry (`~2 s`, strictly `AlreadyLocked`) and `single_instance` listener restore on relaunch rollback.
  - Corrupt `updater-state.json` inline `reset_error`, `reset_in_flight` button disable, and single-path rendering in Settings & modal.
  - Confined-helper stop-timeout handling on restart-install vs graceful quit, `SYS_close_range` `ENOSYS | EPERM` fallback (`pdf_helper.rs`), macOS Sparkle `can_check_for_updates` re-query + Settings refresh, `.deb` control/AppStream metainfo + AUR `curl` `optdepends`, and cross-platform skill sync.
- **Release guardrails:** Keep `HOSTED_UPLOAD_PLATFORMS = frozenset({"linux"})` and all `GITTURTLE_*_CONTEXT` variables unset outside an active owner-authorized gate; never mutate pushed `v*` tags; no `website/public/updates/linux.json*` until Linux Slice 5 & Linux release complete.
- **Next wave (in order):**
  1. **Phase 5 Slice 5 — Linux live rehearsal:** Disposable-key minisign upgrade on `~/.local/bin/gitturtle` verifying atomic swap, `single_instance` relaunch, rollback, dual-key rotation, and AUR/`.deb`/Flatpak package-manager deference.
  2. **Public Linux release:** Cut the next immutable `v*` tag with `linux` (or `linux,macos`) + `sign_updates: true`, deploy `website/public/updates/linux.json{,.minisig}`, flip Linux download links, and publish AUR / Flatpak / `.deb` recipes.

## Deferred manual desktop checks (owner-driven)
- Clean-Mac download & true offline stapled Gatekeeper launch on `v0.1.4`.
- Live macOS VoiceOver speech synthesis, Linux `orca` speech synthesis, multi-character CJK IME checks, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held until Linux Slice 5 completes: public Linux binary release, `website/public/updates/linux.json*`, and AUR/Flatpak/`.deb` publication.
