# Development workflow

GitTurtle combines maintained code contracts with bounded feature work, isolated worktrees, and independent review. Root [AGENTS.md](../../AGENTS.md) is the sole project instruction entry point; [docs/agent-guidance.md](../agent-guidance.md) documents the agent-agnostic layout (`.agents/`, shared `scripts/dev/hooks/`, generated Antigravity/Claude/Codex adapters, and `.githooks/`); [CONTRIBUTING.md](../../CONTRIBUTING.md#commit-cohesive-changes) defines atomic Conventional Commits.

Use any preferred editor, CLI agent, or model (Google Antigravity `agy` CLI and Antigravity App, Claude Code, OpenAI Codex CLI, GitHub Copilot, Cursor, or OpenCode/Aider/Cline/Roo running Grok, DeepSeek, or local models). Every contribution follows the same architecture, commit, and validation contracts.

## Working interactively & resuming across agents

1. **Orient from live state:** Read [STATE.md](STATE.md) (`<= 60` lines) at session start for the latest green `main` commit, active branch, blockers, and next concrete steps. On Antigravity (`agy` CLI & App), Claude Code, and Codex CLI, `scripts/dev/hooks/reinject_task.py` restores this automatically on session start or compaction.
2. **Isolate worktrees and build artifacts:** Never share a mutable `CARGO_TARGET_DIR` across worktrees. Create every feature checkout with `python3 scripts/dev/worktree.py new <name> [base]` (CoW-reflinks `.local/target-base` in `< 0.5 s`) and clean it up after merge with `python3 scripts/dev/worktree.py rm <name> --delete-branch`.
3. **Keep scope and intent sharp:** Distinguish research/discussion, code review, and implementation. Confirm ambiguous or irreversible scope with concrete evidence before mutating; otherwise complete the authorized scope end-to-end.
4. **Handoff cleanly:** Before closing a session or switching tools/models, overwrite [STATE.md](STATE.md) (`<= 60` lines) with the exact resume point and graduate durable engineering rules into `AGENTS.md`, `.agents/skills/`, or `docs/decisions/`.

## Task contracts and ownership

A cohesive task states its observable behavior, affected layer(s), acceptance steps, and required evidence. Keep each PR focused enough to land as one atomic Conventional Commit carrying code, tests, and affected documentation together.

For changes to shared interfaces, retained state, persistence, scheduling, platforms, or dependencies, apply [architecture-review.md](architecture-review.md) up front so state ownership, compatibility, and failure/recovery paths are settled before editing.

| Role | Canonical contract | Responsibility |
| --- | --- | --- |
| Coordinator | [AGENTS.md](../../AGENTS.md) | Scope, task breakdown, shared integration, Git index, commits, PR merges, and written display ownership |
| Implementer | [implementer.md](../../.agents/roles/implementer.md) | Bounded source changes, focused tests, and concise command-backed handoff (no index/commit unless delegated) |
| Code reviewer | [code-reviewer.md](../../.agents/roles/code-reviewer.md) | Read-only correctness, race, regression, and deleted-guard audit |
| Security reviewer | [security-reviewer.md](../../.agents/roles/security-reviewer.md) | Read-only trust-boundary audit under [security-review.md](security-review.md) |
| Design reviewer | [design-reviewer.md](../../.agents/roles/design-reviewer.md) | Read-only visual, resolved-token contrast, focus, and accessibility audit against [DESIGN.md](../../DESIGN.md) |
| Performance reviewer | [performance-reviewer.md](../../.agents/roles/performance-reviewer.md) | Read-only hot-path tracing and release-mode measurement on P-cores with host quiet lock |
| Native QA | [native-qa.md](../../.agents/roles/native-qa.md) | Exclusive desktop display owner driving scenarios and privacy-scanned visual/accessibility bundles |
| Verifier | [verifier.md](../../.agents/roles/verifier.md) | Read-only independent acceptance check and adversarial skeptic refutation ([review-candidate](../../.agents/workflows/review-candidate.md)) |
| Librarian | [librarian.md](../../.agents/roles/librarian.md) | Docs, guidance, skills, roles, website, and third-party license/notice reconciliation |

All canonical roles omit model, effort, and temperature overrides so delegated sessions inherit the active caller's configuration. In guarded subagent sessions (`GITTURTLE_PROTECT_PATHS=1`), `scripts/dev/hooks/protect_paths.py` and `.githooks/pre-commit` prevent unintended edits to policy, guidance, guard, and gate files.

## Verification profiles & evidence

Choose checks proportional to the changed surface; never claim an unrun benchmark or unexercised platform passed, and never commit `"pending"` placeholders in [docs/validation.md](../validation.md).

| Changed behavior | Required evidence source |
| --- | --- |
| Guidance, roles, skills, docs | `python3 scripts/dev/sync_adapters.py --check`, `python3 scripts/check-agent-guidance.py`, `python3 scripts/check-docs-sync.py`, `typos --format brief` |
| Development tooling & CI helpers | `python3 scripts/ci/tooling_suites.py run --directory /tmp/gt-ci-check`, `python3 scripts/check-agent-guidance.py`, `actionlint` (for workflows) |
| Core Git (`crates/git-core`) | Disposable fixtures with independent HEAD/ref/index/working-byte and preservation/refusal assertions; [crates/git-core/AGENTS.md](../../crates/git-core/AGENTS.md#verification) |
| Persistence (`crates/prefs`) | Versioned JSON migration & concurrent merge tests; [crates/prefs/AGENTS.md](../../crates/prefs/AGENTS.md) |
| Preview decoders (`crates/preview`) | Format/output behavior, header preflight, and resource/refusal bounds; [crates/preview/AGENTS.md](../../crates/preview/AGENTS.md#verification) |
| Updater (`crates/updater`) | Signature/manifest/transport/swap unit suites + Linux cross-clippy; [crates/updater/AGENTS.md](../../crates/updater/AGENTS.md#verification) |
| Rust integration | `python3 scripts/gate.py fast` while iterating; `python3 scripts/gate.py full` (or locked workspace tests, all-target Clippy, `cargo deny --locked check`, `cargo fmt --all -- --check`) before PR |
| Native UI & accessibility | Rendered-node `#[gpui::test]` coverage + real-app workflow captures with exact source/build identity; [gitturtle-native-qa](../../.agents/skills/gitturtle-native-qa/SKILL.md) and [visual-evidence.md](../../.agents/skills/gitturtle-native-qa/references/visual-evidence.md) |
| Performance & passive reads | Passive-preservation checks + same-session release measurements against a designated base on P-cores; [gitturtle-performance](../../.agents/skills/gitturtle-performance/SKILL.md) |
| Vendor patches | Patch provenance, consuming regressions, and `scripts/vendor-crate-test.sh`; [vendor/AGENTS.md](../../vendor/AGENTS.md) |
| Packaging & release | Artifact identity, signature/install verification, and platform smoke; [docs/releases.md](../releases.md) and [docs/linux.md](../linux.md) |

## Native display ownership & disk hygiene

- **Single display owner:** Exactly one agent drives the native GUI at a time, confirmed in writing by the coordinator. Before handing off, exit all app/driver processes and quote literal `python3 scripts/native_qa/qa.py display-check` output. Always supply a fresh **absolute** `XDG_CONFIG_HOME` per Linux launch (relative paths are ignored by `crates/prefs`).
- **Two-phase candidate review:** Before opening or merging a non-trivial PR, run [review-candidate.md](../../.agents/workflows/review-candidate.md) (parallel read-only lenses followed by an adversarial skeptic pass).
- **Disk hygiene:** Remove merged worktrees and their `.local/target` directories promptly via `python3 scripts/dev/worktree.py rm <name> --delete-branch`, and prune stale local QA/evidence executables under `.local/` once validated.

## Maintaining guidance & historical records

- Keep living specs (`AGENTS.md`, `DESIGN.md`, `docs/agent-guidance.md`, `.agents/skills/`) concise and timeless.
- Record non-trivial external decisions using [research-template.md](research-template.md) and settle architectural trade-offs in [docs/decisions/](../decisions/README.md).
- The standalone unattended controller (`scripts/agent-loop.py`, `scripts/agent_loop/`, `scripts/operator/`, and append-only `HANDOFF.md`) was retired in November 2026 ([ADR 0004](../decisions/0004-platform-agnostic-agent-architecture.md)); dated 2026-09/2026-10 notes in this directory remain strictly as historical records.
