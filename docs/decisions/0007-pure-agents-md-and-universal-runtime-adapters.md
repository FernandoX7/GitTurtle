# ADR 0007: Pure AGENTS.md Hierarchy and Universal Multi-Runtime Adapters

- **Date:** 2026-12-16
- **Status:** Accepted
- **Extends:** [ADR 0004](0004-platform-agnostic-agent-architecture.md)

## Context
[ADR 0004](0004-platform-agnostic-agent-architecture.md) consolidated skills and roles under `.agents/`, but left behind seven vendor instruction shims (`CLAUDE.md`, `crates/*/CLAUDE.md`, `vendor/CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`), eight Claude-only `.claude/rules/*.md` files, Claude-only hooks under `.claude/hooks/`, vendor-prefixed frontmatter (`claude_*`, `codex_*`) in `.agents/roles/`, no Antigravity (`agy` CLI & App) or Codex CLI hook/subagent parity, and stale runbooks in `docs/development/README.md` and `docs/development/claude-code.md`.

Primary-source verification ([2026-12-16 research note](../development/2026-12-16-agent-agnostic-architecture.md)) established that Google's standalone Gemini CLI is deprecated and superseded by **Google Antigravity (`agy` CLI and Antigravity App)**, which reads `AGENTS.md`, `.agents/skills/`, `.agents/agents/*.md`, and `.agents/hooks.json` natively with zero `.gemini/` directory. Meanwhile Claude Code (v2.1.277+), OpenAI Codex CLI, GitHub Copilot, Cursor, and model-agnostic harnesses (OpenCode, Aider, Cline, Roo Code running Grok, DeepSeek, or local models) all consume `AGENTS.md` and `.agents/skills/` natively. Keeping vendor shims either shadows `AGENTS.md` or duplicates startup context.

## Decision
- Remove all vendor instruction shims (`CLAUDE.md`, `crates/*/CLAUDE.md`, `vendor/CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`), deprecated Gemini CLI `.gemini/` files, `.claude/rules/`, and `.claude/hooks/`, enforcing their permanent absence in `scripts/check-agent-guidance.py`.
- Complete the pure `AGENTS.md` progressive-disclosure hierarchy with `crates/AGENTS.md` (19-crate workspace router), `crates/prefs/AGENTS.md` (universal persistence contract), and `scripts/AGENTS.md` (universal tooling contract), while keeping root `AGENTS.md` strictly `<= 8 KiB` with explicit conversation-intent and `STATE.md` cross-agent session continuity agreements.
- Replace vendor-prefixed frontmatter in `.agents/roles/*.md` with semantic fields (`access: read-only | shell-only | workspace-write`, optional `max_turns`) and extend `scripts/dev/sync_adapters.py` to generate thin subagent adapters for Antigravity (`.agents/agents/*.md`), Claude Code (`.claude/agents/*.md`), and Codex CLI (`.codex/agents/*.toml`) with zero model, effort, or temperature pinning.
- Move lifecycle hooks from `.claude/hooks/` to shared stdlib-only `scripts/dev/hooks/{protect_paths,rm_shapes,stop_gate,reinject_task}.py`, wired from `.agents/hooks.json` (Antigravity `agy` CLI & App camelCase protojson), `.claude/settings.json`, and `.codex/hooks.json`, backed by universal `.githooks/` and expanded AI-trailer guards in `scripts/dev/guards.py` (covering DeepSeek, Grok/xAI, OpenCode, Windsurf, Aider, Cline, Roo Code, Antigravity/`agy`, Gemini, Claude, Codex, and Copilot).
- Retire `docs/development/claude-code.md`, rewrite `docs/development/README.md` and `docs/agent-guidance.md` as timeless tool-neutral guides, and mark historical Sept/Oct 2026 controller/model-pinning notes as superseded.

## Consequences
- Every AI coding agent and model (Google Antigravity `agy` CLI & App, Claude Code, Codex CLI, Copilot, Cursor, Grok, DeepSeek, local models) reads the exact same `AGENTS.md` hierarchy and `.agents/` contracts with zero duplicated startup context, zero `.gemini/` boilerplate, and zero split-brain rules.
- Lifecycle safety hooks and session-state restoration (`STATE.md` + `git status -sb` + isolated `CARGO_TARGET_DIR`) run uniformly across Antigravity (`agy` CLI & App), Claude Code, and Codex CLI, while `.githooks/` enforces commit/diff invariants for all other runtimes and human contributors.
- CI routing continues to classify guidance, adapter, hook, and shim-deletion paths strictly to the fast `tooling` lane without busting hosted Rust caches.
