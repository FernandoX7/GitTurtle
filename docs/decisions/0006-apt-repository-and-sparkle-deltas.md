# ADR 0006: Signed Static APT Repository and Automated macOS Sparkle Binary Deltas

- **Date:** 2026-12-10
- **Status:** Accepted (owner-approved key custody, storage limits, and threat model)
- **Related ADR:** [ADR 0005: In-App Auto-Updater Architecture](0005-in-app-auto-updater.md)
- **Technical specifications:** [docs/updater.md](../updater.md), [docs/releases.md](../releases.md), [website/OPERATIONS.md](../../website/OPERATIONS.md)

## Context

GitTurtle `v0.1.5` (build `6`) ships signed macOS `.dmg`/`.zip` bundles, signed Linux `.tar.gz` bundles, and direct Debian/Ubuntu `.deb` packages (`amd64` and `arm64`) on GitHub Releases alongside static signed update feeds on `https://gitturtle.com/updates/`. Two release-distribution gaps remain:

1. **Debian/Ubuntu APT upgrades:** Installing a standalone `.deb` via `sudo apt install ./GitTurtle-...deb` leaves users without `sudo apt update && sudo apt upgrade` support, and `InstallOrigin::Dpkg` in `crates/updater/src/origin.rs` currently exposes no copyable update command.
2. **macOS Sparkle binary deltas:** `scripts/release/update_feed.py` already supports signing up to 3 `--delta` patches per appcast item, and `BinaryDelta` was live-verified during Slice 5 (`1.33 MiB`, `4.88%` of the full `.zip`), but `.github/workflows/release.yml` does not yet automatically generate, round-trip verify, or publish `.delta` assets.

Live measurements of the published `v0.1.5` `.deb` packages on GitHub Releases establish a hard hosting constraint:

| Asset (`v0.1.5`) | Exact size | Headroom under Cloudflare Pages' 25 MiB (`26,214,400` B) per-file limit |
| --- | ---: | ---: |
| `GitTurtle-0.1.5-3e5c0be49198-linux-amd64.deb` | `24,606,456` B (`23.47` MiB) | `1,607,944` B (`1.53` MiB / `6.1%`) |
| `GitTurtle-0.1.5-3e5c0be49198-linux-arm64.deb` | `23,861,384` B (`22.76` MiB) | `2,353,016` B (`2.24` MiB / `9.0%`) |

Hosting `.deb` binaries directly inside `website/public/apt/pool/` on Cloudflare Pages would add ~`48 MiB` of binary bloat to Git history per release and fail deployment as soon as `amd64.deb` grows by more than `1.53 MiB`.

## Decision

### 1. Static APT Metadata on Cloudflare Pages + Exact `_redirects` Pool (`https://gitturtle.com/apt/`)

- **Hosting split (`$0` static, zero Functions/Workers/R2):** Serve only tiny static signed APT metadata and the armored OpenPGP public key (`< 25 KiB` total) under `website/public/apt/`:
  - `apt/gitturtle-archive-keyring.asc` — ASCII-armored OpenPGP public key (natively accepted by APT `Signed-By:` without `gpg --dearmor`).
  - `apt/dists/stable/InRelease` — inline clearsigned release index only (no unsigned `Release` or detached `Release.gpg` split-file races; no `Valid-Until` field so static hosting never breaks user `apt update` between releases).
  - `apt/dists/stable/main/binary-{amd64,arm64}/Packages`, `Packages.gz` (deterministic `mtime=0`), and content-addressed `by-hash/{SHA256,SHA512}/<hex>` (`Acquire-By-Hash: yes` eliminates Cloudflare CDN propagation `Hash Sum mismatch` errors during the 5-minute cache window for both SHA-512-preferring APT 3.x and SHA-256 clients).
