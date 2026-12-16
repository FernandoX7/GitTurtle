# Architectural Decision Records (ADRs)

Immutable, dated records capturing *why* settled GitTurtle architectural, UI/UX, and development-workflow decisions were made. Living docs (`DESIGN.md`, `AGENTS.md`, `docs/agent-guidance.md`) and executable invariants (`scripts/dev/check_invariants.py`) capture current rules without historical prose; read an ADR only when you need historical rationale or trade-offs.

| ADR | Date | Decision | Status |
| --- | --- | --- | --- |
| [0001](0001-workspace-hierarchy-and-navigation.md) | 2026-09-07 | Native GPUI full-height workspace hierarchy and History -> Compare retention | Accepted |
| [0002](0002-semantic-oklab-contrast-fitting.md) | 2026-11-05 | Semantic palette ownership, OKLab hover/selection ordering, and More contrast fitting | Accepted |
| [0003](0003-focus-rings-and-once-per-press-writes.md) | 2026-11-15 | Device-pixel focus rings, still-pointer write guards, and once-per-press keyboard activation | Accepted |
| [0004](0004-platform-agnostic-agent-architecture.md) | 2026-11-21 | Platform-agnostic `.agents/` architecture, retired unattended controller, and CoW worktrees | Accepted |
| [0005](0005-in-app-auto-updater.md) | 2026-12-05 | In-app auto-updater: Sparkle `2.10.1` on Apple Silicon macOS + pure-Rust Ed25519 `crates/updater` on Linux | Accepted |
| [0006](0006-apt-repository-and-sparkle-deltas.md) | 2026-12-10 | Signed static APT repository (`gitturtle.com/apt/` + `_redirects` pool, offline Certify primary + 2-year signing subkey) and automated macOS Sparkle `.delta` generation | Accepted |
| [0007](0007-pure-agents-md-and-universal-runtime-adapters.md) | 2026-12-16 | Pure `AGENTS.md` hierarchy (zero vendor shims or deprecated `.gemini/`), semantic `.agents/roles/`, shared `scripts/dev/hooks/`, and Antigravity (`agy` CLI & App)/Claude/Codex runtime adapters | Accepted |
