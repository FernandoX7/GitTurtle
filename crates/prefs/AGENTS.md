# Persistence crate guidance

These instructions supplement root [AGENTS.md](../../AGENTS.md) and [crates/AGENTS.md](../AGENTS.md) for `crates/prefs` (`gitturtle-prefs`). Read [writes-and-persistence.md](../app/docs/writes-and-persistence.md) before modifying any store schema or write path.

## Non-negotiable contracts

- **No database & zero plaintext credentials:** Preferences, project libraries, named Git identity profiles, recovery/commit drafts, activity journals, and updater state are versioned JSON stores in the application data directory, written off the UI thread through the serialized preference executor. GitTurtle never writes credentials to disk or to any plaintext file (macOS uses Keychain; Linux uses the desktop keyring via Secret Service / `oo7`).
- **Safety lints:** Preserve `#![cfg_attr(not(any(test, feature = "test-support")), forbid(unsafe_code))]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`, and zero GPUI dependencies.
- **Schema compatibility:** Adding a defaulted field that older builds safely ignore does not bump the store version. Any change older builds would misread bumps the store version, keeps previous versions readable, and ships with a regression test loading both the prior and new versions.
- **Concurrent merge & bounds:** Saves reread the latest store before merging so concurrent writers cannot silently lose updates, enforce documented entry/byte limits without silent data loss, never block a page render, and keep local repository paths or build outputs out of versioned defaults.
- **Environment path discipline:** Ignore relative `XDG_CONFIG_HOME` paths (`absolute_environment_path` in `src/preferences.rs`).

## Verification

- Run `cargo test --locked -p gitturtle-prefs` and `cargo clippy --locked -p gitturtle-prefs --all-targets -- -D warnings`.
- When changing schema or saver wiring consumed by the UI, also run the consuming `crates/app` persistence/settings/profile tests.
