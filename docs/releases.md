# Release preparation

## Tagged release workflow

**Status: live for Apple Silicon macOS and Linux (`v0.1.5`, run `48607241832`).**
Protected GitHub environments (`gitturtle-macos-signing`, `gitturtle-sparkle-signing`,
`gitturtle-linux-signing`, `gitturtle-apt-signing`, and `gitturtle-release`) and active `v*` tag protection
are configured; the coordinator's [C4 checkpoint](development/commit-inspector-and-ci.md#c4--release-rehearsal-and-macos-distribution)
is completed for both Apple Silicon macOS and Linux (`x86_64` & `aarch64`) ([December 2026 validation log](validation/2026-12.md)).
Complete C0 license notices are mandatory for every public binary,
including temporary Actions artifacts.

[`release.yml`](../.github/workflows/release.yml) is an explicitly dispatched
workflow. Ordinary PR, main and tag pushes cannot publish. It supports exactly
`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` and `aarch64-apple-darwin`;
choose `linux`, `macos` or `linux,macos`. `linux` always means both Linux targets:
no selection, and no release context, names one of them alone. Each target is
built natively on its own runner, `ubuntu-24.04` for x86-64, `ubuntu-24.04-arm`
for AArch64 and `macos-26` for macOS; nothing is cross-compiled. Linux-only runs
allocate no macOS runner or Apple credentials.

The release owner chooses the existing tag, exact tag object, workspace version,
full source commit, supported platform set and successful full Quality run.
The chosen source must be the current reviewed `main` revision and the workflow
must execute from that same revision. Older branches, PR artifacts, moved tags
and mixed-source packages fail. This initial workflow intentionally does not
release an older maintenance commit; that needs a reviewed extension of the
trusted-ref policy. It never creates or moves a tag.

### Source, package and privilege boundaries

