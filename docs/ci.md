# CI validation, measurement and diagnostics

[Quality](../.github/workflows/quality.yml) validates development tooling and the
Rust workspace on macOS and Linux. The standard-library
[measurement helper](../scripts/ci/metrics.py) makes its time and failure costs
inspectable. The helper reports evidence; the workflow and Rust setup action own
run policy and optional dependency caching. Collection does not retry jobs, publish
reports or update repository settings.

The source patch prepares local tooling and workflow instrumentation. Hosted
behavior and improvement remain part of
[coordinator checkpoint C1](development/commit-inspector-and-ci.md#c1--hosted-quality-and-merge-protection).
A checked-in workflow or passing fixture is not evidence of an executed hosted run.

The [September 15 hosted observations](benchmarks/2026-09-15-ci.md) record measured
passes, failures, routing behavior and the remaining cache/performance evidence.

## Events and required results

Quality owns normal validation: one `pull_request` run per opened, reopened or
synchronized PR, pushes to `main`, weekly scheduled cache-seed runs on `main`,
and explicit `workflow_dispatch`. Branch pushes do not also start Quality. A
branch without a PR can use manual dispatch. PR runs test GitHub's generated
**merge commit**, including its interaction with the base; they do not claim a
separate branch-head build. Main/manual runs test the selected checkout. Manual dispatch requests all lanes;
pushes to `main` preserve the classified lanes so pure product merges run the
product lane (fitting strictly within GitHub's 5-macOS concurrency cap without
an unrelated macOS `agent-tooling` job), while pure docs, `docs/development/`
Markdown notes (including `STATE.md`), website, or tooling merges to `main` run
only their affected lanes without rebuilding Rust. Weekly scheduled cache-seed
runs refresh only the 6 cache-owning Rust build/release legs (`rust-build-*`
and `rust-release-*`, with zero test shards and zero archive uploads) and
short-circuit build/test steps on exact cache hits. Manual dispatch does not replace
PR-associated required checks. See GitHub's [event semantics](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#pull_request).

The concurrency group is specific to the PR number (or branch ref for non-`main`
manual dispatches). A newer update cancels the older run for that PR; unrelated
PRs remain independent. Main pushes, scheduled seeds and `main` manual runs use
unique run IDs and do not cancel each other or PR validation. A cancelled run
cannot satisfy the successful aggregate. These are the configured
[concurrency semantics](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency),
pending real superseding-run evidence at C1.

### Conservative change routing

The mandatory `Changes and CI policy` job runs a blobless checkout, validates
guidance and the fast `test_changes.py` check, lints every checked-in Actions
workflow with the pinned linter fetched in
[one attempt that names its failure](#the-actionlint-fetch-in-quality), and
classifies the diff. The full CI helper test suite (`scripts/ci/tests`) runs in
parallel in the mandatory `CI policy tests` (`ci-tests`) job so downstream jobs
start as soon as classification finishes. The
[classifier](../scripts/ci/changes.py) produces boolean `product`, `tooling`,
`website` and `has-images` outputs plus a versioned JSON plan. Downstream jobs
consume those flags; the final gate verifies the same recorded plan and actual
job results.

For pull requests:

- Documentation and documentation images under `docs/` (excluding packaged
  notices under `docs/licenses/`), including non-tooling Markdown notes under
  `docs/development/` such as `docs/development/STATE.md`, benchmark data files
  under `docs/benchmarks/`, pure crate/AUR Markdown docs (`crates/app/docs/*.md`,
  `crates/git-core/README.md`, `packaging/aur/README.md`), and the listed
  top-level contributor/design documents use the mandatory inexpensive checks.
- `website/` changes also call Website's existing Python input check and JavaScript
  syntax check. Website is a reusable validation workflow with separate manual
  dispatch; Quality owns its PR/main triggers, avoiding another duplicate run.
- CI helpers, `scripts/dev/` helpers, non-Markdown development-controller files
  under `docs/development/` (such as `tasks.json`), agent guides,
  `.github/workflows/release.yml`, and post-release packaging metadata
  (`packaging/homebrew/gitturtle.rb`, `packaging/aur/gitturtle-bin/PKGBUILD`,
  `packaging/aur/gitturtle-bin/.SRCINFO`) route to the macOS and Ubuntu
  development-tooling matrix (Linux skips `ci-tests` because the parallel
  `CI unit tests` job already runs it). Post-release doc-sync scripts
  (`scripts/release/sync-release-docs.py`,
  `scripts/release/prepare-post-release.py`) route to `tooling` and `website`.
  `packaging/flatpak/**`, `scripts/release/updater-config.json`,
  `scripts/release/workflow.py`, `scripts/release/macos_bundle.py`, and
  `scripts/package-*.sh` remain in the full plan. Six CI helpers are run by
  the product jobs themselves and select **all** lanes instead, so a change of
  one exercises the jobs that run it before it reaches main:
  `scripts/ci/packages.py` (package delivery),
  `scripts/ci/tools.py` (the pinned nextest installer),
  `scripts/ci/apt_install.py`
  ([package installation on Ubuntu](#package-installation-on-ubuntu), which only
  the Rust jobs' setup, the `Image privacy` job and the package transfer job run),
  `scripts/ci/metrics.py` (the CI collector, under which every Rust job runs its
  commands and with which the Rust cache action writes its records),
  `scripts/ci/libdav1d_elf.py` (the Linux ELF linkage and initializer inspector),
  and `scripts/ci/nextest_targets.py` (the fail-closed macOS nextest target
  selector).
- Multi-runtime agent adapters and hooks (`.agents/**`, `.claude/**`, `.codex/**`,
  `scripts/dev/hooks/**`, and legacy shim removals `CLAUDE.md`/`GEMINI.md`/`.github/copilot-instructions.md`)
  route like `AGENTS.md`. No build or package reads them: the guidance check
  validates pure `AGENTS.md` compliance (zero vendor shims or deprecated `.gemini/`), canonical skills and roles,
  generated Antigravity (`agy` CLI & App)/Claude/Codex adapters, runtime settings/hooks JSON, shared hook syntax, and links,
  and the `dev-tooling` and `gate-tooling` suites run the hook and guard tests
  (`test_agent_hooks`, `test_adapter_guidance`, `test_sync_adapters`, `test_guards`, `test_rm_hook`).
- Pure product edits (`crates/`, `vendor/` outside `AGENTS.md`,
  `assets/`, `.cargo/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`,
  `deny.toml`, `typos.toml`) run the full `product` lane (formatting, single
  build + doctests per platform via `cargo nextest archive`, 4 macOS + 4 Ubuntu
  + 4 Arch archived test shards, strict all-target Clippy, release compilation,
  and both platform package checks) plus mandatory `ci-tests`, without starting
  unrelated `agent-tooling` or `website` jobs so Wave 1 (`rust-build-macos`,
  `rust-clippy · macos-15`, `rust-release · macos-26` = 3 slots) and Wave 2 (4
  `macos-15` test shards + `rust-release · macos-26` = 5 slots) stay strictly
  within GitHub's 5-macOS concurrency cap. Build/packaging scripts, `docs/licenses/`, workflow/repository-policy
  changes and unrecognized paths fail closed and run **all** lanes.

Routing uses complete local Git diffs after `checkout` fetches history, avoiding
GitHub path-filter/API changed-file limits. PR classification checks the observed
merge parents against event base/head identities, compares the merge-base to the
PR head and also the base to the exercised merge tree. Main pushes validate the
event's before/after identities, preserve the classified lanes (running full
validation whenever `before` is absent or a full-plan path changed, and running
only the `product` lane on pure product merges so all 5 macOS jobs fit within
GitHub's 5-macOS concurrency cap while still seeding main caches), and skip the
Rust product rebuild when a `main` merge touches only docs, `STATE.md`, website
or development tooling. A deleted or moved product file still requests product
coverage: `--no-renames` reports both sides of moves, including deletions.
Missing objects, stale/malformed event data, empty comparisons, unknown events,
ambiguous paths or comparisons above 10,000 paths/4 MiB select full validation.
Each local Git read has a 60-second timeout. No API or network fallback is needed.
Unknown inputs are expensive by design until their narrower coverage is reviewed.

Paths use NUL delimiters and never become shell fragments or workflow-output
lines. Only fixed flags and a bounded plan are output. PR titles, branch names and
other contributor fields are not interpolated into commands. Quality and the
Website caller/callee use only `contents: read`; checkout does not persist its
credentials. There is no `pull_request_target`, secret inheritance, publication,
Pages permission or signing credential. The one secret Quality reads is the
optional `NATIVE_QA_PRIVACY_TEMPLATES`, passed only to the
[image privacy scan](#image-privacy-scan) step; GitHub withholds it from fork pull
requests. External-fork approval remains controlled
by GitHub's existing repository policy; C1 must observe a real approved fork run.

### Stable gate and compatibility

`Quality gate` runs with `always()` after classification, formatting, the
per-platform build and archived test shard jobs (`rust-build-{macos,ubuntu,arch}`
and `rust-test-{macos,ubuntu,arch}`), Clippy and release platform matrices, the
package transfer job that follows the Linux release matrix, development tooling,
the image privacy scan and the Website call. It requires successful classification
and success for each required lane and for the image privacy job, whose recorded status it prints. A skipped lane is accepted only when the recorded classification says it is
unneeded. Failures, cancellations, unexpected skips, absent jobs, mismatched
outputs or unknown classification versions fail.

For each Linux package the gate also requires a pair, and prints a line for it:
the release leg's `eligible` answer `true` with the package transfer job's word
`verified`, or `false` with `held`. Any other pair, a missing or unexpected
value, or one of the two jobs having run without the other fails the gate, and
the refusal names the label without printing a value that is not one of those
words. A green release job therefore does not pass a product change by itself:
see [the package transfer job](ci-artifacts.md#find-and-verify-a-download). Each matrix keeps
`fail-fast: false` so one platform failure does not discard the other platform's
diagnostics. A checkout/evaluator failure also leaves the gate unsuccessful.

The actual platform work is named `Rust build · <platform>`,
`Rust tests · <platform> · <shard>/<total>`, `Rust Clippy · <platform>`,
`Rust release · <platform>` and, for the two Linux release platforms,
`Package transfer · <platform>`. The test platforms are `macos-15` (four shards:
`1/4`..`4/4`), `ubuntu-24.04` (four shards: `1/4`..`4/4`) and `archlinux` (four
shards: `1/4`..`4/4`) under [test shards](#test-shards) (until November 3, 2026
tests and Clippy were one `Rust tests and Clippy · <platform>` job; until
November 19, 2026 each platform's tests were one `Rust tests · <platform>` job;
and until December 12, 2026 each shard compiled the workspace independently).
`Rust formatting` checks the workspace once on Ubuntu. The aggregate cannot pass a product change unless
the build jobs, archived test shard matrices, Clippy and release matrices, the
package transfer job, formatting and other required lanes succeed; documentation changes may pass after
justified skips. This avoids GitHub's [skipped-job success behavior](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks)
silently bypassing a failed dependency.

The transitional **`Rust · macos-15`** and **`Rust · ubuntu-24.04`** jobs previously
mirrored the complete gate from short Ubuntu jobs. On September 15, 2026 at
23:11:43 UTC, the coordinator applied and verified gate-only main protection:
`Quality gate`, strict/up-to-date checks enabled, GitHub Actions app ID `15368`.
The readback at main `b5d681c1c6db21bfb74b3e07da461c3f8de588dc` preserved all
unrelated protections and the retired CodeQL state. This dated migration result
does not establish completion of the remaining C1 cache, fork or runtime evidence.

The cleanup that removed only the two transitional mirrors landed on main as
`bfd6e24` on September 16, 2026, after independent general and security reviews.
The first main run on it,
[Quality 35107317146](https://github.com/FernandoX7/GitTurtle/actions/runs/35107317146),
passed ten jobs, including `Quality gate`, with no `Rust · <platform>` job. The
classifier, aggregate and every underlying validation phase are unchanged. The
cleanup does not establish the remaining C1 evidence either.

Repository settings are managed separately through the
[required-status-check endpoint](https://docs.github.com/en/rest/branches/branch-protection#update-status-check-protection).
The migration first retained the two Rust requirements while adding the observed
`Quality gate` app binding, then switched to the verified gate-only requirement.
Fresh capture and preserving readback cover strictness, app binding and unrelated
review/conversation settings at each transition. CodeQL was separately retired by
the maintainer; this cleanup does not reintroduce its inactive rule or modify
repository settings.

Before the source cleanup, rollback can restore the latest applicable captured
required-check set through that scoped endpoint while its jobs still exist.
After cleanup, restore the compatibility jobs **before** requiring their names:

1. Prepare a reviewed revert of the cleanup commit against current main. Restore
   the removed job block without overwriting newer workflow changes; keep the
   existing `Quality gate` requirement in place.
2. Integrate the restoration through the protected PR flow and observe the restored
   jobs passing on the intended main revision and current main-targeting PR, with
   the exact GitHub Actions app binding. Source restoration alone is insufficient.
3. Capture fresh protection, then add the observed Rust checks alongside the gate
   through the scoped endpoint. Verify the full readback before any separately
   reviewed change to the aggregate requirement. Preserve strictness, unrelated
   protections and retired CodeQL state; do not replay a stale settings snapshot.

If a settings request has an uncertain result, read back the live state before
another action. Never remove protection to clear a failed check. The independent
[security review](development/security-review.md) is a development acceptance
requirement. It is not an automated GitHub status check, and a successful Quality
gate alone does not establish that the review happened.

### Image privacy scan

The repository is public, and committed screenshots have leaked an account name,
home paths and a hostname-derived Git identity in their pixels. Two checks guard
images. The guidance check in the mandatory `Changes and CI policy` job parses the
text metadata of every tracked image (PNG `tEXt`, `zTXt`, `iTXt` and `eXIf`
chunks, JPEG APP1 EXIF and XMP and COM segments, SVG source) for home paths and
email addresses outside the reserved example domains. Its declared limits: ICC
profiles, JPEG APP13 (Photoshop and IPTC) and C2PA manifests, bytes after a PNG's
`IEND` or a JPEG's end-of-image marker, and pixel data are not read; other formats
and PNG or JPEG files that do not parse are searched whole; decompressed PNG text
is capped at 1 MiB per image, and an image over the cap fails as not fully
checked. Pixels need template matching against the private strings themselves,
which no tracked file may hold.

The `Image privacy` job runs whenever `changes` reports `has-images == 'true'`
(any added or changed PNG, JPEG, GIF or WebP file, or any comparison failure
falling back closed). When `has-images` is `false`, the job is skipped and
`Quality gate` records `no-images` (or `no-comparison` for manual/scheduled/initial
main runs). [`image_privacy.py`](../scripts/ci/image_privacy.py)
lists the PNG, JPEG, GIF and WebP files the event adds or changes, using the
classifier's verified comparisons (the merge-base to the PR head and the base to
the merge commit; a main push's before/after) with deletions excluded. When the
optional `NATIVE_QA_PRIVACY_TEMPLATES` repository secret is present, the job
installs Pillow from the Ubuntu archive when the image lacks it, through the
[package helper](#package-installation-on-ubuntu), and runs the
[native-QA scan](../scripts/native_qa/README.md#automated-scans) with
`--redacted`, which prints each image's path and `clean` or `MATCH` only. Every
frame of an animated GIF, WebP or PNG is scanned; an image with more than 64
frames fails as unscannable rather than being sampled. A match
fails the job and therefore `Quality gate`. The job records one of four statuses,
and the gate prints it:

- `scanned`: every added or changed image was scanned and none matched (across
  all active [shards](#shards) together).
- `no-images`: the event adds or changes no raster image.
- `unavailable`: the secret is absent, which is always the case for a fork pull
  request. The job emits a `::notice::` and a step-summary line saying the images
  were **not** scanned; the gate line says so too. It is not a pass.
- `no-comparison`: manual dispatch, or a main push without a previous commit, has
  nothing to compare, and the notice says the images were not scanned.

#### Shards

As one unpruned 45-minute job, the scanner was cancelled before it finished the
735 images (477 megapixels) of a pull request, printing nothing, so
`Quality gate` failed
([Quality 43781503794](https://github.com/FernandoX7/GitTurtle/actions/runs/43781503794)).
The C engine (`scripts/native_qa/ncc.c`) now uses row-energy-sorted two-sided
Cauchy-Schwarz exact pruning (preserving both positive and inverted dark-mode
negative-polarity matches) with pthread parallelism across templates/strips,
while `changes` sizes the `image-privacy` shard matrix dynamically via
`image-privacy-matrix`: `1` shard for `<= 8` changed images, scaling by
`ceil(images / 8)` up to `8` shards (`Image privacy · 1/N` to
`Image privacy · N/N`, with `fail-fast: false` and 90 minutes each, and
failing closed to `8` shards whenever comparison fails). Each shard uses a
blobless `fetch-depth: 0` checkout (`filter: blob:none`), makes the same plan,
and `image_privacy.py slice` gives it every `N`-th image of the sorted list,
counted from its own number. The slices are a pure function of the list, the
number and the count: each image is in exactly one of them, and a directory of
large frames spreads evenly across shards. `slice` receives the shard number,
the matrix's real job count (`strategy.job-total`), and the declared shard
count (`matrix.shards`); it refuses a number outside `1..8`, a mismatch between
`strategy.job-total` and `matrix.shards`, fewer shards than required for the
planned image count, an empty list, or a list that is not sorted and unique, so
a matrix edited to drop shards fails closed. The shards change which runner
scans an image and nothing else: the comparisons, suffixes, name refusal,
animation-frame rule, templates, threshold, engine and `--redacted` are the
same, and no image is scanned twice.

A shard whose slice is empty, which happens when fewer than eight images are
listed, records `scanned` in the slice step and runs neither the Pillow
installation nor the scan step, so the secret is not mapped into that job. A
shard with images prints its slice's size and then each image's verdict line,
`path: clean` or `path: MATCH`, when that image's scan ends. The lines keep the
list's order, so one waits for the images listed before it while the runner
scans an image per core. The log of a shard cancelled at its limit therefore
shows the images it finished; those after its last line were not scanned.

The 90 minutes are a budget, not a measurement of the secret's set, whose size
is unknown outside the secret. At the cost the
[tooling guide](../scripts/native_qa/README.md#privacy-templates) records for
the local set (17.6 s of one core per 1000x680 frame, about 26 core-seconds per
megapixel), 477 megapixels need about 3.4 core-hours on that faster core,
before the extra readings of magnified crops. Eight four-core shards of 90
minutes allow 48. No hosted run of the shards is recorded here yet.

`Quality gate` reads the matrix as the one job `needs.image-privacy`, exactly
as before, and still requires the result `success` together with one of the
four statuses ([`gate`](../scripts/ci/changes.py)):

- **Outputs.** GitHub combines a matrix's job outputs from all of its jobs, the
  last job to set a name overrides the others, an empty value sets nothing, and
  the jobs run in no guaranteed order
  ([workflow syntax, `jobs.<job_id>.outputs`](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idoutputs)).
  So every shard writes a status that is true of the whole list once all eight
  succeed. The plan's status is the same in every shard, because each reads the
  same event, commit and secret. A shard replaces `scan` with `scanned` only
  when its whole slice was scanned without a match, or was empty; a shard that
  fails, times out or is cancelled leaves `scan`, which the gate does not
  accept.
- **Result.** GitHub's [`needs` context](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#needs-context)
  lists `success`, `failure`, `cancelled` and `skipped` for
  `needs.<job_id>.result` and does not say how a matrix's jobs combine into it.
  The gate relies here on what it already relies on for the test, Clippy,
  release and tooling matrices: the result is `success` only when every job of
  the matrix succeeded. The [validation matrix](validation.md) records both
  cases on this repository: one failed macOS test job beside a green Ubuntu one
  failed the gate in Quality 41900575513, and one test job cancelled at its
  time limit did in Quality 41757534359.

The Linux release matrix (`rust-release-linux`) and the package transfer matrix
rest on the same rule about
outputs and rely on it differently: no two legs set the same name. Each Linux
release leg sets three outputs under its own package label
(`linux-x86_64-eligible`, `-provenance-sha256` and `-artifact-id`, and the same
for `linux-aarch64`), each transfer leg one (`<label>-transfer`), and a leg
leaves the other label's outputs empty. Since an empty value sets nothing, the
job's outputs hold every leg's own values in whatever order the legs end.
`scripts/ci/packages.py` writes each name from the target the leg passes it;
no expression in the workflow tells one leg from another. The gate reads the
pairs from `needs.rust-release-linux.outputs` and `needs.package-transfer.outputs`.
In the first two hosted runs, Quality 44855240815 (the pull request's own) and
44857735574 (`main`'s on its merge), both of November 21, 2026, each transfer
leg's plan step received all six release outputs, three for each label, and
the gate printed both pairs.

With all eight shards successful, every slice was scanned clean and every shard
says `scanned`, whichever sets the output last. With one failed, cancelled,
timed out or skipped, the result is not `success` and the gate fails whatever
the output says. One limit remains: each shard reads at its own start whether
the secret exists. Do not create or remove the secret while a Quality run is in
progress, and re-run the whole run, not only its failed jobs, after changing
it: shards that disagree about the secret would report `unavailable` and
`scanned` side by side, and the gate would print whichever was set last.

#### The secret

The secret is safe to hold because GitHub passes secrets only to runs from this
repository's own branches, whose authors already have write access; a fork pull
request, `pull_request_target` or a Dependabot run never sees it. It carries
grayscale template pixels without file names (`qa.py privacy pack`), fits under
GitHub's 48 KB limit, and reaches only the scan step's environment. That step
writes it to a mode-0600 file under `$RUNNER_TEMP`, strips it from the scanner's
environment, keeps the scanner's temporary files under `$RUNNER_TEMP`, and
removes the file afterwards. GitHub masks the value in logs; the scan prints no
template name, score, position or crop, so nothing else derived from it can
reach a log, and nothing is uploaded or published. Image paths travel
NUL-delimited in a file and unprintable names fail the job. The step stops
workflow commands before the scanner starts, passes each of the scanner's lines
to the log as it is read and resumes commands when the scanner has ended,
with a token the scanner is never given, so a crafted file name cannot become a
workflow command. A step that is interrupted or fails while it passes lines on
kills the scanner first, and still removes the file and resumes commands. The owner creates or rotates the secret with the steps in the
[native-QA tooling guide](../scripts/native_qa/README.md#automated-scans); until
then every run reports `unavailable` or `no-images`. Locally, `python3
scripts/gate.py full` runs the same scan when a templates directory is configured.

## Parallel validation and coverage

After classification, build, Clippy, release, and formatting jobs start in parallel,
and each platform's archived test shards start as soon as its single build job completes:

- `Rust formatting` checks `cargo fmt --all -- --check` on Ubuntu with the pinned
  workspace toolchain. It installs no native packages and restores no target cache.
- `Rust build · macos-15`, `Rust build · ubuntu-24.04`, and `Rust build · archlinux`
  each restore that platform's **debug** cache, install the
  [pinned cargo-nextest](#test-execution-with-nextest), compile the workspace
  once via `cargo nextest archive --locked --workspace --lib --bins --tests --archive-format tar-zst`
  on Ubuntu and Arch (and on macOS via
  [`scripts/ci/nextest_targets.py`](../scripts/ci/nextest_targets.py) `--target-os macos`,
  emitting `--workspace --lib --bins` plus every non-Linux `[[test]]` target
  fail-closed), immediately run `cargo test --locked --workspace --doc --timings`
  while `target/debug` is hot, check Linux `libdav1d` ELF linkage once on Ubuntu
  and Arch, upload a 1-day ephemeral run bundle (`compression-level: 0`, skipped
  on `seed-only == 'true'`), and run `setup-rust` `phase: finish` once as the
  platform's single debug cache writer (on `main` only).
- `Rust tests · macos-15 · 1/4`..`4/4`, `Rust tests · ubuntu-24.04 · 1/4`..`4/4`,
  and `Rust tests · archlinux · 1/4`..`4/4` (four shards per platform) skip
  `rustup`, Cargo cache restore, and Rust compilation completely. Each shard
  downloads its platform's ephemeral build bundle with `digest-mismatch: error`,
  verifies the bundled pinned `cargo-nextest` archive offline against its
  committed SHA-256 (`scripts/ci/tools.py install-nextest --offline --direct`),
  and runs `cargo nextest run --archive-file ... --workspace-remap "$GITHUB_WORKSPACE" -P ci --no-fail-fast --partition "hash:$SHARD/4"`
  (see [Test shards](#test-shards)). There is no package, test-name, or feature
  filter that removes any platform-conditional tests.
- `Rust Clippy · macos-15` and `· ubuntu-24.04` run beside them on the same
  platforms and trigger. Each restores the same platform's **debug** cache (same
  profile, runner and environment, so the same key) and runs
  `cargo clippy --locked --workspace --all-targets --timings -- -D warnings`. It
  never saves: it has no `finish` phase, so `rust-build-*` remains the only writer of
  that entry (see [Why separate test and Clippy jobs](#why-separate-test-and-clippy-jobs)).
- `Rust release · ubuntu-24.04` and `· ubuntu-24.04-arm` (`rust-release-linux`)
  and `Rust release · macos-26` (`rust-release-macos`) are split into separate
  workflow jobs (preserving the exact rendered job names required by
  `scripts/release/github.py`) so Linux downstream work never waits on macOS.
  Each restores the **release** cache
  and builds `gitturtle` with `--release --locked --timings` and an explicit platform
  target. Each job packages that executable without rebuilding it. Linux checks
  archive extraction, isolated installation, installed bytes, notices, desktop
  entry, dynamic libraries and the expected no-display launch failure; macOS
  checks bundle identity and ad-hoc signatures. Complete license notices on a
  platform in the upload set (Linux; the macOS upload is held) enable
  the artifact upload. The job does not read its upload back: it hands the
  uploaded artifact's ID and the SHA-256 of the uploaded provenance file to the
  package transfer job as job outputs, and its own green does not say that the
  upload was downloaded or verified. Known
  C0 notice gaps explicitly withhold public binaries while development package
  checks continue; other collection or verification errors fail the job. See the
  [artifact runbook](ci-artifacts.md) for exact gates and evidence requirements.
  These checks do not establish an interactive native desktop or notarized build.
- `Package transfer · ubuntu-24.04` and `· ubuntu-24.04-arm` need only
  `rust-release-linux`, so they start as soon as both Linux release legs succeed
  without waiting for `macos-26`, each on the runner
  label its package was built on. A leg first refuses anything malformed in what
  its release leg handed on, then installs the runtime libraries the executable
  names and the desktop-entry tools through the
  [package helper](#package-installation-on-ubuntu), downloads the artifact once
  by that exact ID and runs the full payload and install verification on the
  downloaded bytes. It compiles nothing, restores no cache and repeats nothing:
  a failed download fails the job. The [artifact runbook](ci-artifacts.md#find-and-verify-a-download)
  describes its checks, what its green means and what a red one is.
- `Rust build · archlinux` and `Rust tests · archlinux · 1/4`..`4/4` compile
  once inside the digest-pinned Arch Linux container and run the four archived
  test shards offline against the exact signed runtime `.pkg.tar.zst` set
  snapshotted during the build job, with a Rust cache keyed on the Arch packages
  that reach compiled output. See
  [Arch Linux container job](#arch-linux-container-job).
- Safe sparse checkouts and blobless clones: every Rust build, test, Clippy,
  and release job in `quality.yml` uses `filter: blob:none` with
  `sparse-checkout` excluding `docs/evidence/`, `docs/benchmarks/`,
  `docs/screenshots/`, and `website/` (skipping ~182 MiB of non-code media on
  every Rust runner), and `package-transfer` checks out only `scripts/`. The
  `changes` job keeps a full tree checkout so classification and doc/guidance
  checks see every tracked file. `.github/actions/setup-rust/cache.py` ignores
  `docs/` and `website/` manifests so sparse checkouts compute identical cache
  keys to full checkouts.
- Only macOS optimized compilation and packaging use the standard ARM64 macOS 26
  runner. Builds, tests, doctests, strict Clippy and development tooling remain on macOS 15.
  The shared `scripts/release/workflow.py select-xcode` command pre-filters
  `/Applications/Xcode*.app` via `Contents/version.plist` and verifies the
  newest installed Xcode 26.0 or later via `xcodebuild -version` before cache
  identity; missing or older toolchains fail without falling back.
- Development-tooling checks still cover both OSes; Website remains reusable.
  The mandatory `changes` job runs `scripts/dev/check_invariants.py` (crate
  boundary, `Command::new("git")`, and UI-thread I/O checks), all CI helper
  fixtures, pinned `actionlint`, and pinned offline `zizmor v1.33.1`
  (`--offline --min-severity medium .github/workflows .github/actions`) on
  every workflow even for documentation-only changes.
- Debug build and Clippy jobs (`rust-build-{macos,ubuntu,arch}` and `rust-clippy`)
  share `CARGO_PROFILE_TEST_DEBUG=0` and `CARGO_PROFILE_TEST_CODEGEN_UNITS=64`,
  paired in root `Cargo.toml` with `[profile.dev] debug = 1` (all 18 workspace
  library crates at `opt-level = 0`),
  `[profile.dev.package.gitturtle] opt-level = 1`, and
  `[profile.dev.package."*"] opt-level = 2, debug = false` across the 19-crate
  workspace (including the 11 extracted UI/helper/worker crates `crates/helper`,
  `crates/ui`, `crates/diff-ui`, `crates/github-ui`, `crates/history-ui`,
  `crates/preview-ui`, `crates/projects-ui`, `crates/recovery-ui`,
  `crates/settings-ui`, `crates/updater-ui`, and `crates/worker`, plus the `views_tests/`, `github_view_tests/`,
  `motion_tests/`, `repository_tabs_tests/`, `theme_editor_tests/`,
  `recovery_tests/`, `rewrite_review_tests/`, and `appearance_tests/` submodule
  CGUs). Panic `file:line`
  locations come from Rust `#[track_caller]` location tables rather than DWARF,
  macOS defaults to `split-debuginfo = "unpacked"` (whose `.rcgu.o` DWARF files
  are not included in nextest archives anyway, saving ~598 MiB of macOS DWARF I/O)
  while keeping the `gitturtle` unit-test binary's `__TEXT.__eh_frame` under macOS `ld`'s
  16 MiB threshold, Linux archives stay compact, and Clippy keeps the exact same
  debug cache key as `rust-build-*`.
- Exact Rust cache hits (`CI_RUST_CACHE_HIT=true` exported by
  `.github/actions/setup-rust/cache.py` during restore) skip the `finish`
  cache bound/save step so repeated warm runs avoid redundant cache churn.
- Weekly `schedule` runs use `cache_seed_plan()` (`seed-only=true`), running
  only the 6 cache-owning Rust build/release jobs (`rust-build-macos`,
  `rust-build-ubuntu`, `rust-build-arch`, `rust-release-linux`, and
  `rust-release-macos`) — 0 test shards, 0 archive uploads, and 2 macOS runner
  slots instead of the full suite — while skipping
  `ci-tests`, artifact uploads, formatting, Clippy, tooling, and website jobs.
  When a weekly seed leg gets an exact cache hit (`steps.setup.outputs.cache-hit == 'true'`),
  post-setup compile/test/package/finish steps short-circuit because the restore
  already refreshed GitHub's 7-day LRU timer; cold or rolled-image Sundays build
  and save normally.

The existing change classifier owns selection, the setup action owns each cache's
lifetime, and the gate owns the final result. Each platform's single build job
produces one read-only 1-day ephemeral `tar-zst` nextest archive bundle consumed
with `digest-mismatch: error` by its four test shards; no mutable shared target
directory is introduced. Debug/release use separate fresh
runners and matching setup/finish profiles; a finish cannot remove another lane's
inputs. The Clippy jobs only read the debug entry and the archived test shards do
not touch the Rust cache at all, so `rust-build-*` remains the sole writer of
each platform's debug cache entry.
Package/artifact consumers (including nextest archive creation and doctests) must
precede finish because its successful-main cleanup can remove compiled executables.
The final gate requires the formatter, the per-platform build and archived test
shard jobs, Clippy and release platform matrices, and `package-transfer`, in addition to
tooling/Website according to the recorded plan. A successful test matrix cannot
cover a failed, cancelled, missing or unexpectedly skipped build, Clippy, or release job, and a test matrix
is successful only when each of its [shards](#test-shards) is. Removing the transitional mirrors
does not change that dependency or result contract.

### Why separate test and Clippy jobs

On November 3, 2026 Clippy moved out of the test job into `Rust Clippy · <platform>`.
Quality run [41757534359](https://github.com/FernandoX7/GitTurtle/actions/runs/41757534359)
on `36d977aa` cancelled `Rust tests and Clippy · macos-15` at its 45-minute limit
with 1,747 of 1,910 tests passed and none failed. Against the last green run,
[41745637784](https://github.com/FernandoX7/GitTurtle/actions/runs/41745637784)
(same `macos-15-arm64` image 20261028.0489, same cache key), its test build took
17m43s instead of 12m22s and its tests ran 1.8 times slower at the median (4.25
times at p90): a slow runner, not the code. In that green job the nextest step
took 1,470 s (about 12.4 minutes of build and 715 s of tests) and Clippy 267 s,
about 29 minutes in all; the twelve runs before it took 22 to 36 minutes. With
Clippy beside it, the test job's path is the build and the tests only, and a
failing test no longer hides Clippy's result (runs 41505789304 and 41525180845
never reached macOS Clippy after a test failed).

Ubuntu moved too, though its job (about 20 minutes) was not near its limit: one
matrix keeps a single Clippy definition and one job name per platform instead of
an OS condition in each job, and standard hosted runners cost nothing for this
public repository. The cost is runner time off the critical path: each Clippy job
sets up its own runner and, since the test job no longer runs Clippy, the debug
entry no longer holds Clippy's checked (metadata-only) dependency outputs, so each
run checks the dependencies again; build-script, procedural-macro, and `.rmeta`
outputs (preserved via `LIBRARY_SUFFIXES` in
[cache.py](../.github/actions/setup-rust/cache.py)) that match the test build's
are restored rather than rebuilt. In Run 3 (`49075032453`), Wave 1 Clippy ran in
parallel (`7m39s` on `macos-15`, `6m07s` on `ubuntu-24.04`) well off the critical
path.

### Why two compilation lanes per platform

The September 15 baseline spent roughly 13m18s (macOS) and 10m49s (Linux) compiling
workspace tests, followed by only 120.672s and 30.049s through the final doctest
result. The serial Clippy steps took 5m47s and 4m08s; optimized builds added 9m48s
and 7m03s. These are observations from the
[baseline PR run](https://github.com/FernandoX7/GitTurtle/actions/runs/34992350894),
not predictions for the new graph.

Release compilation has a distinct profile and can overlap debug work. Clippy
stayed in the test job until November 2026 to avoid another cold debug dependency
build and another cache reader/writer family; it now has its own job, which only
reads the debug entry (see [above](#why-separate-test-and-clippy-jobs)), so there
is still one debug writer per platform (`rust-build-*`). A failing build or doctest
fails that platform's build job, and a failing test fails its archived test shard
while the other shards and the independent Clippy and release jobs retain their
diagnostics. There is no automatic retry. The September 15 fan-out judged the short
test phase too small to justify nextest, partitions or additional test runners.
Later warm runs made test execution itself visible (see
[Test execution with nextest](#test-execution-with-nextest)), and the local gate
already ran nextest, so CI adopted it. By November 2026 tests were split into
partitions, and since December 12, 2026 each platform builds once via
`cargo nextest archive` and runs four archived test shards (see
[Test shards](#test-shards)).

### Test execution with nextest

`cargo test` ran the workspace's 25 test binaries one after another, each with
its own thread pool: in warm main run
[36164627195](https://github.com/FernandoX7/GitTurtle/actions/runs/36164627195)
libtest reported 146 s of summed test execution on macOS against 59 s on Linux. The local gate already ran
[cargo-nextest](https://nexte.st/) with `-P ci`, so CI and local results could
differ. Each Linux build job (`rust-build-{ubuntu,arch}`) compiles once
with `cargo nextest archive --locked --workspace --lib --bins --tests --timings --archive-format tar-zst`;
`rust-build-macos` invokes [`scripts/ci/nextest_targets.py`](../scripts/ci/nextest_targets.py)
with `--target-os macos` to emit `--workspace --lib --bins` plus every
non-Linux `[[test]]` target, failing closed so any `crates/app/tests/*.rs`
without an unambiguous crate-level `#![cfg(...)]` requiring
`target_os = "linux"` is automatically included on macOS. Because `crates/app`
is a binary-only crate (`[[bin]]` only, no vestigial `[lib]`), skipping the
five Linux-only seccomp integration tests on macOS avoids compiling the
non-test `gitturtle` binary on macOS while `cargo test --locked --workspace --doc --timings`
runs across all 18 library crates with zero extra compilation units (and
Linux still compiles the non-test `gitturtle` binary for `CARGO_BIN_EXE_gitturtle`
and `libdav1d_elf.py`). Each of the four downstream test shards then runs
`cargo-nextest nextest run --archive-file ... --workspace-remap "$GITHUB_WORKSPACE" -P ci --no-fail-fast --partition "hash:$SHARD/4"`
without recompiling. Passing `--lib --bins` plus the selected integration tests
builds every workspace unit and integration test target (skipping unused example
targets), and each shard runs
each test in its own process across the runner's CPUs. Nextest cannot run
doctests, so `Locked workspace doctests` runs `cargo test --locked
--workspace --doc --timings` once in `rust-build-*` and records its own `doctests`
measurement without rebuilding shared dependencies. (Historically, before `crates/app` scoped its
self-dev-dependency and `cargo test --doc` shared the workspace unit graph, CI used
`cargo test --locked --workspace --timings -- "(line "` as a workaround after PR run
[36300227546](https://github.com/FernandoX7/GitTurtle/actions/runs/36300227546)
spent 107 s rebuilding proc-macros.) Every Cargo command after the first would still recompile the app:
[`crates/app/build.rs`](../crates/app/build.rs) watches `.git/packed-refs`, a
shallow checkout has none, and Cargo reruns a build script whose watched file is
missing. The second sample, PR run
[36321021870](https://github.com/FernandoX7/GitTurtle/actions/runs/36321021870),
spent 32 s (Linux) and 72 s (macOS) doing that in the doctest step, so the job
first runs `git pack-refs --all --no-prune`, which writes the file and keeps the
loose refs the build script also watches.

The [`ci` profile](../.config/nextest.toml) sets `fail-fast = false` (the step also
passes `--no-fail-fast`), `retries = 0`, `failure-output = "immediate"` and
`status-level = "skip"`. A failing test's output appears in the log where it fails
and the step still exits non-zero after every test has run; unlike `cargo test`,
a failure in one binary no longer hides the others' results. No test is retried,
so a flaky test fails the job as before. The status level prints one `PASS`,
`FAIL` or `SKIP` line per test, so the log lists every executed and ignored test
as libtest's `test … ok|ignored` lines did. The inherited default profile reports
a test running longer than 60 s as slow and terminates it after 120 s; `cargo test`
had no per-test limit, so a test that hangs now fails with a `TIMEOUT` line
instead of holding the job until its 60-minute timeout. The profile's JUnit report
(`target/nextest/ci/junit.xml`) is not uploaded: it holds unsanitized captured
output of failing tests, and the sanitized `tests.log` already lists every result.
The measurement helper reads nextest's `Summary [ … ]` run duration as the test
harness time; being one parallel run, it is a wall-clock span rather than a sum
of per-binary times.

The pinned version is installed by
[`scripts/ci/tools.py install-nextest`](../scripts/ci/tools.py) before the tests
step, measured as `nextest-install`. It takes the official release archive from
the restored debug cache entry or, when the entry holds none, downloads it over
HTTPS in one anonymous attempt
([below](#the-nextest-archive-in-the-debug-entry)). Either way it verifies the
SHA-256 against the digest committed in that script before reading the archive,
extracts only the regular `cargo-nextest` file into `$RUNNER_TEMP/cargo-nextest`,
checks that `cargo nextest --version` resolves to the pinned release, and only
then adds the directory to `GITHUB_PATH`. Nothing is retried: a failed request
fails the step, and so does a checksum, archive or version mismatch. The step
needs no token or permission beyond the workflow's `contents: read`, and no
third-party install action is used. The pin's version and both digests are part
of the debug [cache key](#tool-choice-and-compatible-reuse), so moving the pin
makes the debug lanes cold once and leaves the release entries alone. The
archive is about 12 MB (Linux) or 17 MB (macOS).

| Runner | Release archive (cargo-nextest 0.9.152) | SHA-256 |
| --- | --- | --- |
| ubuntu-24.04 (Linux X64) | [`cargo-nextest-0.9.152-x86_64-unknown-linux-gnu.tar.gz`](https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.152/cargo-nextest-0.9.152-x86_64-unknown-linux-gnu.tar.gz) | `d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a` |
| macos-15 (macOS ARM64) | [`cargo-nextest-0.9.152-universal-apple-darwin.tar.gz`](https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.152/cargo-nextest-0.9.152-universal-apple-darwin.tar.gz) | `2fadf57df4243e691f088ee3bff4f4ab9af16da0c95a1db84b5cb1685e098a76` |

Version 0.9.152 (November 13, 2026) was the latest release when this was pinned,
on November 19, 2026; the pin before it was 0.9.146 (September 21, 2026). Both
digests matched the release's published `.sha256` assets and GitHub's recorded
asset digests, and the installer itself fetched the Linux archive, matched its
digest and resolved `cargo-nextest 0.9.152 (26ebeda79 2026-11-13)`. The parsers
were checked on real output, not on release notes: that executable ran
`gitturtle-preview` with the `ci` profile, whole and as `--partition slice:1/2`,
on a Linux arm64 host under x86_64 emulation, and its `Starting`, `PASS`, `SKIP`
and `Summary` lines have the shapes of the 0.9.146 lines kept in
`scripts/ci/tests/test_executed_tests.py`. `scripts/ci/executed_tests.py` read
both runs with nothing unreconciled (192 run and 1 skipped; 96 run and 97
skipped). The macOS archive was not run. To move the pin, update the version and
both digests in `tools.py` and this table from the new release's `.sha256`
assets, run the new executable and compare its lines with those kept in the
tests, and run the CI helper tests. The move changes the debug cache key.

#### The nextest archive in the debug entry

Until this change every test job fetched the pinned archive anonymously, in up
to three attempts. The request failed four times in 150 runs, each with HTTP 504
after all three attempts: three inside GitHub's incident of November 9, 2026
(05:59 to 09:09 UTC) and one on November 5, for which no incident was published.
The fault behind the retry was a network request in every test job.

**Rule.** `install-nextest --archive-cache` first looks for the pinned archive in
`$CARGO_HOME/registry/gitturtle-tool-archives`, which the Rust dependency cache
restores and saves with Cargo's registry. On a hit it makes no request. On a miss
it makes one anonymous request and stores the archive there once its digest
matched, under a temporary name and by rename. The line the step prints ends in
`archive from: cache` or `archive from: fetch`. The cache holds the archive and
never the executable, which is unpacked into `$RUNNER_TEMP/cargo-nextest`, outside
every cached path.

**The cache is not trusted.** The cached file is opened without following a
link, in a directory opened the same way. It must be a regular file no larger
than the 64 MiB archive limit, and it is hashed against the pinned SHA-256 before
anything parses it. A link, a directory, an oversized file or another digest
fails the step by name and stays as it is: a fetch never replaces it. Someone
who can write a cache entry therefore gains nothing new, since only the pinned
archive is ever used; in the security consult's words, "an entry writer already
runs code through unverified `target/` outputs, so gains nothing; nor does
pull-request code under GitHub's cache scoping".

**When a cached file is refused.** Nothing saves over a refused file, by design,
so a rerun does not clear the failure: the platform's build job (`rust-build-*`,
the entry's sole writer) fails at its install step (Clippy restores the entry too
and installs nothing, and test shards never touch the Rust cache), and a job that
failed saves nothing. There are two ways out. A maintainer deletes the entry by its key, as a
deliberate act: `DELETE /repos/{owner}/{repo}/actions/caches?key=<key>` in
GitHub's REST API (a classic token needs the `repo` scope), with the full key as
the repository's cache list shows it: the action's prefix, the helper's key and
rust-cache's suffix. The lanes of that key are then cold, each build job fetches
the archive once, and the next `main` run saves a new entry. Or a file under
`.github/actions/setup-rust/` changes, which re-keys every entry and makes every
lane cold once. A refused file also says something about the entry. The
installer stores an archive only after its digest matched, under a temporary
name and by rename, so no save of the helper's put that file there: something
else wrote into the directory before the entry was saved, or wrote the entry
itself. Look at the entry before deleting it.

**The key.** The debug profile's identity has a sixth part, `tools`: the pinned
version and each archive's name and SHA-256, read from the two literals in
`tools.py` without running it. On each platform `rust-build-*` and `rust-clippy`
(which installs nothing) use the debug profile with the same inputs and so
compute one key; the release lanes key no pin and are told of no directory, and
downstream test shards verify the bundled archive offline (`--offline --direct`). A
pin move is a new debug key, so a restored entry never holds another pin's
archive. The identity keys the pin and never what the directory holds, so it is
the same at setup and at [finish](#identity-comparison-at-finish).

**Writers and bytes.** Each platform's debug cache entry has one writer:
`rust-build-{macos,ubuntu,arch}` on `main` (and weekly `schedule` cache seeds).
The directory lies inside the `registry` root.
The pinned rust-cache cleans only `registry/index`, `registry/cache` and
`registry/src` before a save, and the bound phase prunes only `registry/src` and,
over the limit, drops `target`, so the directory survives both and its bytes
count against the 7 GiB debug limit: 12,393,262 bytes in the Ubuntu and the Arch
entry and 17,256,724 in the macOS entry for 0.9.152, and 8 KiB of entry
accounting each. On the Arch lane the restored directory goes to the build
account with the rest of `CARGO_HOME`. A restore that is no exact hit is
discarded whole, this directory included, before the installer looks.

**Failure line.** A failed request names the host of the hop that failed and
the HTTP status or the error's class, as in
`tool download failed: HTTP 504 from release-assets.githubusercontent.com`. The
release redirects to a signed asset URL: Python's `HTTPError` text names no host
and its `url` carries the signed query, so neither is printed.

**Why not the job's token.** GitHub's final text for the November 9 incident
counts authenticated requests that timed out too, so a token would put a
credential into the install steps without removing the failure.

**Shown so far.** In the pull request's run and in `main`'s run on its merge
(Quality runs 44641714260 and 44647613167, November 20, 2026) each of the six
test shards printed `cargo-nextest 0.9.152 (26ebeda79 2026-11-13)` with its
pinned digest and `archive from: fetch`, and the debug entries `main` then saved
are 12.7 MB (Ubuntu), 12.3 MB (Arch) and 17.3 MB (macOS) larger than the last
entries of their lanes, about the archive each now holds. **Acceptance, met.**
In `main`'s next run (44655082744) the five test shards that restored their
entry printed `archive from: cache`, and the sixth, on an older Ubuntu image
whose key had no entry, printed `archive from: fetch` and saved one.

Reproduce the CI test phase locally with the same isolation as the job:

```sh
GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
  cargo nextest run --locked --workspace --lib --bins --tests -P ci --no-fail-fast
GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null cargo test --locked --workspace --doc
```

These run every test in one go. One [shard](#test-shards)'s share is the first
command with `--partition hash:1/4`..`hash:4/4` added. To compare a build-once
run with an earlier run using [`executed_tests.py`](../scripts/ci/executed_tests.py),
pass the platform's build job log (which holds the doctests) together with all
four test shard logs on that side:

```sh
python3 scripts/ci/executed_tests.py compare --before cargo-test-job.log --after nextest-job.log
python3 scripts/ci/executed_tests.py compare --before unsharded-job.log --after build-job.log shard-1.log shard-2.log shard-3.log shard-4.log
```

[`executed_tests.py`](../scripts/ci/executed_tests.py) reads libtest `Running` and
`Doc-tests` headers with their `test … ok|ignored|FAILED` lines, and the result
lines of a nextest run. It keys each test by target kind and Cargo crate name
(`lib:gitturtle_core history::…`, `bin:gitturtle …`, `test:worktrees_reflog …`,
`doc:gitturtle_core …`).

It compares counts, not only names, because a name in a hosted log need not be
one test. The wrapper's
[credential redaction](#workflow-summaries-and-retained-diagnostics) cuts a line
at a key such as `secret` followed by a colon, so every test of
`github::transport::secret_service` prints as
`github::transport::secret_service=[redacted]`: on Linux 28 results under one
name, 23 run and 5 ignored, in a log whose 3,613 tests have 3,591 names. Each key
therefore has a number of executed and a number of ignored results, and two sides
are equal only when every key's numbers are. Several logs of one side are the
shards of one run on one platform, one attempt each, so pass each job's log as its
own file, and only once. Their executed counts add. A key's ignored count is what
the shards list for it less what they executed, because a shard's log prints every
test and marks the other shard's with the same `SKIP` line as an ignored one. A key
executed less often after than before is listed as lost, and one executed more
often as run more than once, each with both numbers and every log's share. A key
the shards executed more often than they list it is an error on its own side, since
a partition runs each test once, and shards that do not list the same tests are
refused as not one run's.

Before its verdict the tool reconciles every log with nextest's own totals. A log
holds one run, from its `Starting … tests across … binaries (… tests skipped)` line
to its `Summary [ … ] N tests run: … passed, … failed, … skipped` line, and the
result lines counted between them must equal the Summary line's tests run, passed,
failed and skipped. The two sides' tests run, summed over each side's logs, must be
equal too. A finished test's line carries its place in the run, such as `(  9/192)`;
a `SLOW` progress line does not and is not a result, and the failures nextest
repeats after the Summary line are not counted again. A result line that is
missing, repeated or printed by a test, a second Starting or Summary line, a run
without a Summary line and a log with no test run each leave the log unreconciled:
the report names the log and gives both numbers, so a hidden line or a forged line
alone cannot make two different runs compare equal. Both together still can: a real
result the tool does not count, with a forged one printed in its place, keeps every
figure. Printing cannot remove a real result line, so that takes a test name the
pattern cannot read or a write into nextest's own stream; the comparison is evidence
about a run that is not trying to deceive it. A count of more than nine digits is
refused as unreadable. These are cargo-nextest 0.9.146's shapes,
taken from three runs of `gitturtle-preview` (unsharded, `slice:1/2` and
`slice:2/2`) and the retained hosted logs; 0.9.152 printed the same shapes in
two such runs (unsharded and `slice:1/2`). A Summary line in another shape is
refused rather than guessed, and so is a log whose `PASS` and `FAIL` lines are not
its passed and failed figures.

`compare` prints the counts, what does not reconcile and every difference, then
`identical`, `different` or `unreconciled`, and exits 0, 1 or 3; an unreconciled
log exits 3 whatever the comparison says. `list` prints one line for each executed
or ignored result. Test names and unread lines come from logs that a pull request's
test output can shape, so the text output escapes every character outside printable
text (control characters, the ESC or CSI that starts a terminal sequence, invisible
formatting characters, and the backslash so an escape stays distinct), as `--json`
does. Two limits remain. Under a redacted name the tool knows how many
results ran, not which: a split that ran one of those tests twice and another not
at all has the same numbers. And libtest lines (the doctests) have no totals to
reconcile with; test output that interrupts a libtest result line can hide that
test, so investigate any listed difference in the log before calling the sets
different. The dated
[nextest record](benchmarks/2026-09-27-ci-nextest-tests.md) holds the hosted
before/after durations and the test-list comparison.

The Clippy matrix has two fixed OS entries and `max-parallel: 2`. Each platform
compiles once in `rust-build-macos`, `rust-build-ubuntu`, and `rust-build-arch`
(45 minutes each), then fans out to four archived test shards (`rust-test-macos`,
`rust-test-ubuntu`, and `rust-test-arch`, `max-parallel: 4`, 30 minutes per
shard). Release compilation is split across `rust-release-linux` (Ubuntu 24.04
and Ubuntu 24.04 ARM, `max-parallel: 2`, 45 minutes) and `rust-release-macos`
(macOS 26, 45 minutes) so `package-transfer` never waits for macOS. All use
`fail-fast: false`. A test shard's 30-minute limit only backs up a hung step,
since the `ci` nextest profile terminates any single test after 120 s and shards
do no Rust compilation. A workflow policy test in `scripts/ci/tests/test_nextest.py`
holds the build jobs at 45 minutes and the test shard matrices at 30 minutes.
Because compilation runs once per platform instead of once per shard, Wave 1 uses
at most 3 macOS runners on a product PR (`rust-build-macos`, `rust-clippy · macos-15`,
`rust-release · macos-26`, plus fast `agent-tooling · macos-15` when tooling changes
= 4/5 slots) and Wave 2 runs 4 `macos-15` test shards beside `rust-release · macos-26`
for an exact 5/5 macOS slot fit with zero queueing. Formatting is bounded
at five minutes, policy and the final gate at five, and tooling at ten. The
[image privacy scan](#shards) dynamically scales from 1 to 8 Ubuntu jobs (at most
90 minutes each) only when `has-images == 'true'`.
GitHub may queue those jobs under the repository's existing concurrency
limits; matrix bounds do not promise simultaneous starts. See the documented
[matrix controls](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/run-job-variations).
Failed commands still retain their exit code, sanitized logs and available Cargo
build timing reports in the three-day diagnostics artifacts. A cancelled runner
may stop before artifact upload; do not claim a missing report was retained.

### Test shards

Since December 12, 2026 Quality uses a **Build-Once, Test-Many** architecture
via `cargo nextest archive` (`tar-zst`). Each test platform builds once
(`rust-build-macos`, `rust-build-ubuntu`, `rust-build-arch`) and fans out to
four archived test shards (`Rust tests · macos-15 · 1/4`..`4/4`,
`Rust tests · ubuntu-24.04 · 1/4`..`4/4`, and
`Rust tests · archlinux · 1/4`..`4/4`), eliminating 7x redundant workspace
compilation across shards (originally introduced as 2 shards/platform on
November 19, 2026, then 3 macOS / 2 Ubuntu / 2 Arch before switching to build-once
archives).

**Why four shards (and exact 5-slot macOS proof).** Under GitHub's 5-concurrent-macOS
runner limit ([Actions limits](https://docs.github.com/en/actions/reference/limits)),
Wave 1 runs `rust-build-macos` + `rust-clippy · macos-15` + `rust-release · macos-26`
(3 slots on a pure product PR, or 4/5 with fast ~35 s `agent-tooling · macos-15`).
By the time `rust-build-macos` finishes and Wave 2 starts, `rust-clippy · macos-15`
has already completed while `rust-release · macos-26` still holds 1 slot, leaving
**4 macOS slots free**: 4 macOS test shards + 1 release job = **5/5 exact fit with
zero queueing** (a 5th shard would queue behind `rust-release · macos-26`). Ubuntu
and Arch likewise run 4 shards each on 4-core Linux runners.

**What the build job does vs. what test shards do.**
- `rust-build-{macos,ubuntu,arch}` restores the platform's debug cache, installs
  pinned `cargo-nextest` (caching the `.tar.gz` in Cargo's cache and copying it
  into the run bundle via `--copy-archive`), compiles the workspace once with
  `cargo nextest archive --locked --workspace --lib --bins --tests --archive-format tar-zst`
  on Ubuntu and Arch or
  [`scripts/ci/nextest_targets.py`](../scripts/ci/nextest_targets.py) `--target-os macos`
  (`--workspace --lib --bins` plus every non-Linux `[[test]]` target) on
  `rust-build-macos`, `CARGO_PROFILE_TEST_DEBUG=0`, and
  `CARGO_PROFILE_TEST_CODEGEN_UNITS=64`,
  immediately runs `cargo test --locked --workspace --doc --timings`
  while `target/debug` is hot, inspects Linux `libdav1d` ELF linkage once on Ubuntu
  and Arch (`scripts/ci/libdav1d_elf.py`), uploads the 1-day ephemeral run bundle
  with `compression-level: 0` (the archive is already zstd-compressed; uploads are
  skipped on weekly `seed-only == 'true'` runs), and runs `setup-rust` `phase: finish`
  as the platform's sole debug cache writer (on `main` only). On Linux, the bundle
  also includes `gzip -1` of `$(rustup which cargo)` (~13 MiB) so
  `crates/preview`'s offline `cargo metadata --no-deps --offline` test runs on
  test shards without `rustup` or `rustc`; tests that spawn `gitturtle` read
  `std::env::var_os("CARGO_BIN_EXE_gitturtle")` before falling back to `env!`.
- `rust-test-{macos,ubuntu,arch}` skips `rustup`, Cargo cache restore, and Rust
  compilation completely. Each shard checks out with sparse checkout (excluding
  `docs/evidence/`, `docs/benchmarks/`, `docs/screenshots/`, `website/`),
  downloads its platform's ephemeral run bundle with `digest-mismatch: error`,
  verifies the bundled pinned `cargo-nextest` archive offline against its
  committed SHA-256 (`scripts/ci/tools.py install-nextest --offline --direct`),
  and runs `cargo nextest run --archive-file ... --workspace-remap "$GITHUB_WORKSPACE" -P ci --no-fail-fast --partition "hash:$SHARD/4"`.
- Ubuntu test shards install only runtime GUI/Vulkan libraries (`libfontconfig1`,
  `fontconfig`, `libfreetype6`, `libx11-6`, `libx11-xcb1`, `libxcb1`,
  `libxkbcommon0`, `libxkbcommon-x11-0`, `libwayland-client0`, `libvulkan1`,
  `shared-mime-info`, `ca-certificates`, `git`, `openssh-client`, `python3`) plus
  `libdav1d-dev`, `pkg-config`, `gcc`, and `libc6-dev` (required at test runtime by
  `crates/preview/src/avif.rs`'s `libdav1d_layouts_match_the_binding` C ABI
  layout check), skipping `clang`, `libssl-dev`, `libzstd-dev`, `libvulkan-dev`,
  `libwayland-dev`, `libxkbcommon-x11-dev`, `libx11-xcb-dev`, `libfontconfig-dev`,
  and `rustup`.

**The cache key** does not see any shard. [`cache.py`](../.github/actions/setup-rust/cache.py)
keys an entry on the profile, the container name, the tracked build inputs
(`vendor/`, the setup action, manifests outside `docs/` and `website/`, the
lockfile, build scripts, the toolchain file and Cargo configuration), the
platform's native inputs (on Ubuntu the packages a build reads, not the image's
inventory: [Ubuntu native key](#ubuntu-native-key)), `rustc -vV` and the
compiler-flag environment (`CARGO_PROFILE_TEST_DEBUG=0`,
`CARGO_PROFILE_TEST_CODEGEN_UNITS=64`). `rust-build-*` and
`rust-clippy` therefore compute the exact same debug key per platform, and
`rust-build-*` is the sole cache writer on `main`.

**Results.** `Quality gate` needs `rust-build-{macos,ubuntu,arch}` and
`rust-test-{macos,ubuntu,arch}` and reads one result for each
([`gate`](../scripts/ci/changes.py)), emitting a unified CI health dashboard
table (classification, Wave 1/Wave 2 status, cache hit/miss, timings, and peak
RSS) to `$GITHUB_STEP_SUMMARY`. A matrix's result is `success` only when
every shard succeeded, so a failed, cancelled or timed-out build job or test
shard fails the gate. None of the jobs has `continue-on-error`, and
`fail-fast: false` lets surviving shards finish and retain diagnostics. Policy
tests in [`test_nextest.py`](../scripts/ci/tests/test_nextest.py) enforce the
build/test job topology, `digest-mismatch: error`, offline nextest verification,
hardened Arch offline installation, `CARGO_PROFILE_TEST_DEBUG=0`,
`CARGO_PROFILE_TEST_CODEGEN_UNITS=64`, sparse checkout,
and timeout limits. The [release preflight](releases.md#source-package-and-privilege-boundaries)
requires both macOS/Ubuntu build jobs and all eight macOS/Ubuntu test shards by name.

**Diagnostics.** Build artifacts are named
`ci-diagnostics-rust-build-<os>-<OS>-<arch>-<run>-<attempt>` (containing build
timings, doctests, `libdav1d` records on Linux, and cache budget records). Test
shard artifacts are named
`ci-diagnostics-rust-test-<os>-<OS>-<arch>-shard-<n>-<run>-<attempt>`
(containing per-shard `tests` measurements and logs). A shard's nextest log lists
other shards' tests as `SKIP`; a `SKIP` line in one shard's log does not by
itself mean an ignored test.

### Arch Linux container job

`Rust build · archlinux` compiles the workspace once on Arch Linux, a rolling
release that picks up new compilers, glibc and native libraries before Ubuntu
does, and `Rust tests · archlinux · 1/4`..`4/4` execute the four archived test
shards offline against the exact same signed Arch runtime packages. Both run on
`ubuntu-24.04` inside the digest-pinned `archlinux:base-devel` container whenever
classification requests the product lane. Clippy, release compilation and
packaging stay on Ubuntu and macOS, and no display or desktop session is involved.

Steps in `rust-build-arch`:

1. As root, verify pacman's configured signature enforcement (`pacman-conf SigLevel`
   includes `PackageRequired` and none of `PackageNever`, `PackageOptional` or
   `PackageTrustAll`, globally and in every repository). Run a clean two-step
   installation:
   - First, initialize an ephemeral container-local signing key (`pacman-key --init`,
     because the official `archlinux:base-devel` image strips private keys from
     `/etc/pacman.d/gnupg`, which would otherwise cause `archlinux-keyring`'s
     `post_upgrade` `pacman-key --populate archlinux` to fail silently on key
     rotations), run `pacman -Sy archlinux-keyring` (explicitly running
     `pacman-key --populate archlinux` fail-closed whenever `archlinux-keyring`
     upgrades), then run `pacman -Su` with the
     runtime + `libdav1d` header/compiler packages (`base-devel git openssh python
     ca-certificates fontconfig freetype2 wayland libxkbcommon libxkbcommon-x11
     libx11 libxcb vulkan-icd-loader openssl zstd dav1d shared-mime-info`),
     verifying 1:1 `.pkg.tar.zst`/`.sig` pairing, recording
     `pacman -Q > runtime-packages.txt`, and packing every downloaded
     `.pkg.tar.zst`, sibling `.sig`, and `runtime-packages.txt` into
     `nextest-bundle/arch-pkgs.tar` (so pacman epoch colons such as
     `fontconfig-2:2.18.4-1` never appear in `actions/upload-artifact` path
     names while preserving exact package filenames).
   - Second, install build-only packages (`clang cmake rustup vulkan-headers`),
     which automatically leaves all ~14 build-only packages (`clang`, `clang-libs`,
     `cmake`, `compiler-rt`, `cppdap`, `hicolor-icon-theme`, `jsoncpp`, `libuv`,
     `llvm`, `llvm-libs`, `llvm-lit`, `rhash`, `rustup`, `vulkan-headers`) out
     of the runtime bundle with no hardcoded blocklist to drift.
2. Create an unprivileged `builder` account matching `RUNNER_TEMP`'s UID with
   zero effective capabilities; every subsequent step runs as `builder` via
   `setpriv --reuid --regid --init-groups` so permission-sensitive tests run
   without root privileges.
3. Isolate `GIT_CONFIG_GLOBAL` and `RUSTUP_HOME` under `RUNNER_TEMP`, sparse-checkout
   the repo (`persist-credentials: false`), `chown -R builder`, install the pinned
   Rust toolchain from `rust-toolchain.toml`, call `setup-rust` (`profile: debug`,
   `vendor-reuse: true`, `container: archlinux`, `run-as: builder`), install pinned
   `cargo-nextest` (`--copy-archive`), build the `tar-zst` nextest archive once,
   run workspace doctests, verify `libdav1d` ELF linkage, upload the 1-day
   ephemeral bundle (`compression-level: 0`, skipped on `seed-only == 'true'`),
   and run `setup-rust` `phase: finish` on `main`.

Steps in `rust-test-arch` (4 shards, zero network calls, zero rolling-ABI drift):

1. Download the run's Arch bundle with `digest-mismatch: error`, then extract
   `nextest-bundle/arch-pkgs.tar` with
   `tar --no-same-owner --no-same-permissions -xf` into `$RUNNER_TEMP/nextest-bundle/arch-pkgs`.
2. As root, fail closed on the extracted offline package directory (installing `git` before
   checkout):
   - Assert every `.pkg.tar.zst` has a sibling `.sig` file, every `.sig` matches
     a `.pkg.tar.zst`, and no unexpected files exist.
   - Generate a strict pacman config forcing
     `LocalFileSigLevel = PackageRequired PackageTrustedOnly` (default pacman
     uses `PackageOptional PackageTrustedOnly`, which would silently install
     unsigned local packages as root) and verify with
     `pacman-conf --config ... LocalFileSigLevel`.
   - When `archlinux-keyring-*.pkg.tar.zst` is present, initialize an ephemeral
     container-local signing key (`pacman-key --init`, preserving the base
     image's trusted master keys), install `archlinux-keyring-*.pkg.tar.zst`
     first via `pacman --config ... -U --noconfirm` (verifying its PGP signature
     under strict `LocalFileSigLevel`), and run `pacman-key --populate archlinux`
     fail-closed offline so rotated packager keys are locally signed before
     installing the remaining signed runtime packages offline via
     `pacman --config ... -U --noconfirm`.
   - Verify `diff -u runtime-packages.txt <(pacman -Q)` matches bit-for-bit and
     check runtime `pkg-config` modules (including `dav1d`).
3. Create the unprivileged `builder` account (`setpriv` with zero effective
   capabilities), isolate `GIT_CONFIG_GLOBAL`, sparse-checkout the repo,
   `chown -R builder`, unpack the bundled `cargo` binary for `crates/preview`'s
   offline metadata test, verify the bundled `cargo-nextest` archive offline
   against its committed SHA-256 (`tools.py install-nextest --offline --direct`),
   and run `cargo nextest run --archive-file ... --workspace-remap "$GITHUB_WORKSPACE" -P ci --no-fail-fast --partition "hash:$SHARD/4"`.

The jobs keep the workflow's `contents: read` permission, read no secret and use
only pinned `actions/checkout`, `actions/upload-artifact`, `actions/download-artifact`,
and `setup-rust`. Diagnostics upload to
`ci-diagnostics-rust-build-arch-Linux-X64-<run>-<attempt>` and
`ci-diagnostics-rust-test-arch-Linux-X64-shard-<n>-<run>-<attempt>`.

**Image pin.** The image is pinned by the digest of its multi-platform index,
`archlinux:base-devel@sha256:4ae23828f35c51930f5c86bb48832100e371907cd9762bd1a1ff5dcee6dae062`.
It was read from the Docker Hub registry (`registry-1.docker.io`, the `base-devel`
manifest's `Docker-Content-Digest`) on December 12, 2026, and matches the Docker
Hub tag API. The index holds one `linux/amd64` image
(`sha256:6fffcf3bdd36db50c688ec6dbb3cbf563eea7386f952bff0d697af98077ff2a3`) and its
attestation, created December 7, 2026 from
[archlinux-docker](https://gitlab.archlinux.org/archlinux/archlinux-docker) revision
`dd17544101a63ec0d4cf6542442b8cd601f60585`. To move the pin, read the current
digest and update the workflow's image and dated comment and this paragraph:

```sh
token=$(curl -fsS 'https://auth.docker.io/token?service=registry.docker.io&scope=repository:library/archlinux:pull' \
  | python3 -c 'import json, sys; print(json.load(sys.stdin)["token"])')
curl -fsSI -H "Authorization: Bearer $token" \
  -H 'Accept: application/vnd.oci.image.index.v1+json' \
  -H 'Accept: application/vnd.docker.distribution.manifest.list.v2+json' \
  https://registry-1.docker.io/v2/library/archlinux/manifests/base-devel | grep -i docker-content-digest
curl -fsS https://hub.docker.com/v2/repositories/library/archlinux/tags/base-devel \
  | python3 -c 'import json, sys; d = json.load(sys.stdin); print(d["digest"], d["last_updated"])'
```

A `.github/` change runs every lane, so the pull request that moves the pin also
runs this job. Refresh it when the upgrade step fails to verify package signatures
(an old image's keyring predates new packager keys) or when the upgrade grows
slow because the image has fallen far behind the repositories.

**Rolling release.** The pin fixes the starting image, not the packages. `pacman
-Syu` installs the current Arch packages at run time, as Arch requires: it does not
support partial upgrades, so installing new packages onto an old image without the
upgrade can break. Two runs of the same commit can therefore build against
different compilers and libraries, and a failure can come from an Arch update
rather than the change under test. Compare the printed package versions of a
failing run with the last passing one before blaming the change. A mirror or
keyring failure fails the job; nothing retries it.

**Cache.** The job shares the other lanes' mechanism: the [setup
action](#bounded-rust-dependency-caching) and its pinned `rust-cache`, with the same
`debug` payload limit, cleanup, vendored reuse and main-only save. Its
`container: archlinux` input changes three things.

- *Key.* The native part of the key is `pacman -Q` over a fixed list of packages
  whose versions reach compiled output, `ARCH_NATIVE_PACKAGES` in the
  [helper](../.github/actions/setup-rust/cache.py): the C toolchain and its
  headers (`binutils clang cmake gcc gcc-libs glibc linux-api-headers llvm-libs
  make pkgconf`), and the libraries that build scripts probe or the test binaries
  link (`dav1d fontconfig freetype2 libx11 libxcb libxkbcommon libxkbcommon-x11
  openssl wayland`). `freetype-sys` links the system FreeType, `dav1d-sys`,
  `yeslogic-fontconfig-sys` and `aws-lc-sys` probe pkg-config (`dav1d-sys` for
  the libdav1d it links, `aws-lc-sys` for `libcrypto` and `openssl`), and the app
  links `libxcb` and `libxkbcommon`. The job's other packages
  (`ARCH_RUNTIME_PACKAGES`) are used only at run time: `vulkan-headers`,
  `vulkan-icd-loader` and `zstd` by the tests and its `pkg-config --exists`
  check, and `shared-mime-info` by the tests, as the MIME database `gio` reads.
  No build script probes them and nothing links them at build time. Nothing else
  in the rolling inventory is keyed, so an update to, say, `git`, `python`, `systemd` or Vulkan
  keeps the entry. An update to any listed package gives a new key and a full cold
  build, never objects built against the old libraries. A test compares both
  lists with the job's install line, so a library added to the job but in neither
  list fails. `pacman -Q` fails the step if a listed package is missing. The setup step
  prints the keyed versions (`Keyed Arch packages: …`) next to the upgrade step's
  own list. The key string reads `debug-archlinux-<hash>`, so the entry is told
  apart from the Ubuntu debug entry in the cache list, although both run on Linux
  x64 runners.
- *Setup.* The action installs no `apt` packages and no toolchain: the job's own
  steps install both first, and the toolchain must exist before the key is
  computed because the key hashes `rustc -vV`.
- *Account.* The container starts as root. The helper becomes `builder` (every
  user and group ID, which also clears its capabilities, and it refuses to run as
  root, and requires the account's primary group to share its name, as
  `useradd --user-group` gives `builder`) before it touches Cargo storage, and
  upstream's `rustc` and `cargo`
  commands run through `setpriv --reuid=builder` via its `cmd-format` input.
  Cargo run as root would leave root-owned registry, lock and target files that
  `builder` cannot update. Upstream's archive extraction itself runs as root and
  keeps the archived owners, so a root step hands everything under the target
  and Cargo home to `builder` (`chown -R -h -P`, never following a link) before
  the helper checks the restore. The job still runs every test as `builder`
  and stores no credential.

Every run still upgrades to that day's packages first, behind the unchanged
signature check, so between two `main` pushes a pull request whose keyed packages
moved in Arch restores nothing and builds cold; the next `main` push whose
`rust-build-arch` succeeds seeds the new key. In the [hosted record](benchmarks/2026-09-29-ci-arch-warm-cache.md):
- The cold job took 927 to 974 s.
- The first `main` push saved the entry in 22 s after an 11 s bound, 4.73 GB of logical payload with no dependency evicted.
- On the first warm product pull request the job took 182 s. The restore took 26 s, 873 of 912 units were fresh, and only the three workspace members compiled. That was 103 s less than the slowest warm `Rust tests and Clippy` job of the same run.

**Budget.** The Arch payload is held to the `debug` limit (7 GiB of logical bytes
before registration) by the same helper and upstream cleanup as the Ubuntu debug
lane. Its first archive is 1,083,913,297 bytes (1.08 GB), against about 1.42 GB for
the Ubuntu debug lane. Only `rust-build-arch` on a push or weekly schedule on
`main` registers a save, after its own steps succeeded and only when no entry has
that exact key, so the lane adds one entry per
new key that `main` builds: a keyed package update or a keyed source change. GitHub removes an entry 7 days after its last
access and, once the repository is over its 10 GB limit, evicts by last access. An
Arch entry superseded by a package update is no longer restored, so it goes before
the Ubuntu and macOS entries that every product run restores. The repository was
already over the limit before the first Arch entry: at 22:48 UTC on September 29,
2026, it held 11 entries, 11.36 GB. The four other lanes' keys then also moved with the
runners' native inventories, and in five hours `main` saved 11 of their entries
with no keyed source change (the record has the list). By 00:14 UTC on September 30,
GitHub had evicted only the seven oldest entries, last accessed by 20:19, and the
Ubuntu, macOS and Arch entries that current runs restore all survived. They total
7.47 GB, counting two Ubuntu keys, because two runner images were in service. The
other 4.11 GB, the four lanes' entries from before #92, were superseded and go first.
A third Ubuntu image (2.28 GB more) and a macOS rollout (1.83 GB) at the same time
would pass the limit and evict entries still in use. Since November 19, 2026 the
Ubuntu lanes no longer key the image's inventory: like this lane they key only the
packages a build reads, found as a dependency closure instead of a written list
([Ubuntu native key](#ubuntu-native-key)). Two images share one entry only when the
closure's versions, the build tools, pkg-config's view and the `/usr/local` listing
also match and neither falls back to the inventory; the first hosted run showed
that for the two clouds' images of one release.

**Cost.** Before the cache, every run was cold: an image pull (about 308 MB
compressed), the package upgrade and install, the toolchain download, a full debug
build of every dependency, then the tests. Its first five hosted runs, on
September 28, 2026, took 12m22s to 16m06s: runs 36395638428 (pull request #69),
36431876305, 36452704324 and 36458949036 (`main` at `1a9fc3e`, `7184b08` and
`8b9fd3d`) and 36501903050 (pull request #74). In run 36622842027 the container
start took 16 s, the upgrade and install 10 s and the toolchain 6 s, while the
nextest step took 902 s, almost all of it compiling dependencies. With an exact
hit the image pull, upgrade and toolchain remain, the dependencies are restored
fresh, and only the workspace members and tests compile, as on the Ubuntu lane.

**Docker Hub limits.** The runner pulls the image from Docker Hub without
credentials. Docker [counts unauthenticated pulls](https://docs.docker.com/docker-hub/usage/pulls/)
per IPv4 address or IPv6 /64 subnet and documents no exemption for GitHub-hosted
runners; users have reported rate-limit errors on hosted runners since mid-2024
([discussion](https://github.com/orgs/community/discussions/130794)). A rate-limited
pull fails the job before any step runs, and a rerun is the remedy. Authenticating
the pull would add a secret to Quality and would not help fork pull requests,
which receive no secrets.

### C1 fan-out experiment and acceptance still open

The new `debug`/`release` identities do not reuse the earlier combined-profile
cache. Verify actual misses on the first cold experiment; an earlier combined
entry is not evidence that these lanes are warm.
Compare like-for-like product inputs and pinned runner/toolchain identities using
the [measurement procedure](#reproduce-coldwarm-and-prmain-measurements), then record:

1. Creation-to-format/policy feedback, per-job queue delay, native/toolchain setup,
   cache restore interval and observed hit state, test compilation/execution,
   Clippy, release/package time and the completed post-job save/cleanup interval.
2. The retained payload subset, compressed sizes and any downloads-only fallback
   under each profile's pre-registration budget. Separate cold PRs from a successful trusted-main
   seed and genuinely restored warm PR/main samples on **both** platforms.
3. Quality creation-to-completion and summed runner intervals across **all** jobs,
   including inexpensive jobs and cache post-actions. Include compatibility checks
   in historical runs that emitted them. More simultaneous jobs can increase
   queue contention and runner minutes even if
   the visible critical path falls. Duplicate Linux package setup/downloads and
   profile-specific build scripts can increase cold cost; report this regression.
4. The full merge path including every active required check. A faster release
   lane alone does not prove a faster merge. Record sample counts, median/tail and
   unavailable observations; a small set does not establish production p95.
5. Real negative PR cases for each Rust phase: failure, cancellation and unexpected
   skip, plus docs-only justified skips. Verify the actual gate remains unsuccessful
   for a failed required platform; the earlier overlap evidence must also cover
   both legacy required names. Local result fixtures establish the evaluator's
   contract, not GitHub's matrix execution.

The [September 16 record](benchmarks/2026-09-16-ci.md) holds the first hosted
warm observations: one controlled PR run reached the Quality gate 7m39s after
creation against 20m33s cold. Those are single samples, so C1 stays open until
the record's [remaining evidence](benchmarks/2026-09-16-ci.md#remaining-evidence)
is collected. If cold overhead,
cache eviction or warm critical-path results miss the initiative targets, propose
measured tuning while retaining tests, doctests, strict lint and platform coverage.

## Collect a report

Use Python 3.11 or newer from the repository root. An exported input works offline:

```sh
python3 scripts/ci/metrics.py report --input export.json --format markdown
python3 scripts/ci/metrics.py report --input export.json --format json
```

For a reproducible synthetic example, use the checked-in fixture:

```sh
python3 scripts/ci/metrics.py report \
  --input scripts/ci/tests/fixtures/representative-runs.json --format markdown
```

Fixture timings demonstrate the model; they are not hosted measurements.

For an authorized read of a particular repository and run, name both explicitly:

```sh
python3 scripts/ci/metrics.py report \
  --repo OWNER/REPO --run-id RUN_ID --format markdown
python3 scripts/ci/metrics.py report \
  --repo OWNER/REPO --run-id PR_RUN_ID --run-id PUSH_RUN_ID --format json
```

Replace the uppercase placeholders with actual identifiers. Public reads can use
an unauthenticated request; where needed, set a read-authorized `GH_TOKEN` or
`GITHUB_TOKEN` through your existing secret mechanism. `GH_TOKEN` takes precedence.
Never place a token in a command argument or an export. Collection is limited to
ten runs, 500 jobs per run, 100 steps per job, a 16 MiB export/aggregate response
budget, 2 MiB per API response, five
100-job pages per run and a 20-second network timeout. Network mode makes only
bounded read-only requests; it does not infer a repository from Git remotes or
enumerate all historical runs. It uses the supported
[GitHub API version](https://docs.github.com/en/rest/about-the-rest-api/api-versions)
`2026-03-10`, requests
the named run and jobs for that run's current attempt, and refuses redirects.
It does not download logs or artifacts. To inspect a historical attempt, supply
its exported data. API and HTTP transport failures, including truncated responses,
produce a concise error and no report. Export mode never contacts GitHub.
Neither report mode appends to an Actions summary or uploads an artifact;
redirect output only to a deliberately chosen location. `--format json` emits the
normalized report, not another input export. Keep the original export when an
exact offline reproduction is needed.

Export files use the versioned envelope below. `run`, `jobs` and `steps` retain the
corresponding GitHub Actions REST field names. The omitted timestamps in this
minimal example produce unavailable durations, not example timing evidence.

```json
{
  "schema_version": 1,
  "runs": [
    {
      "repository": "owner/repository",
      "run": {
        "id": 123,
        "workflow_id": 456,
        "name": "Quality",
        "path": ".github/workflows/quality.yml",
        "run_attempt": 1,
        "head_sha": "0123456789012345678901234567890123456789",
        "event": "pull_request",
        "status": "completed",
        "conclusion": "success"
      },
      "jobs": [],
      "jobs_complete": false
    }
  ]
}
```

Set `jobs_complete` only when all jobs for that attempt were exported. Keep the
attempt number: a rerun is a new observation, and jobs from different attempts
must not be combined. Keep original timestamps and statuses rather than filling
missing fields. Optional `jobs[].steps[].log` text supplies Cargo completion and
test-harness messages, up to 1 MiB per step. The parser normalizes ANSI CSI
sequences, including the literal `^[[...m` caret form observed in saved terminal
exports. Keep the raw export for replay; the report does not rewrite it.
Optional `jobs[].steps[].cache` supplies
measured `restore_seconds`, `save_seconds`, `hit` (boolean) and `size_bytes` fields;
omit unavailable values or use `null`. Cache values are explicit evidence, not
inferred from a cache-like step name. REST responses alone contain neither logs
nor these cache measurements, so the breakdowns can remain unavailable even when
step durations are known. Supply runner labels when available; a job name alone
does not establish its operating system or architecture. Optional
`jobs[].runner` fields `os` and `architecture` can preserve actual runner context. Save source exports privately and
review generated summaries before sharing; raw API data and logs can contain
repository details that do not belong in a public report.

## Read the timing model

Every report keeps repository, workflow ID/name/path, run ID, attempt, commit and
event together. Missing workflow fields remain unavailable. Job and
step conclusions remain visible for successful, failed, cancelled and unfinished
runs. Missing evidence is represented as unavailable (`null` in JSON), with the
partial observations retained where possible. Invalid timestamps, reversed
intervals and conflicting duplicate snapshots produce a clear error.

- **Queue delay** is the interval from run creation to the first executed job start, for
  a first attempt with complete job coverage and known starts for every executed
  job. A missing executed-job start makes queue delay unavailable. This includes scheduling and runner
  wait before the first job; it does not isolate later jobs' dependency/runner
  waits. `run_started_at` alone does not establish runner allocation.
- **Job and step duration** is the recorded completion timestamp minus the start
  timestamp. Missing timestamps and unfinished work do not become zeroes.
  Skipped work has no measured execution cost, even when the API supplies
  placeholder timestamps; it does not move the execution start or end.
- **Observed critical path** (`critical_path_seconds`) spans the first executed job start
  to the last executed job completion. It includes gaps between jobs. It is the observed
  execution span, not a reconstruction of a dependency graph from job names.
- **Elapsed time** (`elapsed_seconds`) spans run creation to the last job
  completion for a completed first attempt with complete jobs. The boundary is
  the last job, not an exact workflow-completion timestamp. The REST run
  `updated_at` field is not used as completion evidence. Rerun queue and elapsed
  values are unavailable because creation belongs to the original run.
- **Runner time** (`total_runner_seconds`) adds measured job intervals to
  describe resource consumption. Concurrent jobs both consume runner time. Their
  sum must never be presented as workflow elapsed time or a critical path.
  `runner_busy_seconds` instead merges overlapping intervals to measure time
  with at least one runner active. `known_runner_seconds` retains the measured
  subset when missing intervals prevent a complete total.
- **Cargo compilation** (`cargo_compilation_seconds`) sums durations from Cargo
  `Finished` profile messages. **Test harness time** (`test_harness_seconds`) sums
  the durations explicitly reported by completed test harnesses: libtest's
  `test result: … finished in` lines and nextest's `Summary [ … ]` run duration. These distinguish
  build cost from measured test work without subtracting compilation from a step
  to invent execution time. Harness totals exclude startup and doctest compilation;
  parallel harness totals are not a wall-clock span. Missing markers leave the
  corresponding value unavailable; a failed or interrupted command can still have
  a known enclosing duration and a partial total from completed markers.

For example, two jobs that both run from 12:00 to 12:10 consume twenty runner
minutes in a ten-minute observed workflow window. Do not add run durations across
simultaneous push and PR workflows and label the result “time to feedback.” Record
their wall-clock span separately from the duplicated runner cost.

The same repository/run/attempt supplied twice with matching measurements is one
observation; conflicting snapshots are rejected. Distinct push and PR runs for
the same commit and workflow ID are potential duplicate work: retain both and
measure their resource cost. Other workflows, including historical CodeQL, and other events
are separate validation. Without a workflow ID, the report retains each run's
measurements but makes no duplicate-work claim; matching names or paths alone
do not establish workflow identity. Keep reruns separate
from first attempts when comparing success latency and failure/retry cost.

Runner seconds are a duration measure, not a monetary bill. Do not infer pricing,
CPU architecture, cache hit, completion time or successful coverage from absent
fields. A partially exported or active run cannot establish final workflow elapsed
or total runner cost.

## Workflow summaries and retained diagnostics

Quality wraps guidance checks, development-tooling tests, CI measurement fixtures,
formatting, the nextest installation, workspace tests, doctests, Clippy, release
compilation and Linux package checks with `measure`. The wrapper preserves the command's result while recording timing,
POSIX peak RSS (`peak_rss_bytes`, taking `max(wait4 ru_maxrss, 0.25s process-group ps rss sample)`, formatted as `Peak RSS MiB` in `summary`),
and a bounded, sanitized log. Each command produces `<name>.json` and `<name>.log`.
Logs retain at most 1 MiB, with a truncation marker when older output is dropped;
individual lines over 16 KiB are omitted. Tests (nextest passes the flag to its
Cargo build), doctests, Clippy and release builds request Cargo `--timings`. The helper copies a newly produced timing report of up to 2 MiB
as sanitized plain text, for example `tests-timing.txt`, instead of retaining an
executable HTML artifact. Missing or oversized timing artifacts remain unavailable.
The uploaded diagnostic artifact expires after **three days**. Quality uses
the pinned [upload-artifact v7.0.2 action](https://github.com/actions/upload-artifact/releases/tag/v7.0.2);
its [inputs](https://github.com/actions/upload-artifact/blob/cf430e030ddbb5b0abf93d22962f4752f3646cd9/action.yml)
support the explicit retention and exclusion of hidden files used here.
Each command's JSON captures the run, commit, event and runner context alongside
its measurements. In PR jobs, `GITHUB_SHA` can identify the tested merge commit;
the REST report's `head_sha` identifies the run's head. Retain both when comparing
observations. Use a fresh diagnostics directory for a new investigation; repeating
a command name replaces that command's previous files, including after a launch
failure, while other command records remain.

`measure` prints each line of its command as it arrives, sanitized and behind a
`[ci] ` prefix, and no line it prints can spell a workflow command. Behind the
prefix no `::name::` starts a line. One function of the helper, `harmless`, is
then applied last: it removes the control characters the sanitizer leaves (the
C1 range), turns the separators U+2028, U+2029 and U+0085 into spaces, so that
nothing in a line can begin a line of its own for a reader that ends lines
there, and breaks up the runner's older command spelling `##[` (`#\x23[`),
which the runner reads anywhere in a line. Whether the runner ends a line at
one of those separators is not established here; they are treated as if it
did. A line of ordinary text is printed as it was before the rule. The same
function is applied to the summary, to both report formats and to a refusal,
which hold runner values, measurement records, fields of an export or an API
answer and a refused argument; a report's values are also made harmless where
they are made, so its JSON stays JSON. The saved log and timing text keep the
sanitized text without this step. No workflow step prints them into a job's log
(Quality uploads them and the release workflow only summarizes its records); a
step that did would have to apply the rule itself. The rule covers what the
helper prints: a measured command runs as the same user and can write to the
helper's output directly.

The summary reserves fields for cache restore duration, save duration, hit/miss,
size and build timing artifacts. Quality's setup action supplies explicit restore
and budget records; compressed size and completed post-job save duration need
hosted evidence. A blank field is not a cache miss, and no restore/save duration
is assumed to be zero. Supply actual restore/save evidence and invalidation
context before comparing cache benefit.

Use the same helper locally when investigating a command:

```sh
python3 scripts/ci/metrics.py measure --name tests --directory .local/ci-metrics \
  -- cargo nextest run --locked --workspace -P ci --no-fail-fast --timings
python3 scripts/ci/metrics.py summary --directory .local/ci-metrics
```

These commands execute the explicitly supplied command and write diagnostics in
the named directory; they are distinct from the read-only collector. A test failure
must still fail the command and workflow. Cancellation or runner loss can prevent
post-job summary and artifact upload entirely; use the run/job API record to keep
that missing evidence visible. The summary is written before upload and post-job
actions; it cannot establish their success or duration.

Keep secrets out of measured command arguments and output. The helper's bounded
sanitized diagnostics reduce accidental exposure; they do not justify logging
a credential. Authorization and Proxy-Authorization values are redacted through
the end of their line, including Basic, Bearer and parameterized schemes.
Credential assignments use the same conservative boundary, including quoted values
with spaces or escaped quotes and compound keys such as `access_token`,
`refreshToken`, `client-secret` and `api_key`. Absolute
paths are redacted through the next quote, markup delimiter or newline so path
components containing spaces cannot leave a private suffix. This conservative
redaction can also omit diagnostic text following a path on the same line.
Publish only the intended diagnostic files, not arbitrary workspace
contents, environment dumps, raw exported API responses or a whole target
folder. Preserve timing evidence before its retention period expires if it is
needed for a checkpoint, after reviewing it for credentials and private paths.

## Reproduce cold/warm and PR/main measurements

Select a representative revision and a comparison revision with equivalent checks
and product coverage. Record full source SHA, run ID/attempt, event, workflow
revision, required-check names, runner OS/architecture/image, toolchain versions,
lockfile identity, job matrix, cache identity/state and relevant input changes.
Keep platform results separate. A moving hosted image or different toolchain is a
comparison variable, not an invisible improvement.

1. Choose a sampling plan before inspecting results. Start with at least five
   completed first-attempt samples per platform, event and cache condition where
   practical. Record the actual count if cost or availability prevents that plan;
   five samples are a starting comparison, not a reliable production p95.
2. Measure **cold** runs with evidence that the applicable dependency/build cache
   was absent or deliberately isolated. Record the mechanism used; elapsed time
   alone does not establish cold state. Cache mutation or workflow dispatch needs
   its own authorized context, outside the collector.
3. Measure **warm** runs only after a compatible preceding run has saved a cache
   and the next run establishes its restore result. Record exact-hit/fallback/miss,
   key and compatibility inputs, size, restore/save time and remaining compilation.
   A repeated run with no build cache is still a no-cache run.
4. Collect PR and main-push observations separately. Include manual runs as a
   separate event when testing the workflow. Keep first attempts, reruns,
   cancellation and failure categories visible rather than discarding expensive
   unsuccessful work. Identify push/PR duplication by workflow ID and head SHA
   while retaining its actual runner cost.
5. Save the raw observations, then report sample count, median and observed maximum
   for queue, end-to-end time, observed critical path, runner time, compilation,
   test execution and cache overhead. State how many observations were unavailable
   for each metric. Use the same boundary and sample selection before and after.
6. If reporting a percentile, name its calculation and sample size. With a small
   sample, report the observed maximum as an observed maximum; do not relabel it a
   reliable p95. For a larger sample, a nearest-rank p95 is the value at position
   `ceil(0.95 * n)` in sorted measurements. Keep raw samples so another reader can
   reproduce the statistic.

For failures, record the failing step, time until useful failure feedback and
runner time consumed before failure, together with retained diagnostics. Record
cancelled and queued runs as their actual states; they are not zero-cost successes.
Required checks can overlap. Measure the full required-check creation-to-final
completion window separately from each workflow and from summed runner minutes.

C1 must also exercise forks, superseded pushes, expected/unexpected skips and
required-job failures. This task adds observation; later run-policy and cache
changes must establish those behaviors on hosted Actions without losing coverage.

## Dated baseline: September 15, 2026

These observations come from the
[September 15 investigation](development/commit-inspector-and-ci.md#dated-baseline-and-performance-targets).
They were measured before this instrumentation and are not validation of this
patch. Approximate compilation splits retain the investigation's precision.

- [Quality PR run 34992350894](https://github.com/FernandoX7/GitTurtle/actions/runs/34992350894)
  took **32m40s from creation to completion**. macOS Rust took **31m18s**, including
  approximately **13m18s test compilation**, **2m test execution**, **5m47s Clippy**
  and **9m48s release compilation**. Linux Rust took **23m25s**, including
  approximately **10m49s test compilation**, **30s test execution**, **4m08s Clippy**
  and **7m03s release compilation**.
- [Push run 34992342236](https://github.com/FernandoX7/GitTurtle/actions/runs/34992342236)
  repeated validation for the same branch/head alongside the PR, consuming
  approximately **54 additional Rust runner minutes**. That is duplicated resource
  time, not 54 extra minutes of elapsed PR latency.
- [CodeQL Rust job 104459875718](https://github.com/FernandoX7/GitTurtle/actions/runs/34992342508/job/104459875718)
  took **22m43s**, including approximately **11m06s extraction**, **1m15s
  finalization** and **9m49s queries**. Its successful conclusion accompanied four
  file extraction errors; success alone does not settle coverage.
- Quality had **no Cargo/build caches**. The inspected cache inventory contained
  CodeQL JavaScript/Python overlay databases. These observations contain no new
  cold/warm sample distribution or measured cache benefit.

The initial targets are **under two minutes for inexpensive feedback** and
**under ten minutes for the warm Quality critical path** on ordinary product PRs.
They are targets, not measured results or authorization to reduce validation.
Record cold-run and runner-minute regressions alongside any warm improvement.
These baseline runs predate CodeQL retirement. Separate that scope change from
cache/fanout improvements when comparing the full required-check completion time.

### Development-tooling job on macOS

For documentation and tooling pull requests, the macOS development-tooling job
is the critical path, and the agent-loop suite takes most of it. Never-merge
probe [run 36284689192](https://github.com/FernandoX7/GitTurtle/actions/runs/36284689192)
(September 27, 2026, `unittest --durations`) found that all 233 tests passed and
four end-to-end controller classes took 94% of the macOS time. Nearly all of
that time was spent inside controller Git writes. Each of the suite's roughly
1,000 writes goes through `run_process`, and the supervisor and watchdog each
waited for a fixed 50 ms tick. A 5-20 ms write therefore cost 110-135 ms on
Linux and 230-350 ms on macOS. The watchdog's Python start-up, the guard
process and seven fsyncs per write make up the rest. Those are the controller's
crash-safety and durability mechanisms, so they stay.

The supervisor now waits on the watchdog with `Popen.wait(timeout=0.05)`. The
watchdog waits on its control pipe, backing off from 1 ms to 50 ms. Short writes
finish within milliseconds, and a stop request or supervisor exit wakes the
watchdog at once. Nothing else changes: spawning, process groups, the guard,
signals, cleanup and durable records. Every agent-loop test still runs on both
platforms, and none was skipped or removed.

| Measurement (macos-15 unless noted) | Before | After |
| --- | --- | --- |
| Agent-loop suite, probe runs | 251 s, 278 s ([36284689192](https://github.com/FernandoX7/GitTurtle/actions/runs/36284689192)) | 119 s, 117 s ([36285858330](https://github.com/FernandoX7/GitTurtle/actions/runs/36285858330)) |
| Agent-loop suite, ubuntu-24.04 probe | 137 s | 69 s |
| Agent-loop step inside the tooling job | 281 s, 293 s (runs 36284332195, 36284341103) | 162.5 s, 141.4 s (run 36285853931 attempts 1 and 2) |
| `Development tooling · macos-15` job | 343 s, 351 s (same runs) | 230 s, 206 s (same run and attempts) |

The before and after runs differ only in `scripts/agent_loop/process.py` and
`records.py`. On a 3-CPU hosted runner, both the per-test profile and the job
durations vary by about 10%.

**November 19, 2026: the four suites run side by side.** The suites kept
growing. `Development tooling · macos-15` took 521, 534 and 575 s in its last
three runs before this change (478 s before pull request #221 added tests to
it), against a limit of 10 minutes. A cut-off there fails a required job while
every test passes. The limit, the job's name and matrix, and every test stay as
they are; the job now uses the runner's processors instead.

Never-merged `Tooling measurement`
[run 44582512263](https://github.com/FernandoX7/GitTurtle/actions/runs/44582512263)
ran the same four suites three ways on one runner per platform (1,206 tests on
macOS, 1,224 on Ubuntu, none failing in any pass):

| Four suites, whole wall time | macos-15, 3 processors | ubuntu-24.04, 4 processors |
| --- | ---: | ---: |
| One after another, as the job ran them | 433.7 s | 262.7 s |
| Six processes at once, the agent-loop suite as three | 188.1 s | 109.9 s |
| The three agent-loop groups, then the other three suites | 221.4 s | 136.3 s |

In the serial pass on macOS the agent-loop suite took 317 s, of which 39 s were
its own processor time and 273 s its descendants': one processor was busy and
the other two idle. Six at once beat the staged form on both platforms, so
nothing is staged. Read these figures with their limits. It is one run, on one
runner per platform. The serial pass ran first, on a macOS runner whose
one-minute load average was still 45 from its own start. Every pass ran under
per-test accounting, which the job does not carry. The measurement's three
groups were whole modules; the job deals single tests.

The job's test step,
`Test development, gate, native-QA and CI tooling side by side`, runs
`python3 scripts/ci/tooling_suites.py run` (with `--skip-ci-tests` on Linux,
where the dedicated `ci-tests` job runs
`python3 scripts/ci/tooling_suites.py unittest-parallel --start scripts/ci/tests --pattern 'test_*.py'`).
When this step was introduced it started six processes (three sharded groups of
the since-retired `scripts/agent_loop` suite plus `native-qa-tooling`,
`operator-tooling`, and `ci-tests`); after `scripts/agent_loop` and
`scripts/operator` were retired it starts the four active tooling suites side
by side, each under `metrics.py measure` and in a session of its own:
`dev-tooling`, `gate-tooling`, `native-qa-tooling`, and `ci-tests` (with
`native-qa-tooling` and `ci-tests` using `tooling_suites.py unittest-parallel`
for file-level concurrency and deterministic output). Their records appear as
one row and one log group each in the summary and diagnostics artifact.

- **All suites run to their end, and any failure fails the step.** No process is
  ended because another failed, nothing is retried or allowed to fail, and any
  suite that runs zero tests fails the step; only the driver's own deadline,
  below, ends a process. The last lines name each process with its exit status,
  its seconds and its test count.
- **Output is printed whole, in a fixed order, after the last process ends**,
  each process in a log group of its name, so suites are never interleaved.
  Every such line is printed behind the collector's `[ci] ` prefix, and only
  after the driver has removed its control characters, turned the separators
  U+2028, U+2029 and U+0085 into spaces and broken up the runner's older command
  spelling `##[` (`#\x23[`), which the runner reads anywhere in a line. That is
  the collector's own rule for each line it prints
  ([Workflow summaries and retained diagnostics](#workflow-summaries-and-retained-diagnostics)),
  and the driver applies it again to every line, whoever prefixed it, which
  changes nothing in a line that already had it: the collector makes harmless
  what it reads from a suite, but a test runs as the same user and can write to
  the collector's output directly. The driver's own lines are the group markers
  and those that start with `tooling-suites: `. Until the end the step prints
  only a line every 30 s that names what is still running.
- **The driver has a deadline of its own, 510 s from its start,** behind the
  job's unchanged limit of 10 minutes. It is stricter than that limit, never
  wider, and nothing is run again after it. Without it, a hang that reached the
  job's limit would leave only the 30-second lines in the log, where the old
  steps streamed each suite's progress up to the hang. At the deadline the
  driver sends SIGTERM to
  the session of each collector that has not ended, and SIGKILL 10 s later to
  those still there. It then prints every process's output as on a normal end,
  names each process it cut with its seconds, and fails the step. A SIGTERM or
  SIGINT sent to the driver is passed on to the collectors and ends the same
  way, failing the step. The deadline ends the collectors, not necessarily the
  suites: a suite that handles or ignores SIGTERM can outlive its collector,
  and is left to the runner's own cleanup at the job's end. A collector that
  had to be killed leaves no record, so the summary has no row for it. In 61
  retained macOS runs the steps before this one took 8.3 to 29.5 s by the log's
  first line and up to 31.1 s counted from the job's start: 31 + 510 + 10 s of
  grace is 551 s, about 49 s inside the job's 600 s.

To run the full tooling suites locally as the job runs them:

```sh
python3 scripts/ci/tooling_suites.py run --directory /tmp/gt-ci-check
```

The first hosted runs of the new step were the pull request's own, Quality
[run 44608780306](https://github.com/FernandoX7/GitTurtle/actions/runs/44608780306),
and `main`'s on its merge,
[run 44613539074](https://github.com/FernandoX7/GitTurtle/actions/runs/44613539074).
The first was also the step's first run on macOS and under Python 3.15.2:

| | macos-15 | ubuntu-24.04 |
| --- | ---: | ---: |
| The job in the three runs before | 521, 534 and 575 s | 316, 228 and 290 s |
| The job in the pull request's run | 267 s | 148 s |
| The new step in it | 244 s | 134 s |
| The job in `main`'s run on the merge | 201 s | 117 s |
| The new step in it | 182 s | 107 s |

In the pull request's run the six processes took 243.1, 238.7 and 213.5 s (the
three agent-loop groups), 96.4 s (native-QA), 42.7 s (operator) and 175.0 s (the
CI tests) on macOS, and 132.4, 134.0, 114.0, 20.6, 14.5 and 64.6 s on Ubuntu,
each with exit 0. Both logs print that the three groups hold the 350 discovered
tests, each once (117 + 117 + 116), and nothing was cut at the deadline. Against
the last run of the four steps on the same base, every suite ran the tests it
ran there: 350 agent-loop tests with 1 skipped, 304 native-QA tests with 80
skipped, 38 operator tests, and the CI tests' 514 on macOS and 532 on Ubuntu
plus the 33 this change added, with the same 25 and 8 skipped. Side by side a
suite takes longer by its own clock than alone: on the macOS runner native-QA
took 94.4 s where it took 55.5 s, and operator 41.8 s where it took 21.7 s,
since six processes share three processors. In `main`'s run on the merge the six
processes took 181.8 s side by side on macOS and 106.2 s on Ubuntu, with the
same counts and the same line about the 350 tests.

### Later measurements and C1

The [September 16 record](benchmarks/2026-09-16-ci.md) documents the first
trusted-main seed after the capacity repair (all four lanes saved; 3.91 GB of
archives), a controlled warm PR run that reached the Quality gate 7m39s after
creation against 20m33s cold, an external fork contribution that restored
the same archives read-only, and a warm main push that found every key already
present and uploaded nothing. Those are single observations; medians and tails,
a new cache generation after a dependency change, hosted invalidation and
corrupt-restore diagnostics, and save overhead on later main pushes remain
pending.

## Local verification

The controller's tooling profile does not automatically discover these CI helper
tests. Run them explicitly; Quality runs them in the mandatory inexpensive policy
job and on both selected development-tooling platforms.
From the repository root:

```sh
python3 -B -m unittest discover -s scripts/ci/tests -p 'test_*.py' -v
python3 -B -c 'import ast; from pathlib import Path; ast.parse(Path("scripts/ci/metrics.py").read_text())'
python3 -B scripts/ci/metrics.py --help
python3 -B scripts/ci/metrics.py report --help
python3 -B scripts/ci/metrics.py measure --help
python3 -B scripts/ci/metrics.py summary --help
python3 -B scripts/ci/changes.py classify --help
python3 -B scripts/ci/changes.py gate --help
```

Validate changed Actions YAML with
[actionlint v1.7.12](https://github.com/rhysd/actionlint/releases/tag/v1.7.12),
the version pinned by Quality. Its [Linux amd64 release archive](https://github.com/rhysd/actionlint/releases/expanded_assets/v1.7.12) SHA-256 is
`8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8`;
the workflow fetches it in one attempt
([below](#the-actionlint-fetch-in-quality)) and verifies that digest before
execution. With that version available:

```sh
actionlint -version
actionlint -shellcheck='' -pyflakes=''
```

The explicit flags make this Actions validation independent of optional installed
ShellCheck/Pyflakes versions. JSON/YAML parsing alone does not validate Actions
expressions and contexts. Focused fixtures cover run states, missing evidence,
concurrent execution, skipped-job timestamps, duplicate observations, bounded
collection, HTTP transport failures and credential redaction (including Basic,
Proxy-Authorization, quoted values and compound keys); they do not establish
hosted timing or cache reuse.

Routing fixtures additionally cover docs/site/tooling/product/vendor/workflow
inputs, real Git renames and deletions, stale/missing merge data, literal hostile
filenames, malformed plans, required failures/cancellation/skips and successful
justified skips. For the small routing subset alone, run
`python3 -m unittest discover -s scripts/ci/tests -p 'test_changes.py'`.
These establish local policy behavior, not GitHub's execution of the DAG,
matrix-result association, fork approval or live branch protection; those remain
candidate-bound C1 evidence.

The CI fixtures place temporary files inside the checkout. For other tooling
tests that use the system temporary directory, use a checkout-local directory when
the session requires it: `mkdir -p .local/ci-observability/tmp`, then prefix the
test command with `TMPDIR="$PWD/.local/ci-observability/tmp"`.

### The actionlint fetch in Quality

The `Changes and CI policy` job downloads the pinned archive with the runner's
curl in one anonymous attempt over HTTPS only, with 15 s to connect and 60 s in
all. Nothing is retried, in the command or around it, and the job's token is not
sent. `--proto '=https' --proto-redir '=https'` refuses every other protocol on
the first request and on every redirect, before anything is asked: a redirect to
plain HTTP ends the step and its target never sees a request. A failed
fetch fails the step: curl prints its own `curl: (22) …` line, and the command's
`--write-out` then ends the step with one `::error::` line that names the host
the failure happened on and the HTTP status or curl's reason, as in
`::error::actionlint download failed at release-assets.githubusercontent.com: The requested URL returned error: 504 (curl exit 22)`.
The release download redirects once, from `github.com` to
`release-assets.githubusercontent.com` with a signed query. The line therefore
takes its host from `%{urle.host}`, the host alone of the last URL curl took up
(for a refused redirect, the target it did not ask), and neither the request's
URL nor its query is printed: a
read of that curl's error messages in its source found none that prints the
request's URL or its query.

A fetched file with another digest ends the step with status 1 and one fixed
line, `::error::actionlint archive's SHA-256 is not the pinned one`, before
anything is unpacked or run. The check is the unchanged
`sha256sum --check --status`, which prints nothing of its own: without
`--status` it would print the runner's path. The line never holds the fetched
file's digest, which would invite a new pin that nobody verified.

**Why one attempt.** Until November 2026 the command carried `--retry 2`
under `--silent`. curl announces a retry in a warning, and `--silent` hides
warnings: a first attempt that fails and a second that succeeds leave a green
step whose only trace is the failed attempt's own `curl: (22) …` line, which
`--show-error` still prints. By that line a past retry can be told, and neither
this fetch nor the [cargo-deny one](#the-cargo-deny-fetch-in-dependency-advisories)
retried in what is kept. The actionlint step succeeded 152 times in the 150
Quality runs of October 6 to November 17, 2026. A retry's first wait is 1 s, so
a step that the job records time at 0 whole seconds held none; the 38 steps
that took a whole second hold no `curl: (N)` line in their job logs, and their
lines span 0.38 to 0.98 s, under that wait. The advisories workflow's cargo-deny
fetch succeeded 30 times in its kept runs with no such line.

**Shown in a container.** The hosted image lists curl `8.5.0-2ubuntu10.16`
([software list](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Readme.md),
image version 20261111.370.1), and that version's source has every write-out
variable the command uses. With that package in a disposable `ubuntu:24.04`
container (arm64), on November 20, 2026, each case ran the step's own text,
taken from the workflow, with only its URL changed unless the case says
otherwise. The local servers spoke TLS with a certificate from a throwaway
authority that the container's trust store was given, so the flags were the
step's own:

| Case | Last line, after `::error::actionlint download failed at ` | Exit |
| --- | --- | --- |
| A first request over plain HTTP | `first.test: Protocol "http" not supported or disabled in libcurl (curl exit 1)` | 1 |
| A redirect to plain HTTP on a second host | `second.test: Protocol "http" not supported or disabled in libcurl (curl exit 1)` | 1 |
| A name that does not resolve | `actionlint-fetch.invalid: Could not resolve host: actionlint-fetch.invalid (curl exit 6)` | 6 |
| A refused connection | `first.test: Failed to connect to first.test port 9 after 0 ms: Couldn't connect to server (curl exit 7)` | 7 |
| HTTP 404 | `first.test: The requested URL returned error: 404 (curl exit 22)` | 22 |
| HTTP 504 | `first.test: The requested URL returned error: 504 (curl exit 22)` | 22 |
| A redirect to a second host that answers 504 | `second.test: The requested URL returned error: 504 (curl exit 22)` | 22 |
| A certificate the container does not trust | `first.test: SSL certificate problem: self-signed certificate (curl exit 60)` | 60 |
| A server that accepts and never answers the TLS handshake | `silent.test: SSL connection timeout (curl exit 28)`, at the 15 s connect limit | 28 |
| A server that completes the handshake and never answers, with `--max-time 3` for the proof only | `silent.test: Operation timed out after N milliseconds with 0 bytes received (curl exit 28)`, N being a little over the limit | 28 |
| The real archive | Nothing printed; the digest verified and the archive unpacked | 0 |

No case asked a server twice, and neither plain-HTTP server saw a request: the
one named in the first row, and the redirect's target in the second (a redirect
to an FTP URL ended the same way). The targets of the other redirects carried a
query that held a marker word: the 504 behind one and three more failures behind
the same kind of redirect (a refused connection, a name that does not resolve, a
silent server) printed neither the word nor a question mark. A server that
answers 504 once and 200 from then on was asked once and the step failed; the
command as it was, with `--retry 2`, asked a 504 server three times in 3 s, and
exited 0 after two requests to the server that recovers, with the first
attempt's `curl: (22) …` line as its whole output.

A body that cannot be written fails the step with the line too, naming the host
the body came from, and no path is printed. With the output file in a directory
that does not exist the line ended
`second.test: Failure writing output to destination (curl exit 23)`, after
curl's own line; with a full device as the output file it ended
`second.test: Failed writing received data to disk/application (curl exit 23)`
and was the only line, curl printing none of its own there.

A redirect to another archive, one whose program would have left a canary file
had it run, ended the step with status 1 and the one line
`::error::actionlint archive's SHA-256 is not the pinned one`: the step's
directory held the fetched file alone and there was no canary. So did an answer
with an empty body. With that archive's own digest in place of the pin, the same
run unpacked it and its program ran, which shows what the canary can tell.
Unchanged, the step fetched the pinned archive, verified it and both runs of the
binary passed on the checked-in workflows, the amd64 binary under the arm64
host's emulation. None of this ran on a hosted runner, so the lines' display
there as error annotations is not shown.

### The cargo-deny fetch in Dependency advisories

The [`Dependency advisories`](../.github/workflows/advisories.yml) workflow
(and the `context` preflight job in [`release.yml`](../.github/workflows/release.yml))
installs its pinned cargo-deny `0.22.3` (`sha256:f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c`)
the same way (previously `0.20.2` when the November 20, 2026 container test below
ran), and until November 2026 its
command carried the same `--retry 2`: one anonymous attempt over HTTPS only,
with 15 s to connect and 120 s in all, and nothing retried. A failed fetch ends
the step with `::error::cargo-deny download failed at <host>: <reason> (curl exit N)`,
and an archive with another digest with
`::error::cargo-deny archive's SHA-256 is not the pinned one`, before anything
is unpacked or run and before the step adds its directory to `GITHUB_PATH`.

Every case above ran on this step's text too, in the same kind of container on
the same day, with the same exits and the same lines but for the tool's name;
its command as it was ran against the server that recovers only, and left the
same one line. Unchanged, the step fetched the pinned archive, verified it, and the binary
printed `cargo-deny 0.20.2` (an amd64 binary, under the same emulation) before
the directory was written to the `GITHUB_PATH` file. This did not run on a
hosted runner either.

### The pinned macOS `.dmg` layout wheels in Release preparation

The `sign` job in [`release.yml`](../.github/workflows/release.yml) runs on
`macos-26` (timeout `105` minutes to accommodate two sequential `notarytool`
submissions for `GitTurtle.app` and the `ULFO` `.dmg`). **Before** any signing
or notarization secret is exposed to a step environment, it creates an isolated
virtual environment under `$RUNNER_TEMP/dmgbuild-venv` (after asserting Python
`>= 3.11`) and installs two pure-Python MIT wheels (`36 kB` total, zero C
extensions, zero `.pth` startup hooks) pinned in
[`scripts/release/requirements-dmg.txt`](../scripts/release/requirements-dmg.txt):

- `ds-store==1.3.4` (MIT, `sha256:6d8ae662921846c96b03c244a92aab19a5b4fb3d9cada118fc83cace9250f049`)
- `mac-alias==2.2.4` (MIT, `sha256:c20f95f75d7f966dd8ea2f84c317d4ff4abee0db9cc8a13b454891c15aa04226`)

Both are installed via `pip install --isolated --disable-pip-version-check --no-cache-dir --require-hashes --only-binary=:all: --no-deps`
(no floating versions, no sdist build execution, no unpinned transitive
dependencies, no Homebrew fetch). [`scripts/release/build-dmg.py`](../scripts/release/build-dmg.py)
drives Apple's `/usr/bin/hdiutil`, `/usr/bin/ditto`, and `/usr/bin/SetFile`
directly, so the wrapper `dmgbuild` wheel itself is intentionally omitted.
[`quality.yml`](../.github/workflows/quality.yml) does not fetch these wheels
(its macOS release leg continues to package and verify the ad-hoc `.zip` only;
`HOSTED_UPLOAD_PLATFORMS` remains `{"linux"}`).

### Pinned Sparkle `2.10.1` and `minisign 2.0.1` downloads

- **`Rust release · macos-26`** in [`quality.yml`](../.github/workflows/quality.yml)
  fetches and SHA-256-verifies `Sparkle-2.10.1.tar.xz` (`16,346,336` B,
  `sha256:1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27`) via
  [`scripts/release/macos_bundle.py`](../scripts/release/macos_bundle.py)
  `fetch-sparkle` (and `build-macos` in [`release.yml`](../.github/workflows/release.yml)
  fetches and verifies the same pinned archive with `curl` + `shasum -a 256`) and
  exports `GITTURTLE_SPARKLE_ARCHIVE` before packaging.
  No Sparkle or Linux update-signing secrets are exposed to PRs or `quality.yml`.
- **Optional update-signing jobs in `release.yml`** (`sign_updates: true`, with
  `release_summary` hashed into `approval_sha256`) run in three separate
  protected environments isolated from `gitturtle-macos-signing`:
  - `sign-sparkle` (`environment: gitturtle-sparkle-signing`, `macos-26`, strictly
    after `sign` appends `build-info.json`): extracts `bin/sign_update` and
    `bin/BinaryDelta` from the pinned `Sparkle-2.10.1.tar.xz` archive, generates
    and verifies `.delta` patches before secret exposure, signs the final
    post-staple `.zip`, deltas, CSP-hardened HTML notes, and `appcast.xml`, and
    self-verifies without secrets in `workflow.py finish-sparkle-signing`.
  - `sign-linux-updates` (`environment: gitturtle-linux-signing`, `ubuntu-24.04`):
    downloads and SHA-256-verifies `minisign-2.0.1-linux.tar.gz` (`366,010` B,
    `sha256:a6e6f0eb5affcd13b730fcd04acc0537c9260ef03eee0b510af2c35255c4273d`),
    signs `linux.json` and both `.tar.gz` archives with `-S -H` (prehashed `ED`),
    and self-verifies without secrets in `workflow.py finish-linux-signing`.
  - `sign-apt` (`environment: gitturtle-apt-signing`, `ubuntu-24.04`): signs
    static Debian/Ubuntu APT repository metadata (`InRelease`, `Packages*`,
    `by-hash/{SHA256,SHA512}/*`, `_redirects.apt`) using an isolated OpenPGP
    signing subkey and self-verifies without secrets in
    `workflow.py finish-apt-signing`.
  - `assemble` re-verifies all update-feed and APT signatures against the final
    archives and hashes the feed files, deltas, and detached `.minisig` files
    into `SHA256SUMS` and `release-manifest.json` so SLSA provenance covers them.

### Source validation evidence

Validated September 15, 2026 on Linux x86_64 with Python 3.12.3, for the source
patch based on `076bb27ac1d94c84b5e4d5a8accff1195b15ff83`:

- The focused unittest command above passed **63 tests**. This includes skipped
  jobs, missing-start queue uncertainty, quoted and compound credential redaction
  including escaped and HTML-encoded Authorization headers in stdout/logs/build
  timing artifacts, historical exported-log replay, same-workflow duplicate
  detection, paths containing spaces, truncated HTTP
  responses, malformed Unicode, and child cleanup after output failure.
- Syntax parsing and all four help commands above passed. The test module also
  passed Python AST parsing.
- `actionlint -version` reported **1.7.12**; the exact linter command above passed.
- Bash syntax checks passed for all five multiline workflow commands.
- `python3 -B scripts/check-agent-guidance.py` passed its 25-file validation.
- `git diff --check` and local documentation link checks passed.

The existing controller suite was also run explicitly:

```sh
mkdir -p .local/ci-observability/tmp
TMPDIR="$PWD/.local/ci-observability/tmp" PYTHONDONTWRITEBYTECODE=1 \
  python3 -B -m unittest discover -s scripts/agent_loop -t scripts -p 'test_*.py'
```

The implementation sandbox run of **132 tests failed with 18 failures and 53
errors**: ancestor ownership and a controller Git-record destination outside the
writable checkout prevented protected-record and Git-fixture setup. That failure
is preserved in `.local/ci-observability/tooling-tests.log`. The controller
subsequently passed its guidance and tooling gates on candidate `1da53d7`, using
the proper private validation environment. No controller or permission controls
were changed. The integrated replay and redaction repairs passed the 63 helper
tests and workflow lint separately. Independent controller review remains paused
after two CLI provider failures; successful command gates do not establish task
acceptance. Interactive independent review and hosted C1 evidence are separate
requirements.

These are local source checks. Rust/native builds were not run for this CI helper
patch. The coordinator owns interactive candidate commits; the paused controller keeps
its original candidates and independent gate records.
Hosted C1 remains pending until candidate-bound observations exist.
Native, product-performance, package and vendor attestations are not required by
this tooling-only contract; controller-added requirements, if any, follow candidate
creation.

Implementation references: [GitHub workflow runs](https://docs.github.com/en/rest/actions/workflow-runs),
[jobs for a run attempt](https://docs.github.com/en/rest/actions/workflow-jobs#list-jobs-for-a-workflow-run-attempt),
and [Cargo build timings](https://doc.rust-lang.org/cargo/reference/timings.html).

## Bounded Rust dependency caching

Quality's [Rust setup action](../.github/actions/setup-rust/action.yml) owns native
setup and the lifetime of optional compilation caches. Each compilation job that
writes a cache, including the [Arch Linux container job](#arch-linux-container-job) in its
`container: archlinux` mode, calls its
`setup` phase before validation and its matching `finish` phase **after every
consumer of `target`**, including package construction and installation checks.
Finish may remove compiled outputs to bound a successful main cache. Keep future
binary/artifact consumers before that boundary. The Clippy jobs call `setup` only
(they restore their platform's debug entry and never save), and the archived
[test shards](#test-shards) do not call `setup-rust` at all, so each platform's
`rust-build-*` job stays its sole debug cache writer. Every build job always
produces the workspace nextest archive and runs doctests (except warm weekly
cache-seed runs), every test shard runs its slice of the archived workspace tests,
the Clippy job always runs strict all-target Clippy, and the separate release job
always runs locked optimized compilation, regardless of a cache hit.
Formatting has no compilation cache or native setup.

### Tool choice and compatible reuse

The action pins
[Swatinem/rust-cache 2.9.3](https://github.com/Swatinem/rust-cache/tree/d1527c8f67ef9af357290475d4af4b0fab8f12e0)
to `d1527c8f67ef9af357290475d4af4b0fab8f12e0`. Version 2.9.2 (`6323deb102c322ba6fcbdcafc7e3dddab59af2b6`) was inspected on
September 15, 2026, and the move to 2.9.3 on November 18, 2026: between the two
commits `src/workspace.ts` and `src/save.ts` are unchanged, `src/config.ts` differs
by one log level, and `src/cleanup.ts` awaits two nested target clean-ups and lets
the week-old sweep, which runs only after a partial match that this action discards,
pass every entry instead of stopping at the first. The upstream key hashes are
unchanged; this action's own files are hashed into the key, so the first `main` run
after the move seeds every lane cold.
Its Node 24 implementation uses the GitHub cache service and removes nondependency
outputs before saving. No sccache, paid runner, toolchain change or product profile
optimization is introduced. The established action disables Cargo incremental
artifacts (`CARGO_INCREMENTAL=0`); workspace optimization, debug information, LTO
and codegen settings remain those in `Cargo.toml`.

#### Vendored path packages

The pinned implementation's
[package selection](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/workspace.ts)
keeps outputs only for packages whose manifest lies outside the configured
workspace root, plus the declared members when `cache-workspace-crates` is true
([save.ts](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/save.ts)).
The vendored GPUI, AccessKit, and Mermaid patches (originally four, now ten
crates under `vendor/`) are neither: they sit beneath the root, are
excluded from the workspace and enter through `[patch.crates-io]`, so with the root
at `.` they were pruned on every save whatever that flag said. They then rebuilt on
every warm run and held the critical path: on the warm runs recorded in
[the vendor warm-reuse record](benchmarks/2026-09-26-ci-vendor-warm-reuse.md)
`gpui-component` alone compiled for 110-158 s of a 154-234 s test build.

The action therefore roots upstream at `crates -> ../target`. Cargo metadata run
from `crates/` still resolves the root workspace and the same `target`, but now
every registry, Git and `vendor/` package lies outside the root and keeps its
outputs, while the workspace members under `crates/` are still pruned.
`cache-workspace-crates` stays false: member sources are not part of the key and
change on ordinary pull requests, so their outputs would only cost space. The
finish helper cleans local path packages with Cargo's whole-package cleanup, except
those under `vendor/`, and never selects a vendored package for dependency
eviction; an oversized payload falls back to discarding the whole target as
before. The budget record reports `retained_vendor_packages` and
`retained_vendor_bytes`. This relies on the pinned upstream's selection rule and
its `cargo metadata` working directory; re-verify both before changing the
pinned commit. With the root at `crates/`, upstream no longer finds `Cargo.lock`
for its own lockfile hash; the local key below hashes the lockfile's bytes, so
compatibility is unchanged.

Kept outputs alone would still rebuild. Cargo treats a path package as dirty when
any source listed in its dep-info is newer than that dep-info, and checkout gives
every file the current time. Quality's six compilation jobs (`rust-build-macos`,
`rust-build-ubuntu`, `rust-build-arch`, `rust-clippy`, `rust-release-linux`, and
`rust-release-macos`) therefore pass the action's `vendor-reuse: true` input, and setup rewinds every tracked file under
`vendor/`, and each directory up to `vendor/` (a build script may watch a
directory), to one fixed time: Cargo's own deterministic registry timestamp,
2006-07-24. It runs in the prepare step, after the key is computed and before the
restore and any Cargo command, on hits and misses alike (a cold build has no
fingerprints to satisfy). This is safe only because every rewound file's bytes are
in the key and a non-exact restore is discarded, so a vendor change is always a
new key and a full rebuild, never a rewound source beside a stale output. It is
never applied to `crates/`, whose sources the key does not hash. A symlink or
other nonregular vendored entry refuses the step without rewinding anything; the
restore record then shows `vendor_mtimes: refused` and the vendored packages
rebuild. Paths under Cargo's home, such as the registry icon directory that
`gpui-component`'s build script watches, are skipped by Cargo's own staleness
check and need no rewinding.

Vendored reuse is Quality-only. The input defaults to false and the release
workflow keeps that default, so its vendored sources keep their checkout times:
any vendored output restored from a Quality-seeded entry is dirty, and Cargo
compiles the GPUI/Mermaid patches from the tagged checkout, as it did before
vendored outputs were cached. The restore record then shows
`vendor_mtimes: disabled`. The finish helper exempts vendored packages from
cleanup and eviction regardless of the input, because only Quality's pushes to
`main` register a save.

[Upstream key construction](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/config.ts)
separates OS/architecture, installed Rust compiler release/host/commit identities,
and Cargo/Rust/native compiler flags. The local compatibility prefix additionally
hashes:

- The selected output family: `debug` for tests/doctests and Clippy, `release` for
  optimized compilation and packaging. These never restore one another's payload.
  The earlier combined `debug-release` identity is not used by the split workflow.
- Actual bytes of all tracked Cargo manifests/lockfiles, toolchain files,
  `build.rs` files, root Cargo configuration (plus an untracked
  `.cargo/config` / `.cargo/config.toml` guard), the setup action and every tracked
  vendor file. Workspace member `version` fields in workspace manifests and
  path-only workspace `Cargo.lock` entries are normalized so release version
  bumps reuse dependency caches while vendored and registry crate versions
  remain strictly keyed. A vendor C/Rust source edit invalidates without needing a manifest
  edit. Ordinary application Rust source edits reuse compatible dependency caches.
- The platform's native inputs. On Ubuntu: `direct` mode hashes direct
  ABI-relevant compiler, linker, C runtime, and linked `-dev` packages
  (`UBUNTU_KEYED_PACKAGES` plus each package's exact-version `=` direct runtime
  dependency, avoiding unrelated recursive runtime packages like `python3.12`,
  `libicu74`, `libsqlite3-0`, and `libexpat1`), the file
  and version behind each build tool name on `PATH`, pkg-config's built-in path
  with the `.pc` files outside dpkg's directories, the `.pc` files of the
  directories a `PKG_CONFIG` variable names, any unsupplied pkg-config probes,
  and the top-level names of `/usr/local/include` and
  `/usr/local/lib` ([Ubuntu native key](#ubuntu-native-key)); the rest of the hosted image's
  inventory is not keyed. On macOS: the Xcode version, SDK version/build, selected
  Clang and OS `productVersion` major.minor (so patch-level runner image rollouts
  share the cache while Xcode/SDK/Clang/OS-minor changes invalidate). The
  Arch container keys its listed packages' pacman versions
  ([Arch cache](#arch-linux-container-job)). Each covers native ABI/SDK changes.
- The active compiler's full `rustc -vV` and the target triple it reports as
  `host` (each keyed job compiles for its host), and the build settings in the
  environment, by name and value ([flags identity](#flags-identity)). Because
  `CI_RUST_CACHE_KEY` is a strict superset of `Swatinem/rust-cache`'s
  environment hash (including `RUSTC_WORKSPACE_WRAPPER`,
  `CARGO_ENCODED_RUSTDOCFLAGS`, `RUSTC_FORCE_RUSTC_VERSION`, `LDFLAGS_*`, and
  `CARGO_{UNSTABLE,PATCH,SOURCE,ENV,REGISTRIES}_*`) while excluding
  `RUST_BACKTRACE`, both `Swatinem/rust-cache` steps pass
  `add-rust-environment-hash-key: false` so `release.yml` reuses `quality.yml`
  release caches. Payload accounting and selective eviction in `cache.py`
  support Cargo 1.100+ V2 `build/<pkg>/<hash>/{out,fingerprint,run}` layouts
  without truncating hyphenated crate names, with clean V1 fallback.

The raw manifest/lock digest is part of the compatibility prefix; unlike upstream's
broader fallback, this deliberately does not restore an older dependency graph.
Compiler/flags/platform/source mismatches cannot fall back to an incompatible
prefix. The full upstream key remains in the Actions cache log; local diagnostics
retain its setup prefix. Changing the versioned `gitturtle-rust-v2` prefix is a
reviewable way to isolate a cold experiment without deleting another job's cache.
Any edit to the setup action already changes the key because its files are hashed;
the prefix moved from `v1` to `v2` with vendored reuse so the two generations are
distinguishable in the cache list.

#### Flags identity

The flags identity hashes the name and value of every set, non-empty environment
variable that changes what rustc, a build script, a compiler or the `cc`, `cmake`
and `pkg-config` crates emit. The step prints the selected names on one line
(`Keyed flag variables: …`; `CARGO_INCREMENTAL` is always among them, as
`prepare` keys its effective value). A flag's value is never printed and never
kept: a value can hold a path or a token. The directories that a
`PKG_CONFIG_PATH` or `PKG_CONFIG_LIBDIR` variable names are not held back with
it. By the rule that lists them under the
[Ubuntu native key](#ubuntu-native-key), they are listed in the log, kept in
the record of the [comparison at finish](#identity-comparison-at-finish) and
printed again in a difference.

**Why the three crates' whole read set.** Cargo reruns a build script only for
the variables the script declared with `rerun-if-env-changed`. `ring` 0.17.14
archives with cc's metadata off, so nothing declares what cc reads for the
archiver, and the `cmake` crate declares nothing at all. For those the flags
identity is the only thing that keeps a restored object from being used under
another setting. The set is read from the sources of the locked `cc` 1.14.0,
`cmake` 0.1.58 and `pkg-config` 0.3.34. A test pins those three versions in
`Cargo.lock` to the reviewed list and fails, naming the functions to read again,
when one moves or a second version is locked.

- *Names looked up in four forms.* cc: `AR`, `ARFLAGS`, `CC`, `CFLAGS`,
  `CPPFLAGS`, `CXX`, `CXXFLAGS`, `CXXSTDLIB`, `CXXSTDLIB_STATIC`, `NVCC`,
  `RANLIB`, `RANLIBFLAGS`. cmake: `CMAKE`,
  `CMAKE_GENERATOR`, `CMAKE_PREFIX_PATH`, `CMAKE_TOOLCHAIN_FILE`, `EMCMAKE`,
  `EMMAKE`. pkg-config: `PKG_CONFIG`, `PKG_CONFIG_ALLOW_CROSS`,
  `PKG_CONFIG_LIBDIR`, `PKG_CONFIG_PATH`, `PKG_CONFIG_SYSROOT_DIR`. Each crate
  asks for `<VAR>_<target>`, `<VAR>_<target with underscores>`, `HOST_<VAR>` or
  `TARGET_<VAR>`, and `<VAR>`. The first two are keyed by the prefix `<VAR>_`;
  `<VAR>`, `HOST_<VAR>` and `TARGET_<VAR>` are keyed as exact names. No bare
  `HOST_` or `TARGET_` prefix is keyed: `HOSTNAME`, or a variable a runner sets
  under such a prefix, would split the key between images again.
- *Names read in one form.* cc: `CRATE_CC_NO_DEFAULTS`, `CROSS_COMPILE`,
  `SDKROOT`, the `MACOSX_`, `IPHONEOS_`, `TVOS_`, `WATCHOS_` and
  `XROS_DEPLOYMENT_TARGET` names, `WASI_SDK_PATH`, `WASI_SYSROOT`,
  `WASM_MUSL_SYSROOT`, `PAUTHTEST_SYSROOT`, `PAUTHTEST_RESOURCE_DIR`,
  `RUSTC_LINKER`, `CARGO_TRIM_PATHS_SCOPE`, `CARGO_TRIM_PATHS_REMAP`,
  `CARGO_CFG_SANITIZE`, the `CARGO_CFG_TARGET_` names `ABI`, `ARCH`, `ENV`,
  `FEATURE`, `OS` and `VENDOR`, and its own `CC_*` settings. pkg-config:
  `SYSROOT` and every other `PKG_CONFIG*` name. Every `CMAKE*` name is keyed as
  before.
- *Forms built around a caller's name.* The cmake crate's
  `DEP_<dependency>_ROOT`, and the pkg-config crate's `<LIBRARY>_NO_PKG_CONFIG`,
  `<LIBRARY>_STATIC` and `<LIBRARY>_DYNAMIC`.
- *What the compilers and the linker read themselves*, and nothing declares:
  `CPATH`, `C_INCLUDE_PATH`, `CPLUS_INCLUDE_PATH`, `LIBRARY_PATH`, and `LDFLAGS`.
- *rustc's and Cargo's settings.* `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS`,
  `RUSTDOCFLAGS`, `RUSTC`, `RUSTC_WRAPPER`, `RUSTC_BOOTSTRAP`,
  `CARGO_INCREMENTAL`, and any `CARGO_BUILD_*`, `CARGO_PROFILE_*` or
  `CARGO_TARGET_*` variable except `CARGO_TARGET_DIR`.

**Out, by decision.** What Cargo sets itself for every build script, so that the
job's value never reaches one: `TARGET`, `HOST`, `OUT_DIR`, `OPT_LEVEL`, `DEBUG`,
`PROFILE`, `NUM_JOBS`, `CARGO_MANIFEST_DIR`, `CARGO_MAKEFLAGS` and
`CARGO_PKG_NAME`. `PATH`, whose value changes from step to step: the Ubuntu
native key holds the file behind each build tool name instead. What cc reads for
MSVC targets alone. And the variables a build script declares itself, for which
Cargo reruns it: `AWS_LC_SYS_*`, bindgen's `LIBCLANG_PATH` and
`BINDGEN_EXTRA_CLANG_ARGS`, a name a script hands to cc's
`flags_from_environment`, and `SYSTEM_DEPS_*`, which the install step refuses
anyway. A name of that kind that has one of pkg-config's forms, such as
`AWS_LC_SYS_STATIC`, is keyed with the form: one name too many never makes a key
stale.

The tests hold real build-script outputs of a release build on aarch64 Linux
(`ring`, `freetype-sys` and `dav1d-sys` whole, and the declarations of
`aws-lc-sys`) under
[`scripts/ci/tests/fixtures/build-script-outputs`](../scripts/ci/tests/fixtures/build-script-outputs):
every `rerun-if-env-changed` name in them that cc or pkg-config reads for the
script changes the digest, and what is left out is exactly the scripts' own
declarations and Cargo's variables. `ring`'s output shows the gap the identity
closes: it declares the `CC` and `CFLAGS` forms and none of the archiver's.

#### Ubuntu native key

Since November 19, 2026 the Ubuntu lanes key the packages a build reads instead of
the hosted image's whole package inventory. The
[helper](../.github/actions/setup-rust/cache.py) takes one `dpkg-query` snapshot
after the action's install step (package, architecture, version, status,
Pre-Depends, Depends and Provides of every package; nothing queries dpkg a second
time) and hashes these parts.

- *Packages.* `name:arch=version` of the direct ABI-relevant compiler, linker, C runtime,
  and linked `-dev` packages (`UBUNTU_KEYED_PACKAGES`: the eleven `UBUNTU_BUILD_PACKAGES`
  roots — `build-essential clang pkg-config libfontconfig-dev libwayland-dev
  libxkbcommon-x11-dev libx11-xcb-dev libssl-dev libzstd-dev libvulkan-dev
  libdav1d-dev` — plus `binutils gcc g++ make pkgconf libc6 libc6-dev linux-libc-dev
  libfreetype-dev libx11-dev libxcb1-dev libxcb-xkb-dev libxkbcommon-dev`) together with
  each package's exact-version (`=`) direct runtime dependencies (`direct` mode: 49
  packages on the Ubuntu 24.04 ARM64 snapshot, avoiding recursive closures that pulled in
  unrelated runtime packages such as `python3.12`, `libicu74`, `libsqlite3-0`, and
  `libexpat1` and split caches across rolling x64/ARM64 runner images).
  apt's `cmake` is not one of them and the action does not install it (*No CMake
  from apt*, below).
  Direct dependencies of every keyed package are still validated against dpkg grammar
  and verified to have an installed (`ii `) provider; lockstep (`=`) dependencies must
  be installed (`ii `) on every matching architecture/provider. Only
  a package in dpkg state `ii ` counts as installed. The action's seven other
  packages (`UBUNTU_TOOL_PACKAGES`: `git openssh-client ca-certificates python3
  python3-pil desktop-file-utils xdg-utils`) are run by the checkout, the tests or
  the packaging checks and are never read into a cached dependency output: `git`
  is run only by `crates/app/build.rs`, a member whose output is never in an
  entry. A test compares both lists with the action's install line, so a package
  added to the action but to neither list fails.
- *Tools.* For each of `cc`, `c++`, `ar`, `ld`, `as`, `make`, `pkg-config`,
  `clang` and `cmake`: the real file the name resolves to on `PATH` and its
  `--version` output. Build scripts and the cc and cmake crates run six of them
  bare; gcc takes the linker and the assembler from `PATH` in its turn, and
  CMake's Makefile generator runs `make`. `cmake3`, the cmake crate's other
  name, is keyed as absent or by the same two values. A required name that does
  not resolve fails the step. `cmake` is the image's own: the action installs
  none, so this part is all that keys it, and an image with no CMake on `PATH`
  fails the step by name (`build tool cmake is not on PATH`).
- *pkg-config's view.* The built-in path (`pkg-config --variable pc_path
  pkg-config`) and, for each directory on it outside `/usr/lib` and `/usr/share`,
  the name of each `.pc` file with a digest of its content: a size would survive
  an edit of `Version: 1.2.3` to `1.2.4`. A clean image has none; a `.pc` under
  `/usr/local` would shadow a keyed library's. The real path decides which
  directories are dpkg's, by whole path components: a link from under `/usr/lib`
  to another place is listed, and `/usr/lib64` is not `/usr/lib`. A directory
  that is there and cannot be listed, like a file that cannot be read, is keyed
  and printed as unreadable with its errno, never as empty; only a directory
  that does not exist is empty.
- *The directories a `PKG_CONFIG` variable names.* Every directory in a set,
  non-empty `PKG_CONFIG_PATH` or `PKG_CONFIG_LIBDIR`, in any form the pkg-config
  crate maps to them (`<VAR>`, `HOST_<VAR>`, `TARGET_<VAR>` and the
  target-suffixed `<VAR>_…`), is listed under its variable's name by the same
  rule: each `.pc` file with a digest of its content, a directory that does not
  exist as empty, one that cannot be listed as unreadable. These directories
  are listed whether or not dpkg owns them. The lists are not one search
  order: `PKG_CONFIG_LIBDIR` replaces the built-in path while `pc_path` still
  prints it, and the pkg-config crate hands the tool only the first set form of
  each variable. The built-in path and each variable's directories are
  therefore keyed side by side, and no order between them is claimed. A set form of either variable, or
  of `PKG_CONFIG_SYSROOT_DIR`, also sends the key to the complete inventory
  (the fallback below), like an unsupplied name that resolves: a digest keys a
  `.pc` file's text, not the headers and libraries it leads to. The warning
  names the variable and never its value. `PKG_CONFIG_TOP_BUILD_DIR` only fills
  a variable of a `.pc` file and is keyed by value alone, in the
  [flags identity](#flags-identity), where the values of all of these are
  keyed too. With none of them set, which is every lane today, the mode, the
  printed lines and the digest's input are those of a key without this part.
- *Names no build package ships.* `aws-lc-sys` 0.45.0 asks pkg-config for
  `openssl`, `aws-lc`, `libcrypto` and `libcrypto-awslc` and links a system
  AWS-LC when one of them resolves to one. `libssl-dev` ships the first and the
  third. No build package ships `aws-lc` or `libcrypto-awslc`, and pkgconf
  answers a name it has no file for from any `.pc` whose `Provides:` names it,
  so the two could resolve on one image and not on the next, and Cargo would
  not rerun the build script. For each of them (`UBUNTU_UNSUPPLIED_PROBES`) the
  helper asks the selected pkg-config `--modversion <name>` and keys the
  answer: absent when the command exits with status 1, pkg-config's own answer
  for a name it cannot resolve, and the version when it succeeds; any other
  status fails the step. A name that resolves also sends the key to the complete inventory
  (the fallback below), because the closure is then not all a build reads.
- *The top level of `/usr/local`, as a tripwire.* gcc searches
  `/usr/local/include` before the system headers and the linker searches
  `/usr/local/lib`, and no dpkg package owns a file in either. The sorted
  entries at the top level of the two directories are keyed and printed: each
  name, with its size for a regular file, a trailing `/` for a directory and its
  target for a link; `missing` for a directory that does not exist and
  `unreadable <errno>` for one that cannot be listed. Nothing is opened and
  nothing below the top level is read. It is a tripwire for a changed image and
  not a content key: a header edited in place at the same size, or a file added
  below a subdirectory, does not change it.

Two images therefore share one entry only when all of these match and neither
falls back: the closure's versions, the file and version behind each tool,
pkg-config's view and its two answers, and the `/usr/local` listing. No hosted
run has shown yet that the two clouds' images agree on them.

**Why.** GitHub serves the `ubuntu-24.04` label from two clouds at once. In 64
retained job logs, image versions 20261111.370.1 and 20261116.376.1 report
"Cloud: Azure" and 20261111.127.1 and 20261116.133.1 report "Cloud: AWS". Each
cloud has its own image build and inventory, so with the inventory in the key one
commit computed two Ubuntu keys, and four during a weekly rollout. Of 47 Ubuntu
jobs that computed a key, 19 found no cache, and a miss costs a test shard about
28 minutes against about 13. The cache held three Ubuntu debug entries of 1.1 GB
each against the 10 GB limit for everything, and a fourth key had none. On all
four images the action's `apt-get` step printed identical lines, so the keys
differed only through packages the action does not install.

**Why a closure.** A build of the workspace's tests was traced with `strace`
(`cargo test --no-run` in an `ubuntu:24.04` arm64 container holding the action's
install list of November 18, 2026, which still named `cmake`). It read files of
75 packages. 71 lie in the closure, which held 195 of that container's 278
packages and, without apt's `cmake`, holds 160 of 271. The other four are `dash`
(`/bin/sh`), `git`, `libc-bin` (`/etc/ld.so.conf`) and `openssl` (`/usr/lib/ssl/cert.pem`). A
written list like [Arch's](#arch-linux-container-job) would silently lose
Ubuntu's version- and architecture-named toolchain packages, such as
`gcc-13-aarch64-linux-gnu` and `libstdc++-13-dev`; the closure reaches them, and
it keeps `linux-libc-dev`, whose headers `libc6-dev` includes. The tests'
[fixture](../scripts/ci/tests/fixtures/ubuntu-24.04-arm64-dpkg.tsv) is the
snapshot of such a container with today's install list, taken on November 19,
2026: the earlier one without `cmake`, `cmake-data`, `libarchive13t64`,
`libcurl4t64`, `libjsoncpp25`, `librhash0` and `libuv1t64`.

**What the narrower key gives up.** The image's other packages, over a thousand
(1,055 of the 1,252 on the AWS x64 image of the first hosted run): a
build script that found a library, header or tool the action does not install
would no longer change the key (the first precondition below). And the state
outside dpkg that the old key followed only by accident, because a new image
changed some package: `PATH` order, `/usr/local` and the alternatives. The tool
and pkg-config parts key that state directly for the build tools and for
pkg-config, and the `/usr/local` listing notices a changed image without keying
what the two directories hold. The hosted image carries a CMake under
`/usr/local` that is no dpkg package, and a version alone does not say which
binary `PATH` and the alternatives select.

**No CMake from apt.** The action installs no CMake, and `cmake` is not a build
package; the tool `cmake` stays a required keyed tool, by the file `PATH`
selects and the digest of its `--version` output. The install step used to fetch
19.2 MB on x64, 13.4 MB of it apt's `cmake` 3.28.3 and `cmake-data`, while in
every hosted log that prints the keyed tools (x64 on both clouds, and arm64) the
build selected the image's own `/usr/local/bin/cmake` 3.31.6, first on `PATH`:
apt's `/usr/bin/cmake` was installed and never run. From the evening of November
18, 2026 the runners' mirrors served at 30 to 600 kB/s and the step took up to
twelve minutes. The image's CMake is a Kitware release that the image build
installs under `/usr/local`; the published software lists for x64 and arm64 name
"CMake 3.31.6", and the image's toolset pins that version with a review date of
December 1, 2026
([research note](development/2026-11-19-ci-ubuntu-apt-step.md)). The AWS-hosted
image versions have no published list, so for them the selected CMake rests on
the hosted logs. Kitware's 3.31.6 binaries for both architectures load only the
C library's own libraries (`libdl`, `librt`, `libpthread`, `libm`, `libc` and
the loader, read from the release archives' dynamic sections), and `libc6` is
in the closure.

Nothing installs a CMake as a fallback or on a condition: the installed set, and
with it the keyed roots, would then depend on the image. An image without a CMake
fails the key step by name instead of building differently. `aws-lc-sys` 0.45.0
is the only locked crate that can run cmake, and it chooses its builder by
variables, features and the target, never by whether `cmake` exists, so the
tool's presence is no input of its own. A dpkg package named `cmake` in the
snapshot, on any architecture and in any state, sends the key to the complete
inventory (the fallback below): the closure no longer keys that package's
version, so an image or a step that brings apt's CMake back is never keyed by
the closure alone.

The rule gives up the 35 packages that were keyed only through apt's `cmake`:
`cmake` and `cmake-data` themselves, and what they depend on (among them
libarchive, libcurl with its TLS, Kerberos and LDAP libraries, libuv, jsoncpp,
rhash, `procps` and `libsystemd0`). The traced build read none of them. Seven left the
container with apt's `cmake`; the other 28 are still installed there and are now
outside the closure. The CMake that runs is keyed as before, by its real path
and its version output, with no package version behind it. The first hosted run
below predates this rule, and its counts include the packages keyed through apt's
`cmake`; the runs with the rule are under *Hosted runs without apt's CMake*.

**Fallback.** A build package that is not installed fails the step, as `pacman
-Q` does on Arch, whatever else is wrong with the snapshot: the build packages
are checked before any line is refused. Every other abnormality sends the key
to the complete inventory, never to a partial closure and never past a skipped
dependency: a snapshot line without six fields, a dependency or provided name
outside dpkg's grammar, a group of alternatives that nothing installed
satisfies, a package the closure reaches in another state than `ii ` (unpacked,
half installed, or removed with its configuration left), a dpkg package named
`cmake` in any state, a set `PKG_CONFIG_PATH`, `PKG_CONFIG_LIBDIR` or
`PKG_CONFIG_SYSROOT_DIR` in any keyed form, or an unsupplied pkg-config name
that resolves. The
fallback hashes every line's package,
architecture, version and status, and the step prints a `::warning::` that names
the first cause. The digest's input starts with the mode (`direct` or
`inventory`), so a fallback key can never equal a direct key. Failing there
would let an optional cache block a release, and skipping would be a stale key;
the fallback is one entry per image again, slower and never stale.

**Preconditions.** The width holds only while two things stay true.

1. Every locked dependency whose build script probes for a library, header or
   tool finds it in the build packages. The image holds over a thousand packages
   outside the closure, and a dependency added later could probe one of them
   without the install line changing. Today the users of `pkg-config`,
   `system-deps`, `cmake` and `bindgen` in `Cargo.lock` are `aws-lc-sys`,
   `dav1d-sys`, `freetype-sys`, `gpui-pre`, `gpui-pre-media`, `khronos-egl`,
   `system-deps`, `wayland-sys`, `x11` and `yeslogic-fontconfig-sys`. A test
   reads the lockfile and requires that set to equal the keys of a table, filled
   from each build script. A row gives the pkg-config names the script asks for
   on Linux, each with the build package that ships its `.pc` file or marked
   unsupplied, the build packages behind what it runs, and any command it runs
   that no build package ships, which must be a required keyed tool (`cmake`, for
   `aws-lc-sys`); or the reason it asks for nothing there. A new one fails the test
   until it is mapped, and the
   package it probes is added to the action's install list and to
   `UBUNTU_BUILD_PACKAGES` if it is new. The table is by name and version as
   `Cargo.lock` writes them (`aws-lc-sys 0.45.0`), one row for each locked
   version, so an update fails the test until its build script has been read
   again: `aws-lc` and `libcrypto-awslc` arrived with an update, unseen. The
   test also requires the names the table marks unsupplied to equal
   `UBUNTU_UNSUPPLIED_PROBES` exactly, so none is asked for without being keyed.
   The test has a limit: it sees a prober only through those four crates. A
   build script that runs a bare command, or that uses only the `cc` crate, is
   not in the set, and nothing checks what it reads. Nor are features in the
   lockfile: `x11` asks for one name for each of its features and its row gives
   the one its users turn on today, so a feature turned on later, which leaves
   the locked version as it is, is not seen either.
2. `dav1d-sys` links the system `libdav1d-dev`. Its build script can instead
   clone and build dav1d with git, meson and ninja, none of them keyed, when a
   `SYSTEM_DEPS_` variable asks for it. The action's install step refuses every
   such variable, and the key relies on that refusal. A test runs the step's
   script with such a variable set and requires it to stop before anything is
   installed.

The snapshot is also the state the build sees only while no job that uses the
action installs packages in its own steps. A test refuses `apt-get`, `apt`,
`dpkg -i` and the package helper (`apt_install.py`, see
[Package installation on Ubuntu](#package-installation-on-ubuntu)) in every such
job of `quality.yml` and `release.yml`. That test has a
limit too: it reads the workflows' text, so an installation inside a script a
step runs, or inside another action, is not seen.

**What the step prints**, so two hosted runs can be compared line by line: the
mode; `Keyed Ubuntu packages: <n> of <m> installed`; inside a collapsed group,
each keyed `name:arch=version` on its own line, sorted; for each tool its real
path, every match on `PATH` in order, a short digest of its whole version output
and that output's first line; the `pc_path` and the `.pc` files, those of a
`PKG_CONFIG` variable's directories with the variable's name; what pkg-config
answers for each unsupplied name (`Keyed pkg-config probe aws-lc: absent`, or
its version); the top level of the two `/usr/local` directories; and the native
digest. The lines are built from the hashed values themselves, with two things
shown and not hashed: a tool's other matches on `PATH` (the first is the one
run and keyed) and the count of installed packages. Of a tool's version output,
all of it hashed, the line shows the short digest and the first line. Every
value is printed with the characters outside printable ASCII escaped and with
the runner's older command spelling `##[` broken up (`#\x23[`), so no keyed
value can start a line of its own or form a workflow command.

The action's files are hashed into the key, so each change to the helper makes
every lane cold once.

**First hosted run.** Run `44457231193`, the change's own pull-request run on
November 19, 2026, computed the key in five Ubuntu jobs, each in the closure mode
with no warning. The four x64 jobs ran on both clouds, three on AWS (image
20261111.127.1) and one on Azure (20261111.370.1), and computed one native
digest: 197 packages keyed, of 1,252 installed on the AWS image and 1,248 on the
Azure one, `cmake` resolving to the image's own 3.31.6 under `/usr/local/bin`, no
`.pc` file outside dpkg's directories, both
unsupplied names absent, and the same entries at the top of `/usr/local/include`
and `/usr/local/lib`. With the inventory in the key those two images had computed
two keys from one commit. The arm64 release job (Azure, 20261111.182.1) keyed 195
of 1,254 packages and computed its own digest. Every lane missed in that run, as
the helper had changed.

**Hits across the clouds, and a later image release.** After `main`'s push run
`44466577349` had saved the new keys from AWS runners, three manually dispatched
runs on November 19, 2026 (`44472062033`, `44490423215` and `44501533068`)
restored them. Every x64 job on an image of the 20261111 release hit, on Azure
(20261111.370.1) and on AWS (20261111.127.1) alike: nine jobs of nine, one native
digest, the tests and the release job's package checks green. The images of the
20261116 release carry a newer C library (`libc6`, `libc6-dev` and `libc-dev-bin`
at 2.39-0ubuntu8.12 against 2.39-0ubuntu8.9). Its Azure build (20261116.376.1) and
its AWS build (20261116.133.1) computed one new digest between them, and the arm64
image 20261116.188.1 its own; each misses until a push to `main` has saved from
such an image. So a weekly rollout that moves a keyed package gives two keys while
it lasts, one per state of that package, where the inventory gave one per image
build.

**Hosted runs without apt's CMake.** Run `44508754249`, that change's own
pull-request run on November 19, 2026, computed the key in five Ubuntu jobs, each
in the closure mode with no warning. On x64 162 packages were keyed where 197
were: the three jobs on images of the 20261111 release, on both clouds, computed
one native digest, and the job on the AWS image of the 20261116 release another
that differs by the three C library lines. The arm64 job keyed 160 of 1,250
packages. The install fetched 5.7 MB on x64 and 5.5 MB on arm64 where it fetched
19.2 and 18.1 MB, 32 packages where 36 were (33 where 37 on arm64), and set up no
`cmake`. `main`'s push run on the merge, `44515423271`, saved the x64 debug and
release entries from images of the 20261111 release (an Azure runner and an AWS
runner) and the arm64 entry from 20261116.188.1. The manually dispatched run
`44567826647` then restored every key that had an entry: on x64 across the clouds
in both directions (Clippy on AWS and a test shard on Azure took the entry an
Azure runner had saved, the release job on Azure the one an AWS runner had saved),
and on arm64. Its other test shard drew the AWS image of the 20261116 release,
whose debug key nothing had saved, and missed. The mirrors were no faster in those
three runs: the AWS runners' mirror served the install at 20 to 130 kB/s, and the step
took 79 to 327 s there (six jobs) against 242 to 718 s in the three runs before
the change, 13 to 59 s on the Azure x64 runners and 24 to 26 s on arm64.

#### Identity comparison at finish

`prepare` computes the key once, at setup. Nothing used to check at the end of a
job that the machine was still the one that was keyed: a step that installed a
package or a tool between the two phases would have saved outputs built against
the later state under the earlier key, and only tests that read the workflows'
text forbid such steps. The finish phase therefore computes the identity again,
and a changed one refuses the save.

- *One function, twice.* `cache_identity` computes the five parts (`profile`,
  `source`, `native`, `toolchain`, `flags`), for the debug profile a sixth
  ([`tools`](#the-nextest-archive-in-the-debug-entry)), and the key with no side effect: it
  creates no directory, rewinds no timestamp, exports nothing and prints
  nothing. `prepare` calls it, exports the key, and keeps the parts, the native
  part's keyed lines and a digest of each flag's value in
  `gitturtle-cache-identity.json` under the runner's temporary directory. The
  finish phase's `Compare cache identity with setup` step calls it again, as
  the build account, with the profile, container and account that setup had.
- *The verdict.* The recomputed key is compared with the `CI_RUST_CACHE_KEY`
  the save step reads. What `prepare` kept only names a difference; it never
  decides. The same step also asks rustup for its list of toolchains again,
  because the save step hashes that list a second time and the helper's key
  does not hold it: see [the image's own Rust](#the-images-own-rust), "The
  list at finish".
- *Stable by construction.* The restore action exports `CARGO_INCREMENTAL=0`
  after `prepare` on the five lanes that set none (the Arch job sets it for the
  whole job), so the flags differed between the phases. `prepare` keys the
  variable's effective value and exports `CARGO_INCREMENTAL=0` itself when the
  job set none. No variable is exempted. No lane sets `CARGO_INCREMENTAL` to
  anything but 0. A lane that did would either keep its value through both
  phases and save as usual or, if the restore action's export replaced it,
  have its save refused, with the warning and a line that names the variable:
  slower, never stale. Whether a value exported through `GITHUB_ENV` replaces
  one set in a job's `env:` has not been verified.
- *Every event.* The step has no event, ref or repository condition: pull
  requests, manual runs and the release workflow's build job compare too, and
  save nothing. A pull request's own run thereby shows on each lane that the
  identity is stable between the phases before `main` depends on it.
- *What it prints.* Unchanged: one line, `Cache identity unchanged since setup:
  <key>`. Changed: one `::warning::` that names the parts that differ; for the
  native part the keyed lines that differ, setup's after `- ` and this phase's
  after `+ `; for the flags the names of the variables that differ, never a
  value. Every value is escaped as the key step's lines are. The verdict is
  written to the step's output before any line is printed, so the positive
  line appears only on a lane whose bound phase can read `unchanged`. A
  verdict that cannot be written prints no positive line and one `::warning::`
  with a fixed text instead, after the lines of a changed identity if there
  are any.
- *Never a failed job.* Validation has passed when the step runs. An
  exception, a missing `CI_RUST_CACHE_KEY`, a missing or unreadable record, an
  account that cannot be taken and a verdict that cannot be written each
  refuse the save, with a warning where one can be printed and exit status 0.
  None of them is read as unchanged.
- *The bound phase* refuses, with `save=false` and the fixed reason `cache
  identity changed or was not confirmed since setup`, unless the comparison's
  verdict is `unchanged`. The save step's condition is as it was.

A refused save is slower and never stale: the next run of that key finds no
entry, or the one an earlier run saved, and compiles what is missing. Nothing
built against one state is stored under the key of another.

**Acceptance.** This part ships only if the pull request's own hosted run
prints the positive line on all six lanes that save: Ubuntu debug, Ubuntu
release on x64 and on arm64, macOS debug, macOS release and Arch debug. The
hosted result follows. The tests build each lane's two environments
from the logs of hosted run `44457231193`, from the variables the runner printed
for the prepare step and for the finish phase's first step, and assume that the
runner's own process environment, which a log does not print, holds no flag
variable in either phase; the `Keyed flag variables` line shows that on a hosted
run.

**Hosted result.** The pull request's own run, `44508754249` on November 19,
2026, printed the positive line on all six lanes, each with the key its prepare
step had computed, and `Keyed flag variables: CARGO_INCREMENTAL` with no other
name in all ten Rust job logs read. In `main`'s push run on the merge,
`44515423271`, every lane was cold: the six lanes printed the positive line again,
the bound step after it reported `"save": true` in each, and the cache then listed
six entries under those keys. The manually dispatched run `44567826647` printed
the line on the same six lanes after restoring them (a dispatched run saves
nothing). No run has printed the warning, so the refusal itself has only its tests
behind it.

#### The image's own Rust

The pinned rust-cache appends a suffix of its own to the key this action hands it,
and hashes into it `rustc -vV` and the same output of every toolchain that
`rustup toolchain list --quiet` names (`getRustVersions` in its `src/config.ts`).
A hosted image ships a default Rust that no build here runs, beside the 1.99.0
that `rust-toolchain.toml` selects: 1.99.1 on older images, 1.100.0 on the newest
macOS and Ubuntu ones. In Quality run `44608780306` (November 19, 2026)
`Rust Clippy · macos-15` on image 20261118.0550.1 computed the same helper key
as the test shards on 20261104.0514.1 and another rust-cache suffix (`6129b690`
against `941ba66b`), and built cold.

**Rule.** In the setup phase, after the pinned toolchain is installed and before
the key is computed, the helper's `toolchains` phase uninstalls every listed
toolchain but the active one (`rustup toolchain uninstall`, one name a command)
and prints each name with the seconds. Then, on every job, the step fails by name
unless rustup lists the active toolchain and no other. A rustup command that
fails, does not answer within 120 s or cannot be started fails the step too, with
one `::error::` line that names the command and how it ended (for a failure, its
exit status and the last line rustup wrote, cut to 200 characters), never with a
traceback. The active toolchain must
be the one `rust-toolchain.toml` selects, so a `RUSTUP_TOOLCHAIN` that names
another fails the step before anything is uninstalled. A name is checked against
a pattern before it reaches a command line. The Arch container job uninstalls
nothing: its fresh `RUSTUP_HOME` holds only the toolchain the job installed, and
the check keeps that true. The helper's `toolchains` step still keeps `rustup` limited to the single
pinned toolchain installed via `rustup toolchain install --no-self-update`,
while both `Swatinem/rust-cache` steps pass `add-rust-environment-hash-key: false`
because `CI_RUST_CACHE_KEY` covers the complete compiler, lockfile, untracked
`.cargo/config*`, and environment flag superset without splitting `release.yml`
on `RUST_BACKTRACE`. The helper's own `toolchain` part still keys the active
compiler's whole `rustc -vV` and its host triple.

**What it gives up.** After the step the image's default is gone: a `rustc` or
`cargo` run outside the checkout, or one that names a toolchain (`rustc +stable`),
makes rustup download that toolchain again, and the list then holds two. With
rustup 1.29.3 in a local container each of the three began that download. No step
of `quality.yml` or `release.yml` after the setup phase runs a Rust tool outside
the checkout or names a toolchain, and the scripts they call run Cargo in the
repository root.

**The list at finish.** The save step is a second run of the pinned rust-cache,
which hashes the list again, while the helper's key holds only the active
compiler. A toolchain that came back between the phases would store the entry
under a suffix no setup phase computes, with the
[comparison](#identity-comparison-at-finish) printing its positive line. So the
comparison step asks rustup what the setup phase asked, with the same functions
and as the same account: the active toolchain must be the one
`rust-toolchain.toml` selects, and `rustup toolchain list --quiet` must hold it
alone. When it does not, the verdict is `changed`, the save is refused and one
`::warning::` names what rustup lists (`Rust toolchains changed since setup, so
this job saves no cache entry: …`), after the key's own warning when the key
changed too. A rustup that cannot be run, fails or does not answer within the
helper's 120 s a command gives the verdict `unconfirmed` and one warning with the
error's class. Neither is read as unchanged, and neither fails the job. The
finish phase only reads: it uninstalls nothing, so the cost of a toolchain that
came back is that job's save and never a wrong entry. The check first ran on
hosted runners in the pull request's own run (Quality run 44641714260), where
all six saving lanes printed the comparison's positive line, and again in
`main`'s run on the merge (44647613167), where the same six then saved. The two
warnings have only their tests behind them, and one local run of the check
against rustup 1.29.3 on a host that listed `stable` beside the pinned toolchain,
which gave `changed` and named both.

**Acceptance, met in the pull request's runs and in `main`'s.** In Quality runs
44635428693, 44641714260 and 44647613167 the step uninstalled the image's
`stable` toolchain on every hosted lane (27 jobs, within 0.4 s of the step's
start) and found the pinned toolchain alone in all 33 jobs, the six in the Arch
container among them, and the cache action's "Rust Versions" held 1.99.0 alone.
The twelve macOS jobs computed one suffix, `19727863`, on four image releases:
macos-15 20261104.0514.1 and 20261118.0550.1, which had computed two before,
and macos-26 20261102.0473.1 and 20261117.0516.1. The twelve Ubuntu x64 jobs
computed one, `fe7a48b2`, on four image releases of both clouds. Before these
runs the uninstall and the check had run only against rustup 1.29.3 in a local
container, on a `RUSTUP_HOME` that listed a default beside the pinned toolchain.
In `main`'s next run (44655082744) the debug entry saved on macos-15
20261118.0550.1 was restored on 20261104.0514.1 as well, the two images whose
own Rust differs.

#### Package installation on Ubuntu

On November 11, 2026 the hosted x64 runners could not resolve their cloud
mirror's name. `sudo apt-get update` spent 203 to 207 s on it, printed warnings
and exited 0, and `sudo apt-get install` then failed for 25 minutes, one lookup
every 20 s. A failed index was a warning, and nothing bounded either command but
the job's own limit of 45 or 60 minutes. With the rule below that case ends by
name. When no listed name resolves, the step fails at the lookup, before apt and
after at most 5 s a name. Otherwise one warning names the cloud mirror, and
`apt-get update` then succeeds through another mirror, exits 100 for an index it
could not fetch, or is ended by its 300 s deadline; in the last two cases
`install` does not run.

**Rule.** The action's install step, the `Image privacy` job and the package
transfer job install through
[`scripts/ci/apt_install.py`](../scripts/ci/apt_install.py). The last of them
names runtime packages only (the four libraries the executable links beside the
C and GCC runtime, and `desktop-file-utils` for the installer's two commands)
and has the shortest limit of a job that installs packages, 30 minutes, above
the 1,220 s the two deadlines below allow. A step's text keeps
the selection and the package names; the helper does the rest, each thing once:

1. *One selection.* `-o Dir::Etc::sourcelist=/etc/apt/sources.list.d/ubuntu.sources
   -o Dir::Etc::sourceparts=-` is written once in the step and handed to both apt
   commands, so `update` and `install` read the image's own, unmodified Ubuntu
   source file and no other. The helper accepts those two options and nothing
   else, and only package names after them. A missing file fails the step by
   name; it never falls back to every listed source. The image also lists
   `packages.microsoft.com` and other sources no build here uses, and with every
   source listed the stricter `update` below would fail whenever one of them is
   down.
2. *A bounded lookup.* The hosts are those apt reads on that runner: the URIs of
   the file's enabled paragraphs and, where one names a `mirror+file:` list (the
   x64 image), the mirrors of that list; the arm64 image names `ports.ubuntu.com`
   in the file itself. Every name must match a hostname pattern before any
   command runs, and a file that holds one outside it fails the step, an IPv6
   literal included. Each name is then one argument of `getent ahosts` under
   `timeout`, 5 s a name; the names, the bound and each answer are printed. When
   none resolves, the step fails and names them before apt runs. When some do
   not, one `::warning::` names those and the step goes on: the mirrors serve one
   signed archive, so a host is a matter of availability, not of trust.
3. *`apt-get update --error-on=any`*, which exits 100 for an index it could not
   fetch, where the plain command warns and exits 0.
4. *`apt-get install -y --no-install-recommends`* of the step's names.

**Deadlines.** Each of the two apt commands runs as
`sudo timeout --kill-after=10 <seconds> apt-get …`: 300 s for `update`, 900 s for
`install`. Both are constants of the helper. No option of its command line, no
input of the action and no environment variable sets one; a reproduction lowers
them through the helper's function arguments, which refuse a wider value.
`timeout` stands on the root side because apt runs as root: it sends TERM to apt
and its process group at the deadline and KILL 10 s later. When a deadline ends a
command the step fails, and below what apt had printed stands one line that
names the phase, the bound and the hosts with which of them had resolved.
Nothing is run again. In 110 hosted Ubuntu job logs of November 16 to 19, 2026,
`update`'s own fetch took 2 s at the median, 18 s at p95 and 49 s at most, and
`install`'s fetch 5 s at the median, 292 s at p95 and 640 s at most: that maximum
was 19.2 MB from a mirror serving about 30 kB/s, and with the 5.7 MB the step
fetches since apt's CMake left it the slowest was about 290 s.

**The hang the deadline answers.** In a disposable `ubuntu:24.04` container
(arm64, apt 2.8.3) with the hosted x64 image's apt settings (`Acquire::Retries
"1"`, 15 s timeouts) and its `mirror+file` layout, a first mirror whose name does
not resolve, or one that resolves and never answers (`192.0.2.1`), makes
`apt-get update` print its first index lines and then sleep. Every apt process
was asleep at 285 s, and `timeout 300` ended the command with status 124, for
the plain command and for `--error-on=any` alike. So the plain command the step
ran before this rule hangs the same way, and neither `--error-on=any` nor the
lookup ends it. With every host dead the command ends in 1 s, with status 0
plain and 100 with `--error-on=any`. The hang was reproduced in that container
and never seen on a hosted runner; "the first host does not resolve" is
therefore a warning and not a failure, and the deadline stands behind it.

**The step in that container.** The step's own script ran as an unprivileged
account with `sudo`, in one fresh container a case. The three failing cases ran
with the deadlines lowered to 30 s and 120 s through the helper's function
arguments; the healthy one kept 300 s and 900 s.

| Case | The step |
| --- | --- |
| Healthy | Exit 0 in under a minute: `update` 3 s, `install` of the step's 18 names 40 and 50 s in two runs. |
| Every host dead | Exit 1 in under a second, at the lookup and before apt: `none of the hosts /etc/apt/sources.list.d/ubuntu.sources names resolved within 5 s`, then the three names. |
| First dead, second alive | The warning that names the first, then at 30 s `apt-get update did not end within its 30 s deadline and was stopped; hosts: dead-mirror.invalid (did not resolve), ports.ubuntu.com (resolved)`; exit 1. |
| First silent, second alive | No warning: the address passes the hostname pattern and its lookup answers at once; the same line at 30 s with both hosts resolved; exit 1. |

After each of them `ps` listed no process of apt and none of the step's
`sudo timeout`. A root command
that ignores TERM was ended by KILL 10 s after its deadline: `sudo` then ends by
that signal, and the helper names the deadline. With the deadline on the
unprivileged side (`timeout … sudo …`) the same command stayed behind as a root
process.

**No package changes.** In 65 retained hosted logs whose step installed packages
(24 on Azure-hosted x64, 29 on AWS-hosted x64 and 12 on arm64) all 2,252 package
lines name an Ubuntu archive host (`azure.archive.ubuntu.com`,
`us-east-2.ec2.archive.ubuntu.com`, `archive.ubuntu.com` or `ports.ubuntu.com`),
so reading the Ubuntu source file alone takes no package away. No signature
check changes, no file under `/etc/apt` is written, no package is added or
removed, and the step still runs before the key is computed. The helper lives
outside the action's folder because every file in that folder is hashed into
every Rust cache key: the step's text changes the keys once, and a later
correction of the helper does not. Such a correction still runs every lane: the
[change routing](#conservative-change-routing) selects the full plan for a change
of the helper, as it does for the pinned tool installer, because the tooling lane
tests the helper and never runs it.

**Acceptance, met for healthy mirrors.** The helper ran in the 15 hosted Ubuntu
jobs of Quality runs 44635428693, 44641714260 and 44647613167, on both clouds
and on arm64. Each image's `Ubuntu native digest` line is unchanged by it:
`2432e09588b4` on the x64 20261111 images, `2371b93bc9b8` on 20261116.133.1,
`3de5484704a9` on arm64 20261116.188.1 and `e91b57fc1421` on arm64
20261111.182.1. The Azure image 20261116.376.1, which no job had drawn since the
digest's rules last changed, printed its AWS sibling's `2371b93bc9b8`, as the two
had agreed before. The lookup resolved every host in 0.0 to 0.2 s, `update`
ended in 4 to 20 s and `install` in 9 to 105 s, the longest on the AWS runners,
and no deadline was reached. The failure paths have still run only in the
container, which was arm64 with a living mirror that spoke HTTP: a name that
does not resolve, a dead or silent first mirror and a reached deadline have not
happened on a hosted runner since the helper exists.

### Trust, failure and storage bounds

Cargo cache storage is isolated under the fresh runner's temporary directory.
Only its `registry` and `git` subtrees and the workspace `target` are eligible;
Cargo binaries, configuration and credential files are excluded. Checkout keeps
`persist-credentials: false`, and existing Git configuration isolation and Linux
native prerequisites remain in place. No cache is a trusted release input; release
builds do not opt into [vendored reuse](#vendored-path-packages).

Setup always restores with saving disabled. Only the `finish` phase registers a
save, and only on a **`push` or weekly `schedule` on `FernandoX7/GitTurtle`'s
`main`**; PRs, fork PRs and manual runs are read-only consumers. On every event
so is `rust-clippy` (which has no `finish` phase), while the archived
[test shards](#test-shards) do not touch the Rust cache at all. Each debug entry
therefore has one writer, its platform's `rust-build-*` job, and each release
entry its `rust-release-*` job. A job saves only after its own earlier steps
succeeded, so a job whose compilation or doctests failed or was cancelled cannot
save. The save does not wait for the run's other jobs: on `main`, `rust-build-*`
saves when its archive build and doctests passed, even if a downstream test
shard, Clippy or a release build later fails. The entry holds dependency outputs
keyed by their inputs, not results, and the run as a whole still fails.
A main job's finish action checks for the existing exact key without downloading
again and registers upstream's normal post-job save only when its
[identity comparison](#identity-comparison-at-finish) said unchanged and its
payload budget passes. An existing exact entry is immutable and needs no duplicate save.

The restore action's `cache-hit` means exact match only. A miss, partial match,
service/extraction error or missing/failed action result discards the restored
`target`, registry and Git payload before Cargo runs. This also removes a partial
archive. Cargo downloads and builds from the locked inputs normally. Unexpected
lockfile mutation during cache metadata discovery is an error, never a cached
success. The action cannot skip a test command; compilation and test failures
retain their normal failing result, without blind retries.

Before registering a save,
[.github/actions/setup-rust/cache.py](../.github/actions/setup-rust/cache.py)
resolves locked all-feature metadata (matching the upstream save graph), then
accounts logical file bytes plus a conservative 4 KiB per directory/file entry,
counting hardlinked aliases separately. Every entry is checked, including source
trees excluded from the projected payload; symlinks, special files, traversal
errors, more than 250,000 entries or an expired accounting deadline refuse saving.
The verified logical payload limits are **7 GiB for `debug` and 3.5 GiB for
`release`**; the older combined mode uses their 10.5 GiB sum. The debug limit was
6 GiB until September 28, 2026, for the reason in the paragraph after next.
The limits were first sized from
the [second trusted-main seed](benchmarks/2026-09-15-ci.md#four-budget-timeouts)
(run 35036670099), whose projected payloads after local cleanup and source pruning
were about 5.9 GB (Linux debug), 3.9 GB (macOS debug), 3.1 GB (Linux release) and
2.8 GB (macOS release), including about 0.46 GB of retained downloads per lane,
and from local `zstd -3 --long=30` measurements of a CI-like payload of the same
workspace: roughly 6.3× for debug outputs, 5.0× for release outputs and 1.2× for
archives and index. Applied to those hosted sizes, one generation of four archives
is estimated at roughly 3.3 GB compressed (under 4 GB even if every retained
download compressed only 1.2×) against the repository's 10 GB cache quota, of
which 0.2 GB was in use by historical CodeQL entries. Keeping vendored outputs adds
roughly 0.33-0.36 GB of logical payload per debug lane and 0.14 GB per release lane
(local measurement of the rlib/rmeta files, Linux), about 0.25 GB compressed per
generation at the observed archive ratios; the Linux debug lane's headroom under
its original 6 GiB limit fell to roughly 0.2 GB. These are local
pre-registration measurements and compression estimates, not compressed archive
sizes or unconditional archive ceilings.

The first measured generation, from the `main` run for `1a9fc3e` (run 36431876305,
September 28, 2026), confirmed that headroom: the Linux debug lane retained 6.21 GB
of its 6.44 GB (6 GiB) limit, 0.33 GB of it vendored outputs, and evicted no
dependency. The four lanes retained 6.21 GB (Linux debug), 3.74 GB (macOS debug),
2.88 GB (Linux release) and 2.68 GB (macOS release), and the repository's cache
inventory listed their archives at 1.42 GB, 1.04 GB, 0.86 GB and 0.79 GB: 4.11 GB
per generation rather than the 3.3 GB estimate, because the Linux debug payload
compressed about 4.4× rather than 6.3×. With 0.23 GB left, the next growth in
dependencies would have evicted up to eight dependency groups before every Linux
debug save, so that lane's warm runs would recompile them without any failure to
show it. The debug limit therefore became 7 GiB (7.52 GB). At the observed ratio the
extra 1.07 GB of payload costs at most about 0.25 GB of archive, so one generation
stays under about 4.4 GB of the 10 GB quota; the macOS debug lane is far below
either limit. The helper is part of every lane's cache identity, so the first `main`
run after the change seeds all four lanes cold. The AArch64 Linux release leg added on
2026-11-15 saves an entry of its own from `main` pushes; its size has not been measured
against the quota.

The helper projects only the extracted registry package directories that pinned
[rust-cache registry cleanup](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/cleanup.ts)
removes. It preserves current `*-sys` source directories because native build
scripts can depend on their timestamps, and counts all Git databases and checkouts.
The [Cargo cache layout](https://doc.rust-lang.org/cargo/guide/cargo-home.html)
contains both downloadable archives and extracted sources. The helper previously
counted those removable copies against the compiled-output allowance. The first
trusted-main seed discarded every target and refused all four saves, but its
diagnostics did not measure the removable-source volume. The second seed measured
them (about 1.33 GB per lane) and supplied the payload sizes above, then failed
every lane by exhausting its budget. Both
[observed failures](benchmarks/2026-09-15-ci.md#four-cache-budget-refusals)
are retained separately from repair validation.

After removing local package outputs outside `vendor/` through `cargo clean --locked
--profile <profile> --package`, the helper may clean up to eight largest dependency package
groups. Packages are ranked by bytes attributed only from structured locations
relative to the target root: the artifact file directly under `deps`, or the whole
package directory directly under `build` or `.fingerprint`, keyed by the name
before its trailing hash and matched against the package name and its library-kind
target names (`lib`, `rlib`, `dylib`, `cdylib`, `staticlib` and `proc-macro`, the
pinned upstream save targets). Test, example, bench, binary and build-script target
names and path components above the target root never score, so a dependency test
named `debug` cannot claim a whole profile tree and each `build_script_build`
binary counts only for its own package. Eviction is a growth safety valve rather
than the primary fit mechanism: with this attribution the eight largest dependency
groups hold roughly 1.0 GB (debug) and 0.5 GB (release) on a local build of this
workspace. Two separate time bounds apply. A 90-second scheduling budget governs
starting cleanup work: another dependency eviction begins only while the remaining
budget covers the last observed cleanup duration plus twice the last measurement
duration, one measurement of headroom for scan variance (each Cargo command has a
30-second timeout). A separate 90-second allowance then bounds
source pruning, the verification scan, the optional whole-target fallback and its
scan, so an exhausted eviction loop no longer fails the fallback. A scan that
overruns either bound refuses saving. Both local and dependency cleanup select
Cargo's `dev` profile for a debug job and `release` for a release job; the older
combined mode visits both profiles within each selected package group. A job
that compiles with an explicit `--target` passes that triple to its finish phase
through the action's `target` input (the release jobs pass their matrix target,
validated as a plain triple in both the action and the helper); each selected
group is then cleaned once for the host layout (`target/<profile>`, build scripts
and procedural macros) and once more with `--target` for the triple layout
(`target/<triple>/<profile>`, the dependency artifacts). Package-scoped clean
otherwise defaults to `dev` and, without `--target`, touches only the host layout,
so the earlier release cleanups were no-ops for both reasons even when the command
succeeded. The triple appears only in Cargo arguments, never in diagnostics.
Cargo owns removal of fingerprints, libraries and generated native outputs together.
Extracted sources stay present through every Cargo command, then only the
projected source directories are removed. A new scan must equal the projection
before save registration. If the actual payload still exceeds its ceiling, the
entire target is discarded and a bounded downloads-only payload may be prepared.
If downloads alone exceed the limit, or accounting/cleanup fails, no save is
registered. It never deletes individual build-script `OUT_DIR` members while
keeping their fingerprint. Budget fallback may reduce warm reuse and must be
measured.

Pinned upstream post-save metadata discovery recreates the removed pure-Rust
sources, then its registry cleanup removes them again. The pinned Cargo fixture
covers that sequence and a real local archive round trip. Upstream catches
cleanup errors, so the verified pre-registration bound is **not a guarantee that
every saved archive stays under its profile limit**: a failed upstream cleanup may
retain recreated sources. Actual post-save archive sizes, post-save upstream
behavior, useful compiled payloads and warm reuse on each hosted platform/profile
remain unverified until a new trusted-main seed. No aggregate archive ceiling
follows from the four local logical limits; the 3.3 GB figure is a compression
estimate, not an observed size.

Upstream performs additional dependency/age cleanup in its post action. GitHub
also applies repository-wide
[cache limits and eviction](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#usage-limits-and-eviction-policy).
This patch does not change repository storage settings or delete caches through
the API. Old compatibility generations and retained historical CodeQL caches
share that quota. C1 must record
actual compressed cache sizes, eviction/miss rates and transfer cost; the local
baseline's full debug/release disk footprint is not the action's archive size.
Ordinary source-only PRs neither create new cache generations nor upload entries.
Do not add per-commit/per-run keys or job variants that continually evict useful
platform entries. If observed storage churn defeats reuse, adjust the retained
families/budgets in a reviewed change using those measurements.

### Cache observations and pending C1 evidence

`rust-cache-restore.json` uses the existing metrics schema and supplies exact-hit
state and a monotonic restore interval. Its documented boundary includes action
initialization, runner dispatch and recovery/cleanup; it is **not** isolated network
transfer time. `rust-cache-budget.json` records cleanup wall time, the payload
ceiling (also on failure), retained pre-registration accounting, removed-package
count, whole-target fallback and save eligibility. Snapshots before/after local
cleanup, each dependency cleanup, source pruning and target fallback separate
logical bytes and entry
overhead for target, registry sources (retained/removable), archives/index, and Git
databases/checkouts. They count library files, generated build-script output files
and fingerprint files, with their logical bytes. Evictions include bounded safe
package names/versions and metadata ordinals, never full package IDs or source URLs.
Fixed stage names and elapsed times separate metadata, profile-specific Cargo
cleanup, dependency selection, accounting, source pruning and projection
verification. Completed snapshots,
stage timings and safe package identities survive a later budget failure with a
fixed failure reason and failed-stage name. Each package attempt reports whether
its cleanup commands completed; only the snapshots establish the resulting byte
change. No Cargo output, package source URL or local path is copied into diagnostics.
Both records live in the existing three-day diagnostics
artifact. The summary displays explicit cache values, preserving unknown fields
as unavailable and `false`/zero as observations.

Upstream exposes no compressed-byte or save-duration action outputs. Those remain
`null` before the job ends. The completed Actions job's restore/save step intervals,
upstream cache-size log and cache inventory provide later evidence. When preparing
a report export, attach a measured cache value only to its observed step; identify
whether save time includes cleanup/compression/upload and whether bytes describe
the compressed archive. Do not substitute the helper's pre-registration limit for a
compressed size. Include the final post action in end-to-end job and merge timing.

Local tests exercise source/vendor/native/profile invalidation, isolated path
refusal, partial restore removal, bounded whole-package cleanup and truthful cache
summaries. The opt-in
[consumer fixture](../scripts/ci/tests/test_rust_cache_consumer.py) uses the workspace's
pinned Cargo with a disposable loopback sparse registry (pure-Rust and native
`*-sys` packages), a commit-pinned local Git dependency and generated build output.
It checks debug and release source recreation/pruning and local archive restoration, then proves
retained dependencies are `Fresh`, the local consumer recompiles, preserved native
source/output timestamps stay valid, and a fully evicted native package rebuilds
and links successfully. A separate local-crate recovery fixture covers both profiles
in the older combined mode. A vendored-reuse fixture builds an excluded `vendor/`
path package and a `crates/` member, shows that checkout times alone recompile the
kept vendored package, that after rewinding it stays `Fresh` while the cleaned
member recompiles, and that a vendored content change produces a new key. Run the optional Cargo fixtures explicitly with
`GITTURTLE_CACHE_CARGO_QA=1 python3 -B -m unittest discover -s scripts/ci/tests -p 'test_rust_cache*.py'`;
ordinary development-tooling jobs do not install a Rust toolchain just for these
fixtures. These checks establish source behavior, not a hosted cache hit, pinned
action archive execution or speed improvement. C1 still requires a reviewed main revision to seed trusted
entries, cold/warm PR/main samples on each platform, fork read-only behavior,
lock/toolchain/vendor/native invalidation, stale/corrupt cache refusal, post-save
cost, actual retained subset/eviction and all required tests executing on warm runs.
Manual branch repeats alone cannot establish a trusted-main warm cache.

### Phase 6 Run 3 hosted telemetry (PR #292, run 49075032453)

Hosted Quality run
[49075032453](https://github.com/FernandoX7/GitTurtle/actions/runs/49075032453)
on PR #292 exercised the Phase 6 modularized workspace (`crates/helper`,
`crates/ui`, `crates/diff-ui`), split `crates/app` test CGUs (`views_tests/`,
`github_view_tests/`, `motion_tests/`), `CARGO_PROFILE_TEST_CODEGEN_UNITS=128`,
`[profile.dev.package.gitturtle] opt-level = 1`, `arch-pkgs.tar` wrapping, and
`metrics.py` `Peak RSS MiB` collection cold against a newly restructured dependency
key, passing 100% across all platforms:

- **End-to-end baseline vs. cold Run 3:** Pre-overhaul warm `main`
  (`48600081447`) ran `33m45s` (`macos-15` shard `2/3` queued `1m58s` and shards
  ran `27m27s–30m56s`, or `27m30s–32m54s` from `Changes` completion including
  queue; `archlinux` `22m41s–23m52s`; `ubuntu-24.04` `19m49s–22m36s`). Cold-key
  Run 3 (`49075032453`) had **zero macOS 5-slot queueing** (`2s` queue): Wave 1
  peaked at `4/5` macOS slots during the first `87s` because `Development
  tooling · macos-15` ran alongside `rust-build-macos`, `rust-clippy ·
  macos-15`, and `rust-release · macos-26` on that CI/docs PR (pure-product runs
  use `3/5` in Wave 1), `rust-release · macos-26` finished before Wave 2
  started, and Wave 2 used `4/5` slots for the four `macos-15` test shards.
- **Build legs & peak RSS (cold key):** `Rust build · macos-15` `26m08s`
  (`test-build` `1508.71s`, `peak_rss` `3.56 GiB <= 7 GB`), `Rust build ·
  ubuntu-24.04` `20m47s` (`test-build` `1193.59s`, `8.19 GiB` RSS), `Rust build ·
  archlinux` `16m29s` (`test-build` `931.65s`, `8.20 GiB` RSS).
- **Ephemeral nextest archives & transfer:** `macos-15` `188.5 MiB` (`3s` upload /
  `15s` max download), `ubuntu-24.04` `260.4 MiB` (`3s` upload / `12s` max
  download), `archlinux` `294 MiB` including `arch-pkgs.tar` (`7s` upload /
  `33s` max download; `6s–33s` across shards 1..4: `28s`, `8s`, `33s`, `6s`).
- **Test shards (`1/4`..`4/4`):** `macos-15` `3m20s–6m12s` (`174.1s–331.5s`
  nextest harness, `450–457 MiB` RSS), `ubuntu-24.04` `4m29s–5m23s`
  (`235.1s–274.2s` harness, `436–724 MiB` RSS), `archlinux` `3m41s–4m19s`
  (`155.1s–219.7s` harness, `437–713 MiB` RSS).
- **Clippy & Linux `libdav1d` checks:** `Rust Clippy` ran off the critical path
  in Wave 1 (`macos-15` `7m39s` at `3.00 GiB` RSS, `ubuntu-24.04` `6m07s` at
  `4.45 GiB` RSS; `.rmeta` outputs preserved via `LIBRARY_SUFFIXES` in
  `cache.py`). `scripts/ci/libdav1d_elf.py` and
  `avif::tests::libdav1d_layouts_match_the_binding` passed on both Ubuntu and
  Arch.
- **Actions cache baseline:** The existing pre-overhaul `refs/heads/main`
  6-entry generation baseline (`debug-{macos,ubuntu,arch}` and
  `release-{macos,ubuntu-x64,ubuntu-arm64}`) occupies **`4.29 GiB`**
  (`4,388.75 MiB` for the 6 newest `refs/heads/main` entries;
  `4,388.54–4,391.99 MiB` across all 6-entry min..max combinations), comfortably
  under the `6.5 / 10 GiB` ceiling. PR run `49075032453` had `cache.hit = false`
  on all lanes and wrote no cache; pre-overhaul superseded `main` caches (`15`
  total entries / `10.59 GiB` observed via `gh cache list --limit 100`) are
  pruned post-merge via `gh cache delete`, and Phase 6 warm `main` cache
  sizes/timings remain pending the first `main` merge seed.

### Wave 2 hosted telemetry (PR #293, runs 49176305023 & 49180390454)

Wave 2 combined fail-closed macOS integration-test pruning
([`scripts/ci/nextest_targets.py`](../scripts/ci/nextest_targets.py) `--target-os
macos`, removing the vestigial `crates/app` `[lib]`), 19-crate workspace
modularization (extracting `crates/github-ui`, `crates/history-ui`,
`crates/preview-ui`, `crates/projects-ui`, `crates/recovery-ui`,
`crates/settings-ui`, `crates/updater-ui`, and `crates/worker` — reducing
`crates/app` LOC by `43.3%` — plus five additional split test CGU directories),
dev/test profile tuning (`18` workspace library crates at `-O0`, modularized
`gitturtle` at `-O1`, `CARGO_PROFILE_TEST_CODEGEN_UNITS=64`), macOS release
`-Wl,-exported_symbol,_main` + `-Wl,-dead_strip`, and the unified **CI Health
Dashboard** emitted to `$GITHUB_STEP_SUMMARY` by `Quality gate`
(`scripts/ci/changes.py gate` consuming scalar outputs from
`scripts/ci/metrics.py summary --github-output`).

Two full hosted cold-key runs on PR #293 passed 100% across all 5 runner classes
(`30/30` active checks green, `Image privacy` skipped, plus `Dependency
advisories` green in `27s`): run
[49176305023](https://github.com/FernandoX7/GitTurtle/actions/runs/49176305023)
(`b85042fc`) and run
[49180390454](https://github.com/FernandoX7/GitTurtle/actions/runs/49180390454)
(`c1576449`), compared against the seeded `main` baseline run
[49087128847](https://github.com/FernandoX7/GitTurtle/actions/runs/49087128847)
(`e1f26437`):

- **Linux build times & Peak RSS (cold key vs. `main`):**
  - `Rust build · ubuntu-24.04`: `11m37s` job (`652.0s` wall / `643.0s` compile,
    `6.19 GiB` Peak RSS) in run `49180390454` and `813.1s` wall (`5.77 GiB` RSS,
    `gitturtle` units `203.1s` vs `352.0s`) in run `49176305023`, down from
    `16m34s` job (`898.2s` wall, `8.24 GiB` RSS) on `main` (`-25%` to `-30%`
    Peak RSS, zero doctest recompiles, `4,109/4,109` tests passed across 4 shards).
  - `Rust build · archlinux`: `13m59s` job (`777.4s` wall / `771.0s` compile,
    `6.04 GiB` Peak RSS) in run `49180390454` and `801.7s` wall (`5.72 GiB` RSS,
    `gitturtle` units `183.1s` vs `363.2s`) in run `49176305023`, down from
    `17m24s` job (`958.6s` wall, `8.24 GiB` RSS) on `main` (`-27%` to `-31%`
    Peak RSS, zero doctest recompiles, `4,109/4,109` tests passed across 4 shards).
- **macOS build, `__eh_frame`, & 5-slot proof (cold key):**
  - `Rust build · macos-15`: `19m13s` job (`1,094.3s` wall / `1,081.0s` compile,
    `3.42 GiB` Peak RSS) in run `49180390454` and `1,052.3s` wall (`3.46 GiB` RSS,
    `non_test_app=[]` confirming Phase 1 pruning) in run `49176305023`, with
    **zero** Apple ld64 `__TEXT.__eh_frame` warnings (`12.07 MiB < 16 MiB`), zero
    doctest recompiles, and `3,716/3,716` tests passed across 4 shards (`4m14s–5m40s`).
  - Peak simultaneous macOS jobs remained `<= 4/5` (zero macOS slot queueing; all
    four Wave 2 shards started immediately after `rust-build-macos`).
- **Clippy & Release legs (cold key):**
  - `Rust Clippy` remained comfortably off the critical path in Wave 1: `macos-15`
    `8m03s` job (`446.2s` wall, `2.42 GiB` RSS in `49180390454`; `419.7s` /
    `2.48 GiB` in `49176305023` vs `9m30s` on `main`), `ubuntu-24.04` `6m23s` job
    (`324.2s` wall, `3.78 GiB` RSS in `49180390454`; `284.1s` / `3.23 GiB` in
    `49176305023`).
  - `Rust release`: `ubuntu-24.04` `9m10s` (vs `10m17s` `main`), `ubuntu-24.04-arm`
    `8m29s` (vs `10m03s` `main`), `macos-26` `11m32s` (`614.0s` wall, `3.19 GiB`
    RSS in `49180390454`; `457.2s` / `3.27 GiB` in `49176305023`). Local Apple
    Silicon `--release -p gitturtle` binary measured **`76.89 MiB`**
    (`80,620,448` B, `-6.98 MiB` under the `83.87 MiB` ceiling) with
    `-Wl,-exported_symbol,_main` and `-Wl,-dead_strip`.
- **Release-CD readiness audit (`release.yml`, `quality.yml`, `advisories.yml`, `website.yml`):**
  - `test_rust_cache.py` proves byte-identical `CI_RUST_CACHE_KEY` across
    `quality.yml` `rust-release-{linux,macos}` and `release.yml`
    `build-{linux,macos}` (`vendor-reuse: false` and release-only env vars do not
    alter the key).
  - `test_release_workflow.py` evaluates all 24 `release.yml` dispatch
    combinations (`linux`/`macos`/`linux,macos` × `ad-hoc`/`notarized` ×
    `sign_updates` × `publish`) plus upstream failure/cancel/unexpected-skip
    negative paths across `assemble`, `publish`, and `post-release-pr`.
  - `test_changes.py` and `test_release_post_pr.py` prove the exact 14-path
    `post-release-pr` allowlist (including `website/public/llms.txt` and
    `website/public/llms-full.txt` generated by `website/build_guides.py`)
    stages every modified file cleanly with zero drift and classifies as
    `product=false, tooling=true, website=true` (zero Rust rebuilds), and
    `test_changes.py` verifies every `seed-only == 'true'` guard across all 5
    cache-seed jobs in `quality.yml` and `setup-rust/action.yml` for both warm
    and cold Sunday `schedule` runs.
- **Ephemeral archives & 6-cache V2 footprint:**
  - Ephemeral `nextest-bundle-*` archives (run `49176305023`): macOS `297.88 MiB`,
    Ubuntu `435.17 MiB`, Arch `469.09 MiB` (larger than Phase 6 due to the 8
    newly extracted GPUI test binaries built at `-O0`).
  - Prior to merge, the pre-Wave-2 6-cache V2 `refs/heads/main` footprint was
    `4,507.40 MiB` (`4.40 GiB` of the `10.00 GiB` quota, keeping Clippy
    read-only against the debug caches with no 7th/8th cache family). PR #293
    runs intentionally missed cache (`cache-hit=false`) due to the 8 new
    workspace members and `CARGO_PROFILE_TEST_CODEGEN_UNITS=64`, and never wrote
    to `main` caches.

### Wave 2 seeded `main` and first warm PR telemetry (runs 49200156265 & 49206358119)

After PR #293 merged to `main` (`7be3661b`), the post-merge `main` Quality run
[49200156265](https://github.com/FernandoX7/GitTurtle/actions/runs/49200156265)
passed 100% (`29/29` active checks green, `Image privacy` skipped, `22m37s`
end-to-end on the cold Wave 2 key) and seeded the 6 fresh Wave 2 `refs/heads/main`
V2 caches; superseded pre-Wave-2 entries were pruned, leaving a clean 6-entry
footprint of **`4,494.70 MiB` (`4.39 GiB` / `10.00 GiB` quota)** verified via
`gh cache list --limit 100`:

| Cache entry (`refs/heads/main`) | Size |
| --- | --- |
| `debug-Darwin-arm64` | `666.80 MiB` |
| `release-Darwin-arm64` | `650.08 MiB` |
| `debug-ubuntu-Linux-x64` | `808.12 MiB` |
| `debug-archlinux-Linux-x64` | `807.68 MiB` |
| `release-Linux-x64` | `786.17 MiB` |
| `release-Linux-arm64` | `775.85 MiB` |
| **Total (6 entries)** | **`4,494.70 MiB` (`4.39 GiB`)** |

PR #294 (`cfe7b15f`, pure-product `crates/ui` + `crates/app` macOS display
preference test-isolation fix) then executed the first live **warm Wave 2** PR
Quality run
[49206358119](https://github.com/FernandoX7/GitTurtle/actions/runs/49206358119),
passing 100% (`26/26` active jobs green; `Development tooling`, `Website`, and
`Image privacy` skipped) in **`11m52s` (`712s`) end-to-end** — a **`64.8%`**
reduction (`-21m53s`) from the pre-overhaul warm `main` baseline (`33m45s`, run
`48600081447`) — with **`cache-hit=true` across all `8/8` Rust legs** and zero
cache writes (`gh cache list --limit 100` unchanged at `6` entries /
`4,494.70 MiB`):

| Lane | Cold Wave 2 seed (`main` `49200156265`) | Warm Wave 2 PR (`#294` `49206358119`) | Warm cache hit / restore | Warm Peak RSS |
| --- | --- | --- | --- | --- |
| `Rust build · macos-15` | `16m43s` job (`883.0s` wall / `872.0s` compile, `3.49 GiB` RSS) | **`5m44s` job** (`278.3s` wall / `266.0s` compile) | `hit=true` (`15.7s`) | `3.75 GiB` (`3,838.8 MiB`) |
| `Rust build · ubuntu-24.04` | `14m37s` job (`789.6s` wall / `782.0s` compile, `6.15 GiB` RSS) | **`5m14s` job** (`218.1s` wall / `213.0s` compile) | `hit=true` (`19.5s`) | `5.57 GiB` (`5,700.9 MiB`) |
| `Rust build · archlinux` | `16m00s` job (`878.6s` wall / `870.0s` compile, `6.26 GiB` RSS) | **`6m04s` job** (`282.6s` wall / `274.0s` compile) | `hit=true` (`17.1s`) | `5.58 GiB` (`5,716.2 MiB`) |
| `Rust Clippy · macos-15` | `7m58s` job (`440.7s` wall, `2.47 GiB` RSS) | **`3m58s` job** (`192.6s` wall) | `hit=true` (`12.4s`) | `2.57 GiB` (`2,632.0 MiB`) |
| `Rust Clippy · ubuntu-24.04` | `5m36s` job (`292.0s` wall, `3.22 GiB` RSS) | **`3m14s` job** (`124.9s` wall) | `hit=true` (`18.5s`) | `3.12 GiB` (`3,197.0 MiB`) |
| `Rust release · macos-26` | `16m50s` job (`803.9s` wall / `802.0s` compile, `3.26 GiB` RSS) | **`7m25s` job** (`337.9s` wall / `337.0s` compile) | `hit=true` (`18.1s`) | `2.90 GiB` (`2,969.6 MiB`) |
| `Rust release · ubuntu-24.04` | `11m59s` job (`618.7s` wall / `618.0s` compile, `6.40 GiB` RSS) | **`4m34s` job** (`199.9s` wall / `199.0s` compile) | `hit=true` (`14.7s`) | `3.61 GiB` (`3,701.3 MiB`) |
| `Rust release · ubuntu-24.04-arm` | `9m12s` job (`455.5s` wall / `455.0s` compile, `6.22 GiB` RSS) | **`5m06s` job** (`222.5s` wall / `222.0s` compile) | `hit=true` (`11.5s`) | `3.53 GiB` (`3,618.2 MiB`) |
| **End-to-end `Quality` wall** | **`22m37s`** (`1,357s`) | **`11m52s`** (`712s`) | `8/8` hits | Peak `5/5` macOS slots |

- **Shards, doctests, archives, & package transfer (warm PR run `49206358119`):**
  - Zero doctest recompiles across all three build legs (`macos-15` `11.7s`,
    `ubuntu-24.04` `3.0s`, `archlinux` `4.6s`), zero Apple `ld64`
    `__TEXT.__eh_frame` warnings on `macos-15`.
  - Archived test shards passed 100%: `macos-15` `3,718/3,718` (`3m37s–5m31s`),
    `ubuntu-24.04` `4,111/4,111` (`3m36s–4m56s`), `archlinux` `4,111/4,111`
    (`3m07s–4m00s`); all four `macos-15` shards started within `3–5s` of
    `rust-build-macos` completing (Wave 1 used `3/5` macOS slots; Wave 2 peaked
    at `5/5` slots with zero macOS runner queueing).
  - Ephemeral nextest bundles: macOS `297.88 MiB`, Ubuntu `435.77 MiB`, Arch
    `469.24 MiB` (matching seed run `49200156265`: `297.88 MiB`, `435.34 MiB`,
    `468.93 MiB`). `Package transfer` verified both Linux release artifacts
    (`ubuntu-24.04` `31s`, `ubuntu-24.04-arm` `36s`).
- **Post-merge warm `main` confirmation (run `49209310941` on `09699952`):**
  After PR #294 squash-merged to `main` (`09699952`), the post-merge `main`
  Quality run
  [49209310941](https://github.com/FernandoX7/GitTurtle/actions/runs/49209310941)
  passed 100% (`26/26` active jobs green; `Development tooling`, `Website`, and
  `Image privacy` skipped) in **`12m52s` (`772s`)** with **`8/8`
  `cache-hit=true`** (`rust-build-macos` `7m16s`, `rust-build-ubuntu` `4m43s`,
  `rust-build-arch` `4m22s`, `rust-release-macos` `8m10s`, `rust-release-linux`
  x64 `4m21s` / ARM64 `5m27s`). Exact cache hits skipped `finish` writes
  (`CI_RUST_CACHE_HIT=true`), keeping `gh cache list --limit 100` unchanged at
  **`6` entries / `4,494.70 MiB` (`4.39 GiB` / `10.00 GiB`)**.

## Security review and historical scanning

CodeQL was retired at the maintainer's request. The [retirement record](ci-codeql.md)
preserves the distinction between this scope change and measured CI optimization.
The [security reviewer](development/security-review.md) checks actual trust
boundaries before development acceptance; it does not publish per-finding PR
comments. Preserve historical scan measurements as historical observations.
