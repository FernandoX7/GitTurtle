# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-12
- **Active branch / worktree:** `feat/ci-cd-overhaul` in `.local/wt/ci-cd-overhaul`
- **CI/CD overhaul — Phase 1 of 6 completed (CI/CD Foundation):**
  - **Cargo 1.100.0 V2 cache accounting & cache-key fixes (`.github/actions/setup-rust/cache.py`, `action.yml`):**
    - Repaired `package_artifact_bytes()` and `payload_snapshot()` for Cargo 1.100 V2 `build/<pkg>/<hash>/{out,fingerprint,run}` (preserving hyphenated crate names for selective eviction and accurately reporting `libraries`, `fingerprints`, and `native_generated`, with clean V1 fallback).
    - Made `CI_RUST_CACHE_KEY` a strict superset of `Swatinem/rust-cache` (`RUSTC_WORKSPACE_WRAPPER`, `CARGO_ENCODED_RUSTDOCFLAGS`, `RUSTC_FORCE_RUSTC_VERSION`, `LDFLAGS_*`, `CARGO_{UNSTABLE,PATCH,SOURCE,ENV,REGISTRIES}_*`, plus untracked `.cargo/config*` guard) and enabled `add-rust-environment-hash-key: false` on restore/save so `release.yml` reuses `quality.yml` release caches without splitting on `RUST_BACKTRACE`.
    - Fixed 3 cache-splitting bugs: macOS `native_identity()` hashes `sw_vers -productVersion` major.minor; `source_identity()` normalizes workspace member `version` fields while keeping vendored/registry versions strict; Ubuntu `native_identity()` hashes direct ABI packages + lockstep `=` runtime deps (`direct` mode, 49 packages instead of 160-package recursive closures pulling in `python3.12`/`libicu74`/`libsqlite3-0`/`libexpat1`).
    - Replaced `rustup show active-toolchain` auto-install with `rustup toolchain install --no-self-update` and replaced `GIT_CONFIG_GLOBAL: /dev/null` in `release.yml` with `$RUNNER_TEMP/gitturtle-ci-gitconfig`.
  - **Change routing & 5-slot macOS concurrency fix (`scripts/ci/changes.py`):**
    - Routed `.github/workflows/release.yml`, Homebrew cask, and AUR `PKGBUILD`/`.SRCINFO` to `tooling`, and `sync-release-docs.py`/`prepare-post-release.py` to `tooling` + `website`, keeping `packaging/flatpak/**`, `scripts/release/updater-config.json`, `workflow.py`, `macos_bundle.py`, and `scripts/package-*.sh` in `full_plan()`.
    - Exempted `docs/development/STATE.md` and non-tooling Markdown under `docs/development/` from `tooling: true`.
    - Preserved classified lanes on `push: main` so pure product merges run `<= 5` macOS jobs with zero slot starvation.
  - **Compile, test, Xcode selection & workflow decoupling wins:**
    - Scoped self-dev-dep `gitturtle` (`test-support`) in `crates/app/Cargo.toml` to Linux, set `[[bin]] test = false`, switched `quality.yml` nextest to `--lib --tests` + `--partition "hash:$SHARD/$SHARDS"`, and switched `quality.yml` + `scripts/gate.py` doctests to `cargo test --locked --workspace --doc`.
    - Pre-filtered `/Applications/Xcode*.app` via `plistlib` on `Contents/version.plist` in `scripts/release/workflow.py select_xcode()`.
    - Split `rust-release` into `rust-release-linux` + `rust-release-macos` in `quality.yml` (preserving exact rendered job names required by `scripts/release/github.py`) so `package-transfer` depends only on `rust-release-linux`, and split `build` into `build-linux` + `build-macos` in `release.yml` so Linux signing jobs overlap with macOS build/signing.
    - Short-circuited warm weekly `schedule` cache-seed runs (skipping `ci-tests` and post-setup build/test/finish steps on exact cache hits).
- **Next phase:** **Phase 2 of 6** — Full Dependency, Toolchain & Security Update (on shared branch `feat/ci-cd-overhaul`).
- **Latest published unified release (macOS + Linux):** **`v0.1.5`** (build `6`, commit `3e5c0be49198`, `release.yml` run `48607241832`) — GitHub Releases, Homebrew tap, `https://gitturtle.com`, and signed APT repo `https://gitturtle.com/apt/`.
- **Governance & guardrails:** 5 protected environments (`gitturtle-macos-signing`, `gitturtle-sparkle-signing`, `gitturtle-linux-signing`, `gitturtle-apt-signing`, `gitturtle-release`) and active `v*` tag ruleset live; all `GITTURTLE_*_CONTEXT` variables empty; `HOSTED_UPLOAD_PLATFORMS == frozenset({"linux"})`.

## Deferred manual desktop checks (owner-driven)
- Physical Apple Silicon macOS checks (`v0.1.5` Homebrew audit, live Sparkle delta upgrade on `v0.1.6`, clean-Mac offline stapled Gatekeeper launch) and `sqv >= 1.2` standalone cross-check.
- Live macOS VoiceOver / Linux `orca` speech synthesis, multi-character CJK IME checks, interactive COSMIC `FileChooser` space-path selection, `x86_64` physical Arch/Omarchy AUR check, `aarch64` Flatpak hardware build, and Ubuntu 24.04 GNOME physical desktop pass.
- Upstream-blocked distribution pushes: AUR `gitturtle-bin` (`https://aur.archlinux.org/register` HTTP 503) and Flathub (`flathub/org.freedesktop.Sdk.Extension.rust-stable#557`).
