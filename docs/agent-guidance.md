# Development agent architecture

GitTurtle's agent configuration is strictly development tooling for the native Rust/GPUI client; the shipped application has no AI features. Product execution evidence remains tied to exact source and build identities in [validation.md](validation.md).

All durable rules, skills, roles, workflows, hooks, and executable checks are **100% agent- and model-agnostic** and follow open standards (`AGENTS.md`, `agentskills.io` `.agents/skills/`, `.agents/roles/`, `.agents/agents/`, `.agents/hooks.json`, `.githooks/`, and stdlib-only Python 3.11+ scripts). Any coding agent or model — Google Antigravity (`agy` CLI and Antigravity App), Claude Code, OpenAI Codex CLI, GitHub Copilot, Cursor, or open/model-agnostic harnesses (OpenCode, Aider, Cline, Roo Code) running Grok, DeepSeek, or local models — shares identical ground truth with zero vendor instruction shims and zero deprecated Gemini CLI files. See [ADR 0007](decisions/0007-pure-agents-md-and-universal-runtime-adapters.md) and the [2026-12-16 research note](development/2026-12-16-agent-agnostic-architecture.md).

## Canonical layout & generated runtime adapters

| Path | Role |
| --- | --- |
| [AGENTS.md](../AGENTS.md) | Concise root constitution (`<= 8 KiB`): mission, conversation/intent & `STATE.md` continuity rules, invariants, commit/no-AI-attribution rules, CoW worktree isolation, routing table, validation |
| Scoped `AGENTS.md` hierarchy | Progressive-disclosure contracts: [crates/AGENTS.md](../crates/AGENTS.md) (19-crate router), [crates/app/AGENTS.md](../crates/app/AGENTS.md), [crates/git-core/AGENTS.md](../crates/git-core/AGENTS.md), [crates/prefs/AGENTS.md](../crates/prefs/AGENTS.md), [crates/preview/AGENTS.md](../crates/preview/AGENTS.md), [crates/updater/AGENTS.md](../crates/updater/AGENTS.md), [vendor/AGENTS.md](../vendor/AGENTS.md), [scripts/AGENTS.md](../scripts/AGENTS.md). Vendor instruction shims (`CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`, `.cursorrules`, `.windsurfrules`, `.clinerules`, `.cursor/rules/`, `.windsurf/rules/`), deprecated `.gemini/`, `.claude/rules/`, and `.claude/hooks/` are mechanically forbidden by `scripts/check-agent-guidance.py`. |
| `.agents/skills/*/SKILL.md` | 13 canonical Open Agent Skills (`agentskills.io`, progressive disclosure); discovered natively by Antigravity (`agy` CLI & App), Codex, Copilot, OpenCode, and Cursor, and symlinked 1:1 into `.claude/skills/` |
| `.agents/roles/*.md` | 8 canonical tool-neutral role contracts (`implementer`, `code-reviewer`, `security-reviewer`, `design-reviewer`, `performance-reviewer`, `native-qa`, `librarian`, `verifier`) using semantic `access` (`read-only`, `shell-only`, `workspace-write`) and optional `max_turns` — **zero model, effort, temperature, or vendor-key pinning** |
| `.agents/workflows/review-candidate.md` | Portable two-phase candidate review protocol (4 parallel read-only lenses + adversarial skeptic verifier) |
| `scripts/dev/hooks/*.py` | Shared stdlib-only lifecycle hooks (`protect_paths.py`, `rm_shapes.py`, `stop_gate.py`, `reinject_task.py`) handling Antigravity (`agy` CLI & App camelCase protojson), Claude Code, and Codex CLI tool/session payloads uniformly |
| `.agents/agents/*.md`, `.claude/agents/*.md`, `.codex/agents/*.toml` | Thin generated custom agent / subagent adapters produced deterministically by `python3 scripts/dev/sync_adapters.py --write` (verified by `scripts/check-agent-guidance.py`) |
| `.agents/hooks.json`, `.claude/settings.json`, `.codex/hooks.json` | Thin runtime hook wirings pointing to `scripts/dev/hooks/*.py` (`.agents/hooks.json` powers both `agy` CLI and Antigravity App; no `.gemini/` directory is used) |
| `.githooks/{pre-commit,commit-msg,pre-push}` | Universal Git hooks (`git config core.hooksPath .githooks`) delegating to `scripts/dev/guards.py` and fast checks — protects every agent (including Grok/DeepSeek harnesses without hook APIs) and human contributor |
| `scripts/dev/` | Portable Python dev tooling: `worktree.py` (CoW reflink worktrees), `build_slot.py` (slots + benchmark quiet lock), `guards.py`, `guidance.py`, `sync_adapters.py`, `check_invariants.py`, `vendor_patch_audit.py` |
| [docs/development/STATE.md](development/STATE.md) | Overwritten active working state (`<= 60` lines, enforced by `check-agent-guidance.py`) shared across sessions, tools, and models; restored automatically by `reinject_task.py` on session start/compaction |

