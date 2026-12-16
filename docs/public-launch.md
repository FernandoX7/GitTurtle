# Public launch checklist

The owner made the repository public on September 14, 2026, published the
first official Apple Silicon macOS binary release (`v0.1.4`) on December 9,
2026, and published the first unified macOS + Linux (`x86_64` & `aarch64`)
release (`v0.1.5`) on December 10, 2026. Separate AUR and Flathub store
submissions remain next steps. This record tracks source publication,
repository settings, completed release checks, and remaining desktop/store
requirements.

## Source publication and repository settings

- [x] Apply the owner-approved [MIT license](../LICENSE) to GitTurtle-owned code
  and all workspace manifests. Preserve [third-party terms](../THIRD_PARTY_NOTICES.md).
- [x] Prepare the README, contributor/support guidance, issue forms, PR template,
  and code of conduct. Issues are enabled. Existing `bug`, `enhancement`, and
  `question` labels distinguish defects, requests, and support; `documentation`,
  `accessibility`, `good first issue`, and `help wanted` cover focused follow-up.
- [x] Publish source through the owner's visibility change. The historical privacy
  findings below remain part of the record; publication does not erase earlier
  revisions or establish a new privacy audit. No history rewrite was requested
  or performed.
- [x] Record current [native validation](archive/2026-09/public-launch-validation.md) and genuine
  README screenshots. Actual desktop checks remain separate from clean builds,
  headless checks, virtual X11/Wayland sessions, and historical macOS results.
- [x] Configure repository description/topics, Dependabot alerts, full-commit
  pinning for Actions, and protection for `main`. Contributions require a pull
  request, resolved conversations, an up-to-date branch and the required
  `Quality gate` aggregate check (which replaced the earlier per-platform
  `Rust · macos-15` and `Rust · ubuntu-24.04` rules). Force pushes and branch
  deletion are disabled. No approving review is required while this is a solo
  project; the owner's administrator override remains available.
- [x] Enable [private vulnerability reporting](../SECURITY.md). The API reports it
  enabled, and the public Security page displays **Report a vulnerability**.
- [x] Require approval for **all external contributors**, enable secret scanning
  and push protection, and retain read-only Actions tokens with workflow PR
  approval disabled. These settings were verified after publication. See
  GitHub's [Actions settings](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository)
  and [security settings](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-security-and-analysis-settings-for-your-repository).
- [x] Use squash merges with the PR title/body, expose Update Branch and optional
  per-PR auto-merge, and delete merged contribution branches automatically.
  Keep documentation in the repository and disable the unused Wiki. Issues and
  support questions share the existing labels/forms; Discussions remain off.
