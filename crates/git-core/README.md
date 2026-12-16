# `gitturtle-core`

Headless Git inspection and explicit repository-operation engine for GitTurtle (`#![forbid(unsafe_code)]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`, zero GPUI dependencies — enforced by `scripts/dev/check_invariants.py`).

## Budgets and behavior

- **Passive reads (`src/lib.rs`, `src/history.rs`, `src/inspection.rs`, `src/blame.rs`, `src/local_watch.rs`, `src/preview_assets.rs`):** Fixed-argument invocations through centralized `git_command` / `passive_status_command` builders with `GIT_OPTIONAL_LOCKS=0`, `GIT_NO_LAZY_FETCH=1`, `GIT_CONFIG_NOSYSTEM=1`, empty global config, disabled filters/helpers/fsmonitor, `--end-of-options`, and NUL-delimited byte-safe paths. Never follow stored symlinks as preview files; enforce explicit byte, entry, and deadline bounds defined as crate constants.
- **Object reading & cancellation:** Shared `BatchPool` (`git cat-file --batch-command --buffer`) discards unclean or unwinding leases; cancellation actively terminates and reaps child processes and joins pipe threads.

## Explicit everyday operations

- **Typed writes (`src/work.rs`, `src/work/*`):** Prepared plans capture repository identity, refs, index, and working snapshots, revalidate before mutating through `normal_command` (preserving user identity, hooks, filters, signing, and credentials while scrubbing inherited target env vars), and return explicit uncertainty on nonzero exit, timeout, cancellation, or overflow without silent retry.
- **Authentication & redaction (`src/work/authentication.rs`, `src/work/diagnostics.rs`):** Operation-scoped transient askpass IPC and framed stderr progress redaction (`reported_redacted`, enforced by `check_invariants.py`).

## Initial measurement (September 7, 2026)

Historical backend measurements live in [docs/benchmarks/](../../docs/benchmarks/everyday-bench.md).