- **Exact static `_redirects` to GitHub Releases:** Emit exact per-package `302` rules in `website/public/_redirects` mapping `/apt/pool/main/g/gitturtle/GitTurtle-<VER>-<REV12>-linux-<ARCH>.deb` to `https://github.com/FernandoX7/GitTurtle/releases/download/v<VER>/GitTurtle-<VER>-<REV12>-linux-<ARCH>.deb 302`. Wildcards, splats, off-origin hosts, and orphan entries are refused by `website/check.py`. APT follows HTTPS `302` redirects by default and cryptographically verifies downloaded `.deb` bytes against the `Size`, `SHA256`, and `SHA512` hashes signed inside `InRelease` → `Packages`.
- **Suite & retention:** Single distro-agnostic suite (`Suites: stable`, `Components: main`, `Architectures: amd64 arm64`, targeting `glibc >= 2.39` on Ubuntu 24.04+, Pop!_OS 26.04+, and Debian 13+), retaining the **3 most recent** releases in `Packages` and `_redirects`.
- **Client configuration (`deb822`):** Document `/etc/apt/keyrings/gitturtle-archive-keyring.asc` referenced via `Signed-By: /etc/apt/keyrings/gitturtle-archive-keyring.asc` inside `/etc/apt/sources.list.d/gitturtle.sources` (following Debian/Ubuntu's `ThirdPartyRepos` convention).

### 2. Dedicated 4th OpenPGP Keypair, Custody, Expiry, and Rotation

- **Algorithm & key hierarchy:** OpenPGP v4 **Ed25519 + SHA-512** (natively verified by both Ubuntu 24.04 `gpgv` and Pop!_OS 26.04 / Debian 13 `apt 3.2` Sequoia `sqv`, with zero SHA-1 or weak-RSA policy issues):
  - **Primary key (Certify-only, non-expiring):** Generated and stored **strictly offline** in the owner's password manager (`8F5DB561E91B75E63D6A1A092433FBEB2C72681E`). Never uploaded to GitHub Actions or Cloudflare.
  - **Signing subkey (Sign-only, 2-year expiry, passphrase-encrypted):** Exported solely via `gpg --armor --export-secret-subkeys` (`6485105630EFEE72625C463AACD60ECD4358AA77`, expires `2028-12-10` UTC, public armored keyring SHA-256 `b2a18996a7eb675bf7ed037dd1505031df9e83c331a2777ddb4244e71f2c6ed5`) into a new dedicated 4th protected GitHub environment **`gitturtle-apt-signing`** (`main`-only, required reviewer `FernandoX7`, secrets `APT_GPG_PRIVATE_KEY` and `APT_GPG_KEY_PASSPHRASE`), strictly isolated from `gitturtle-macos-signing`, `gitturtle-sparkle-signing`, `gitturtle-linux-signing`, and `gitturtle-release`. `scripts/release/apt_repo.py` mechanically inspects `gpg --list-secret-keys --with-colons` and **refuses** any secret key import where the primary key is live (`+`) rather than an offline stub (`#`).
- **`release.yml` activation gate:** Add a separate `sign-apt` job (`ubuntu-24.04`, `environment: gitturtle-apt-signing`) triggered whenever `inputs.sign_updates && linux == 'true'`, gated by `vars.GITTURTLE_APT_SIGNING_CONTEXT` matching `context.approval_sha256`. It verifies both same-run `.deb` receipts before exposing secrets, signs `InRelease` inside a signal-guarded `0700` `GNUPGHOME` (stopping `gpg-agent` and shredding key files in `finally`), and self-verifies `InRelease` + `Packages` in a secret-free step (`finish-apt-signing`) against only the committed public key and fingerprints in `scripts/release/updater-config.json`. `assemble` cryptographically re-verifies the `release-apt-*` artifact against the exact same-run `.deb` SHA-256/SHA-512 digests and records its inventory in `release-manifest.json["update_feeds"]["apt"]` without cluttering the GitHub Releases asset list.
- **Rotation runbooks:**
  - *Planned 2-year subkey renewal/rotation:* At least 60 days before subkey expiry, either extend the signing subkey's expiration or bind a new 2-year Ed25519 signing subkey offline using the Certify-only primary key, update `gitturtle-archive-keyring.asc` and `updater-config.json` (`signing_subkey_fingerprints`, `public_key_sha256`), replace `APT_GPG_PRIVATE_KEY` in `gitturtle-apt-signing`, and publish refresh instructions for `/etc/apt/keyrings/gitturtle-archive-keyring.asc` on `gitturtle.com/install/ubuntu/` and release notes.
  - *Lost subkey (uncompromised):* Bind a new 2-year Ed25519 signing subkey offline with the Certify primary key, update `gitturtle-archive-keyring.asc` and `gitturtle-apt-signing`, re-sign `InRelease`, and publish keyring refresh instructions.
  - *Compromised signing subkey:* Immediately remove `APT_GPG_PRIVATE_KEY` from `gitturtle-apt-signing`, generate a subkey revocation certificate offline with the Certify primary key, append the revocation and bind a fresh subkey into the published `gitturtle-archive-keyring.asc`, audit Cloudflare Pages deploy history and GitHub Releases, bump release version above any unauthorized index, and publish a security advisory instructing users to refresh `/etc/apt/keyrings/gitturtle-archive-keyring.asc`.
  - *Compromised primary key:* Revoke the primary key offline, generate a brand-new offline Certify primary + 2-year signing subkey under a new primary fingerprint, replace `gitturtle-archive-keyring.asc`, audit all deployments, and publish an advisory requiring manual keyring replacement.

### 3. Website Validation, Caching, and `InstallOrigin::Dpkg` Detection

- **`website/check.py` & `website/public/_headers`:**
  - Enforce a closed allowlist under `website/public/apt/` (rejecting symlinks, hidden files, `.deb` binaries, and unreferenced files), cryptographically verify `InRelease` via `gpgv` (and `sqv` when present) against the exact committed primary + signing-subkey fingerprints and SHA-256/SHA-512 algorithms, verify every `Packages`, `Packages.gz`, and `by-hash/{SHA256,SHA512}/<hex>` hash/size, and verify 1:1 parity with exact static `302` rules in `website/public/_redirects`.
  - Cache rules: `max-age=300, must-revalidate` for `InRelease` and `Packages*`; `max-age=31536000, immutable` for content-addressed `by-hash/{SHA256,SHA512}/<hex>` (verified by `check_headers` to match the file's exact SHA-256 or SHA-512 digest); `max-age=3600, must-revalidate` for `gitturtle-archive-keyring.asc`.
- **`crates/updater/src/origin.rs`:**
  - Extend `InstallOrigin::Dpkg { package: String, apt_repo_configured: bool }` using a bounded, read-only `O_NOFOLLOW` scan of root-owned regular `.sources` and `.list` files under `/etc/apt/sources.list.d/` (abstracted on `OriginProbe`) checking for an enabled `https://gitturtle.com/apt` URI.
  - Return `Some("sudo apt update && sudo apt upgrade")` only when `apt_repo_configured == true`; standalone `.deb` installs keep `update_command() -> None` and guide users to `https://gitturtle.com/install/ubuntu/` or GitHub Releases.

### 4. Automated macOS Sparkle `.delta` Generation (`v0.1.6+`)

- Run a **secret-free pre-step inside `sign-sparkle`** whenever `inputs.sign_updates && macos == 'true' && macos_signing == 'notarized'` (reusing the `macos-26` runner and SHA-256-pinned `Sparkle-2.10.1.tar.xz` `BinaryDelta`, strictly before `SPARKLE_EDDSA_PRIVATE_KEY` is exposed):
  1. EdDSA-verify committed `website/public/updates/macos/appcast.xml` against `updater-config.json` and select up to the **3** most recent prior stable items (`build < current`, `semver < current`).
  2. Download each prior notarized `.zip` from its signed `enclosure.url` over HTTPS (`<= 128 MiB`, `300 s` timeout), **EdDSA-verify against `enclosure.edSignature` + `enclosure.length` before extraction**, then verify ZIP hygiene (`macos_bundle.verify_zip_entries`), `codesign --verify --deep --strict`, `xcrun stapler validate`, and `Info.plist`.
  3. Measure the exact post-sign `Sparkle.framework/Versions/B/Sparkle` byte size and sorted `*.lproj` stems, invoke `BinaryDelta create --version=4`, enforce `0 < size <= 64 MiB` and `< 85%` of full `.zip` size, and run mandatory **`BinaryDelta apply` round-trip verification** (`snapshot_app(patched) == snapshot_app(new)` plus `codesign --verify --deep --strict` and `xcrun stapler validate`).
  4. **Fail-closed fallback:** Any per-delta download, signature, validation, size, or round-trip failure discards that delta, records a sanitized warning in `$GITHUB_STEP_SUMMARY`, and continues with remaining valid deltas or pure full-`.zip` fallback (never blocking a release or signing an unverified patch).
  5. Propagate verified `*.delta` files through `update_feed.py sign-macos`, `finish-sparkle-signing`, `assemble`, `SHA256SUMS`, `release-manifest.json`, GitHub Releases, and SLSA provenance.

## Threat Model & Residual Risks

- **Mitigated threats:** CDN/MITM tampering (`InRelease` Ed25519 + `Packages` SHA-256/SHA-512 over redirected `.deb`s; EdDSA + Developer ID notarization over prior `.zip`s and `.delta`s), cross-channel key compromise (4 strictly separated protected GitHub environments + offline Certify-only primary key enforced via `sec#`), open redirects (closed exact-path `_redirects` validator), CDN cache skew (`Acquire-By-Hash: yes`), broken delta patches (`BinaryDelta apply` round-trip verification), and CI secret leakage (secret-free pre-steps, `0700` shredded workspaces, `gpg-agent` shutdown, zero secret CLI args).
- **Explicit residual risks:**
  1. Static `InRelease` omits `Valid-Until`, so indefinite CDN freeze of the current version's signed index is not auto-detected offline (matching `appcast.xml` and `linux.json`).
  2. `apt install` / `apt upgrade` relies on GitHub Releases availability and APT's default `Acquire::http::AllowRedirect=true` setting.
  3. While active release subkeys live in protected GitHub environments reviewed by one owner account, compromise of that GitHub account itself is bounded by blast-radius separation (offline Certify primary key can revoke the 2-year APT subkey; Apple Developer ID `.p12` remains separate).

## Alternatives Considered

- **Cloudflare R2 (`apt.gitturtle.com` or Pages Function proxy):** Removes redirect dependence and the 25 MiB Pages cap, but adds a separate Cloudflare storage/credential boundary and either changes the URL origin or breaks `website/OPERATIONS.md`'s pure-static Direct Upload posture. Rejected in favor of exact static `_redirects` to GitHub Releases.
- **Direct `.deb` files inside `website/public/apt/pool/`:** Rejected because `v0.1.5` `amd64.deb` is already `23.47 MiB` (`1.53 MiB` below Pages' 25 MiB limit) and commits ~`48 MiB`/release to Git history.
- **Single Ed25519 key in CI (no offline Certify primary):** Simpler ceremony, but exposes the certification root if the GitHub environment secret is compromised. Rejected in favor of offline Certify-only primary + 2-year signing subkey.
- **Separate `build-macos-deltas` `macos-26` job:** Adds a macOS runner slot and ~3 minutes of VM boot overhead per release when `sign-sparkle` already executes secret-free download/verification pre-steps before exposing `SPARKLE_EDDSA_PRIVATE_KEY`. Rejected to preserve free-tier macOS slot headroom.

## Consequences

- Adds `scripts/release/apt_repo.py`, `scripts/release/macos_deltas.py`, and their unit test suites under `scripts/ci/tests/`.
- Adds an `"apt"` section to `scripts/release/updater-config.json` and a 4th protected GitHub environment (`gitturtle-apt-signing`) with activation variable `GITTURTLE_APT_SIGNING_CONTEXT`.
- Extends `website/check.py`, `website/public/_headers`, `website/public/_redirects`, `crates/updater/src/origin.rs`, and `.github/workflows/release.yml`.
- Seeds `v0.1.5` into `website/public/apt/` and `website/public/_redirects` under the production Ed25519 keypair, enabling `sudo apt update && sudo apt upgrade` for `v0.1.6+`.
