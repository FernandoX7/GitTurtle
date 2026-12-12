# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-12
- **Active branch / worktree:** `feat/ci-cd-overhaul` in `.local/wt/ci-cd-overhaul`
- **CI/CD overhaul — Phase 1 of 6 completed (CI/CD Foundation):**
  - Repaired Cargo 1.100 V2 cache accounting/keys in `.github/actions/setup-rust/cache.py` (`add-rust-environment-hash-key: false`, macOS major.minor, workspace version normalization, Ubuntu direct ABI closure), fixed change routing & 5-slot macOS concurrency in `scripts/ci/changes.py`, decoupled Linux/macOS release lanes in `quality.yml`/`release.yml`, pre-filtered Xcode via `plistlib`, and short-circuited warm weekly cache-seed runs.
- **CI/CD overhaul — Phase 2 of 6 completed (Dependency, Toolchain & Security Update):**
  - **GitHub Actions (live-verified latest stable):** `actions/checkout` `v7.0.1` (`3d3c42e5`), `actions/upload-artifact` `v7.0.2` (`cf430e03`), `actions/download-artifact` `v8.0.2` (`9000827c`), `actions/attest-build-provenance` `v4.2.2` (`4d101475`), `Swatinem/rust-cache` `v2.9.3` (`d1527c8f`). Excluded `!vendor/**/*.md` from `advisories.yml` `paths:`.
  - **Pinned CI/release tools & Arch digest (SHA-256 verified):**
    - `zizmor`: `1.32.0` -> `1.33.1` (`quality.yml`).
    - `cargo-deny`: `0.21.0` -> `0.22.3` (`advisories.yml` + `release.yml`, in sync).
    - `minisign`: `2.0.0` -> `2.0.1` (`release.yml`, `scripts/release/updater-config.json`, `scripts/release/update_feed.py`, docs).
    - `archlinux:base-devel`: refreshed `sha256:8745817f...` (2026-09-21) -> `sha256:4ae23828f35c51930f5c86bb48832100e371907cd9762bd1a1ff5dcee6dae062` (`linux/amd64` `sha256:6fffcf3b...`, 2026-12-07).
    - Already latest stable: `cargo-nextest` `0.9.152`, `actionlint` `1.7.12`, `Sparkle` `2.10.1`.
  - **Rust toolchain & workspace dependencies:**
    - Upgraded `rust-toolchain.toml` `1.100.0` -> `1.100.1` (workspace MSRV remains `"1.100"`), synced docs and website install guides.
    - Upgraded direct crates: `resvg` `0.50.0` -> `0.51.0` (migrated `crates/preview/src/lib.rs` `decode_svg` to `usvg::Resolvers` + `FontdbResolver::system()` with `image_href` resolvers disabled and added SVG text/`file://`/`feImage` tests), `objc2` `0.6.4` -> `0.6.5` (autoreleased return fix #861), `ignore` `0.4.34` -> `0.4.35`, `minisign-verify` `0.3.0` -> `0.3.2`, `unicode-segmentation` `1.13.3` -> `1.14.0`, `moxcms` `0.8.1` -> `0.8.2` (including Linux `avif.rs` scan pin).
    - Updated `Cargo.lock` (210 changed, 5 added, 5 removed), `docs/licenses/dependencies.json` (9 bumped crates), `THIRD_PARTY_NOTICES.md` + website notices, `packaging/flatpak/cargo-sources.json` (930 crates), and `.github/actions/setup-rust/cache.py` + `test_rust_cache.py` (`cc` `1.4.5` -> `1.14.0` adding `CPPFLAGS`, `CXXSTDLIB_STATIC`, `CARGO_CFG_SANITIZE`; `yeslogic-fontconfig-sys` `6.0.1` -> `6.0.2`).
  - **Intentionally held pins:**
    - Vendored compatibility set (`gpui-kit =0.10.0`, `gpui-pre-* =0.3.12`, `accesskit_*`, `accesskit_consumer =0.38.0`) + coupled `ashpd =0.13.13`, `oo7 =0.6.0`, `notify =8.2.0` (preserves 9-crate vendored stack without duplicate graphs; `mermaid-rs-renderer =0.3.1` is latest).
    - Linux-only `hayro =0.9.0` / `hayro-jpeg2000 =0.5.0` (breaking `0.10`/`0.6` APIs untestable natively on macOS); `moxcms` held on `0.8.2` (matches `image 0.25.10`); `notify-rust` held at `4.18.2` in `Cargo.lock` (avoids duplicating `zbus 6` alongside `zbus 5` on Linux); `Sparkle` held at `2.10.1` (`2.11.0-beta.2` is pre-release).
- **Next phase:** **Phase 3 of 6** — 31x `ncc.c` Privacy Engine, Python Test Suite Overhaul & Local `gate.py` / Pre-Push Parallelism (on shared branch `feat/ci-cd-overhaul`).
- **Latest published unified release (macOS + Linux):** **`v0.1.5`** (build `6`, commit `3e5c0be49198`, `release.yml` run `48607241832`) — GitHub Releases, Homebrew tap, `https://gitturtle.com`, and signed APT repo `https://gitturtle.com/apt/`.
- **Governance & guardrails:** 5 protected environments (`gitturtle-macos-signing`, `gitturtle-sparkle-signing`, `gitturtle-linux-signing`, `gitturtle-apt-signing`, `gitturtle-release`) and active `v*` tag ruleset live; all `GITTURTLE_*_CONTEXT` variables empty; `HOSTED_UPLOAD_PLATFORMS == frozenset({"linux"})`.

## Deferred manual desktop checks (owner-driven)
- Physical Apple Silicon macOS checks (`v0.1.5` Homebrew audit, live Sparkle delta upgrade on `v0.1.6`, clean-Mac offline stapled Gatekeeper launch) and `sqv >= 1.2` standalone cross-check.
- Live macOS VoiceOver / Linux `orca` speech synthesis, multi-character CJK IME checks, interactive COSMIC `FileChooser` space-path selection, `x86_64` physical Arch/Omarchy AUR check, `aarch64` Flatpak hardware build, and Ubuntu 24.04 GNOME physical desktop pass.
- Upstream-blocked distribution pushes: AUR `gitturtle-bin` (`https://aur.archlinux.org/register` HTTP 503) and Flathub (`flathub/org.freedesktop.Sdk.Extension.rust-stable#557`).