## Runtime compatibility matrix

| Runtime / Model Family | Instructions | Skills | Subagents / Agents | Hooks & Guardrails |
| --- | --- | --- | --- | --- |
| **Antigravity (`agy` CLI & App)** | Native `AGENTS.md` (root + parent walk; zero `GEMINI.md` / `.gemini/`) | Native `.agents/skills/` | `.agents/agents/*.md` (generated; `/agents` & `invoke_subagent`) | `.agents/hooks.json` -> `scripts/dev/hooks/` + `.githooks/` |
| **Claude Code** (v2.1.277+) | Native `AGENTS.md` fallback (root + nested; zero `CLAUDE.md`) | `.claude/skills/*` symlinks -> `.agents/skills/*` | `.claude/agents/*.md` (generated) | `.claude/settings.json` -> `scripts/dev/hooks/` + `.githooks/` |
| **OpenAI Codex CLI** | Native `AGENTS.md` walk (root -> cwd) | Native `.agents/skills/` | `.codex/agents/*.toml` (generated) | `.codex/hooks.json` -> `scripts/dev/hooks/` (approve once via `/hooks`) + `.githooks/` |
| **GitHub Copilot / Cursor** | Native `AGENTS.md` (root + nested) | Native `.agents/skills/` | Prompt/role delegation via `.agents/roles/` | `.githooks/` |
| **OpenCode, Aider, Cline, Roo Code** (Grok, DeepSeek, local models) | Native `AGENTS.md` (root + nested) | Native `.agents/skills/` (or linked from `AGENTS.md`) | Prompt/role delegation via `.agents/roles/` & `.agents/workflows/` | `.githooks/` (`scripts/dev/guards.py` + `scripts/gate.py`) |

## Roles, delegation & model inheritance

- Every canonical role and generated adapter omits hardcoded `model`, `effort`, and `temperature` overrides so delegated work inherits the caller's active session configuration unless the user explicitly asks otherwise (`scripts/check-agent-guidance.py` enforces this across `.agents/roles/`, `.agents/agents/`, `.claude/agents/`, and `.codex/agents/`).
- The coordinator owns integration, the Git index, commits, PR merges, and display handover. Exactly one owner drives the native GUI at a time, confirmed with literal `python3 scripts/native_qa/qa.py display-check` output.
- Review roles (`code-reviewer`, `security-reviewer`, `design-reviewer`, `performance-reviewer`, `verifier`) remain strictly read-only. Security review follows [docs/development/security-review.md](development/security-review.md); structural/interface changes follow [docs/development/architecture-review.md](development/architecture-review.md).

## Retired tooling (historical context)

- The standalone unattended controller (`scripts/agent_loop/`, `scripts/agent-loop.py`, `scripts/operator/`) was retired in November 2026 ([ADR 0004](decisions/0004-platform-agnostic-agent-architecture.md)).
- The deprecated standalone Gemini CLI (`.gemini/`, `GEMINI.md`) was replaced by Google Antigravity (`agy` CLI and Antigravity App), which consumes `AGENTS.md`, `.agents/skills/`, `.agents/agents/`, and `.agents/hooks.json` natively with zero extra vendor directory ([ADR 0007](decisions/0007-pure-agents-md-and-universal-runtime-adapters.md)).

## Validation

Run these fast build-free checks after changing guidance, skills, roles, hooks, adapters, or dev tooling:

- `python3 scripts/dev/sync_adapters.py --check`
- `python3 scripts/check-agent-guidance.py`
- `python3 scripts/check-docs-sync.py`
- `typos --format brief`
- `python3 scripts/ci/tooling_suites.py run --directory /tmp/gt-tooling-check`
