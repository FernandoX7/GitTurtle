# Active Development State

> Strictly `<= 60` lines (enforced by `scripts/check-agent-guidance.py`). Overwrite on task close; never append session logs here. Graduate durable lessons into `.agents/skills/` or `docs/decisions/`.

- **Updated:** 2026-12-16
- **Latest green product `main`:** `09699952` (PR `#294`), post-merge `Quality` run [49209310941](https://github.com/FernandoX7/GitTurtle/actions/runs/49209310941) (`12m52s` / `772s`, `26/26` active jobs green, `8/8` `cache-hit=true`, zero cache churn).
- **Wave 2 CI/CD baseline (`docs/ci.md`):**
  - **6-cache V2 `refs/heads/main` footprint:** **`4,494.70 MiB` (`4.39 GiB` / `10.00 GiB` quota)** seeded by `main` `7be3661b` / run [49200156265](https://github.com/FernandoX7/GitTurtle/actions/runs/49200156265) (`22m37s` cold seed, `29/29` active checks green) with superseded pre-Wave-2 caches pruned; confirmed unchanged after PR `#294` merge (`49209310941`).
  - **First warm Wave 2 PR run ([49206358119](https://github.com/FernandoX7/GitTurtle/actions/runs/49206358119), PR `#294` `cfe7b15f`):** **`11m52s` (`712s`) end-to-end** (`-64.8%` vs pre-overhaul warm `main` `33m45s`, `26/26` active jobs green, **`8/8` `cache-hit=true`**, peak `5/5` macOS slots with zero queueing, `0` doctest recompiles, `0` Apple `ld64` `__eh_frame` warnings):
    - `rust-build`: macOS `5m44s` (`278.3s` wall, `3.75 GiB` RSS, `3,718/3,718` tests), Ubuntu `5m14s` (`218.1s` wall, `5.57 GiB` RSS, `4,111/4,111` tests), Arch `6m04s` (`282.6s` wall, `5.58 GiB` RSS, `4,111/4,111` tests).
    - `rust-clippy`: macOS `3m58s` (`192.6s` wall, `2.57 GiB` RSS), Ubuntu `3m14s` (`124.9s` wall, `3.12 GiB` RSS).
    - `rust-release` + `package-transfer`: macOS-26 `7m25s` (`337.9s` wall, `2.90 GiB` RSS), Ubuntu x64 `4m34s` (`199.9s` wall, `3.61 GiB` RSS, transfer `31s`), Ubuntu ARM64 `5m06s` (`222.5s` wall, `3.53 GiB` RSS, transfer `36s`).
- **Local macOS test isolation (`09699952`, `crates/ui` + `crates/app`):**
  - Gated macOS `NSWorkspace::sharedWorkspace()` reads in `gitturtle_ui::a11y::display_preferences()` and AppKit observer registration in `native_accessibility::observe_display_preferences()` on GPUI's runtime test scheduler (`is_test_scheduler(cx)`, matching `gpui-base`).
  - Verified locally on Apple Silicon macOS with System Settings Reduce Motion OFF: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace` (**`3,718 passed, 0 failed, 21 ignored`** across all 19 crates, matching hosted `macos-15` `3,718/3,718`), `cargo test --locked --workspace --doc`, and `ITERATIONS=20` GPUI sweeps all passed.
- **Latest published unified release (macOS + Linux):** **`v0.1.5`** (build `6`, commit `3e5c0be49198`, `release.yml` run `48607241832`) — GitHub Releases, Homebrew tap, `https://gitturtle.com`, and signed APT repo `https://gitturtle.com/apt/`.
- **Agent-agnostic architecture (`ADR 0007`, `docs/agent-guidance.md`):**
  - Removed all vendor instruction shims (`CLAUDE.md`, `crates/*/CLAUDE.md`, `vendor/CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`), deprecated Gemini CLI `.gemini/` files, and `.claude/rules/`, enforced permanently in `scripts/check-agent-guidance.py`; added `crates/AGENTS.md`, `crates/prefs/AGENTS.md`, and `scripts/AGENTS.md` for progressive disclosure.
  - Refactored `.agents/roles/` to tool-neutral semantic frontmatter (`access`, `max_turns`), extended `scripts/dev/sync_adapters.py` to generate Antigravity (`.agents/agents/*.md` for `agy` CLI & App), Claude, and Codex adapters with zero model/effort/temperature pins, moved hooks to shared `scripts/dev/hooks/` wired across `.agents/hooks.json`, `.claude/settings.json`, and `.codex/hooks.json`, and retired stale controller/Claude-only runbooks.
- **Active blockers:** None.
- **Open manual desktop checks:** Live interactive macOS System Settings toggling (Reduce Motion / Increase Contrast / Accent Color) and physical desktop/packaging/AUR/Flathub QA remain deferred (`HOSTED_UPLOAD_PLATFORMS == frozenset({"linux"})`).
- **Next concrete steps:**
  1. Run live interactive macOS desktop QA toggling System Settings -> Accessibility -> Display -> Reduce Motion & Increase Contrast on a non-test build.
  2. Begin the next authorized product milestone on a fresh worktree from `main`.
  3. Cut `v0.1.6` via `release.yml` only when explicitly authorized.
