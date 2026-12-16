# Development agent guidance

GitTurtle ships zero AI product features. Development-time agent rules follow one minimal root [AGENTS.md](../AGENTS.md) (`<= 2048` bytes) backed by executable checks rather than unstructured skills, roles, or spec prose (validated by blinded ablation eval):

- **Executable invariants (`scripts/dev/check_invariants.py`):** crate safety (`forbid(unsafe_code)`, `deny(clippy::unwrap_used)` across all 19 crates), crate dependency graph, workspace manifest/profile invariants, Git passive/redaction builders, preview/headless purity & FFI allowlist, UI render non-blocking, `cfg(target_os = "macos")` copy guards, zero `#[gpui::test]` retries, GPUI scale-after-resize test order, `UpdaterError: Copy`, prefs forward compatibility, SHA-pinned GitHub Actions, and stdlib-only core scripts.
- **Git & runtime hooks:** `.githooks/` (`scripts/dev/guards.py`: Conventional Commits, zero AI trailers, conflict/probe/snapshot guards) and `scripts/dev/hooks/` wired via `.agents/hooks.json`, `.claude/settings.json`, and `.codex/hooks.json` (injecting `docs/development/STATE.md`, capped at `<= 60` lines / `<= 2048` bytes).
- **Structural checks:** `python3 scripts/check-agent-guidance.py`, `python3 scripts/check-docs-sync.py`, `python3 scripts/dev/vendor_patch_audit.py`, and `python3 scripts/gate.py fast`.
