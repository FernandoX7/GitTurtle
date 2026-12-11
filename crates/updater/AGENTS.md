# Updater crate guidance

These instructions supplement root [AGENTS.md](../../AGENTS.md) for `crates/updater` (`gitturtle-updater`). See [updater.md](../../docs/updater.md) for the full Phase 5 contract and [security-review.md](../../docs/development/security-review.md#auto-update-security-invariants) for threat-model invariants.

## Module map

| Concern | Source |
| --- | --- |
| Sanitized typed error enum (`&'static str` payloads only) | [src/error.rs](src/error.rs) |
| Committed public keys, canonical base64, strict `ED` minisign verification | [src/keys.rs](src/keys.rs) |
| Byte/timeout caps and strict per-request-kind HTTPS URL allowlists | [src/url.rs](src/url.rs) |
| SemVer, monotonic build numbers, anti-rollback, macOS candidate checks, RFC 3339, summary sanitization | [src/version.rs](src/version.rs) |
| Strict `linux.json` duplicate-key-rejecting parser and verify-before-parse entry point | [src/manifest.rs](src/manifest.rs) |
| Monotonic generation-guarded UI state machine | [src/state.rs](src/state.rs) |
| 8-tier Linux package-manager & install-origin detector (including bounded root-owned `O_NOFOLLOW` `/etc/apt/sources.list.d/` probe), host/`--user` Flatpak system-tool verifier, and macOS origin helper | [src/origin.rs](src/origin.rs) |
| Bounded pure-Rust `.tar.gz` extractor, ELF64 inspector, and `--build-info` verifier | [src/archive.rs](src/archive.rs) |
| Fixed-arg hardened `curl` HTTPS transport and header dump parser | [src/transport.rs](src/transport.rs) |
| Bounded Unix subprocess runner with `process_group(0)` teardown | [src/proc.rs](src/proc.rs) |
| `O_NOFOLLOW` walk with `confined_to_euid`/UPG/ACL checks, `flock`, single-fd verify/extract, transactional atomic swap, rollback, relaunch, backup pruning | [src/install.rs](src/install.rs) |

## Non-negotiable invariants

- Keep `#![forbid(unsafe_code)]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`, zero `gpui*` dependencies, and zero dependency on `crates/app` (`InstalledIdentity` crosses the boundary as plain data).
- Never embed untrusted comments, proxy URLs, credentials, or external subprocess stderr text inside `UpdaterError` variants or logs.
- Keep `SPARKLE_PUBLIC_ED_KEY` and `TRUSTED_PUBLIC_KEYS` synchronized verbatim with [updater-config.json](../../scripts/release/updater-config.json) (enforced by unit test). Every key in a `KeyRing` must have a distinct 8-byte `KeyNum`.
- Reject legacy non-prehashed (`Ed`) minisign signatures (`allow_legacy = false`) and non-LF line separators. Always verify Ed25519 **before** parsing `linux.json` or inspecting trusted comments, require exact byte equality on canonical trusted comments, and require manifest and archive signatures to share the same `KeyNum`.
- Keep `curl` fixed-arg execution starting with `-q`, cleared environment (`LC_ALL=C`, `TZ=UTC`, validated `HTTPS_PROXY` / `NO_PROXY` only), `--max-redirs 0`, and explicit per-hop allowlist validation (`<= 3` hops on payloads; zero redirects on feeds).
- Keep archive extraction strictly inside a private `0700` same-filesystem staging directory via `O_NOFOLLOW`, rewinding the same verified open file descriptor without reopening by path. Propagate `confined_to_euid` (`0700` or `07x0` with strict UPG and no extended POSIX ACL) across swap and rollback (`StagedUpdate`/`AppliedSwap`), and allow unconfined `0o020` (`0775`, never `0o002`) on `euid`-owned directories solely when bounded `O_NOFOLLOW` root-owned `/etc/nsswitch.conf` (local-only `passwd`/`group`/`initgroups`), `/etc/passwd`, and `/etc/group` reads prove a strict single-user private group with no POSIX ACL. Never relax host (`in_flatpak == false`) `verify_system_tool` checks; in `--user` Flatpak (`in_flatpak == true`), permit `st_uid == euid` on `/usr`, `/usr/bin`, and the `O_RDONLY | O_NOFOLLOW | O_CLOEXEC` regular-file leaf solely on `StatVfsMountFlags::RDONLY` mounts. Never raise `highest_seen_build` prior to clean startup of the new executable, hold `AppliedSwap`'s `O_CLOEXEC` `flock` across relaunch/rollback/cleanup, and always call `AppliedSwap::cleanup_staging()` explicitly before `std::process::exit(0)`.
- `install.py` inside Linux release tarballs is permitted mode `0755` per `scripts/package-linux.sh` and `scripts/release/update_feed.py`, and is skipped without ever being written to disk.

## Verification

- Run `cargo test --locked -p gitturtle-updater` and `cargo clippy --locked -p gitturtle-updater --all-targets -- -D warnings`.
- Cross-check Linux compilation with `cargo clippy --locked -p gitturtle-updater --target aarch64-unknown-linux-gnu -- -D warnings` (or `x86_64-unknown-linux-gnu` on x86-64 hosts) before integrating changes.
