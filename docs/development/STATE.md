# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-09
- **Latest published macOS release:** **`v0.1.4`** (build `5`, commit `cb04839e3fba`, `release.yml` run `48351547209`, `Quality` `48335013795` `21/21` green, `Dependency advisories` `48335013644` green) — [GitHub Releases (`Latest`)](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.4).
  - Governance live: protected environment `gitturtle-release` (`id: 29965987291`, `main`-only, reviewer `FernandoX7`) and active tag protection ruleset `Release tag protection (v*)` (`id: 29002577`). Pre-launch tags `v0.1.0`–`v0.1.3` remain immutable and unpublished.
  - Release hardening merged on `main`: PR `#272` (`23edf17e`), `#273` (`961074a3`), `#274` (`0ce483da`), `#275` (`0bfe1b58`), `#276` (`cb04839e`), `#277` (`61a91d1a`). All `GITTURTLE_*_CONTEXT` variables cleared (`[]`).
  - Live `v0.1.4` verification complete: `14/14` GitHub Release asset parity vs assembly (`6bb3eb4c...`), `12/12` `SHA256SUMS`, dual Apple notarization (`5da298a5...` app `.zip`, `397fd85d...` `ULFO` `.dmg`, both `Accepted`, `0` errors/`0` warnings), `5/5` Sigstore SLSA v1 attestations (`gh attestation verify`), CycloneDX 1.5 SBOM (`943` components), quarantined `.dmg` Gatekeeper & isolated launch.
  - Live website & Sparkle feed deployed: Cloudflare Pages deployment `b71f3dcb-b8cc-47f2-902f-a59d5a80c956` (`https://b71f3dcb.gitturtle.pages.dev`, source `61a91d1a`), `website/smoke.py` 10/10 on preview & `https://gitturtle.com`, live `appcast.xml` (`0e1bf49a...`) & `notes/0.1.4.html` (`b1664a0d...`, detached CSP) SHA-256 parity + EdDSA verified, and live `v0.1.4` `.dmg` **`GitTurtle → Check for Updates…`** reported **"You’re up to date! GitTurtle 0.1.4 is currently the newest version available."** (`SULastCheckTime = 2026-12-09 17:44:19 +0000`, zero errors; host restored).
- **Release guardrails:** Keep `HOSTED_UPLOAD_PLATFORMS = frozenset({"linux"})` and all `GITTURTLE_*_CONTEXT` variables unset outside an active owner-authorized gate; never mutate pushed `v*` tags; no `website/public/updates/linux.json*` until Linux Slice 5 & Linux release complete.
- **Next wave (in order):**
  1. **Phase 5 Slice 5 — Linux live rehearsal:** Disposable-key minisign upgrade on `~/.local/bin/gitturtle` verifying atomic swap, `single_instance` relaunch, rollback, dual-key rotation, and AUR/`.deb`/Flatpak package-manager deference.
  2. **Public Linux release (plus small macOS updater UX polish):** Cut the next immutable `v*` tag with `linux` (or `linux,macos`) + `sign_updates: true`, deploy `website/public/updates/linux.json{,.minisig}`, flip Linux download links, and publish AUR / Flatpak / `.deb` recipes. Also re-query `bridge.read_settings().can_check_for_updates` in `check_for_updates_manual` after Sparkle's first-run permission dialog closes so a follow-up manual check works in the same session.

## Deferred manual desktop checks (owner-driven)
- Clean-Mac download & true offline stapled Gatekeeper launch on `v0.1.4`.
- Live macOS VoiceOver speech synthesis, Linux `orca` speech synthesis, multi-character CJK IME checks, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held until Linux Slice 5 completes: public Linux binary release, `website/public/updates/linux.json*`, and AUR/Flatpak/`.deb` publication.
