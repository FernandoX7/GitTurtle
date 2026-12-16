# Architecture

GitTurtle is a native Rust/GPUI desktop Git client organized into 19 workspace crates (`Cargo.toml`). Crate safety attributes, upward-dependency boundaries, preview/headless purity, Git command boundaries, and non-blocking render rules are mechanically enforced by `scripts/dev/check_invariants.py`.

```mermaid
flowchart LR
    UI[GPUI workspace state] -->|Replaceable reads| Worker[2-lane worker + LRU cache]
    UI -->|Explicit writes| Ops[Serialized operation executor]
    UI -->|Settings & drafts| Prefs[Serialized preference writer]
    Worker --> Core[gitturtle-core passive reads]
    Worker --> Preview[gitturtle-preview / Linux seccomp helper]
    Ops --> CoreWrite[gitturtle-core explicit writes]
    Core --> Gen[Generation & repo-identity guard] --> UI
```

## Core flows

- **History -> Compare -> Back:** Commit selection loads changed files only; explicit file activation enters Compare; Back retains history scope, query, selection, and scroll without re-reading Git, and late previews never reopen Compare.
- **Passive vs explicit boundary:** Filesystem watchers, focus regain, history, diffs, blame, and previews trigger passive local reads only. Explicit user actions dispatch typed commands through the serialized operation executor with captured target revalidation and preserved uncertainty on failure. The sole background network exception is consented update checks (`crates/updater`, [docs/updater.md](updater.md)).

## Budgets and validation

- Ordinary history uses 500-row pages with a visible window of at most 5,000 rows or 64 MiB (`crates/worker/src/history_paging.rs`), bounded LRU preview caches, and retained-tab memory accounting. Exact numeric caps live as constants beside their owning crate code and unit tests.
- Native validation records live in [docs/validation.md](validation.md) and [docs/linux.md](linux.md).

## Prepared diff presentation

- The worker prepares unified-patch gutters, decorations, aligned Split rows, and decoded image buffers off the UI thread; only the active editor mode is constructed, and Find updates highlight ranges without rescanning full source text.

## Revision inspection, review and recovery

- Revision comparisons, Quick Open, File History, Blame, Stash inspection, Interactive Rebase, and Rewritten-Series review run bounded passive reads off the UI thread, guard replies by generation and repository identity, and route mutations through prepared core plans and the serialized operation executor.
