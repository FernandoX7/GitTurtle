<p align="center">
  <img src="assets/app-icon.png" alt="GitTurtle's mint turtle app icon" width="112" height="112">
</p>

<h1 align="center">GitTurtle</h1>

<p align="center">
  <b>A fast, calm native Git client for macOS and Linux</b><br>
  <i>115 ms warm launch · 28 syntax languages · Native 3D GLB/CAD &amp; PDF diffs · Opt-in signed auto-updates · Zero Electron</i>
</p>

<p align="center">
  <a href="https://github.com/FernandoX7/GitTurtle/releases/latest"><img src="https://img.shields.io/github/v/release/FernandoX7/GitTurtle?label=release&amp;color=2EA043&amp;style=flat" alt="Latest release"></a>
  <a href="https://github.com/FernandoX7/GitTurtle/actions/workflows/quality.yml"><img src="https://github.com/FernandoX7/GitTurtle/actions/workflows/quality.yml/badge.svg" alt="Quality workflow status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3B82F6?style=flat" alt="License: MIT"></a>
  <a href="#platform-status"><img src="https://img.shields.io/badge/platforms-macOS%2012%2B%20%C2%B7%20Linux%20x86--64%20%2F%20ARM64-6366F1?style=flat" alt="Platforms: macOS 12+ · Linux x86-64 / ARM64"></a>
  <a href="https://gitturtle.com/"><img src="https://img.shields.io/badge/website-gitturtle.com-0D9488?style=flat" alt="Website: gitturtle.com"></a>
  <br>
  <a href="#architecture"><img src="https://img.shields.io/badge/Rust%201.100-GPUI-B7410E?style=flat&amp;logo=rust&amp;logoColor=white" alt="Stack: Rust 1.100 · GPUI"></a>
  <a href="#previews--28-languages"><img src="https://img.shields.io/badge/28%20Languages-3D%20GLB%20%C2%B7%20PDF-7C3AED?style=flat" alt="Previews: 28 Languages · 3D GLB · PDF"></a>
  <a href="#updates--security"><img src="https://img.shields.io/badge/Zero%20Telemetry-Signed%20Updates%20%C2%B7%20SLSA-0284C7?style=flat" alt="Privacy and updates: Zero Telemetry · Signed Updates · SLSA"></a>
  <a href="#measured"><img src="https://img.shields.io/badge/115%20ms%20Launch-5%20ms%20Diff-059669?style=flat" alt="Speed: 115 ms Launch · 5 ms Diff"></a>
</p>

<p align="center">
  <a href="https://gitturtle.com/">Website</a> ·
  <a href="#quick-install">Quick Install</a> ·
  <a href="#showcase">Showcase</a> ·
  <a href="#previews--28-languages">Previews &amp; 28 Languages</a> ·
  <a href="#measured">Speed</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#updates--security">Updates &amp; Security</a> ·
  <a href="#ecosystem-comparison">Ecosystem Comparison</a> ·
  <a href="docs/user-guide.md">Docs</a>
</p>

<p align="center">
  <img src="docs/screenshots/readme/history.png" alt="GitTurtle's History view: project list, branches, tags and stashes, commit graph, and selected commit's message and changed files" width="920">
</p>

<p align="center"><i>Captured natively on Linux at 2× display scale using a disposable demo repository.</i></p>

<table width="100%">
  <tr>
    <td align="center" width="25%"><b>115 ms</b><br><sub>Warm launch to window</sub></td>
    <td align="center" width="25%"><b>21 ms · 5 ms</b><br><sub>Commit files · history diff</sub></td>
    <td align="center" width="25%"><b>28 Languages + 3D/PDF</b><br><sub>Syntax, GLB/CAD, PDF &amp; images</sub></td>
    <td align="center" width="25%"><b>100% Native</b><br><sub>Rust 1.100.0 · GPUI · MIT</sub></td>
  </tr>
</table>

<p align="center"><sub>GitTurtle is an open source, native Rust Git client built on GPU-rendered GPUI for macOS and Linux (including live Omarchy and Pop!_OS COSMIC desktop integration) — with 28 syntax languages, interactive 3D GLB/CAD diffs, searchable PDF diffs, zero Electron, and zero telemetry. All timings above are <a href="#measured">measured release numbers</a> on real hardware.</sub></p>

---

## Quick Install

