# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-13
- **Latest green `main`:** `e1f26437` (PR `#292`), hosted `Quality` run [49087128847](https://github.com/FernandoX7/GitTurtle/actions/runs/49087128847) — 100% green across 5 runner classes; 6-cache V2 baseline `4,507.40 MiB` (`4.40 GiB`) vs `10.00 GiB` cap.
- **Active branch / worktree:** `perf/ci-cd-wave2` in `.local/wt/ci-cd-perfection` (Wave 2 Phases 1–2 complete; Phase 3 hosted CI verification next).
- **Wave 2 Phase 1 deliverables (macOS build pruning & cleanup):** `scripts/ci/nextest_targets.py` Linux-only integration test pruning, binary-only `crates/app` (`crates/app/src/main.rs`), deprecated `rustup` docs/workflow cleanup.
- **Wave 2 Phase 2 deliverables (deep `crates/app` modularization & `-O0` dev/test build):**
  - Extracted 8 cold workspace crates inheriting `[profile.release] opt-level = "s"` (`gitturtle-github-ui` 35,748 LOC, `gitturtle-recovery-ui` 33,925, `gitturtle-settings-ui` 27,536, `gitturtle-preview-ui` 23,741, `gitturtle-worker` 14,799, `gitturtle-updater-ui` 9,858, `gitturtle-history-ui` 7,194, `gitturtle-projects-ui` 6,165) plus +26,530 LOC into `gitturtle-ui`, `gitturtle-diff-ui`, and `gitturtle-core` (**185,496 LOC extracted**; `crates/app` reduced `394,807 -> 223,669` LOC, `-43.3%`; 0 dependency cycles; 0 external `Cargo.lock` drift).
  - Retained `opt-level = 3` on hot crates (`gitturtle`, `gitturtle-core`, `gitturtle-diff-model`, `gitturtle-diff-ui`, `gitturtle-preview`, `gitturtle-ui`).
  - Split the 5 remaining monolithic test CGUs (`appearance_tests/`, `recovery_tests/`, `repository_tabs_tests/`, `rewrite_review_tests/`, `theme_editor_tests/`), plus `views/` and `workspace/`, preserving all `3,737` workspace tests.
  - Removed `[profile.dev.package.gitturtle] opt-level = 1` so `gitturtle` builds at `-O0` while the 18 workspace library crates build at `-O1`; kept `CARGO_PROFILE_TEST_CODEGEN_UNITS=128` in `quality.yml` (`43.10s` / `14.41 MiB` vs `51.11s` / `14.36 MiB` at `64`). Added macOS-only `-Wl,-exported_symbol,_main` and `-Wl,-dead_strip` in `crates/app/build.rs`, and updated `check_invariants.py`, `gate.py`, `identity.py`, `test_nextest_targets.py`, `docs/architecture.md`, and `crates/app/AGENTS.md`.
- **Verified locally (macOS, `.local/wt/ci-cd-perfection/.local/target`, post-edit vs `516fdbe1`):**
  - **Test `__TEXT.__eh_frame` (`-O0`):** `14,986,596` B (`14.29 MiB`, `< 15 MiB` and `< 16 MiB`, 0 linker warnings) vs `11.24 MiB` (`-O1` baseline).
  - **Warm incremental rebuild (`touch crates/app/src/main.rs`):** `cargo check` `0.91s`; `cargo test --bin gitturtle --no-run` `6.82s` (`real 6.86s`) vs `40.65s / 41.15s` (**~6.0x faster, -83.2%**).
  - **Release (`cargo build --locked --release -p gitturtle`):** Peak RSS `4,865,900,544` B (`4.5317 GiB <= 4.58 GiB`, **-7.9%** vs `4.9219 GiB`); binary `80,620,448` B (`76.89 MiB <= 83.87 MiB`, **-8.0%** vs `83.57 MiB`); `--build-info` exit `0`.
  - **`scripts/bench-app-review.py`:** `3.6092s` seed+run vs `3.9541s` (**-8.7%**), `after_all_samples` RSS `116,448` KiB (vs `116,976`), `working_cached_grouped_all_50k` `-10.8%` p50 / `-14.3%` p95.
  - **Tests & checks:** `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test --doc`, 18/18 lib crates (`2,126 passed; 0 failed; 9 ignored`), `check-agent-guidance.py`, `check-docs-sync.py`, `check_invariants.py`, `vendor_patch_audit.py`, `tooling_suites.py` (1,307 tests), `collect-third-party-licenses.py` (571 records), and `typos` all exit `0`. `gitturtle --bin gitturtle`: `1,588 passed; 3 failed; 11 ignored` (0 new regressions; same 3 pre-existing `516fdbe1` failures, 1 passes isolated).
- **Unexercised locally:** `cargo-nextest` & `cargo-deny` (not installed), Linux compilation/runtime (`#[cfg(target_os = "linux")]` statically audited), hosted CI wall-time/cache/RSS.
- **Next 3 concrete tasks:**
  1. Wave 2 Phase 3: Run hosted `Quality` on the Wave 2 PR across macOS, Ubuntu, and Arch runners (`cargo-nextest`, `cargo-deny`, CGU `64` vs `128`).
  2. Address any hosted Linux/CI findings and record hosted CI wall-time & cache deltas.
  3. Squash-merge Wave 2 PR to `main` and remove `.local/wt/ci-cd-perfection`.
- **Latest published unified release (macOS + Linux):** **`v0.1.5`** (build `6`, commit `3e5c0be49198`, `release.yml` run `48607241832`) — GitHub Releases, Homebrew tap, `https://gitturtle.com`, and signed APT repo `https://gitturtle.com/apt/`.
- **Governance & deferred manual desktop checks:** 5 protected environments + `v*` tag ruleset live; `HOSTED_UPLOAD_PLATFORMS == frozenset({"linux"})`; physical desktop/packaging/AUR/Flathub checks remain deferred.