1. **Context preflight** uses the existing read-only
   [`identity.py`](../scripts/release/identity.py) to verify the exact tag object,
   peeled commit, workspace/member versions, lockfile and actual tracked source
   bytes. It also checks the remote tag and current main revision. The declared
   Quality run must be a successful `push` or `workflow_dispatch` run from this
   repository at that source. Actual successful jobs must include formatting,
   both platform build/doctest jobs (`Rust build · macos-15` and
   `Rust build · ubuntu-24.04`), all four macOS test shards
   (`Rust tests · macos-15 · 1/4` through `Rust tests · macos-15 · 4/4`), all
   four Ubuntu test shards (`Rust tests · ubuntu-24.04 · 1/4` through
   `Rust tests · ubuntu-24.04 · 4/4`), both platform Clippy jobs, the three
   release jobs (`Rust release · macos-26`, `Rust release · ubuntu-24.04` and
   `Rust release · ubuntu-24.04-arm`) and the Quality gate, whichever platforms
   the release selects (17 required jobs total). Each name is required exactly
   once, so a run that lacks a build job or test shard, or in which one failed,
   was cancelled or was skipped, is refused. So is every run from before the
   [build-once test-many shard split](ci.md#test-shards), whose test jobs carry
   unsharded or older shard names.
   The Arch Linux build and test shards are not named here; the required Quality
   gate covers them. Neither are the two `Package transfer` jobs, which download
   and verify what the Linux release jobs uploaded: the gate requires them too,
   and with them each Linux package's upload and verification as a pair
   ([CI package downloads](ci-artifacts.md#find-and-verify-a-download)). A Quality run without the AArch64 Linux release job,
   which is every run from before Quality built that target, is refused.
   Skipped product validation is insufficient. A changed Quality attempt
   requires a newly reviewed context.
2. **Read-only build jobs (`build-linux`, `build-macos`)** are decoupled so
   Linux update/APT signing never waits on macOS, and compile the selected
   explicit targets from clean source. They use the pinned compiler and restore
   the exact same `CI_RUST_CACHE_KEY` seeded by `quality.yml`
   `rust-release-{linux,macos}` (while intentionally keeping `vendor-reuse:
   false` so vendored crates under `vendor/` always compile fresh from the
   tagged checkout, and calling `setup-rust` `phase: finish` after package
   consumers). macOS package compilation uses the standard
   ARM64 macOS 26 runner and selects the newest installed stable Xcode 26 or
   later (`scripts/release/workflow.py select-xcode`) before cache identity.
   Quality uses the same selector and its release validator requires
   `Rust release · macos-26` alongside the retained macOS 15 test and Clippy jobs.
   Missing or changed tools fail without fallback. The deferred signing job also
   runs on `macos-26` with the same Xcode selector; actual signing remains a C4
   requirement. This [packaging-environment workaround](benchmarks/2026-09-15-ci.md#icon-compiler-environment)
   does not establish package/native compatibility or signing success. The local
   packager's full Xcode 26+ requirement is unchanged. The existing packagers require
   clean release identity and complete target-specific notices. Each extracted archive receives
   the platform package checks before upload. License gaps fail before upload;
   development packages cannot become release inputs. For Linux targets
   (`x86_64-unknown-linux-gnu` -> `amd64`, `aarch64-unknown-linux-gnu` ->
   `arm64`), `prepare()` then invokes
   [`scripts/package-deb.sh`](../scripts/package-deb.sh) against the
   already-verified bundle to emit
   `GitTurtle-VERSION-COMMIT12-linux-{amd64,arm64}.deb`, verifies `dpkg-deb -I`
   control fields (`Package: gitturtle`, matching `Version`/`Architecture`,
   `Homepage: https://gitturtle.com`, `libc6 (>= ...)`, and no hard `libdav1d`
   dependency), `dpkg-deb -c` bounded entry/ownership/mode rules (`root/root`,
   zero symlinks/hardlinks, `0755` only on `./usr/bin/gitturtle`, `0644`
   elsewhere, required desktop/metainfo/doc/license/icon paths),
   `desktop-file-validate`, and exact binary SHA-256 parity with the `.tar.gz`,
   and records detached `.deb.sha256` + `.deb.manifest.json` sidecars in
   `receipt.json["deb"]`.
3. **Optional signing** consumes only the macOS package created by this workflow
   run and attempt. Archive and manifest digests, source, version, monotonic
   integer `build_number`, target, original executable digest, `@executable_path/../Frameworks`
   `LC_RPATH`, exact thinned `arm64` `Sparkle.framework` (`2.10.1`, stripped of
   `XPCServices/`, `Headers/`, `Modules/`, and `PrivateHeaders/`), full notices
   and the ad-hoc signature are checked before the credential-bearing step. The
   constant `gitturtle-macos-signing` environment must authorize the precise
   context (`GITTURTLE_SIGNING_CONTEXT`). The signing helper executes the
   explicit 5-step inside-out `codesign` plan without `--deep`, handles
   credentials and cleanup; no signing step builds Rust or runs PR code.
   - **Optional signed update feeds & APT metadata (`sign_updates: true`, with required
     `release_summary` hashed into `approval_sha256`):** run in **three separate**
     protected GitHub environments — `gitturtle-sparkle-signing`
     (`GITTURTLE_SPARKLE_SIGNING_CONTEXT`, `SPARKLE_EDDSA_PRIVATE_KEY`, on
     `macos-26`, strictly after `sign` appends `build-info.json` so EdDSA
     signatures cover the exact final post-staple `release_archive` bytes and
     never pre-append `final_archive`, preceded by a secret-free
     [`scripts/release/macos_deltas.py`](../scripts/release/macos_deltas.py) step
     generating and `BinaryDelta apply` round-trip verifying up to 3 `.delta`
     patches in parallel (up to 3 workers, deterministic output order, with
     fail-closed fallback to full `.zip`), `gitturtle-linux-signing`
     (`GITTURTLE_LINUX_SIGNING_CONTEXT`, `LINUX_MINISIGN_PRIVATE_KEY`,
     `LINUX_MINISIGN_KEY_PASSWORD`, on `ubuntu-24.04`, using pinned
     `minisign 2.0.1` `-S -H` prehashed `ED` signatures; `sign-linux-updates`
     validates each full Linux receipt including `.deb*`, but signs strictly
     the two `.tar.gz` archives and `linux.json` — never `.deb` packages), and
     `gitturtle-apt-signing` (`GITTURTLE_APT_SIGNING_CONTEXT`,
     `APT_GPG_PRIVATE_KEY` exported via `--export-secret-subkeys` so the offline
     Certify primary key never touches CI, and `APT_GPG_KEY_PASSPHRASE`, on
     `ubuntu-24.04`, invoking [`scripts/release/apt_repo.py`](../scripts/release/apt_repo.py)
     to generate and Ed25519/SHA-512 clearsign static `InRelease`, `Packages*`,
     `by-hash/{SHA256,SHA512}/*`, and exact `_redirects.apt` rules per
     [ADR 0006](decisions/0006-apt-repository-and-sparkle-deltas.md)).
     None of these keys is ever
     co-located with the Apple Developer ID `.p12`. Each job independently
     self-verifies all emitted signatures against the committed public keys/fingerprints in
     [`scripts/release/updater-config.json`](../scripts/release/updater-config.json)
     in a secret-free step before uploading its artifact. Keep
     `HOSTED_UPLOAD_PLATFORMS` at `frozenset({"linux"})` in
     [`scripts/ci/packages.py`](../scripts/ci/packages.py) and keep all
     `GITTURTLE_*_CONTEXT` variables unset outside an active owner-authorized
     gate.
4. **Assembly** downloads same-run packages with artifact digest mismatch set to
   `error`, then independently checks package bytes and every inventory notice
   digest. Missing or extra promised platforms fail: a Linux release needs both
   Linux archives, so one without the other fails, and so does an archive that
   the selection did not promise. Cross-platform assembly
   parses and hashes archives; it does not execute downloaded binaries. For each
   Linux target, assembly re-verifies `.deb` sidecars (`.deb.sha256` and
   `.deb.manifest.json` against the tarball manifest) and calls
   `verify_deb_archive` (`dpkg-deb -I`/`-c`/`-x` and binary SHA-256 parity with
   the tarball, without executing any binary), then copies both `.deb` packages
   and their sidecars into `SHA256SUMS`, `release-manifest.json`, and
   `RELEASE_NOTES.md`. A signed
   Mac package additionally needs the accepted signing report (including
   `build_number` and all 5 verified inside-out component signatures), selected
   certificate/Team ID, final executable digest and final archive digest. When
   `sign_updates` is `true`, assembly also cryptographically re-verifies
   `appcast.xml`, `GitTurtle-<VERSION>-macos-notes.html`, any emitted macOS
   `*.delta` patches, `linux.json`, `linux.json.minisig`, and both
   `.tar.gz.minisig` files against the exact copied final archives and includes
   them (plus receipts) in `SHA256SUMS` and `release-manifest.json` so SLSA
   provenance covers them; it additionally re-verifies the `release-apt-*`
   static APT repository artifact (`InRelease`, `Packages*`, `by-hash/{SHA256,SHA512}/*`,
   and `_redirects.apt`) against both copied `.deb` packages and records its
   verified inventory under `release-manifest.json["update_feeds"]["apt"]`
   without cluttering the GitHub Releases asset list.
5. **Publication** is a separate Ubuntu job with `contents: write`,
   `id-token: write`, and `attestations: write`, selected only by an explicit
   `publish: true`. The constant `gitturtle-release` environment must authorize
   the context after the exact assembled assets are reviewable. It verifies the
   assembly digest from the producer job, all local asset bytes, remote tag and
   unchanged successful Quality evidence before any release write, publishes the
   release once, and attests the assembled `SHA256SUMS` subjects with pinned
   `actions/attest-build-provenance` (SLSA build provenance, free for public
   repositories, covering the `.tar.gz`, `.zip`, `.dmg`, and `.deb` release
   assets plus their sidecars and SBOM). It rechecks the tag around draft creation and before/after
   publication; C4 must additionally establish the protected-tag boundary
   described below. No PR-generated binary can enter this path.

The workflow uses immutable action commits. GitHub's
[manual workflow trigger](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#workflow_dispatch)
and [environments](https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments)
provide the execution and approval boundaries. An environment name in YAML does
**not** configure protection. C4 requires the account owner to configure reviewer
protection, prevent self-approval where supported, restrict deployment to `main`
and review who can change the environment. Secrets must exist only in the
signing environment. Neither source tests nor a dispatch attempt certifies these
live settings.

### Concrete C4 activation and rehearsal

Before dispatch, retain a reviewed input record containing all workflow inputs:
`tag`, `version`, `commit`, `tag_object`, `quality_run`, `platforms`,
`macos_signing`, `certificate`, `team_id`, `sign_updates`, `release_summary`
(required plain-text summary when `sign_updates` is `true`) and `publish`. The certificate is the
exact Developer ID Application SHA-1 fingerprint; the Team ID is also explicit.
Both must be empty for ad-hoc or Linux-only runs. Choose `publish: false` for
assembly rehearsal; this is the default. No example here invents a release tag
or authorizes publication.

1. Complete C0 for all chosen targets, refresh the candidate and collect required
   native/package evidence on that exact build. Ensure the release workflow and
   package source have been reviewed and integrated into `main`.
2. The release owner explicitly chooses and approves the version/tag/source,
   platform and signing set. Establish the existing tag through that separate
   authorized operation and capture its object SHA; this workflow will not
   manufacture one. Retain a successful full Quality run for the exact commit.
3. Configure the protected environments above, leaving activation variables
   unset initially. For signing, provision the credentials in the component
   section below. Protect the selected release tag against deletion and force
   updates and exclude concurrent tag writers throughout publication. GitHub's
   release-creation API has no atomic “tag still equals this object” condition
   and can create a missing tag; local preflight cannot enforce remote tag
   immutability on its own. Do not make Linux-only operation depend on the
   signing environment.
4. Dispatch the reviewed input record with publication disabled:

   ```sh
   gh workflow run release.yml --ref main --json < reviewed-release-inputs.json
   ```

   The input file is the owner's concrete record, not a repository default. The
   preflight prints a context SHA-256 binding source, tag object, version,
   platforms, signing identity and exact Quality evidence. For a notarized
   rehearsal, set environment variable `GITTURTLE_SIGNING_CONTEXT` to that exact
   digest only after reviewing the context, then approve the waiting signing job.
   An absent or different activation value fails instead of falling back.
5. Download the `release-assembly-RUN-ATTEMPT` artifact. Keep its run URL, exact
   manifest SHA-256, asset hashes, notices and proposed `RELEASE_NOTES.md`.
   Hard-verify checksums, extract into disposable locations and follow the native
   package procedure. For macOS, establish actual Apple acceptance and the
   quarantined/offline Gatekeeper launch flow described below. These observations
   cannot be replaced by the source fixtures or a command-line signature check.
6. Rehearse collision/partial-failure handling with the local tests. Any live
   draft rehearsal that creates GitHub release objects needs its own approved
   context; there is no hidden live test publication. If actual public
   publication is selected, dispatch with `publish: true` and review that run's
   exact assembly before approving its queued publication job. The fresh build
   may have different bytes from an earlier rehearsal; verify the current hashes.
   Set environment variable `GITTURTLE_RELEASE_CONTEXT` to the reviewed context
   digest only for that explicitly authorized release.
7. After publication, download the actual release assets into fresh locations,
   verify hashes and package identity again, and retain the applicable install
   and native observations. Only then update user-facing download links. Clear
   both activation variables when the approved operation is finished.
8. **Homebrew Cask bump (macOS releases):** After `appcast.xml` is deployed on
   `gitturtle.com`, run [`scripts/release/update-homebrew-cask.py`](../scripts/release/update-homebrew-cask.py)
   against the verified `release-manifest.json`, `SHA256SUMS`, and `appcast.xml`
   to update [`packaging/homebrew/gitturtle.rb`](../packaging/homebrew/gitturtle.rb)
   and `Casks/gitturtle.rb` in [`FernandoX7/homebrew-tap`](https://github.com/FernandoX7/homebrew-tap)
   (never from an unverified download). Verify `brew style`,
   `brew livecheck --cask --verbose fernandox7/tap/gitturtle`, and
   `brew audit --cask --strict --online fernandox7/tap/gitturtle` on Apple
   Silicon macOS before pushing the tap update ([Homebrew cask guide](../packaging/homebrew/README.md),
   which also records eligibility thresholds for future submission to official
   `homebrew/homebrew-cask`).
9. **Automated post-release sync PR (`post-release-pr` job in `release.yml`):**
   Immediately after `publish` succeeds on a unified signed release
   (`platforms: linux,macos`, `macos_signing: notarized`, `sign_updates: true`,
   `publish: true`), the secret-free `post-release-pr` job runs
   [`scripts/release/prepare-post-release.py`](../scripts/release/prepare-post-release.py)
   against the verified `release-assembly` and `release-apt` artifacts to:
   - publish `website/public/updates/` (`appcast.xml`, `macos/notes/<ver>.html`
     with orphaned note pruning, `linux.json{,.minisig}`),
   - publish `website/public/apt/` and `website/public/_redirects`,
   - sync `packaging/homebrew/gitturtle.rb` and `packaging/aur/gitturtle-bin/{PKGBUILD,.SRCINFO}`,
   - sync `README.md`, `docs/linux.md`, `docs/user-guide.md`,
     `website/public/index.html`, and `website/guides/reference/**` via
     [`scripts/release/sync-release-docs.py`](../scripts/release/sync-release-docs.py)
     (and regenerate `website/public/` including `website/public/llms.txt` and
     `website/public/llms-full.txt` via `website/build_guides.py`),
   - verify everything with `check-docs-sync.py`, `check-agent-guidance.py`,
     `website/check.py`, and `website/build_guides.py --check`,
   - push `release/post-v<VERSION>` and open a ready-to-merge PR targeting `main`
     (its exact 14-path allowlist classifies via `scripts/ci/changes.py` as
     `product: false, tooling: true, website: true` for ~1 m CI with zero Rust
     rebuilds; owner reviews and squash-merges, Cloudflare Pages deploys
     `gitturtle.com` on merge, and `check-docs-sync.py` blocks any future drift
     in CI).
   You can also run `scripts/release/sync-release-docs.py --manifest /path/to/release-manifest.json`
   or `scripts/release/prepare-post-release.py` locally whenever needed.

A rehearsal is useful evidence, not authorization to publish a later arbitrary
version. The context digest deliberately excludes workflow run IDs so the same
chosen release can be rehearsed again, but receipts include the exact run and
attempt. Rerunning only failed jobs with an earlier context is refused; use a
new complete reviewed run. Build timestamps/signing may change asset bytes, so a
fresh run never establishes an identical publication retry merely by sharing a
version number.

### Public release records (`v0.1.5` unified macOS + Linux; `v0.1.4` initial macOS)

**Unified macOS + Linux release completed (2026-12-10):** GitTurtle **`v0.1.5`** (`3e5c0be4919864a9fa2f954968258ae2be8a0ec0`, `tag_object: 2ab4b0eed53beb2a35b971234e82733a5fb08896`, `build_number: 6`, `Quality` run `48600081447` `21/21` green, `Dependency advisories` `48600081196` green) was built natively across `macos-26`, `ubuntu-24.04`, and `ubuntu-24.04-arm`, Developer ID signed and dual-notarized (`7c36639d` / `1c4c7b88` `Accepted`), Sparkle EdDSA signed (`appcast.xml` + `0.1.5.html`), minisign Ed25519 signed (`linux.json{,.minisig}` + both `.tar.gz.minisig`, `keynum da17183000419891`), assembled (`release-manifest.json` `7576077c...`), published to [GitHub Releases (`Latest`, `id: 477101250`, `31` assets)](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.5), and attested with `29/29` Sigstore SLSA v1 provenance attestations via `release.yml` run [`48607241832`](https://github.com/FernandoX7/GitTurtle/actions/runs/48607241832) (`approval_sha256: 6cc6388421bc18b6b6cb526758eaa015920ffee089ec38f8c69cb4797ea91fb0`). [`FernandoX7/homebrew-tap`](https://github.com/FernandoX7/homebrew-tap) updated to `0.1.5` (`ac26e482`), `https://gitturtle.com` deployed live signed macOS + Linux update feeds and Linux `.deb`/`.tar.gz` download guides (`71a62d8b-d900-47e5-baf5-347d709fd44d`, source `a06110b0`), and live post-publish Pop!_OS 26.04 COSMIC Wayland smoke verified both the `.tar.gz` live updater check and `.deb` Tier-5 `dpkg` deference ([docs/validation/2026-12.md](validation/2026-12.md)). All activation variables (`GITTURTLE_*_CONTEXT`) were cleared immediately after each gate (`[]`).

**Initial macOS release (2026-12-09):** Protected GitHub environment `gitturtle-release` (`id: 29965987291`, `main`-only, reviewer `FernandoX7`) and active tag protection ruleset `Release tag protection (v*)` (`id: 29002577`, deletion and non-fast-forward disabled) went live alongside `gitturtle-macos-signing` (`id: 29639935458`), `gitturtle-sparkle-signing` (`id: 29782073804`), and `gitturtle-linux-signing` (`id: 29782135088`), shipping Apple Silicon macOS **`v0.1.4`** (`cb04839e3fbaa546908393b24fbdde118a3662f2`, `tag_object: 4ee03ee1bc7f77f933698976fc798e465163f439`, `build_number: 5`, `Quality` `48335013795`, `release.yml` `48351547209`, `approval_sha256: 776a5d2d...`). Pre-launch annotated tags `v0.1.0`–`v0.1.3` remain immutable and unpublished (zero GitHub Releases) from hosted CI hardening passes (PRs `#272`–`#276`).

**Remaining Linux distribution store submissions (owner-driven):**

1. **AUR (`gitturtle-bin`):** Populate `packaging/aur/gitturtle-bin/{PKGBUILD,.SRCINFO}` deterministically from `v0.1.5`'s verified `SHA256SUMS` via [`scripts/release/update-aur-package.py`](../scripts/release/update-aur-package.py), validate with `packaging/aur/test-local.sh` on Arch/Omarchy, publish to AUR, and update the Arch/Omarchy website guide.
2. **Flathub (`com.gitturtle.GitTurtle`):** Once upstream Flathub `org.freedesktop.Sdk.Extension.rust-stable//26.08` provides Rust `>= 1.100.0`, pin `tag: v0.1.5` and `commit: '3e5c0be4919864a9fa2f954968258ae2be8a0ec0'` in `packaging/flatpak/com.gitturtle.GitTurtle.yml`, test `x86_64`/`aarch64`, and submit to Flathub.

### Release contents and signing provenance

Assembly contains the selected `.tar.gz`, `.deb`, `.zip`, and (for notarized
macOS) `.dmg` files, each detached `.sha256` and `.manifest.json`, a
deterministic CycloneDX 1.5 SBOM (`GitTurtle-VERSION-COMMIT12-sbom.cdx.json`,
generated from `Cargo.lock` and `Cargo.toml` by
[`scripts/generate-sbom.py`](../scripts/generate-sbom.py) with zero external
dependencies — chosen over embedding `cargo-auditable` tables so release
binaries stay lean and CI requires no extra Rust wrapper tool), `SHA256SUMS`,
`RELEASE_NOTES.md` and `release-manifest.json`. A Linux release holds two
tarballs and two Debian/Ubuntu packages that differ by their target only, where
`COMMIT12` is the first twelve characters of the source commit:

- `GitTurtle-VERSION-COMMIT12-linux-x86_64-release.tar.gz` and
  `GitTurtle-VERSION-COMMIT12-linux-amd64.deb` for `x86_64-unknown-linux-gnu`
- `GitTurtle-VERSION-COMMIT12-linux-aarch64-release.tar.gz` and
  `GitTurtle-VERSION-COMMIT12-linux-arm64.deb` for `aarch64-unknown-linux-gnu`

Debian/Ubuntu `.deb` packages are built by
[`scripts/package-deb.sh`](../scripts/package-deb.sh) and published directly by
`release.yml` (verified in `prepare()` and `assemble()`, and covered by
`SHA256SUMS` and `actions/attest-build-provenance`, while `sign-linux-updates`
signs strictly `.tar.gz` + `linux.json`). Additional Linux distribution recipes
prepared in-repo for separate publication: Arch AUR
(`packaging/aur/gitturtle-bin/`, updated deterministically via
[`scripts/release/update-aur-package.py`](../scripts/release/update-aur-package.py))
and the Flathub offline source-build Flatpak recipe (`packaging/flatpak/` on
`org.freedesktop.Platform//26.08`, with offline `cargo-sources.json` generated
deterministically via
[`scripts/release/generate-flatpak-cargo-sources.py`](../scripts/release/generate-flatpak-cargo-sources.py)).

Each extracts to one directory named after the archive without `.tar.gz`. The
ad-hoc macOS archive is `GitTurtle-VERSION-COMMIT12-macos-arm64-release.zip`; the
notarized name is given under the signing component below. `SHA256SUMS`,
`RELEASE_NOTES.md` and the release manifest list every selected archive. The
target labels come from `TARGETS` in [`packages.py`](../scripts/ci/packages.py),
which names Quality's CI archives the same way.

The release manifest binds the context, platform/signing
labels and all other asset hashes. The manifest's own hash is recorded in the
workflow summary and publication report. Each archive contains complete license
notices and its format-2 package identity. macOS keeps `build-info.json` outside
the app seal. `SHA256SUMS` covers the downloadable payloads and notes; its own
hash and the other asset hashes are in the release manifest.

Ad-hoc macOS output is labelled `ad-hoc`; it is not Developer ID signed or
notarized. A selected notarized path never silently falls back. After the signing
helper completes credential cleanup, the wrapper preserves its signed ZIP entries
without AppleDouble sidecars, adds only detached package provenance
(`build-info.json` at mode `0644`), then computes the final archive digest. A
bounded extraction and ZIP hygiene check verify normalized `0755`/`0644` modes
and zero `._*`/`__MACOSX` entries; `ditto` extracts into a second private tree
for mode and Apple validation. Actual app bytes and executable modes are compared
before strict signature and staple validation.

The detached `macos-signing-result.json` preserves the helper's original
`final_archive` as the stapled app ZIP **before** detached package provenance,
adds `release_archive` for the exact distributed ZIP, and records `final_dmg` /
`release_dmg` (identical bytes — the stapled `.dmg` is never modified after
stapling; its `.dmg.sha256` and `.dmg.manifest.json` remain strictly detached
alongside it). It separately records pre-sign, signed and post-staple
executable hashes, both distinct `notarytool` submission IDs/logs (`notarization`
for `GitTurtle.app` and `dmg_notarization` for the `ULFO` `.dmg`), the outer
`.dmg` Developer ID signature, `dmg_background_sha256`, `dmg_detach_cleanup`,
and `dmg_app_matches_zip: true`. The final package manifest uses
`developer-id-notarized` and the actual final executable digest; source,
version, target, original build input and complete notice checks still apply.
No already signed app file or stapled `.dmg` is edited to insert provenance.

### Publication retries and uncertain outcomes

[`github.py`](../scripts/release/github.py) creates one draft, uploads each
asset once, downloads and hashes the uploaded bytes immediately after upload,
rechecks the complete draft asset listing (ID, name, size, `uploaded` state,
`updated_at`, and GitHub digest metadata against the verified upload pass without
a redundant second full-asset download) and tag, then publishes once. Every
`fetch-depth: 0` checkout in `release.yml` uses `filter: blob:none` so full
commit/tag history is present without fetching historical blobs. It leaves
`make_latest` false; promoting a
release to latest is a separate owner decision. The implementation follows the
[GitHub releases API](https://docs.github.com/en/rest/releases/releases) and
[release assets API](https://docs.github.com/en/rest/releases/assets). It does
not request broader workflow-write credentials; an API refusal remains a
visible unresolved operation.

Before each write, the private publication report records the potentially
uncertain operation. On an error, cancellation or lost reply, preserve that
report and inspect GitHub before retrying. An existing complete published release
is accepted only when identity, exact description, complete asset names/sizes
and downloaded hashes all match. A different asset, changed description,
extra/missing asset, existing draft or partial release stops for inspection.
There is no overwrite, deletion, tag movement or blind resume. If an authorized
owner decides to recover a partial draft, the owner must first inspect its
recorded ID and exact uploaded bytes; this initial workflow does not automate
that recovery.

A local retry reuses neither old signing credentials nor an unknown notarization
submission. Credential and service ambiguity follows the signing recovery
procedure below. Action artifacts expire after three days; retain the approved
release record outside transient run storage before relying on it.

### Source validation for assembly and publication

```sh
python3 -m py_compile scripts/release/identity.py scripts/release/github.py scripts/release/workflow.py scripts/release/build-dmg.py scripts/release/render-dmg-background.py scripts/release/update-homebrew-cask.py scripts/release/update-aur-package.py scripts/release/sync-release-docs.py scripts/release/prepare-post-release.py scripts/release/apt_repo.py scripts/release/macos_deltas.py
python3 scripts/release/workflow.py --help
python3 scripts/release/apt_repo.py --help
python3 scripts/release/macos_deltas.py --help
python3 scripts/release/update-homebrew-cask.py --help
python3 scripts/release/update-aur-package.py --help
python3 scripts/release/sync-release-docs.py --help
python3 scripts/release/prepare-post-release.py --help
python3 -m unittest discover -s scripts/ci/tests -p 'test_release*.py'
python3 -m unittest scripts/ci/tests/test_build_dmg.py scripts/ci/tests/test_sign_macos.py scripts/ci/tests/test_package_macos.py scripts/ci/tests/test_package_deb.py scripts/ci/tests/test_aur_package.py scripts/ci/tests/test_apt_repo.py scripts/ci/tests/test_macos_deltas.py
actionlint -shellcheck='' -pyflakes='' .github/workflows/release.yml
```

Fixtures exercise real local archive/hash/manifest validation with fabricated
binary headers, an in-memory GitHub service and explicitly simulated Apple
commands. They cover exact-source checks, selected platforms, complete notices,
unsafe paths, digest failures, changed certificates, final signing transforms,
collisions and uncertain publication. Local fixture tests do not by themselves
establish hosted workflow success, downloadable assets, Apple notarization, or
native launch; hosted Apple Silicon macOS and Linux C4 evidence is recorded separately in
[docs/validation/2026-12.md](validation/2026-12.md).


## macOS Developer ID signing component

**Status:** live-verified on hosted macOS 26 CI through public release **`v0.1.4`** (`release.yml` run `48351547209`, dual Apple notarization `Accepted` with `0` errors/`0` warnings, quarantined Gatekeeper and isolated launch verified in [docs/validation/2026-12.md](validation/2026-12.md)). The local unit tests below simulate Apple tools and service responses for fast offline regression coverage; real Apple signing, notarization, and downloaded Gatekeeper evidence comes from the hosted release record.

[`scripts/release/sign-macos.py`](../scripts/release/sign-macos.py) owns the
credential lifetime and the transformation of one trusted app into **both**
signed, notarized, and independently stapled Apple Silicon artifacts:

- `GitTurtle-VERSION-aarch64-apple-darwin-SOURCE12-notarized.dmg` — primary
  human drag-to-Applications installer (`ULFO` LZFSE read-only HFS+ disk image,
  compatible with macOS 10.11+ / every Apple Silicon Mac on macOS 11+). Built
  100% headlessly by [`scripts/release/build-dmg.py`](../scripts/release/build-dmg.py)
  (zero AppleScript or live Finder dependency) using hash-pinned pure-Python MIT
  `ds-store==1.3.4` and `mac-alias==2.2.4` wheels from the `dmgbuild` project
  ([`scripts/release/requirements-dmg.txt`](../scripts/release/requirements-dmg.txt))
  installed strictly via `pip install --isolated --disable-pip-version-check --no-cache-dir --require-hashes --only-binary=:all: --no-deps`
  before credentials are exposed, plus `/usr/bin/hdiutil`,
  `/usr/bin/ditto --norsrc --noextattr --noqtn --noacl`, `/usr/bin/SetFile`,
  and the deterministic 1× + 2× Retina TIFF background in
  [`assets/dmg/background.tiff`](../assets/dmg/README.md).
- `GitTurtle-VERSION-aarch64-apple-darwin-SOURCE12-notarized.zip` — retained
  application archive for scripted verification and future updater flows.

The existing local [`package-macos.sh`](../scripts/package-macos.sh) remains the
ad-hoc development path (pass `--archive-dir <dir> --dmg` with optional
`--dmg-python` / `--dmg-background` for offline ad-hoc `.dmg` layout previews).
The signing helper does not build, fetch artifacts, change tags, upload GitHub
assets or publish a release.

### Integration prerequisites

The outer release workflow must establish all of these **before** it provides
credentials or invokes the helper:

- An explicitly approved release context: exact source commit, version, platform
  set and artifact list; reviewed environment protection and trusted workflow/ref.
  A YAML environment name alone does not configure reviewer protection.
- Successful required checks on that exact source and a trusted package run.
  PR-generated artifacts and arbitrary local app paths are not signing inputs.
- Hard-failing verification of the downloaded input archive digest, package
  manifest, executable digest, notices/inventory and source/version/target.
  Complete target-specific license clearance at C0 is required before sending a
  distribution package to Apple. The helper does not duplicate the package
  manifest or certify its notices.
- Safe extraction into a private, immutable input directory. The helper executes
  the captured executable's `--build-info`; a matching caller-supplied digest is
  meaningful only after the caller establishes artifact trust.
- A dedicated, disposable macOS runner user, one signing process at a time,
  selected Xcode 26 or later, and sufficient job time for upload, the bounded
  notarization wait and cleanup. Do not run this secret-bearing path on PRs,
  untrusted refs, shared desktop sessions or persistent shared runner users.

The currently declared macOS distribution target is
`aarch64-apple-darwin`. Intel and universal delivery require a separately reviewed
target/package extension and their own evidence. The helper accepts a numeric
`major.minor.patch` version and requires the same value in both bundle version
fields. It does not silently map Cargo prerelease versions to Apple build
numbers. See Apple's [version-number definition](https://developer.apple.com/help/glossary/version-number/)
and [CFBundleVersion reference](https://developer.apple.com/documentation/BundleResources/Information-Property-List/CFBundleVersion).

### Credentials and cleanup

Supply these environment variables only to the protected signing step; do not
write them to a job summary, shell trace, cache, output manifest or artifact:

- `GITTURTLE_SIGNING_P12_BASE64`: base64-encoded PKCS#12 import bundle containing
  exactly the chosen Developer ID Application identity and private key.
- `GITTURTLE_SIGNING_P12_PASSWORD`: its nonempty import password.
- `GITTURTLE_NOTARY_KEY_BASE64`: base64-encoded App Store Connect **team** API
  private key in PKCS#8 `.p8` form.
- `GITTURTLE_NOTARY_KEY_ID` and `GITTURTLE_NOTARY_ISSUER_ID`: the corresponding key
  ID and issuer UUID. Individual API keys are not this authentication route.

Apple documents the `--key`, `--key-id` and `--issuer` authentication route in
[TN3147](https://developer.apple.com/documentation/technotes/tn3147-migrating-to-the-latest-notarization-tool).
The account owner selects the narrow appropriate API-key role and configures it
through the protected environment; no credentials belong in this repository.
[Apple's API-key guidance](https://developer.apple.com/documentation/appstoreconnectapi/creating-api-keys-for-app-store-connect-api)
distinguishes team and individual keys.

The helper uses a private temporary directory, a randomly passworded keychain,
explicit codesign keychain selection and a narrow subprocess environment. It
does not forward signing environment variables to child tools or print command
arguments/output. The `security` import/partition commands necessarily receive
passwords as arguments, so the dedicated disposable-user boundary matters.
Only the intended public certificate fingerprint, Team ID, signature properties,
submission ID and sanitized status/count fields enter the report.

Keychain search-list and default-keychain state are captured before creation,
switched to the temporary signing keychain (`-S apple-tool:,apple:,codesign:`
partition list, `-f pkcs12` import, and optional SHA-256-pinned DER
`DeveloperIDG2CA.cer` intermediate CA via `--intermediate-cert` in
`release.yml`), and restored afterward.
Restoration and deletion each have a 20-second command limit and both are
attempted even if one fails. Normal success, exceptions, SIGINT and SIGTERM
remove the temporary keychain, decoded import bundle and API-key file. Cleanup
failure withholds the final artifact. A second ordinary termination signal is
ignored during those bounded keychain cleanup commands. SIGKILL, power loss and
runner destruction cannot run Python cleanup; the workflow must use a disposable
runner and an `always()` cleanup step for its own secret files. Do not upload a
workspace or runner temporary-directory wildcard.

### Helper interface and output

Invoke only after those prerequisites have been checked. All path arguments
must be absolute. Expected identity values come from the validated release and
package, not values newly trusted from the input app:

```sh
python3 scripts/release/sign-macos.py \
  --app "$TRUSTED_EXTRACTED_APP" \
  --output "$NEW_SIGNING_OUTPUT" \
  --source "$RELEASE_SOURCE_SHA" \
  --version "$RELEASE_VERSION" \
  --build-number "$RELEASE_BUILD_NUMBER" \
  --target aarch64-apple-darwin \
  --executable-sha256 "$EXPECTED_INPUT_EXECUTABLE_SHA256" \
  --identity "$EXPECTED_CERTIFICATE_SHA1" \
  --team-id "$EXPECTED_TEAM_ID" \
  --notary-timeout-seconds 1800
```

`--identity` is the exact 40-hex certificate fingerprint, not an ambiguous
certificate name. The imported keychain must expose exactly one valid signing
identity with that fingerprint and the expected Developer ID Application Team
ID. The input app stays unchanged. Existing outputs, including dangling
symlinks, are refused. The helper copies into a private workspace, compares
every input file's bytes/mode and exact symlink targets (without following
symlinks) with the copy and checks compiled clean source, version, monotonic
integer `build`, release profile, physical `arm64` Mach-O architecture (on the
main executable and all 3 thinned Sparkle `2.10.1` Mach-Os), `@executable_path/../Frameworks`
`LC_RPATH`, bundle identifier, `LSMinimumSystemVersion = 12.0`, monotonic
`CFBundleVersion`, `SUPublicEDKey`, and required Sparkle `Info.plist` keys
(leaving `SUEnableAutomaticChecks` unset). It enforces the closed allowlist in
[`scripts/release/macos_bundle.py`](../scripts/release/macos_bundle.py) and
rejects any other symlink, special file, stripped `XPCServices/`/`Headers/`/`Modules/`/`PrivateHeaders/`
entry, `.dylib`/`.so`/`.a`, extra executable, hidden Mach-O, or nested bundle.

`codesign` executes the explicit 5-step **inside-out** plan (never `--deep`
when signing) with `--force --timestamp --options runtime` and an empty
entitlement dictionary (`{}`):
1. `Contents/Frameworks/Sparkle.framework/Versions/B/Autoupdate` (with explicit `--identifier org.sparkle-project.Sparkle.Autoupdate`)
2. `Contents/Frameworks/Sparkle.framework/Versions/B/Updater.app/Contents/MacOS/Updater`
3. `Contents/Frameworks/Sparkle.framework/Versions/B/Updater.app`
4. `Contents/Frameworks/Sparkle.framework`
5. `GitTurtle.app`

There is no `--deep` signing, inherited debugging entitlement, speculative JIT
allowance or disabled library validation. Post-sign verification runs
`codesign --verify --deep --strict --verbose=2` on `GitTurtle.app` **plus**
individual `--verify --strict`, `--display --verbose=4` (`Identifier`,
`TeamIdentifier`, `Authority`, `Timestamp`, `runtime`), and
`--entitlements - --xml` (`{}`) across all 5 components. Apple's
[distribution-signing guide](https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac/),
[Hardened Runtime reference](https://developer.apple.com/documentation/security/hardened-runtime)
and [notarization diagnostics](https://developer.apple.com/documentation/security/resolving-common-notarization-issues)
describe those constraints.

Offline/CI update feed generation uses [`scripts/release/update_feed.py`](../scripts/release/update_feed.py)
(requiring `--signing-result` on `sign-macos` to enforce post-staple,
post-`build-info.json` signing order, and prehashed `ED` signatures on
`sign-linux`), with pure-stdlib RFC 8032 prime-order public-key verification in
[`scripts/release/_ed25519.py`](../scripts/release/_ed25519.py) and committed
public keys in [`scripts/release/updater-config.json`](../scripts/release/updater-config.json).
When generating a new Linux minisign keypair with `minisign 2.0.1`, always pass
`-E` (`minisign -G -E`) because `2.0.x` defaults to SLH-DSA otherwise.

The signing helper performs these sequential state transitions (two distinct
`notarytool` submissions with zero blind retries so **both** the outer `.dmg`
and the inner mounted `GitTurtle.app` carry stapled tickets and remain
byte-for-byte identical between `.dmg` and `.zip`; single-submission `.dmg`
notarization leaves `GitTurtle.app/Contents/CodeResources` absent inside the
read-only `.dmg`, causing `xcrun stapler validate` on the mounted or dragged
`.app` to fail offline):

1. Verify the private copy (in a resolved `0700` temp root so macOS
   `/var -> /private/var` never collides with strict symlink guards), normalize
   inner `.app` modes to `0755`/`0644` (keeping staging parents, keychains,
   credentials and private outputs `0700`/`0600`, and refusing unexpected
   execute bits), sign it (`--timestamp --options runtime`, empty entitlements,
   no `--deep`), re-normalize `Contents/_CodeSignature`, and verify signature,
   timestamp, runtime, entitlements and unchanged compiled identity.
2. **Submission 1 (app):** archive that signed app with
   `ditto --norsrc --noextattr --noqtn --noacl` (omitting host AppleDouble
   `._*` sidecars), verify ZIP entry hygiene (`0755`/`0644`, zero
   `._*`/`__MACOSX`), hash the exact submission, materialize `AuthKey.p8` only
   for the active `notarytool` scope (zero-overwritten and unlinked in
   `finally`), submit once, and persist the submission ID before waiting.
3. Wait for at most the configured 60–3600 seconds; require a matching terminal
   result and an accepted log bound to the submission ID and archive SHA-256.
   Retrieve a rejection log when the tool supplies a parsable terminal response,
   including on a nonzero wait exit. Never retry submission automatically.
4. Staple the ticket onto `GitTurtle.app`, normalize `Contents/CodeResources` to
   `0644`, validate the staple and strict signature, recheck compiled identity,
   recreate the final `.zip` with `ditto --norsrc --noextattr --noqtn --noacl`,
   and verify ZIP entry hygiene.
5. **Build and sign `.dmg`:** while `AuthKey.p8` is wiped from disk, invoke
   `scripts/release/build-dmg.py` (`python3 -E -s`) to build the custom-window
   `ULFO` `.dmg` (`660 × 400` canvas, `660 × 428` window rect, 128 px icons,
   hidden toolbar/sidebar/statusbar/pathbar/tabview, visible root strictly
   `{GitTurtle.app, Applications}`, `Applications -> /Applications` sole
   symlink, hidden `.background/background.tiff`, `.DS_Store` with canonical
   `/Volumes/GitTurtle` alias, `.VolumeIcon.icns`, normalized `0755`/`0644`
   modes). Verify layout before signing, confirm the staged stapled app is
   unchanged, then sign the `.dmg` with `--timestamp` and
   `--identifier com.gitturtle.GitTurtle.dmg` (no `--deep`) and verify
   `Format=disk image`, Team ID, authority, identifier, and secure timestamp.
6. **Submission 2 (DMG):** submit `notarization-input.dmg` once with a fresh
   scoped `AuthKey.p8`, persist `dmg_notarization.id` before waiting, verify the
   accepted log matches `submitted_dmg_sha256`, staple the ticket to
   `.final.dmg.partial`, validate the staple and DMG `codesign` signature, and
   mount read-only in a **separate** private temp directory (outside the
   credential workspace, with signal-guarded `hdiutil detach` + `-force`
   fallback in `finally`) to verify exact layout, symlink allowlist, byte/mode
   parity with the stapled `.app` in `.zip`, strict deep `.app` signature, and
   inner `stapler validate`.
7. Compute both final digests after stapling; wipe credentials, restore and
   delete the temporary keychain, and clean up temp workspaces before renaming
   the final `.dmg` and `.zip` filenames into place.

A successful helper directory contains only the final
`GitTurtle-VERSION-aarch64-apple-darwin-SOURCE12-notarized.dmg`,
`GitTurtle-VERSION-aarch64-apple-darwin-SOURCE12-notarized.zip`, `SHA256SUMS`
(covering both sorted alphabetically), and `signing-result.json`. The result is
a detached signing record, **not** a second package manifest or release
authorization. On failure, `notarization-input.zip` and/or
`notarization-input.dmg` may remain alongside sanitized `signing-result.json`
(retaining any allocated submission IDs without retrying). Outer package/release
provenance must be updated from these final bytes without editing the already
signed app or stapled `.dmg`. The outer workflow (`workflow.py finish-signing`
and `assemble`) requires `status: signed-notarized-stapled`, distinct app and
DMG submission IDs/digests, `dmg_format: "ULFO"`, `dmg_staple_validation: "passed"`,
`dmg_detach_cleanup: "passed"`, `dmg_app_matches_zip: true`, matching
`dmg_background_sha256` against the verified checkout's
`assets/dmg/background.tiff`, exact detached `.sha256`/`.manifest.json` sidecars
for both `.dmg` and `.zip`, and separate release publication approval. A
filename containing `notarized` is insufficient.

### Failure and reviewable recovery

Failure exits nonzero and keeps a sanitized `signing-result.json` when the new
output directory was created. No ad-hoc fallback or publication occurs. A
submitted archive may remain as `notarization-input.zip`; it is a diagnostic
input, not the final distribution. Upload only explicitly approved sanitized
diagnostics; never upload the entire failure directory automatically.

The report retains command stage, bounded duration, exit code when available,
allowlisted constant `diagnostic_codes` on failed non-secret steps, notary
submission ID and an allowlist of notary status/issue counts/codes. It omits
free-form Apple messages and private paths. An authorized macOS owner can
retrieve the detailed log separately using the recorded ID. If a submission
reply is lost and no ID is available, inspect notary history for the captured
archive digest before deciding whether another submission is appropriate.

After a timeout, rejection, upload ambiguity or cleanup failure, preserve the
directory and investigate that exact submission. Do not rerun into the same
output path or blindly submit the source again. A reviewed recovery may use the
retained submitted archive and ID, revalidate all identity/digest boundaries,
then staple/repack if Apple accepted it. This initial helper intentionally does
not automate that recovery or reuse old credentials. A correction requiring new
input bytes is a new reviewed candidate and submission.

### Required real macOS evidence

Before a macOS release claim, record selected Xcode/notarytool/codesign versions,
OS/architecture, exact source, input/final archive hashes, signing Team ID,
certificate fingerprint, notary submission/log and cleanup outcome. Download
the actual uploaded final archive into a fresh location; hard-verify its checksum
and package/signing identities before extraction and launch.

On the extracted app, require strict signature verification and staple
validation. Test the actual quarantined download/install/launch flow on a clean
macOS machine or snapshot, including offline launch of the stapled app. Record
native resources and applicable GitTurtle smoke interactions, and preserve the
user's installed app/state. On macOS 14 and later, `syspolicy_check distribution`
is useful additional preflight; command-line assessment alone does not establish
the user flow. Follow [Apple DTS's distribution test procedure](https://developer.apple.com/forums/thread/130560)
and the [GitTurtle macOS package procedure](../.agents/skills/gitturtle-native-qa/references/macos-package.md).
Clean-Mac offline download/launch checks remain a separate owner pass; macOS `v0.1.4` live signed, notarized, SLSA-attested, and quarantined Gatekeeper evidence is recorded in [docs/validation/2026-12.md](validation/2026-12.md).

### Source validation

```sh
python3 -m py_compile scripts/release/sign-macos.py
python3 scripts/release/sign-macos.py --help
python3 -m unittest discover -s scripts/ci/tests -p 'test_sign_macos.py'
```

The tests use explicitly simulated Mach-O bytes, macOS command responses,
notary submissions and tickets. They check ordinary failure/cancellation cleanup,
source and output preservation, identity and architecture refusals, final-archive
hashing order and log credential isolation. Separate local subprocess fixtures
exercise output/time bounds and environment stripping using Python processes.
They make no Apple-service, package-installation or native-GPUI claim. Primary
Apple references above were rechecked on 2026-09-15; verify the actual runner's
tool help and real response formats during macOS integration.