Install **`v0.1.5`** on Apple Silicon macOS or Linux (`x86_64` & `aarch64`). Checksum, Sigstore SLSA, Gatekeeper verification, and building from source live in [Verify & build from source](#get-started).

### macOS (Apple Silicon, macOS 12+) — Homebrew Cask *(Recommended)*

```sh
brew install --cask fernandox7/tap/gitturtle
```

<sub>Developer ID–signed and dual-notarized by Apple (<code>CloakShell LLC</code>, Team ID <code>MPVXFK9R85</code>), with opt-in signed <b>Sparkle 2.10.1</b> in-app updates (<code>auto_updates true</code> cooperates cleanly with <code>brew upgrade</code>). Direct downloads: <a href="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/GitTurtle-0.1.5-aarch64-apple-darwin-3e5c0be49198-notarized.dmg">.dmg installer</a> · <a href="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/GitTurtle-0.1.5-aarch64-apple-darwin-3e5c0be49198-notarized.zip">.zip archive</a> · <a href="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/SHA256SUMS">SHA256SUMS</a> · <a href="packaging/homebrew/README.md">Homebrew notes</a>.</sub>

### Ubuntu 24.04+ / Pop!_OS / Debian — OpenPGP-Signed APT Repository *(Recommended)*

```sh
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://gitturtle.com/apt/gitturtle-archive-keyring.asc \
  | sudo tee /etc/apt/keyrings/gitturtle-archive-keyring.asc >/dev/null
sudo chmod 0644 /etc/apt/keyrings/gitturtle-archive-keyring.asc
echo "b2a18996a7eb675bf7ed037dd1505031df9e83c331a2777ddb4244e71f2c6ed5  /etc/apt/keyrings/gitturtle-archive-keyring.asc" | sha256sum -c -
gpg --show-keys --with-fingerprint /etc/apt/keyrings/gitturtle-archive-keyring.asc

sudo tee /etc/apt/sources.list.d/gitturtle.sources >/dev/null <<'EOF'
Types: deb
URIs: https://gitturtle.com/apt
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/gitturtle-archive-keyring.asc
EOF
sudo apt update && sudo apt install gitturtle
```

<sub>Primary Ed25519 fingerprint: <code>8F5DB561E91B75E63D6A1A092433FBEB2C72681E</code> (2-year signing subkey <code>6485105630EFEE72625C463AACD60ECD4358AA77</code>). Future releases arrive via <code>sudo apt update &amp;&amp; sudo apt upgrade</code>. Prefer a standalone package? Direct <a href="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/GitTurtle-0.1.5-3e5c0be49198-linux-amd64.deb">.deb (amd64)</a> · <a href="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/GitTurtle-0.1.5-3e5c0be49198-linux-arm64.deb">.deb (arm64)</a> · <a href="https://gitturtle.com/install/ubuntu/#apt">Ubuntu &amp; Pop!_OS guide</a>.</sub>

### Arch / Omarchy / Any Linux — Minisign-Signed `.tar.gz` *(with In-App Auto-Updates)*

Download the signed archive for **[`x86_64`](https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/GitTurtle-0.1.5-3e5c0be49198-linux-x86_64-release.tar.gz)** or **[`aarch64`](https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/GitTurtle-0.1.5-3e5c0be49198-linux-aarch64-release.tar.gz)** ([`SHA256SUMS`](https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/SHA256SUMS)), then extract and run `install.py` as your regular user (zero `sudo`, installs to `~/.local/bin/gitturtle` with atomic rollback and signed in-app auto-updates):

```sh
ARCH="$(uname -m)"
tar -xzf "GitTurtle-0.1.5-3e5c0be49198-linux-${ARCH}-release.tar.gz"
python3 "GitTurtle-0.1.5-3e5c0be49198-linux-${ARCH}-release/install.py"
```

<sub>Dedicated AUR (<code>gitturtle-bin</code>) and Flathub listings are prepared in-repo and follow next.</sub>

---

## Showcase

<p align="center">
  <img src="docs/screenshots/readme/changes.png" alt="GitTurtle's Changes view: staged and unstaged files, diff with Stage hunk and Discard hunk buttons and per-line checkboxes, and commit composer" width="920">
</p>

<p align="center"><sub><b>Stage or discard down to the single line.</b> Inspect staged and unstaged changes in unified or split diff, toggle individual lines via checkboxes or <code>Space</code>, add a DCO <code>Signed-off-by</code> trailer, and use <b>Commit &amp; Push</b> — with independent saved commit drafts per worktree.</sub></p>

<table>
  <tr>
    <th width="50%">Interactive 3D GLB &amp; CAD Diff</th>
    <th width="50%">Native Multi-Page PDF Diff &amp; Search</th>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/screenshots/readme/3d-glb-compare.png" alt="Side-by-side interactive 3D GLB comparison in GitTurtle showing Before and After beacon hardware models with linked isometric cameras and axes" width="100%">
      <br><sub>Orbit, pan, zoom, wireframe, and linked cameras across <code>GLB 2.0</code> (textures, skins, morphs, animations), <code>STL</code>, <code>OBJ</code>, <code>FBX</code>, <code>3MF</code>, and finite <code>STEP/STP</code> — with shared camera scale and axis gizmos.</sub>
    </td>
    <td valign="top">
      <img src="docs/screenshots/readme/pdf-compare.png" alt="Side-by-side multi-page PDF comparison in GitTurtle with the Search PDF modal open showing 14 matches across 4 pages" width="100%">
      <br><sub>Compare multi-page PDFs with linked or independent pages, selectable page text, and off-thread <code>Search document…</code> jumping straight to matching pages (CoreGraphics/PDFKit on macOS; seccomp-confined <code>hayro</code> on Linux).</sub>
    </td>
  </tr>
  <tr>
    <th width="50%">Split Diff &amp; 28 Syntax Languages</th>
    <th width="50%">Deep History Search Filters</th>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/screenshots/readme/compare.png" alt="A split diff of a source file in GitTurtle with syntax highlighting" width="100%">
      <br><sub>Unified and aligned split diffs across 28 Tree-sitter languages, word-level intraline highlights, Patience/Myers/Histogram matching, soft-wrap in unified/source views, configurable tab width, and merge-parent comparisons.</sub>
    </td>
    <td valign="top">
      <img src="docs/screenshots/readme/history-filters.png" alt="GitTurtle's History view with the collapsible search filter bar expanded" width="100%">
      <br><sub>Bounded history (<b>5,000 rows</b> or <b>64 MiB</b> per window) with collapsible filter chips for changed code (<code>-S</code>/<code>-G</code>), author, path, dates, regex, first-parent, and non-merge commits — plus <code>Shift+Click</code> commit-range compare.</sub>
    </td>
  </tr>
  <tr>
    <th width="50%">File History &amp; Line Blame</th>
    <th width="50%">Native GitHub PR Review</th>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/screenshots/readme/file-history.png" alt="The rename-following history of one file in GitTurtle" width="100%">
      <br><sub>Follow any file across renames along first-parent history, inspect committed or working-tree Blame, and trace the full revision lineage of any single line.</sub>
    </td>
    <td valign="top">
      <img src="docs/screenshots/readme/github-review.png" alt="GitTurtle's native GitHub pull request review panel showing changed files and an inline diff" width="100%">
      <br><sub>Browse PRs, review diffs, comment on lines or ranges, resolve threads, toggle draft/ready, and merge (merge/squash/rebase) — with durable local drafts and OS keyring auth.</sub>
    </td>
  </tr>
  <tr>
    <th width="50%">Visual Image &amp; Synced GIF Wipe</th>
    <th width="50%">Native Markdown &amp; Mermaid Diagrams</th>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/screenshots/readme/image-compare.png" alt="Side-by-side image comparison in GitTurtle with linked zoom" width="100%">
      <br><sub>Side-by-side, Overlay, and draggable Wipe with linked zoom/pan across PNG, JPEG, WebP, SVG, BMP, TIFF, ICO, AVIF, JPEG 2000, and macOS HEIC — plus synchronized animated GIF playback.</sub>
    </td>
    <td valign="top">
      <img src="docs/screenshots/readme/markdown.png" alt="A Markdown file rendered natively in GitTurtle with a Mermaid diagram and table" width="100%">
      <br><sub>CommonMark/GFM Markdown rendered natively off the UI thread with inline static Mermaid diagrams, tables, and captured-revision local images — zero webview, zero scripts.</sub>
    </td>
  </tr>
  <tr>
    <th width="50%">Structured CSV/TSV Tables &amp; Formatted Data</th>
    <th width="50%">Command Palette &amp; Quick Open</th>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/screenshots/readme/structured-data.png" alt="GitTurtle's native CSV Table view showing 26 rows and 7 columns of structured hardware telemetry beside Diff, Split, Before, and After tabs" width="100%">
      <br><sub>Inspect <code>.csv</code>/<code>.tsv</code> files in a bounded <b>Table</b> grid and <code>.json</code>/<code>.toml</code>/<code>.yaml</code> in a <b>Formatted</b> projection alongside exact source tabs.</sub>
    </td>
    <td valign="top">
      <img src="docs/screenshots/readme/command-palette.png" alt="GitTurtle's command palette filtering commands" width="100%">
      <br><sub>Press <b>⌘⇧P</b> / <b>Ctrl+Shift+P</b> for any action (including user-configured no-shell custom commands) or <b>⌘P</b> / <b>Ctrl+P</b> to jump straight to any tracked file in the current worktree or a pinned revision — while keeping <b>up to eight repository and worktree tabs</b> open.</sub>
    </td>
  </tr>
  <tr>
    <th width="50%">Searchable Shortcuts &amp; Native Accessibility</th>
    <th width="50%">20 Built-in Themes &amp; Live Theme Editor</th>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/screenshots/readme/keyboard-shortcuts.png" alt="GitTurtle's searchable Keyboard Shortcuts view" width="100%">
      <br><sub>Searchable shortcuts dialog, native macOS menu bar &amp; Dock menu, Linux <b>F10</b> menu, AccessKit semantics, Reduce Motion, and Increase Contrast (<a href="docs/command-palette.md">guide</a>).</sub>
    </td>
    <td valign="top">
      <img src="docs/screenshots/readme/theme-editor.png" alt="GitTurtle's custom theme editor with live readability feedback" width="100%">
      <br><sub>Pick from <b>twenty built-in</b> light and dark palettes or craft <b>up to 32 themes</b> with live OKLab/WCAG readability warnings and shareable JSON export/import.</sub>
    </td>
  </tr>
</table>

<a id="themes"></a>
<a id="first-class-omarchy-support"></a>
### First-Class Omarchy & COSMIC Desktop Craft

GitTurtle treats Linux desktops as first-class citizens — matching [Omarchy](https://omarchy.org/) and Pop!_OS COSMIC out of the box with zero patches or templates:

<p align="center">
  <img src="docs/screenshots/readme/omarchy-desktop.png" alt="GitTurtle tiled beside a terminal on an Omarchy desktop in Tokyo Night, Catppuccin Latte and Gruvbox" width="920">
</p>

<table>
  <tr>
    <th width="50%">Twenty Built-in Light &amp; Dark Palettes</th>
    <th width="50%">Live Omarchy 3.x / 4.x Theme &amp; Font Sync</th>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/screenshots/readme/themes-builtin.png" alt="GitTurtle in eight of its built-in themes, four dark and four light" width="100%">
      <br><sub>Follows macOS appearance &amp; system accent color, or freedesktop/COSMIC XDG portal dark mode, desktop accent color, text scaling, and font antialiasing on Linux.</sub>
    </td>
    <td valign="top">
      <img src="docs/screenshots/readme/omarchy-themes.png" alt="GitTurtle following 23 of Omarchy's stock themes" width="100%">
      <br><sub>Follows <code>omarchy theme set</code> and <code>omarchy font set</code> live, supports <code>Super+C/V/X/A</code>, Linux <code>PRIMARY</code> middle-click paste, <code>460 × 480</code> Hyprland splits, and single-instance <code>gitturtle /path</code> tab handoff.</sub>
    </td>
  </tr>
</table>

Add a global Hyprland launch-or-focus binding to `~/.config/hypr/bindings.lua`:

```lua
o.bind("SUPER + CTRL + G", "GitTurtle", { launch = "gitturtle", focus = "com.gitturtle.GitTurtle" })
```

---

## Previews & 28 Languages

Expand any drawer below for the complete language list, Git workflow coverage, or theme and accessibility specifications.

<details>
<summary><b>Explore all 28 syntax-highlighted languages &amp; rich file previews</b></summary>

- **28 Tree-sitter syntax grammars:** `Rust`, `TypeScript`, `TSX`, `JavaScript/JSX`, `JSON/JSONC`, `CSS`, `Markdown`, `YAML`, `TOML`, `HTML`, `Python`, `Go`, `Shell/Bash`, `C`, `C++`, `Java`, `Ruby`, `PHP`, `Kotlin`, `Scala`, `SQL`, `Lua`, `Zig`, `Elixir`, `Make`, `Svelte`, `Astro`, and `Diff`. Diff views keep font ligatures off so `->`, `!=`, and `--` remain unambiguous.
- **Interactive 3D & CAD:**
  - **`GLB 2.0`:** Embedded PNG/JPEG textures, vertex colors, unlit and simplified base-color PBR inspection, skins, morph targets, node/morph animation with synced playback & scrubbing, and bounded `EXT_meshopt_compression`.
  - **`STL` (ASCII/binary), `OBJ`, `FBX`, `3MF`, and finite `STEP/STP`:** Retained native meshes with orbit, pan, zoom, Fit/Reset, orthographic presets, wireframe, orientation axes, and linked or independent Before/After cameras.
- **Native PDF (`%PDF-`):** On-demand page rendering, linked/independent Before & After page counters, `Read page text` selectable extraction, and bounded multi-page `Search document…` (scans up to 256 pages, cancellable, jumping straight to matching pages). Uses CoreGraphics/PDFKit on macOS and a seccomp-confined `hayro` helper on Linux.
- **Images & synced animated GIFs:** Side-by-side, Overlay, and draggable Wipe with linked zoom and pan across `PNG`, `JPEG`, `WebP`, static self-contained `SVG`, `BMP`, `TIFF`, `ICO`, `AVIF`, `JPEG 2000` (`JP2`/`J2K`), and macOS `HEIC/HEIF` — plus synchronized Play/Pause and frame-step animated `GIF` comparisons that respect Reduce Motion.
- **Documents, structured data & verified Git LFS:** Native rendered CommonMark/GFM **Markdown** with inline static **Mermaid** diagrams and captured-revision local images, bounded **CSV/TSV Table** (up to 10,000 rows / 128 columns), **Formatted JSON/TOML/YAML**, strict `UTF-16` decoding, container/archive/audio/video/font metadata, and verified local **Git LFS** previews (SHA-256 + size checked up to 32 MiB; missing objects remain pointers until an explicit reviewed download).

See the complete [file preview format matrix](docs/file-previews.md) and [interactive 3D/CAD contract](docs/interactive-3d.md).

</details>

<details>
<summary><b>Explore everyday &amp; advanced Git workflows</b></summary>

- **Staging, discard & diffs:** Unified and aligned split diffs, file/hunk/per-line staging and unstaging (checkboxes or `Space`), reviewed file/hunk discard, DCO `Signed-off-by`, **Commit & Push**, and per-worktree commit drafts.
- **History, ranges & search:** Incremental 500-commit paging bounded to **5,000 rows** or **64 MiB**, `Shift+Click` / `Shift+Up/Down` commit-range compare, collapsible search filters (`-S`/`-G`, author, path, dates, regex, first-parent, non-merge), jump to `HEAD` or any ref, rename-following File History, committed & working-tree Blame with line history, Quick Open (`⌘P` / `Ctrl+P`), optional nested Project List sidebar, and **up to eight repository and worktree tabs** in saved workspaces.
- **Interactive rebase, bisect & conflicts:** Drag-to-reorder linear [interactive rebase](docs/interactive-rebase.md) (up to 100 commits: Pick, Reword, Edit, Squash, Fixup, Drop) with exact-lease rewritten-series review, contextual Git bisect banner, and 3-way syntax-highlighted [conflict blocks](docs/conflict-blocks.md) with durable recovery drafts.
- **Branches, worktrees, recovery & submodules:** Branch search/create/rename/tracking/safe deletion, explicit Pull & Merge strategies, linked [worktrees](docs/parallel-work-recovery.md), local [reflog recovery](docs/parallel-work-recovery.md), named stashes with staged/unstaged/untracked inspection, tags, `.gitignore` / `info/exclude` preview, and submodule inspection with explicit init/update (plus recursive clone).
- **Signatures, patches, custom commands & GitHub PRs:** Offline GPG (OpenPGP) and SSH commit signature verification strictly against the local keyring or global/system `allowedSignersFile` (X.509 signatures are detected and labeled without offline verification; never reads untrusted repo `.git/config` or fetches network keys), `.patch` export and apply, user-configured no-shell custom commands (`{repo}`, `{branch}`, `{commit}`, `{path}`), named [identity profiles](docs/profiles.md), and native [GitHub pull request review](docs/github-collaboration.md) with durable local drafts.

See the complete [user guide](docs/user-guide.md#current-source-features).

</details>

<details>
<summary><b>Explore all 20 built-in themes, custom Theme Editor &amp; Accessibility</b></summary>

- **Twenty built-in themes:**
  - *Dark (12):* Midnight, Graphite, Tokyo Night, Catppuccin Mocha, Nord, Deep Sea, Ember, Solarized Dark, One Dark, Rosé Pine, Dracula, Kanagawa Wave.
  - *Light (8):* Braden, Porcelain, Sandstone, Solarized Light, One Light, Rosé Pine Dawn, Alucard, Kanagawa Lotus.
- **Custom Theme Editor:** Create **up to 32 themes** across 21 color roles with live OKLab/WCAG readability warnings and shareable `.gitturtle-theme.json` export/import.
- **OS & desktop theme integration:** Follow-system Light/Dark switching, macOS system accent tint, live Omarchy 3.x/4.x theme & `omarchy font set` reload, and Pop!_OS COSMIC / freedesktop XDG portal dark mode, desktop accent color, text scaling, and font antialiasing.
- **Native Accessibility (`AccessKit`):** Explicit roles, names, active descendants, modal dialog containment, clipped-viewport semantics, single-stop lists, `Shift+F10` / Menu row menus, `F10` Linux menu, **Reduce Motion** (pauses GIF & GLB playback), and **Increase Contrast** across macOS VoiceOver (`accesskit_macos`) and Linux Orca/AT-SPI (`accesskit_unix`). Screen-reader-off accessible text-run hook overhead measures **`0.083 µs` p50** ([Nov 24 benchmark](docs/benchmarks/2026-11-24-pre10-release-benchmarks.md)). *Honest status:* automated AccessKit and AT-SPI adapter tests verify semantics and clipping; full live VoiceOver and Orca speech-synthesis passes remain separate checks ([accessibility guide](docs/native-accessibility.md)).

<p align="center">
  <img src="docs/screenshots/readme/settings-themes.png" alt="Theme picker and project settings in GitTurtle" width="760">
</p>

</details>

---

## Measured

Real `--release` timings on Apple Silicon hardware (excluding display presentation):

| What you do | Median | Environment & record |
| --- | ---: | --- |
| Warm launch to window on screen | **115 ms** | Apple M2 Pro · Linux Wayland ([record](docs/validation/2026-10.md#october-27-the-linux-interface-draws-its-real-weights)) |
| Select a commit → changed files ready | **21.2 ms** | Apple M4 Max · 653-commit repo ([record](docs/benchmarks/2026-09-08-everyday-workflows.md)) |
| Open a file from history → diff ready | **4.9 ms** | Apple M4 Max · 653-commit repo ([record](docs/benchmarks/2026-09-08-everyday-workflows.md)) |
| Scroll a 3,000-commit history *(UI CPU / notch)* | **8.2 ms** | Apple M2 Pro · Linux ([record](docs/benchmarks/2026-10-27-compact-chrome-history-scroll.md)) |
| Load the next 500 commits in a 120k history | **0.5 ms** | Apple M2 Pro · backend ([record](docs/benchmarks/2026-11-24-pre10-release-benchmarks.md)) |
| Select changed files across a 120k history | **0.8 ms** | Apple M2 Pro · backend ([record](docs/benchmarks/2026-11-24-pre10-release-benchmarks.md)) |
| Check working-tree status *(demo repo)* | **1.8 ms** | Apple M2 Pro · backend ([record](docs/benchmarks/2026-11-24-pre10-release-benchmarks.md)) |
| Selective filter over 50,000 cached History / Working paths | **0.6–0.8 ms** | Apple M2 Pro · app CPU ([record](docs/benchmarks/2026-11-24-pre10-release-benchmarks.md)) |
| Prepare intraline diffs on a 20,000-line split diff | **2.4 ms** | Apple M2 Pro · app CPU ([record](docs/benchmarks/2026-11-24-pre10-release-benchmarks.md)) |
| Quick Open across 12,000 tracked files *(5 queries)* | **4.6 ms** | Apple M2 Pro · backend ([record](docs/benchmarks/2026-11-22-wave3b-monorepo-scalability.md)) |

<sub>Each figure belongs to the build and repository in its record. See [docs/architecture.md](docs/architecture.md) for how background lanes, monorepo bounds, and isolated preview decoders work under the hood.</sub>

---

## Architecture

GitTurtle splits headless Git, diff, preview, GitHub, theme, persistence, and updater logic across **8 modular Rust workspace crates** so every core subsystem builds, lints, and tests independently of GPUI:

```mermaid
flowchart LR
    subgraph UI["crates/app · GPUI UI (Metal / Vulkan)"]
        Views["History · Compare · Changes · PRs · Settings<br/>28 Tree-sitter grammars · Native Markdown"]
        ReadLane["Bounded 2-Lane Worker<br/>reader + lazy preview"]
        WriteLane["Serialized Write Executor<br/>+ UpdateShutdownGate"]
        PrefsLane["Serialized Prefs Writer<br/>off-UI-thread atomic I/O"]
    end

    subgraph Headless["7 Headless Workspace Crates"]
        Core["crates/git-core<br/>Passive reads · Explicit writes"]
        Diff["crates/diff-model<br/>Graph · Split diff · Partial staging"]
        Preview["crates/preview<br/>Images · GIF · PDF · Mermaid · 3D/CAD"]
        GitHub["crates/github<br/>PR API · Keychain / oo7"]
        Theme["crates/theme<br/>20 palettes · OKLab · Omarchy"]
        Prefs["crates/prefs<br/>Settings · Drafts · updater-state.json"]
        Updater["crates/updater<br/>Minisign · Anti-rollback · Swap"]
    end

    Seccomp["Linux Seccomp Helper<br/>PDF · AVIF · JP2 · ufbx · meshopt"]

    Views -->|"Passive reads & previews"| ReadLane
    ReadLane --> Core
    ReadLane --> Diff
    ReadLane --> Preview
    ReadLane -.->|"Linux x86-64 / ARM64"| Seccomp
    Seccomp -->|"Confined decode"| Preview
    Views -->|"Explicit writes & PRs"| WriteLane
    WriteLane --> Core
    WriteLane --> GitHub
    Views -->|"Settings & drafts"| PrefsLane
    PrefsLane --> Prefs
    Views --> Theme
    Views -->|"Opt-in updates (worker / Sparkle)"| Updater
```

### Workspace Crate Boundaries

| Crate | Package | Safety boundary | Owns |
| --- | --- | --- | --- |
| `crates/git-core` | `gitturtle-core` | `#![forbid(unsafe_code)]` · `deny(unwrap_used)` *(prod)* | Byte-safe paths, passive Git reads, pooled `cat-file` readers, LFS, offline commit signatures, typed writes |
| `crates/diff-model` | `gitturtle-diff-model` | `#![forbid(unsafe_code)]` · `deny(unwrap_used)` *(prod)* | Commit-graph layout, patch presentation, split-diff alignment, partial-staging views, path filters |
| `crates/theme` | `gitturtle-theme` | `#![forbid(unsafe_code)]` · `deny(unwrap_used)` *(prod)* | Semantic palettes, OKLab/WCAG contrast fitting, syntax tokens, Omarchy theme parsing |
| `crates/github` | `gitturtle-github` | `#![forbid(unsafe_code)]` · `deny(unwrap_used)` *(prod)* | GitHub PR API transport, OS keyring (`security-framework` / `oo7`), durable drafts & attempt logs |
| `crates/updater` | `gitturtle-updater` | `#![forbid(unsafe_code)]` · `deny(unwrap_used)` *(prod)* | Minisign Ed25519 verification, URL allowlists, anti-rollback, 8-tier Linux install-origin detection, Linux atomic swap |
| `crates/prefs` | `gitturtle-prefs` | `forbid(unsafe_code)` *(prod)* · `deny(unwrap_used)` *(prod)* | Atomic settings, project library, profiles, activity log, recovery drafts, fail-closed `updater-state.json` |
| `crates/preview` | `gitturtle-preview` | `deny(unwrap_used)` *(prod)* | Bounded supplied-byte image/GIF, PDF, Mermaid, structured data (CSV/JSON/TOML/YAML), 3D/CAD decoders & Linux seccomp protocol |
| `crates/app` | `gitturtle` | GPUI UI & OS bridges | Native views, 28 Tree-sitter grammars, rendered Markdown, 2-lane bounded worker, serialized write & prefs executors, `UpdateShutdownGate`, Linux seccomp confinement, AccessKit, Sparkle & portals |

### Built with

Core library versions are pinned in `Cargo.lock` and verified mechanically in CI:

| Layer | Stack |
| --- | --- |
| **Core** | **Rust 1.100.0** (Edition 2024) · 8 modular crates · [Architecture](docs/architecture.md) |
| **UI & GPU** | `gpui-kit 0.10.0` · `gpui-pre 0.3.12` · `wgpu 30.0.1` *(Metal & Vulkan)* |
| **Code & Diffs** | `tree-sitter 0.26.13` *(28 grammars)* · `similar 3.2.1` |
| **Rich Previews** | `image 0.25.10` · `resvg 0.50.0` · `hayro 0.9.0` · `mermaid-rs-renderer 0.3.1` · `ufbx 0.11.5` |
| **OS & A11y** | `accesskit 0.24.1` · `objc2 0.6.4` · `ashpd 0.13.13` · `oo7 0.6.0` · `jiff 1.0.2` |
| **Distribution & Updates** | `Sparkle 2.10.1` · `minisign-verify 0.3.0` · OpenPGP APT repo · Sigstore SLSA & CycloneDX 1.5 SBOM |

---

## Updates & Security

> [!NOTE]
> **Strictly read-only browsing & zero telemetry.** Opening repositories, switching commits, searching history, inspecting diffs, or refocusing the window **never** runs `git fetch`, executes repository hooks/filters, downloads LFS blobs, follows stored symlinks, or sends telemetry. Passive Git reads use fixed argument arrays with `GIT_NO_LAZY_FETCH=1` and `GIT_OPTIONAL_LOCKS=0`. Explicit writes run through a serialized background executor that preserves your real Git hooks, signing, and credentials, guards against quitting mid-write, and never silently retries uncertain outcomes.

- **Opt-in signed auto-updates (`v0.1.5+`):** Fresh installs make zero background network requests. A non-blocking prompt asks on the **second launch** (or configure anytime in **Settings → Updates**), polling static feeds on `https://gitturtle.com/updates/` at most once every **24 hours** with zero system profiling (`sendsSystemProfile = NO`, static `GitTurtle/<version>` User-Agent). Silent download and install-on-quit is **off by default**.
- **Platform-native cryptographic verification:**
  - **macOS (Apple Silicon):** Embedded **Sparkle `2.10.1`** (`SURequireSignedFeed`, `SUVerifyUpdateBeforeExtraction`, XPC services stripped, thinned to `arm64`) verifying EdDSA-signed `appcast.xml`, release notes, and notarized payloads, with automated `BinaryDelta` binary patches wired for **`v0.1.6+`**.
  - **Linux (`x86_64` & `aarch64`):** Pure-Rust `crates/updater` verifying prehashed BLAKE2b Ed25519 minisign signatures (`allow_legacy = false`, canonical trusted-comment byte equality, same `keynum`) over fixed-arg HTTPS-only `curl` with strict per-hop host allowlists, plus `O_NOFOLLOW`/`flock` atomic swap and rollback for user-local installs.
- **Package-manager deference:** On macOS, the Homebrew Cask sets `auto_updates true` so `brew upgrade` cooperates with Sparkle (rather than being runtime-detected). On Linux, `crates/updater`'s 8-tier detector **never self-modifies** package-managed, read-only, or custom installs: it surfaces a copyable update command with a 1-click Copy button for OpenPGP APT (`https://gitturtle.com/apt`), Arch/AUR (`pacman`), Flatpak, and Snap, and upgrade guidance text for standalone `dpkg` (without the APT source), Nix, and read-only system or custom paths.
- **Safe shutdown & fail-closed anti-rollback:** Before restarting or quitting for an update, `UpdateShutdownGate` finishes active Git/GitHub writes, blocks new writes, and flushes drafts non-destructively. Monotonic `highest_seen_build` lives in a dedicated `updater-state.json` store that advances only on clean startup of the newly running binary; malformed files fail closed intact on disk until inspected or explicitly reset.
- **Supply-chain provenance & Linux seccomp isolation:** Every public release ships with Apple Developer ID signing and dual notarization (`.app` + `.dmg`), OpenPGP-signed APT metadata (`InRelease` + `Acquire-By-Hash`), Sigstore SLSA v1 provenance, and a CycloneDX 1.5 SBOM. On Linux `x86_64` and `aarch64`, untrusted PDF (`hayro`), AVIF (dynamically loaded `libdav1d.so.7`), JPEG 2000 (`hayro-jpeg2000`), and native C/C++ 3D decoders (`ufbx` and GLB `meshopt`) run inside a **seccomp-confined helper process** with no file, network, or process syscalls and a 10-second kill deadline.

> [!TIP]
> Read the full [auto-updater specification](docs/updater.md), [ADR 0006 (APT & Sparkle deltas)](docs/decisions/0006-apt-repository-and-sparkle-deltas.md), and [SECURITY.md](SECURITY.md) for threat-model and verification details.

---

## Ecosystem Comparison

Different tools optimize for different trade-offs. Here is how GitTurtle's architecture compares factually with common categories of Git clients:

| Capability | **GitTurtle** | **Electron Git GUIs** | **Proprietary Native GUIs** | **Terminal Git UIs (TUI)** |
| --- | --- | --- | --- | --- |
| **Rendering & Runtime** | Native Rust + GPU (`GPUI` / `wgpu` Metal & Vulkan), zero webview | Chromium + Node.js runtime | Native OS or custom C++/Swift UI | Terminal emulator grid |
| **License & Telemetry** | **MIT** open source · **zero telemetry** | Mix of proprietary, freemium & OSS; telemetry varies | Commercial / closed source; paid license required | Mostly open source · zero telemetry |
| **macOS & Linux Parity** | Apple Silicon macOS + Linux (`x86_64`/`ARM64`), live **Omarchy** & **Pop!_OS COSMIC** portals | Cross-platform; uniform web chrome | Often macOS-first or commercial cross-platform | Cross-platform inside any terminal |
| **Code & Rich Diffs** | **28 syntax languages**, interactive **3D GLB/CAD**, searchable **PDF**, synced **GIF/Image wipe**, Markdown/Mermaid, CSV tables | Text diffs + selected image/Markdown plugins | Strong text & image diffs; rarely native 3D/CAD or searchable PDF | Fast text diffs; limited visual, 3D, or PDF diffing |
| **Updates & Packaging** | **Opt-in signed updates** (Sparkle / minisign), **OpenPGP APT**, Homebrew, 8-tier Linux package-manager deference | Bundled auto-updaters (often enabled by default) | Built-in proprietary updaters | Managed by OS or language package managers |
| **Native Accessibility** | **AccessKit** (`VoiceOver` / `Orca` AT-SPI), Reduce Motion, Increase Contrast *(live speech passes ongoing)* | Chromium ARIA / OS accessibility bridge | Native OS accessibility APIs | Relies on terminal emulator accessibility |

<sub>Terminal UIs remain unbeatable over SSH and in minimal shell environments, and mature commercial or Electron clients offer Windows builds, plugin marketplaces, and localized UIs. GitTurtle focuses on native macOS & Linux speed, calm visual diffs, and open-source transparency (UI is currently English; Windows is out of scope).</sub>

---

## Platform status

| Platform | Status |
| --- | --- |
| **macOS · Apple Silicon** | First-class target. Official `v0.1.5` Developer ID–signed, dual-notarized `.dmg`/`.zip` published on [GitHub Releases](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.5) and [Homebrew Cask](https://github.com/FernandoX7/homebrew-tap) (`brew install --cask fernandox7/tap/gitturtle`) with SLSA provenance and signed Sparkle updates (automated binary deltas wired for `v0.1.6+`) ([Dec 10 record](docs/validation/2026-12.md#december-10-unified-macos--linux-v015-release-homebrew-tap-update-cloudflare-pages-deploy-and-live-pop_os-2604-smoke)); built, tested (`macos-15`), and packaged (`macos-26`) on CI for every product change. |
| **Linux · Pop!_OS 26.04 & Ubuntu 24.04 (`x86_64` & `aarch64`)** | Official `v0.1.5` live **OpenPGP-signed APT repository (`https://gitturtle.com/apt/`)**, direct `.deb` (`amd64`/`arm64`), and minisign-signed `.tar.gz` (with in-app updates) published on [GitHub Releases](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.5) with SLSA provenance; natively verified on Pop!_OS 26.04 COSMIC Wayland ([Dec 9–10 checks](docs/validation/2026-12.md)) plus live APT install verification on Ubuntu 24.04 Docker and Ubuntu 24.04 CI (physical Ubuntu 24.04 GNOME desktop pass pending). |
| **Linux · Arch & Omarchy (`x86_64` & `aarch64`)** | Official `v0.1.5` minisign-signed `.tar.gz` user-local bundles with in-app updates published on [GitHub Releases](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.5); natively verified on Omarchy 4.5 (`x86_64` & Apple Silicon `aarch64`) and Omarchy 4.6.1 ([Nov 23](docs/validation/2026-11.md#november-23-the-readmes-and-websites-screenshots-are-refreshed-on-omarchy-45) & [Dec 10 checks](docs/validation/2026-12.md#december-10-pinned-v015-1-aur-gitturtle-bin-build-namcap-and-live-omarchy-461-pacman--u-desktop-verification-e8f80a8c--wtlinux-aur-v015)) and tested on Arch CI; AUR `gitturtle-bin` is prepared in-repo and follows next. |

Full build logs and honest caveats live in [validation](docs/validation.md), [current limits](docs/user-guide.md#current-limits), and [Linux limits](docs/linux.md#platform-limits).

**Good to know today:** GitTurtle's UI is currently **English**. Both Apple Silicon macOS and Linux (`x86_64` & `aarch64`) ship as official `v0.1.5` public releases on [GitHub Releases](https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.5) with SLSA build provenance, a live OpenPGP-signed APT repository (`https://gitturtle.com/apt/`), and signed in-app update feeds on `gitturtle.com`; dedicated AUR (`packaging/aur`) and Flathub (`packaging/flatpak`) store listings are prepared in-repo and follow next. HEIC and full Quick Look require macOS; live VoiceOver / Orca speech synthesis, multi-character CJK IME sessions, physical macOS `v0.1.5` `brew audit` / Sparkle upgrade, clean-Mac offline checks, and physical Ubuntu 24.04 GNOME desktop passes remain separate checks.

---

## Get started

### Verify a release download

Verify SHA-256 digests against [`SHA256SUMS`](https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/SHA256SUMS), verify Sigstore SLSA build provenance via GitHub CLI, and (on macOS) confirm Apple Gatekeeper acceptance:

```sh
# macOS (.dmg)
shasum -a 256 GitTurtle-0.1.5-aarch64-apple-darwin-3e5c0be49198-notarized.dmg
gh attestation verify GitTurtle-0.1.5-aarch64-apple-darwin-3e5c0be49198-notarized.dmg -R FernandoX7/GitTurtle
spctl -a -vv -t exec /Applications/GitTurtle.app

# Linux (.deb or .tar.gz)
sha256sum -c --ignore-missing SHA256SUMS
gh attestation verify GitTurtle-0.1.5-3e5c0be49198-linux-amd64.deb -R FernandoX7/GitTurtle
```

### Build from source (macOS & Linux)

Requires Git and [Rust via rustup](https://rustup.rs/) (`rust-toolchain.toml` automatically selects **Rust 1.100.0**):

```sh
git clone https://github.com/FernandoX7/GitTurtle.git
cd GitTurtle
```

- **macOS (Apple Silicon)** — requires Xcode 26+ (with Metal toolchain) & Python 3.11+:
  ```sh
  ./scripts/package-macos.sh
  open dist/GitTurtle.app
  ```
- **Arch & Omarchy (`x86_64` & Apple Silicon `aarch64`):**
  ```sh
  sudo pacman -S --needed rustup python-pillow cmake
  ./scripts/package-linux.sh
  python3 dist/gitturtle-linux-$(uname -m)/install.py
  ```
- **Ubuntu 24.04 (`x86_64` & `aarch64`)** — install [build & runtime packages](docs/linux.md#build-from-source-on-ubuntu-2404) first, then run without `sudo`:
  ```sh
  ./scripts/package-linux.sh
  python3 dist/gitturtle-linux-$(uname -m)/install.py
  ```
- **Run straight from the checkout:**
  ```sh
  cargo run --release --locked -p gitturtle -- /absolute/path/to/repository
  ```

See the [macOS guide](docs/user-guide.md#package-locally-on-macos) and [Linux guide](docs/linux.md) for stock Arch dependencies, upgrades, rollback, and packaging recipes.

---

## Docs & community

[User guide](docs/user-guide.md) · [Linux setup](docs/linux.md) · [macOS conventions](docs/macos-features.md) · [Preview formats](docs/file-previews.md) · [Auto-updates](docs/updater.md) · [Accessibility](docs/native-accessibility.md) · [Architecture](docs/architecture.md) · [Design](DESIGN.md) · [Contributing](CONTRIBUTING.md) · [Issues](https://github.com/FernandoX7/GitTurtle/issues/new/choose) · [Get help](SUPPORT.md) · [Security](SECURITY.md) · [Code of conduct](CODE_OF_CONDUCT.md)

## Support the project

GitTurtle is free, open source, and built with zero telemetry or subscriptions. If it makes your day faster, star the repo or [sponsor development on GitHub](https://github.com/sponsors/FernandoX7). Contributions of all sizes are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE) · Third-party crates and assets retain their own terms ([THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