- [x] Enable Dependabot security-update PRs on standard GitHub runners.
- [x] Retire CodeQL scanning and its dedicated merge rule at the maintainer's
  request on September 15, 2026. Default setup is off, the advanced workflow is
  disabled, and the [old ruleset](https://github.com/FernandoX7/GitTurtle/rules/23351839)
  is inactive. Historical results remain available. See the
  [retirement record](ci-codeql.md) and [security invariants](../scripts/dev/check_invariants.py).
- [x] Schedule weekly [Dependabot Actions updates](../.github/dependabot.yml),
  grouping minor/patch updates and limiting open version-update PRs to two.
  Cargo version upgrades remain reviewed maintenance because the matching GPUI
  stack and local vendor patches must be checked together; security-update PRs
  remain enabled. No dependency PR is automatically approved or merged.

No additional email alias, funding enrollment or visibility action is needed.
Use pull requests for future contributions and review their changes and checks
before merging; enabling auto-merge does not automatically merge every PR.
The owner retains administrator override for emergencies. The Quality workflow uses standard free public-repository runners
(`ubuntu-24.04`, `ubuntu-24.04-arm`, `macos-15`, and `macos-26`); earlier
private runs used the account's allowance. See
[GitHub Actions billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions).

The owner should select **Watch → Custom → Security alerts** on GitHub and check
their personal notification/email preferences so confidential reports reach
them. The connected token cannot inspect or change personal subscriptions;
repository-level private reporting is already enabled.

The owner's [GitHub Sponsors profile](https://github.com/sponsors/FernandoX7)
is live and verified, with one-time and monthly contributions. The
[funding configuration](../.github/FUNDING.yml) and README/support links use that
destination. GitHub's API recognizes the funding link after the configuration
reached the private default branch in `3c4fa51`. After publication, an anonymous
public-page check also found **Sponsor this project**, and the destination
offers one-time and monthly contributions; see the
[funding activation record](funding.md).

## Security review and CodeQL retirement

Current contributions enforce trust boundaries mechanically in [check_invariants.py](../scripts/dev/check_invariants.py) alongside manual security review.
The maintainer explicitly replaced CodeQL with an independent development-agent
review on September 15, 2026. This is a change in coverage, not evidence that AI
review detects every vulnerability. Quality, dependency review, secret scanning,
push protection and private reporting remain part of the process.

The [retirement record](ci-codeql.md) documents the exact GitHub changes and the
rollback procedure. Historical launch observations below describe the checks in
use at the time; they do not imply that CodeQL is currently enabled.

## Current release status (unified macOS + Linux `v0.1.5` live)

On **December 10, 2026**, GitTurtle published its first unified public **Apple Silicon macOS + Linux** binary release — **`v0.1.5`** (`3e5c0be4919864a9fa2f954968258ae2be8a0ec0`, build `6`, `release.yml` run `48607241832`) on [GitHub Releases (`Latest`)](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.5) and via [`FernandoX7/homebrew-tap`](https://github.com/FernandoX7/homebrew-tap) (`ac26e482`) — attaching CloakShell Developer ID–signed, dual-notarized macOS `.dmg` + `.zip` (`appcast.xml` + `notes/0.1.5.html`), minisign-signed Linux `x86_64` & `aarch64` `.tar.gz` bundles (`linux.json{,.minisig}`), direct Linux `amd64` & `arm64` `.deb` packages, CycloneDX 1.5 SBOM, and `29/29` Sigstore SLSA v1 provenance attestations, alongside live `gitturtle.com` feed deployment (`71a62d8b`) and live Pop!_OS 26.04 COSMIC Wayland `.tar.gz` + `.deb` post-publish smoke ([December 2026 validation log](validation/2026-12.md)). GitTurtle's initial public Apple Silicon macOS release (`v0.1.4`, build `5`, `cb04839e3fba`) shipped December 9, 2026. Separate AUR (`gitturtle-bin`) and Flathub submissions follow next.

Historical November 2026 readiness note: release-readiness work landed on `main` across PRs `#241`–`#249`, followed by Phase 5 auto-updater slices (`#266`–`#270`) and hosted release hardening (`#272`–`#276`).

Historical September 14, 2026 baseline note: the [draft preview notes](preview-release-notes.md), [refresh validation](benchmarks/2026-09-14-refresh-reliability.md), and [native investigation](benchmarks/2026-09-14-native-preview.md) record the initial source-preview verification (`417b5e8` / merge `483782d`); subsequent CI runs are recorded in [docs/ci.md](ci.md).

The [website](../website/README.md) lives separately in `website/public/` and
requires no native build or package-manager installation. It presents real app
screenshots, direct `v0.1.5` notarized macOS and signed Linux (`.deb` / `.tar.gz`)
downloads with checksum verification, signed macOS and Linux update feeds under
`website/public/updates/`, and source-build guidance. Its README records
screenshot provenance, automated static/visual QA checks, completed browser
checks, remaining checks, and the Cloudflare Pages deployment.

Website publication was separately approved and completed:

- [x] Publish the reviewed static assets to project `gitturtle` at
  [gitturtle.pages.dev](https://gitturtle.pages.dev) (initial September 14
  deployment `b39cf661`; latest recorded production deployments live in
  [website/README.md](../website/README.md#cloudflare-pages-deployment)).
- [x] Create the approved `gitturtle.com` custom-domain binding and its apex
  CNAME to `gitturtle.pages.dev`. This was the only DNS record added.
- [x] Confirm Cloudflare reports `gitturtle.com` active with verification and
  certificate validation active. Authoritative DNS, Cloudflare and Google DNS
  return its addresses. HTTPS at those addresses validates the domain certificate
  and serves the exact reviewed files. DNS propagation temporarily limited local
  browser verification, which used the Pages hostname. See the website QA record
  for this boundary.

The full [deployment record and procedure](../website/README.md#cloudflare-pages-deployment)
is maintained with the site, including remaining browser checks and rollback
instructions. Website publication does not clear or authorize a binary release.

## Before a public binary release

- [x] Resolve the target's `licenses/REVIEW_REQUIRED.md` entries and pass
  `scripts/collect-third-party-licenses.py --require-complete --target TARGET OUTPUT`.
  Local packages retain available notices and report unresolved attribution;
  they do not establish completed license clearance. See the
  [notice inventory and source requirements](../THIRD_PARTY_NOTICES.md).
  Linux strict collection passes since November 15, 2026: the
  [exact-source review](licenses/linux-notice-review.md) records the evidence
  and how the `mac` 0.1.1 and Rust `ufbx` wrapper notices were resolved. With
  GPUI Kit 0.10.0 / GPUI 0.3.12 (`objc2`), macOS strict collection passes as
  well (`KNOWN_GAPS` is empty on all declared targets). The pass
  is not a release: by the owner's decision of November 15, 2026, Quality uploads
  the verified Linux CI archive as a seven-day Actions artifact, which is a CI
  build (GitHub Releases is the release channel), and macOS archives stay held
  until macOS distribution and signing are decided (`HOSTED_UPLOAD_PLATFORMS` in
  `scripts/ci/packages.py`; [CI package downloads](ci-artifacts.md#license-boundary-and-availability)).
- [x] **Unified Apple Silicon macOS & Linux (`v0.1.5`):** Built and tested exact
  release source `3e5c0be4919864a9fa2f954968258ae2be8a0ec0` (`Quality`
  `48600081447`, `release.yml` `48607241832`), verified `31/31` live asset
  parity, `29/29` `SHA256SUMS` & Sigstore SLSA v1 attestations, complete
  license notices, dual Apple notarization, Sparkle EdDSA + Linux minisign
  feeds on `gitturtle.com`, Homebrew Cask update, and live Pop!_OS 26.04
  `.tar.gz` + `.deb` post-publish smoke ([December 2026 log](validation/2026-12.md)).
- [ ] Complete remaining physical desktop checks: physical Apple Silicon macOS
  `v0.1.5` `brew audit` / Sparkle `0.1.4 -> 0.1.5` check, Ubuntu 24.04 x86-64
  GNOME desktop pass, clean-Mac offline download/launch check, and live
  VoiceOver / Orca speech-synthesis passes (earlier macOS Apple Silicon native
  QA, custom `.dmg`, Sparkle updater, Pop!_OS 26.04 COSMIC Wayland, and Linux
  updater rehearsal passes are recorded in [validation/2026-12.md](validation/2026-12.md)).
  Do not describe an ad-hoc-signed local macOS bundle as notarized, or an
  unpublished AUR/Flathub listing as live.
- [x] Obtain separate owner approval to publish unified `v0.1.5` macOS + Linux
  binaries, signed Sparkle + Linux minisign feeds, Homebrew tap update, and
  live `gitturtle.com` deployment (separate AUR and Flathub submissions remain
  held for owner-driven follow-up).

## September 14, 2026 audit record

Baseline: `d904f2798659e37fd93837fc7739ebacf28921db`, before launch changes.
The bounded local scan covered **1,287 tracked files**, all **2,018 reachable
blobs across 130 commits**, and commit messages/author metadata. The blob limit
was 16 MiB; no reachable blob exceeded it. Patterns checked recognizable GitHub,
AWS, OpenAI/Anthropic, Slack and Google API token forms, private-key markers,
authenticated HTTP(S) URLs, and absolute home paths. No credentials matching
those token patterns were found. Private-key markers and authenticated URLs were
confirmed synthetic authentication/profile tests. The sole commit identity uses
a GitHub `noreply` address.

Three benchmark JSONs contained four personal home prefixes. Current copies of
`2026-09-08-macos-milestone-backend.json`, `2026-09-09-review-app.json`, and
`2026-09-09-review-backend.json` now replace only those prefixes with
`/Users/REDACTED`; metrics and all other bytes remain unchanged. Original blobs
remain in the named baseline/history. The vendored renderer's
`tests/quality_baseline.json` contains its upstream author's machine paths;
that published upstream baseline was retained unchanged. A fourth GitTurtle
JSON match was explanatory sanitization prose, not a personal path.

All **79 tracked historical images** in `docs/evidence` and `docs/screenshots`
(60 and 19 respectively) were inspected for metadata and OCRed with Tesseract
5.3.4. Metadata inspection found dimensions but no GPS, author, or comment tags.
OCR found no recognizable token/private-key/authenticated-URL patterns. All 14
flagged originals were also viewed: at least 11 display the maintainer's name,
seven show full or truncated home paths, and three Settings captures show a
GitHub `noreply` identity. Other email-like text was synthetic fixture data or
OCR error. Existing images were retained, including
`macos-milestone/before-settings.jpg`, `after-settings.jpg`, and
`after-ignore-review.jpg`, plus `consistency-milestone/before-settings.jpeg`.
Those disclosures were flagged before publication and remain in the published
history and evidence.

This is a pattern scan, metadata inspection, OCR, and selected visual review;
it is not proof that every secret or private detail is absent. Historical binary
images were scanned as bytes but not all separately OCRed at every revision;
unreachable Git objects, external artifacts, private services, and untracked files
were outside this publication scan. New launch screenshots have their own
fixture/build validation record.

**Update 2026-09-24:** the owner asked for the remaining personal details to be removed from the current tree. Every committed image outside `docs/evidence/themes/` (184 files) was viewed at full resolution by reviewers, because this host has no OCR. 99 regions in 38 images showed the maintainer's name, home paths, the GitHub noreply identity or an account-named branch folder, including the retained images listed above. They are now filled with the surrounding background, and each citing record carries a dated note. Two benchmark JSONs and the research PDF under `output/pdf/` replace only the name with `REDACTED`. No image showed a hostname, a `*.ts.net` name or any other email address. History was not rewritten: the originals remain in earlier commits until the owner authorizes a purge.

The existing Quality workflow uses `pull_request`, read-only `contents`
permission, a full-commit-pinned checkout with persisted credentials disabled,
hosted runners, and timeouts. It references no secrets and uses no
`pull_request_target` or privileged follow-up workflow. The launch change adds
strict default shell error handling and verifies installed license retention.
Initial settings inspection found Actions enabled, default token permissions set to
read, and PR approval by Actions disabled. All Actions were permitted and `main`
had no branch protection. These observations are settings checks, not an audit
of every external dependency.

The subsequent owner-authorized settings update added a description and six
relevant topics, enabled Dependabot alerts, required full SHA pins for Actions,
and protected `main` as described above. Read-back verified those settings. The
dependency graph was populated and Dependabot reported no alerts at the time;
this does not replace the bounded source/privacy review or prove the absence of
vulnerabilities. Issues and the existing form labels were already configured.

Hosted Actions runs were inspected after the initial settings audit.
[Run 34879397939](https://github.com/FernandoX7/GitTurtle/actions/runs/34879397939)
at `3c4fa51e950e7cf0744e4a3e722d4f3706e97fb6` failed immediately at
18:12:33 UTC on September 14, 2026, with zero jobs/check runs and no job log.
[Run 34871557009](https://github.com/FernandoX7/GitTurtle/actions/runs/34871557009)
at `4ad8e27352c1f33cecd145eac866ee5ff9c33e26` failed in the same way at
16:55:09 UTC. Neither run executed Rust checks or platform builds.

Local actionlint 1.7.12 identified an invalid `runner.temp` expression in the
job-level `env` mapping; GitHub's
[context availability table](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#context-availability)
confirms `runner` is unavailable there. The workflow now sets the same isolated
Git-config path through `GITHUB_ENV` in an initial runner step, before checkout.
The corrected workflow passes actionlint. The zero-job failures and invalid
expression establish a workflow validation problem; they provide no evidence
of a Rust failure or an account/billing restriction.

After the correction reached private `main` in `326fa0f`,
[run 34881050919](https://github.com/FernandoX7/GitTurtle/actions/runs/34881050919)
successfully created both macOS and Ubuntu jobs. Git isolation and checkout
passed on both; macOS also passed toolchain setup and formatting and entered
workspace tests. Ubuntu entered native dependency installation. The workflow
validation failure is resolved; a completed hosted pass remains to be verified.

The later macOS job in
[run 34881541215](https://github.com/FernandoX7/GitTurtle/actions/runs/34881541215)
reached the preview tests and exposed missing ImageIO dimension metadata for a
JPEG 2000 fixture. Commit `712d99e` adds bounded JP2/codestream dimension checks
before native decoding and preserves the pixel/orientation assertions. The full
local workspace tests and strict Clippy passed in Ubuntu 24.04 userspace; these
Linux checks do not exercise ImageIO. The hosted rerun is
[run 34883934089](https://github.com/FernandoX7/GitTurtle/actions/runs/34883934089).

The initial Python and JavaScript CodeQL results were reviewed using their full
source-to-sink traces. Thirty-two path findings concerned intentionally selected
local fixture/reference paths or per-user installation paths; each dismissal
records its specific trust-boundary reasoning in GitHub. Commit `79c5a13` also
hardens the three benchmark scripts: baseline arguments resolve to verified
commit OIDs with Git option parsing stopped, and the measured executable resolves
once before hashing and execution. Syntax checks, 18 disposable revision probes,
and a competing-PATH executable probe passed. No benchmark performance claim is
made by these checks. Local and remote CodeQL threat sources were enabled at
the time; the later retirement decision is recorded above.

The complete initial [CodeQL analysis](https://github.com/FernandoX7/GitTurtle/actions/runs/34883960956)
finished successfully for Actions, Python, JavaScript/TypeScript and Rust.
Its 291 findings were reviewed by source and sink. The intentional local-path,
fixture, structured-command and unused-toolkit flows have individual disposition
explanations in GitHub; a successful scanner job alone does not resolve alerts.
Inspection also found missing recovery-path validation before metadata traversal
(`3385807`) and predictable temporary paths in six upstream renderer tests
(`aee1879`). Regression checks cover malformed Git trees without changing
repository/outside-file state; renderer tests now use private temporary
directories. These findings did not demonstrate arbitrary production command
execution or writing. That historical scan included tooling and local inputs.

The macOS rerun at `712d99e` passed JP2 pixels but failed raw J2K decoding.
An independent [native probe](benchmarks/jpeg2000-macos15-20260914.json) on macOS
15.7.9 confirmed that both direct decoding and thumbnail creation reject the raw
fixture. Commit `49e8c40` tests that documented codec-dependent boundary using an
independent fixed-fixture capability probe: capable systems retain all pixel,
dimension and orientation assertions; others must report the exact unsupported
result. JP2 remains unconditional. This does not claim raw J2K rendering on
macOS 15 or replace the separate historical macOS 26 evidence.

After integration, local Ubuntu 24.04 userspace passed formatting, app checking,
the complete workspace tests and strict workspace Clippy. The new recovery
regression also passed after its lint-only adjustment. All 26 recovery tests,
eight upstream renderer CLI tests and the two edited renderer configuration
test bodies passed. The published vendor archive omits fixtures needed to
compile its complete library test suite, so those two configuration test bodies
were exercised in a disposable integration harness instead. Hosted reruns remain
separate evidence; no binary release or native GUI check is implied.
