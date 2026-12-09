# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-09
- **Latest published macOS release:** **`v0.1.4`** (build `5`, commit `cb04839e3fba`, `release.yml` run `48351547209`, `Quality` `48335013795` `21/21` green, `Dependency advisories` `48335013644` green) — [GitHub Releases](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.4).
  - Governance live: protected environment `gitturtle-release` (`id: 29965987291`, `main`-only, reviewer `FernandoX7`) and active tag protection ruleset `Release tag protection (v*)` (`id: 29002577`, deletion & non-fast-forward blocked). Pre-launch tags `v0.1.0`–`v0.1.3` remain immutable and unpublished.
  - Release hardening merged on `main`: PR `#272` (`23edf17e`, shutdown gate drop-order race), PR `#273` (`961074a3`, headless CI keychain signing + pinned Apple G2 CA), PR `#274` (`0ce483da`, explicit `download-artifact` names), PR `#275` (`0bfe1b58`, yanked `serde*` `1.0.229 -> 1.0.230`), PR `#276` (`cb04839e`, `!cancelled()` on `publish.if` for skipped transitive ancestors).
  - Live `v0.1.4` verification complete: `14/14` asset byte parity vs approved assembly (`6bb3eb4c...`), `12/12` `SHA256SUMS`, dual Apple notarization (`5da298a5...` app `.zip` & `397fd85d...` `ULFO` `.dmg`, both `Accepted`, `0` errors/`0` warnings), `5/5` Sigstore SLSA v1 attestations (`gh attestation verify`), CycloneDX 1.5 SBOM (`943` components), Sparkle EdDSA feed verified, quarantined `.dmg` Gatekeeper (`codesign`, `stapler`, `spctl`, `syspolicy_check distribution`, `gktool scan`), `--build-info`, and isolated native launch. All `GITTURTLE_*_CONTEXT` variables cleared (`[]`).
  - Website & signed Sparkle feed staged (`website/public/updates/macos/{appcast.xml,notes/0.1.4.html}`, homepage + `/install/` + `/install/macos/` + `/releases/` flipped to `v0.1.4`), ready for Cloudflare Pages Direct Upload and live `Check for Updates…` smoke verification.
- **Release guardrails:** Keep `HOSTED_UPLOAD_PLATFORMS = frozenset({"linux"})` and all `GITTURTLE_*_CONTEXT` variables unset outside an active owner-authorized release gate; never mutate pushed `v*` tags; no `website/public/updates/linux.json*` until Linux Slice 5 and Linux release complete.
- **Next wave (in order):**
  1. **Deploy `gitturtle.com` & verify live `Check for Updates…`:** Deploy `website/public/` via Wrangler Direct Upload, run `website/smoke.py`, verify `https://gitturtle.com/updates/macos/appcast.xml` SHA-256 parity, and run live `Check for Updates…` ("You're up to date!") from the downloaded `v0.1.4` `.dmg`.
  2. **Phase 5 Slice 5 — Linux live rehearsal:** Disposable-key minisign upgrade on `~/.local/bin/gitturtle` verifying atomic swap, `single_instance` relaunch, rollback, dual-key rotation, and AUR/`.deb`/Flatpak package-manager deference.
  3. **Public Linux release:** Cut the next immutable `v*` tag with `linux` (or `linux,macos`) + `sign_updates: true`, deploy `website/public/updates/linux.json{,.minisig}`, flip Linux download links, and publish AUR / Flatpak / `.deb` recipes.

## Deferred manual desktop checks (owner-driven)
- Clean-Mac download & true offline stapled Gatekeeper launch on `v0.1.4`.
- Live macOS VoiceOver speech synthesis, Linux `orca` speech synthesis, multi-character CJK IME checks, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held until Linux Slice 5 completes: public Linux binary release, `website/public/updates/linux.json*`, and AUR/Flatpak/`.deb` publication.
