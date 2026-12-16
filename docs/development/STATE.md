# Active Development State

> `<= 60` lines / `<= 2048` B (`scripts/check-agent-guidance.py`). Overwrite on close; graduate durable rules into code/lints/tests (`scripts/dev/check_invariants.py`) or `docs/decisions/`.

- **Updated:** 2026-12-16
- **Green `main`:** `09699952` (PR `#294`), `Quality` run [49209310941](https://github.com/FernandoX7/GitTurtle/actions/runs/49209310941) (`12m52s`, `26/26` green, `8/8` cache hits).
- **CI baseline (`docs/ci.md`):** 6-cache V2 `4.39 / 10 GiB` (seeded `7be3661b`); warm PR `11m52s` (`-64.8%`, `3,718` macOS / `4,111` Linux tests).
- **macOS test isolation (`09699952`):** `a11y::display_preferences()` & `observe_display_preferences()` gated on `is_test_scheduler(cx)` (`3,718/3,718` local).
- **Release:** `v0.1.5` (build `6`, `3e5c0be49198`) — GitHub Releases, Homebrew, `gitturtle.com`, APT.
- **Agent invariants (`ADR 0007`, `docs/agent-guidance.md`):** `AGENTS.md` (`<= 2048` B) + `check_invariants.py` + shared hooks (`.agents`, `.claude`, `.codex`); zero vendor shims/skills/roles (headless + GPUI ablated).
- **Blockers:** None.
- **Open manual QA:** Live macOS Reduce Motion / Increase Contrast / Accent Color toggling; physical desktop/AUR/Flathub QA (`HOSTED_UPLOAD_PLATFORMS == frozenset({"linux"})`).
- **Next:**
  1. Live macOS Accessibility Display toggling QA on a non-test build.
  2. Next authorized milestone on a fresh worktree from `main`.
  3. Cut `v0.1.6` via `release.yml` only when explicitly authorized.
