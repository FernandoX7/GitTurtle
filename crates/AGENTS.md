# Workspace crates router

These notes supplement root [AGENTS.md](../AGENTS.md) for all 19 Rust workspace crates under `crates/`. Every crate inherits `[workspace.package]` and `[workspace.lints]` (`[lints] workspace = true`); follow [gitturtle-rust](../.agents/skills/gitturtle-rust/SKILL.md).

## Crate ownership map

| Crate(s) | Responsibility | Governing contract |
| --- | --- | --- |
| `crates/git-core` | Passive Git reads, typed writes, byte-safe paths, askpass/redaction | [crates/git-core/AGENTS.md](git-core/AGENTS.md) |
| `crates/preview` | Supplied-byte raster/GIF/SVG/PDF/Mermaid/3D/STEP decoders | [crates/preview/AGENTS.md](preview/AGENTS.md) |
| `crates/updater` | Headless Ed25519/Sparkle verification, curl transport, Linux atomic swap | [crates/updater/AGENTS.md](updater/AGENTS.md) |
| `crates/prefs` | Versioned JSON stores (preferences, library, profiles, drafts, activity, updater state) | [crates/prefs/AGENTS.md](prefs/AGENTS.md) |
| `crates/app` | Native GPUI application shell, page composition, cross-feature transitions, integration tests | [crates/app/AGENTS.md](app/AGENTS.md) |
| `crates/worker`, `crates/diff-model`, `crates/theme`, `crates/github` | Headless app-layer worker scheduling/caches, diff/graph models, OKLab palettes, GitHub transport | [crates/app/AGENTS.md](app/AGENTS.md); [docs/architecture.md](../docs/architecture.md) |
| `crates/helper` | Linux seccomp-confined helper IPC (`pdf_helper`, `image_helper`, `mesh_helper`) | [crates/app/AGENTS.md](app/AGENTS.md); [crates/preview/AGENTS.md](preview/AGENTS.md) |
| `crates/ui`, `crates/diff-ui`, `crates/preview-ui`, `crates/history-ui`, `crates/github-ui`, `crates/projects-ui`, `crates/recovery-ui`, `crates/settings-ui`, `crates/updater-ui` | Modularized GPUI UI primitives and feature presentation crates (re-exported by `crates/app`) | [crates/app/AGENTS.md](app/AGENTS.md); [DESIGN.md](../DESIGN.md); [gitturtle-gpui-testing](../.agents/skills/gitturtle-gpui-testing/SKILL.md) |

## Quick crate-scoped validation

- Run targeted unit tests with `cargo test --locked -p <package>` and workspace lints with `cargo clippy --locked --workspace --all-targets -- -D warnings`.
- Use `python3 scripts/gate.py fast` before finishing any Rust edit, and keep per-worktree `CARGO_TARGET_DIR` isolated via `scripts/dev/worktree.py`.
