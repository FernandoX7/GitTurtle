# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-13
- **Latest green `main`:** `e1f26437` (PR `#292`), hosted `Quality` run [49087128847](https://github.com/FernandoX7/GitTurtle/actions/runs/49087128847) — 100% green (29 passed, `Image privacy` skipped `no-images`, `Quality gate` green):
  - `Rust build · macos-15` `16m17s`, `ubuntu-24.04` `16m34s`, `archlinux` `17m24s`; `Rust release · macos-26` `9m23s`, `ubuntu-24.04` `10m17s`, `ubuntu-24.04-arm` `10m03s`; `Rust Clippy` `9m30s` (macOS) / `5m55s` (Ubuntu); macOS shards `5m23s–7m01s` (`3,716` run/passed), Ubuntu shards `3m41s–4m45s`, Arch shards `3m23s–4m42s`.
  - **6-cache `refs/heads/main` baseline:** all 6 suffix-free V2 entries saved cleanly at **`4,507.40 MiB` (`4.40 GiB`) vs `10.00 GiB` cap** (`debug`: `811.03 MiB` Arch, `811.85 MiB` Ubuntu, `667.78 MiB` macOS; `release`: `790.86 MiB` Ubuntu x64, `775.89 MiB` Ubuntu ARM64, `650.00 MiB` macOS; 2 generations fit at `8.80 GiB`).
  - **Cargo 1.100 V2 accounting verified in production:** `macos-build` (`retained_vendor_bytes` `167.8 MB` / 10 pkgs, `96.1%` target classified across `1,089` libs / `156` native / `3,428` fingerprints), `ubuntu-build` (`240.5 MB`, `96.6%`), `arch-build` (`240.4 MB`, `96.6%`), `macos-release` (`197.7 MB`, `94.1%`); exact `projection_verification` on all 4 jobs.
- **Active branch / worktree:** `perf/ci-cd-wave2` in `.local/wt/ci-cd-perfection` (Wave 2 Phase 1 complete; Phase 2 next).
- **Wave 2 Phase 1 deliverables (macOS build pruning & post-PR-#292 cleanup):**
  - Added fail-closed stdlib-only `scripts/ci/nextest_targets.py` + `scripts/ci/tests/test_nextest_targets.py` + full-plan routing in `scripts/ci/changes.py`: skips `crates/app/tests/*.rs` on macOS only when crate-level `#![cfg(...)]` unambiguously restricts to `target_os = "linux"` (auto-includes any cross-platform/malformed/symlinked test).
  - Removed vestigial `crates/app` `[lib]` target (`crates/app/src/lib.rs` -> `crates/app/src/main.rs`, `[[bin]]` only with `test = true`, `doc = false`), eliminating both the non-test `gitturtle` `[lib]` (`131.2s`) and `[[bin]]` (`3.5s`) compilations on macOS while keeping `cargo test --locked --workspace --doc` at `0` extra units (Cargo 1.100 `--doc` ignores `[lib] doctest = false`); updated Linux build jobs to `--workspace --lib --bins --tests`.
  - Removed leftover deprecated `rustup show active-toolchain` in `rust-build-arch` (`quality.yml`) and `docs/linux.md`; updated stale macOS 5-slot comment in `scripts/ci/changes.py` and synced docs/skills/adapters (`docs/ci.md`, `crates/app/AGENTS.md`, `.agents/skills/gitturtle-performance/SKILL.md`).
- **Verified locally (macOS, `.local/wt/ci-cd-perfection/.local/target`):**
  - `--unit-graph` and real `cargo test` confirmed `0` non-test `gitturtle` lib/bin units on macOS, exact `3,716` active macOS tests (`3,737` total, `21` ignored) across all 11 crates + 25 non-Linux integration tests, and `0` recompiled units in `cargo test --locked --workspace --doc` across all 10 library crates.
  - Passed: `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `tooling_suites.py` (`1,303` tests), `check-agent-guidance.py`, `check-docs-sync.py`, `check_invariants.py`, `vendor_patch_audit.py`, `actionlint`, `typos`.
- **Unexercised locally:** `cargo-nextest`, `cargo-deny`, Linux seccomp integration execution & `libdav1d_elf.py` (exercised by Linux CI on `--lib --bins --tests`), and hosted warm-cache/post-pruning wall time.
- **Next 3 concrete tasks:**
  1. Wave 2 Phase 2: Deep `crates/app` modularization, split remaining 5 monolithic test CGUs, and remove `[profile.dev.package.gitturtle] opt-level = 1`.
  2. Wave 2 Phases 3–4: Complete remaining CI/CD perfection phases on `perf/ci-cd-wave2` and validate hosted `Quality` across all 5 runner classes.
  3. Squash-merge Wave 2 PR to `main` and remove `.local/wt/ci-cd-perfection`.
- **Latest published unified release (macOS + Linux):** **`v0.1.5`** (build `6`, commit `3e5c0be49198`, `release.yml` run `48607241832`) — GitHub Releases, Homebrew tap, `https://gitturtle.com`, and signed APT repo `https://gitturtle.com/apt/`.
- **Governance & deferred manual desktop checks:** 5 protected environments + `v*` tag ruleset live; `HOSTED_UPLOAD_PLATFORMS == frozenset({"linux"})`; physical Apple Silicon Homebrew/`v0.1.6` Sparkle/Gatekeeper, VoiceOver/`orca`, CJK IME, COSMIC `FileChooser`, `x86_64` Arch AUR, `aarch64` Flatpak, and Ubuntu 24.04 GNOME checks deferred; AUR `gitturtle-bin` (HTTP 503) & Flathub (`#557`) upstream-blocked.
