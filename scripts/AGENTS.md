# Development scripts and tooling guidance

These instructions supplement root [AGENTS.md](../AGENTS.md) for `scripts/` (`scripts/dev/`, `scripts/ci/`, `scripts/native_qa/`, `scripts/release/`, `scripts/gate.py`).

## Conventions

- **Standard library only:** Keep all Python scripts under `scripts/` strictly Python 3.11+ standard-library only so macOS, Ubuntu, and Arch hosts and CI runners run them without virtualenv or third-party installs.
- **Agent-agnostic canonical sources:**
  - Canonical skills live in `.agents/skills/<name>/SKILL.md` (`agentskills.io` spec); canonical roles live in `.agents/roles/<name>.md` (semantic `access` and `max_turns` only — zero model/effort/temperature or vendor-prefixed keys).
  - Run `python3 scripts/dev/sync_adapters.py --write` after editing `.agents/roles/` or `.agents/skills/` to regenerate `.agents/agents/` (Antigravity `agy` CLI & App), `.claude/agents/`, `.codex/agents/`, and `.claude/skills/` symlinks.
  - Shared runtime hooks live in `scripts/dev/hooks/` (wired from `.agents/hooks.json`, `.claude/settings.json`, and `.codex/hooks.json`); universal Git safety guards live in `scripts/dev/guards.py` and `.githooks/`.
- **CI routing awareness:** `scripts/ci/changes.py` classifies paths fail-closed. Editing `.github/actions/setup-rust/` or core CI helpers (`packages.py`, `tools.py`, `apt_install.py`, `metrics.py`, `libdav1d_elf.py`, `nextest_targets.py`) widens to the full CI plan — read [gitturtle-ci-ops](../.agents/skills/gitturtle-ci-ops/SKILL.md) before touching them.

## Validation

Run these build-free checks after any script, hook, guidance, role, or skill edit:

- `python3 scripts/dev/sync_adapters.py --check`
- `python3 scripts/check-agent-guidance.py`
- `python3 scripts/check-docs-sync.py`
- `python3 scripts/ci/tooling_suites.py run --directory /tmp/gt-tooling-check`
- `typos --format brief`
