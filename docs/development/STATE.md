# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-05
- **Latest `main`:** `89f13cbc` (PR `#263`) — Recorded Apple Silicon macOS `27.2.1` Developer ID signing, Apple notarization (`8256f5f8-b498-47f1-bfcd-3bfa0182bc1d` `Accepted`), stapling, and Gatekeeper / Hardened Runtime verification on `997e4198` (PR `#262` `100755` asset-license fix, Quality `47544305789` 21/21 green; `5/5` secrets provisioned in `gitturtle-macos-signing`).
- **Active branch / PR:** `wt/macos-zip-hygiene` — Normalizes inner `.app` and ZIP `build-info.json` modes to `0755`/`0644` under `umask 077` (keeping private staging/signing dirs `0700`/`0600`), strips host AppleDouble (`._*`/`__MACOSX`) sidecars via `ditto --norsrc --noextattr --noqtn --noacl`, enforces strict fail-fast ZIP hygiene across `package-macos.py`/`sign-macos.py`/`packages.py`/`workflow.py`, and records the owner's Finder unzip + `/Applications` drag-install + launch pass on `997e4198`.
- **Verified locally — macOS ZIP hygiene (`0ab613fd`, macOS `27.2.1` ARM64, Xcode `27.2`):**
  - Ad-hoc distribution archive `GitTurtle-0.1.0-0ab613fdd8da-macos-arm64-release.zip` (`26,427,861 B`, sha256 `2a0b0eba…`, thin `arm64` Mach-O UUID `6E39BDF4-92AF-3717-8C69-252DA45EAC72`): `1,621` entries, `0` `._*`/`__MACOSX` sidecars, `create_system == 3`, strictly `0755` (dirs + `Contents/MacOS/gitturtle`) / `0644` (all other files + `build-info.json`), outer files `0600` in `0700` dir, `packages.verify_payload`/`platform_checks` and `codesign --verify --deep --strict` passed.
  - Disposable stapled `997e4198` copy parity probe (`1,622` entries, `0` `._*`, `26,429,870 B`, no Apple submission): passed `app_snapshot`, `verify_restored_modes`, `codesign --verify --deep --strict`, `xcrun stapler validate`, `spctl` (`source=Notarized Developer ID`), and `syspolicy_check distribution`.
  - Independent read-only security review clean (`0` blocker, `0` major; `4` minor defense-in-depth hardenings applied in `0ab613fd`); Python test suites (`42+32+92+86+5`) passed.
- **Verified locally — macOS Developer ID signing & Gatekeeper (`997e4198`, macOS `27.2.1` ARM64):**
  - `GitTurtle-0.1.0-aarch64-apple-darwin-997e4198e770-notarized.zip` (`27,013,434 B`, sha256 `9d7f9a68…`, `Developer ID Application: CloakShell LLC (MPVXFK9R85)`, Mach-O UUID `889CCFB1-DAAC-313C-BBCE-52A8C2711740`, Hardened Runtime, empty entitlements `{}`): **owner confirmed** Finder unzip, drag-install to `/Applications/GitTurtle.app`, and clean launch with no Gatekeeper block (in addition to earlier `spctl`, `syspolicy_check`, Safari-quarantined `gktool scan`, and live `csops` `0x22011311` launch).
  - `gitturtle-macos-signing`: `required_reviewers: FernandoX7`, `main`-only policy, `5/5` secrets provisioned, `GITTURTLE_SIGNING_CONTEXT` and `GITTURTLE_RELEASE_CONTEXT` intentionally unset; no tags or releases created.
- **Verified locally — Native desktop QA:**
  - **Apple Silicon macOS `27.2.1` (`103d381b`):** dark/light/follow-system launch, layouts, densities, `18 pt`, menus/shortcuts, `NSOpenPanel`, LaunchServices drop & `gitturtle://open`, PDFKit, Quick Look, PNG/AVIF/JP2, Markdown+Mermaid, Metal 3D GLB, PR `#255`, `QA-146`, live `AXUIElement`, dead-key IME, masked `AXSecureTextField`.
  - **Omarchy 4.5 ARM64 Wayland (`046a6b0a`):** Hyprland `0.56.2` reduced-motion fix (PR `#258`), PR `#255`, PR `#256` AT-SPI & `zwp_text_input_v3`, confined helpers, and live `gitturtle.com` deploy (`80e7d694-da8b-4a7e-848e-9dadf04281c2`).
- **Next wave (in order):**
  1. **macOS `.dmg` packaging & live notarization rehearsal (Slice 2):** run live Apple notarization covering both `.zip` and `.dmg`.
  2. **Public `v0.1.0` release & Linux packages:** configure `gitturtle-release` environment & `v*` tag protection, set `GITTURTLE_SIGNING_CONTEXT` / `GITTURTLE_RELEASE_CONTEXT` when authorized, rehearse & publish `release.yml`, push AUR / Flatpak / `.deb` recipes, and flip `gitturtle.com` download links.
  3. **Post-`v0.1.0` (held):** opt-in auto-update design/implementation after explicit owner approval of the passive-network policy amendment.

## Deferred manual desktop checks (owner-driven)
- True offline (network-disabled) stapled Gatekeeper launch and separate clean-Mac download test (Finder unzip, `/Applications/GitTurtle.app` drag-install, and clean launch passed on `997e4198`).
- Live macOS VoiceOver speech synthesis and multi-character CJK/Pinyin IME check (`AXUIElement` tree and `U.S.` dead-key IME verified).
- Live Linux `orca` speech synthesis, multi-character CJK/preedit `fcitx5`/`IBus` typing, and Ubuntu 24.04 x86-64 GNOME physical desktop pass.
- Held for release wave: `v0.1.0`/`v1.0.0` GitHub Release tagging, `GITTURTLE_SIGNING_CONTEXT`, `GITTURTLE_RELEASE_CONTEXT`, `HOSTED_UPLOAD_PLATFORMS` decision, and AUR/Flatpak/`.deb` publication.
