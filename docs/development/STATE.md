# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-14
- **Latest green `main`:** `7be3661b` (Wave 2 PR `#293`), hosted `Quality` run [49200156265](https://github.com/FernandoX7/GitTurtle/actions/runs/49200156265) (`22m37s` cold seed, `29/29` active checks green) — seeded the fresh 6-cache Wave 2 V2 baseline of **`4,494.70 MiB` (`4.39 GiB` / `10.00 GiB` quota)** with superseded pre-Wave-2 caches pruned.
- **Post-Wave-2 cleanup PR `#294` (`wt/post-wave2-cleanup`):** Ready to squash-merge.
  - **Local macOS Reduce Motion test isolation (`crates/ui`, `crates/app`):** Gated macOS `NSWorkspace::sharedWorkspace()` reads in `gitturtle_ui::a11y::display_preferences()` and live AppKit notification registration in `native_accessibility::observe_display_preferences()` on GPUI's runtime test scheduler (`is_test_scheduler(cx)`, matching `gpui-base`). Production macOS display-preference detection and live notifications remain unchanged, while explicit test `cx.set_reduce_motion(true)` is no longer clobbered on window activation (`the_palette_s_query_draws_its_caret_as_it_takes_focus` and `a_page_change_hides_the_tooltip_shown_or_waiting` pass locally with macOS Reduce Motion OFF).
  - **Local verification (Apple Silicon macOS, Reduce Motion OFF):** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace` (`3,719 passed, 0 failed, 21 ignored`, zero `--exclude`), `cargo test --locked --workspace --doc`, `ITERATIONS=20` GPUI sweep + mutation proofs for both new regression tests, `check-agent-guidance.py`, `check-docs-sync.py`, `check_invariants.py`, `vendor_patch_audit.py`, and `typos` all passed.
  - **First warm Wave 2 hosted PR run ([49206358119](https://github.com/FernandoX7/GitTurtle/actions/runs/49206358119), commit `cfe7b15f`):** **`11m52s` (`712s`) end-to-end** (`-64.8%` vs pre-overhaul warm `main` `33m45s`, `26/26` active jobs green, **`8/8` `cache-hit=true`**, zero PR cache writes, peak `5/5` macOS slots with zero queueing):
    - `rust-build-macos`: `5m44s` job (`278.3s` wall / `266.0s` compile, `15.7s` restore, `3.75 GiB` RSS, `0` doctest recompiles, `0` `__eh_frame` warnings, `3,718/3,718` tests in `3m37s–5m31s`, archive `297.88 MiB`).
    - `rust-build-ubuntu`: `5m14s` job (`218.1s` wall / `213.0s` compile, `19.5s` restore, `5.57 GiB` RSS, `0` doctest recompiles, `4,111/4,111` tests in `3m36s–4m56s`, archive `435.77 MiB`).
    - `rust-build-arch`: `6m04s` job (`282.6s` wall / `274.0s` compile, `17.1s` restore, `5.58 GiB` RSS, `0` doctest recompiles, `4,111/4,111` tests in `3m07s–4m00s`, archive `469.24 MiB`).
    - `rust-clippy`: macOS `3m58s` (`192.6s` wall, `2.57 GiB` RSS), Ubuntu `3m14s` (`124.9s` wall, `3.12 GiB` RSS).
    - `rust-release`: macOS-26 `7m25s` (`337.9s` wall, `2.90 GiB` RSS), Ubuntu x64 `4m34s` (`199.9s` wall, `3.61 GiB` RSS), Ubuntu ARM64 `5m06s` (`222.5s` wall, `3.53 GiB` RSS); `package-transfer` verified both Linux artifacts (`31s` / `36s`).
  - **Docs synced:** Updated `docs/ci.md` with the seeded `main` (`49200156265`) 6-cache V2 sizes (`4,494.70 MiB` / `4.39 GiB`) and warm Wave 2 PR `#294` (`49206358119`) timings, and refreshed this file.
- **Latest published unified release (macOS + Linux):** **`v0.1.5`** (build `6`, commit `3e5c0be49198`, `release.yml` run `48607241832`) — GitHub Releases, Homebrew tap, `https://gitturtle.com`, and signed APT repo `https://gitturtle.com/apt/`.
- **Governance & deferred manual desktop checks:** 5 protected environments + `v*` tag ruleset live; `HOSTED_UPLOAD_PLATFORMS == frozenset({"linux"})`; physical desktop/packaging/AUR/Flathub checks remain deferred.
- **Next concrete steps:**
  1. Squash-merge PR `#294`, verify `main`'s post-merge `Quality` run stays 100% green and `gh cache list --limit 100` remains at 6 entries under `10.00 GiB`.
  2. Fast-forward local `main` and remove `.local/wt/post-wave2-cleanup`.
  3. Proceed to the next product milestone or release cut (`v0.1.6`) when authorized.
