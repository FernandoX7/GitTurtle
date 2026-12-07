# GitTurtle user guide

[Back to GitTurtle](../README.md) · [Linux installation](linux.md) · [Contributing](../CONTRIBUTING.md)

GitTurtle is a native Git client built with Rust and GPUI for everyday Git work, history, code changes, and image comparisons. It uses your installed Git executable, with no Electron runtime or AI features. Browsing stays local; repository writes and network operations start from explicit actions.

Native builds have been exercised on macOS Apple Silicon and Linux (Omarchy 4.5 on x86-64 and AArch64, plus earlier Pop!_OS/Ubuntu startup checks); [docs/validation.md](validation.md) and its monthly logs identify every checked build, OS, backend, and limit. Actual physical Ubuntu GNOME desktop acceptance remains pending. The [quality workflow](../.github/workflows/quality.yml) runs on GitHub-hosted macOS (`macos-15`, `macos-26`) and Linux (`ubuntu-24.04`, `ubuntu-24.04-arm`, and an Arch Linux container) runners; [docs/ci.md](ci.md) describes current jobs and hosted run records. See [DESIGN.md](../DESIGN.md) for the living design system.

## Current source features

- A project hub with searchable recent repositories, client-only project names, native folder selection, clone, and create. An optional project list pane on the far left groups every known project into named, nested groups that keep their collapsed state. Up to eight repository/worktree tabs, pinned repositories, and named local workspaces retain browsing context.
- Working changes with visible multi-file/range selection, path filtering, directory grouping, exact file/hunk/changed-line staging, reviewed hunk/file discard, DCO `Signed-off-by` insertion, Commit &amp; Push, and saved commit drafts per worktree.
- Explicit branch creation/switching, tracking, rename, safe deletion, upstream and remote configuration, fetch, explicit pull strategies (fast-forward only, merge, rebase, or rebase with autostash), explicit merge strategies (default, fast-forward only, no fast-forward, or squash), and push to a chosen remote branch.
- Configured credential-helper and SSH-agent authentication, native fallback prompts, transfer progress, cancellation, active-write close/quit protection, and actionable credential/signing failures.
- A filterable local tag browser (and sidebar Tags section), annotation inspection, lightweight/annotated creation, captured local deletion, and explicit push of one named tag.
- Contextual ignore for untracked files or their containing directory, with exact shared `.gitignore` or local `info/exclude` rule review.
- Reviewed merge/rebase and native linear interactive rebase plans, contextual Git bisect banner (visible only while bisect is active), per-block conflict choices, manual result drafts, explicit saving/staging, and Continue, Abort, or Keep files actions.
- Reviewed worktree creation/removal and handoff; submodule inspection and explicit init, update, and sync; local operation activity, reflog inspection, and recovery branch creation that preserves current work.
- Named stashes (in Working Changes and the sidebar Stashes section) with staged/unstaged/untracked inspection, separate apply/pop/branch/drop actions, amend, undo of an eligible last local commit, revert, reset (soft/mixed/hard), and cherry-pick via right-click commit/branch/stash menus.
- Local and remote-tracking branches grouped into expandable folders, linked worktrees, cancellable repository-wide search with a collapsible filter bar (`-S`/`-G`, author, path, date range, regex, first-parent, no merges), jump to `HEAD` (`Command-Shift-H` / `Ctrl+Shift+H`) or any ref/commit (`Command-G` / `Ctrl+G`), and file history that follows renames.
- Committed and working-file blame, explicit uncommitted lines, selected-line history, and commit comparison with retained return context.
- Full-height history with incremental captured traversal, bounded deep browsing, and separate reference, graph, and commit-summary columns alongside persistent commit details and changed files.
- Full-height file comparison, searchable Before/After local revision targets, endpoint or merge-base comparisons, root comparisons, and explicit merge-parent selection.
- Command-P Quick Open of tracked paths in the current worktree or a pinned revision, with direct File History and Blame access.
- Selectable, read-only unified and aligned split diffs with 28 syntax grammars, configurable tab width (2/4/8), soft-wrap, Patience/Myers/Histogram matching, intraline highlights, line numbers, whitespace review filtering, change navigation, bounded context expansion, and separate **Before** and **After** source tabs.
- Side-by-side, Overlay and draggable Wipe comparisons for PNG, JPEG, WebP, GIF, and supported static SVG previews, with transparency backgrounds, shared source geometry, linked zoom/pan, and keyboard controls.
- Verified local Git LFS text/image previews and an explicit reviewed download for one missing object, with authentication, cancellation, size and SHA-256 verification.
- Twenty built-in themes: Midnight, Braden, Graphite, Tokyo Night, Catppuccin Mocha, Nord, Porcelain, Sandstone, Deep Sea, Ember, Solarized Dark, Solarized Light, One Dark, One Light, Rosé Pine, Rosé Pine Dawn, Dracula, Alucard, Kanagawa Wave, and Kanagawa Lotus, plus up to 32 custom themes of your own and, on Linux desktops running Omarchy, an Omarchy theme that follows the desktop's (across Omarchy 3.x and 4.x); follow-system appearance and optional desktop/macOS accent tint; independent interface/code text sizes; comfortable/compact density; configurable history columns; recent-project and startup preferences.
- A searchable Command-Shift-P / Ctrl+Shift+P command palette (including user-configured no-shell custom commands), native macOS menus and resident Dock menu (`gitturtle://open`, Finder drop, Quick Look), a Linux Menu (F10) with single-instance IPC and `PRIMARY` selection, searchable shortcut help, and explicit repository handoff to the file manager, a terminal or a preferred editor.
- Native PDF pages on demand with extracted text and document search, rendered GFM Markdown with inline Mermaid and captured-revision images, bounded CSV/TSV Table and JSON/TOML/YAML Formatted projections, and interactive linked or independent 3D cameras (with confined Linux helpers for PDF, AV1/JPEG 2000, and native 3D `ufbx`/`meshopt`). [Document preview coverage](document-previews.md) describes the finite formats, resources and fallbacks.
- Explicit GitHub account connection, stored in macOS Keychain or, on Linux, in your desktop keyring (live sign-in, disconnect/reconnect, and end-to-end PR creation passed on Omarchy 4.5 on [November 16](validation/2026-11.md#november-16-a-live-github-sign-in-writes-no-token-and-the-app-creates-a-pull-request-end-to-end); live commenting/review/merge actions on Linux and live sign-in on macOS remain unchecked), PR discovery and creation, native changed-file review, inline lines/ranges, thread reply and resolve/unresolve, draft/ready transitions, explicit PR merge (merge/squash/rebase), and collected review submission with durable drafts. [GitHub collaboration](github-collaboration.md) records provider and verification limits.
- Repository Git identity settings, resizable panes, keyboard navigation, and local refresh after filesystem changes or returning focus.

## Open a project and work with Git

Use **Projects** to reopen a recent repository, choose an existing folder, clone a URL or local repository, or create a new repository. Clone and Create take a parent folder and project-folder name; the destination must be new or empty. Create also lets you choose the initial branch.

A project can carry a name of your own instead of its folder name. Use the rename control beside a recent project, or **Rename current project…** in the **Workspaces** menu. The chosen name appears in the project hub, repository tabs and menus, the repository heading, saved workspaces and operation status, and project search matches either the chosen name or the folder path; recent projects also keep their folder name beside their location. This is a GitTurtle setting only, saved with your other preferences: nothing on disk is moved or renamed, and Git never sees the name. The name field is ready to type when the dialog opens. Cancel discards your edit; Save keeps the dialog open if your preferences cannot be saved, with an explanation beside the field. Leave the field empty to go back to the folder name. Names are at most 128 bytes on a single line, and up to 128 projects can carry one.

Turn on **Show the project list** in **Settings**, or press Command-Shift-B (Ctrl+Shift+B on Linux), or choose **View → Toggle Project List** or the **Show or hide the project list** command, for a pane on the far left. It lists every project you have opened, not only the ten most recent, and it stays beside History, Working Changes, comparisons and Settings. The project hub keeps the whole window, so the pane is hidden there. Groups come first and each level is sorted by name; a project whose name repeats shows its parent folder beside it, and hovering any row shows its full path. Select a project to open it; the open project is marked. Use **+** in the pane header for a group. Right-click a row, press Shift-F10 or, on Linux, the Menu key on it, or use the actions control that appears when you hover it, to rename a group, add a group inside it, move a group or project to another place, remove a group, open or rename a project, or remove a project from the list. Impossible moves stay visible but disabled, and your current place is checked. The pane is one keyboard stop: Up/Down/Home/End move, Right expands or enters a group, Left collapses or returns to its group, and Enter opens. A turtle marks a project and a folder marks a group, so the two never look alike. Groups nest up to five levels, and the pane remembers which groups you collapsed. Drag the pane's right edge to resize it. Removing a group keeps its projects and subgroups; nothing on disk is moved or deleted. If the list cannot be saved, the pane says so and offers Retry, keeping your edit on screen. Up to 64 groups and 256 projects are saved.

Use **+** or Command-T to open a repository tab. Control-Tab and Control-Shift-Tab switch tabs; Command-Option-1 through 8 selects a tab directly. The Workspaces menu provides tab switching, pinning and reorder commands, and Command-W closes the selected tab while preserving its saved commit drafts. **Pin current repository** keeps a repository in **Workspaces** after closing; named local workspaces group related repositories and open their tabs without fetching. Linked worktrees have separate tabs and drafts. See [repository tabs and restoration](repository-tabs.md) for session, resource, and unavailable-folder behavior.

**Pull requests** keeps Overview, Files, and Review together. Select a changed line or a supported same-side range, compose a comment, and **Add to review** to collect it locally. Review the captured repository, account, head/base, summary, and inline comments before sending. Drafts retain their original positions when the PR head moves; reopening the panel preserves recent browsing context without a network request.

**Working Changes** separates staged and unstaged files. Select either side to inspect it, then stage or unstage a file, a text hunk, selected changed lines, or the whole list. To select changed lines, click their checkboxes, or put the diff's caret on a line, or select several lines with Shift-Up/Down, and press Space; Tab then reaches **Stage N lines**. Command-click (Ctrl+click on Linux) toggles files; Shift-click or Shift-Up/Down extends a range; Command-A selects visible rows while the file list has focus, and Command-C (Ctrl+C on Linux) then copies the selected files' repository paths, one per line in list order, each file once even when it is selected in both lists. **Stage N** and **Unstage N** review only the selected files in that area, including both rename paths. Filtering and changing directory grouping clear selection; refresh retains only visible, surviving paths. Tab switches retain each worktree’s valid selection; filtering clears hidden selections. Filtered lists disable all-files actions. A file can appear in both lists when it has staged and further unstaged edits. The title and optional description commit only the staged snapshot; drafts are saved separately for each worktree and retained after a failure. Ordinary previews remain read-only.

The current-branch menu exposes branch search, switching, and management. **Targets** expands branch creation and the selected remote and destination branch for network operations. Creating a branch also switches to it. **Pull** supports explicit fast-forward only, merge, rebase, or rebase with autostash strategies; **Merge** offers default, fast-forward only, no fast-forward, or squash strategies; **Push** uses the current local branch and an explicit destination branch, without force. A branch's first successful push sets that destination as its upstream; later pushes to another remote leave the upstream unchanged. Branch selection in the history navigator still changes only the history scope.

Branch context actions manage tracking, names, safe deletion, and upstreams; **Manage remotes** in the current-branch menu edits remote URLs and fetch mappings. Merge and rebase review the chosen branch and affected paths before running. Conflicts show the base and both named sides, with a bounded manual resolution editor, side choices, and an external-editor handoff. Continue reviews staged paths. Abort protects work it cannot safely restore; **Keep files** ends the operation while retaining the current files and index.

The Working Changes **Actions** menu offers **Ignore selected untracked file…**, saves named stashes, browses saved work, amends the last commit, or undoes an eligible last local commit. Restoring a stash keeps it saved until a separate Drop action. Selected-commit actions offer revert and cherry-pick, with an explicit mainline choice for merge commits. Recovery actions review their target and affected files before writing.

**Tags…** in the current-branch menu filters and inspects local tags. Create resolves the chosen commit before review, preserves configured Git signing, and retains the form after failure. Delete checks the captured tag object ID; remote tags are unchanged. A separate named-tag Push identifies one remote and never broadens ordinary branch Push into pushing tags.

For untracked content, choose **Ignore…** from a working row's context menu (right-click the row, or press Shift-F10 or, on Linux, the Menu key on it) or **Actions → Ignore selected untracked file…**. Preview shows the exact literal rule and destination before applying it. Shared `.gitignore` edits remain unstaged; local excludes stay in Git metadata. A containing-directory rule leaves tracked files tracked. Stale or symbolic destinations are refused; no ignore action untracks, stages, or deletes content. See [tag and ignore workflows](macos-git-actions.md) for details and limits.

To revert one file to the last commit, choose **Discard changes…** from its working row's context menu. The review names the file, the last commit, and whether staged, unstaged, or both changes disappear. A rename restores its source path, a file added since the last commit is removed, and a deleted file returns. For an untracked file the item reads **Delete untracked file…**. Discarded content is not recoverable from Git. A conflicted row, a submodule, an untracked directory, a path or parent path that another file or folder now occupies, or a file that changes after the review is refused. The review also stops for file/directory transitions that could affect other paths, if the repository target changes, or if the file cannot be fully inspected within its safety limits (64 MiB per file). Other files, their staged changes, and the branch stay as they are.

**Settings** controls manual or follow-system appearance, independent interface (11–18) and code (10–24) sizes with resets, on Linux the desktop's monospace font for code (fontconfig's `monospace` family, when it is monospace; the embedded DejaVu Sans Mono otherwise; a change to your fontconfig configuration, such as `omarchy font set`, applies at once), density, startup behavior, the project list pane, the external editor, default branch for new projects, and history column visibility. Drag header dividers to resize columns; narrow windows scroll horizontally without hiding your choices. The commit-message column stays visible. Git name/email edits are saved only after **Save repository identity** for the displayed repository.

On Linux desktops running [Omarchy](https://github.com/omacom/omarchy), **Settings** also shows an **Omarchy** card in a **Desktop** group above the other themes. A first launch on Omarchy, before GitTurtle has saved any preferences, selects it and turns on **Use the desktop's monospace font**, so GitTurtle matches your desktop from its first window; choosing another theme or turning the font off is remembered like any other setting. It is captioned with the name of your current Omarchy theme, such as "Follows Tokyo Night". Choosing it gives GitTurtle the colors of that theme, adjusted where needed so text, icons and graph lanes stay readable. When red and green would look alike in a diff, GitTurtle uses its own added and removed colors instead. The card keeps following you: switch your Omarchy theme and GitTurtle changes with it within a moment, and a theme changed while GitTurtle was in the background is picked up when you return to its window. While **Settings** is open, the card shows your current Omarchy theme even when you use another one, and choosing it applies the theme your desktop has now. While the Omarchy theme is selected, **Follow system appearance** is off and cannot be turned on, because your desktop decides the theme; choosing any other theme makes it available again. GitTurtle only reads the current theme's files under `$XDG_STATE_HOME/omarchy/current/` (defaulting to `~/.local/state/omarchy/current/`, with `$XDG_CONFIG_HOME/omarchy/current/` fallback on Omarchy 3.x), and never writes there. If that file is missing or cannot be used, GitTurtle keeps the last colors it read, or Midnight: the card says "Unavailable" and which colors it keeps, and a line under it gives the reason.

**Your themes**, directly under the theme picker in **Settings**, keeps the themes you make yourself. **New theme…** starts from the built-in theme you are using, and the editor adjusts each of the 21 colors with a live preview before you save it under your own name; **Edit…** and **Delete…** change or remove a saved theme, and deleting the theme you are using switches to the built-in it came from. Up to 32 custom themes are saved with your other preferences. Saved themes also appear in the theme picker under **Your themes**, on the same preview cards as the built-ins, so you choose one the way you choose a built-in; a card whose colors fail a readability check shows the warning mark with the count beside its name. With **Follow system appearance** on, a dark custom theme stays in use in Dark Mode and Light Mode shows Braden, as with a built-in dark theme.

**Export…** on a theme's row saves it as a JSON file wherever you choose. The save dialog suggests a file name built from the theme's own: plain A–Z letters and digits become lowercase and everything else, accented letters included, becomes a hyphen, so "Harbor Dusk" is offered as `harbor-dusk.gitturtle-theme.json`, and a name with nothing usable in it falls back to `theme.gitturtle-theme.json`. You can rename it in the dialog. **Import…** adds a theme from such a file; its dialog offers files only. The imported theme is added to the list and highlighted, not applied, so your current appearance does not change; when its name is already taken it arrives as "<name> (imported)". A theme file must be a regular JSON file of at most 64 KiB in GitTurtle's own format: one that is too large, is a symbolic link, is not that format, was written by a newer GitTurtle, or is missing or misnames a color is refused with the reason in the card, and nothing is saved. A base theme this version does not know is replaced by Midnight or Braden, whichever suits the palette, and the card says so. Closing either dialog without choosing changes nothing.

**Worktrees…** reviews a new or existing branch and destination before creation, refusing an occupied branch or existing destination. Inspect a worktree to see its local state and open it in GitTurtle, Finder, or the configured editor. Removal protects the main/current worktree and refuses dirty, untracked, ignored, locked, missing, conflicted, or stale targets. **Force remove worktree…** is a separate action that deletes a worktree together with its reviewed changed, untracked, and ignored files and unfinished operation state. Its confirmation keeps the irreversible-loss warning visible and separates what will be deleted from what will be kept. Both removal actions explain why a target is protected. Force removal also refuses hidden index changes, submodules, nested repositories (including bare repositories), and content that cannot be safely inspected. Changes made after review require a fresh confirmation. Neither action deletes the branch. [Worktree and reflog semantics](parallel-work-recovery.md) describes the checks and partial-failure feedback.

**Activity…** (Command-Shift-A) records the latest 200 GitTurtle operations locally, including their target and result. It excludes arbitrary hook/server diagnostics from retained history and does not claim to cover other tools. **Local reflog & recovery…** inspects local reflog entries and can create a new branch at an available commit without checking it out. Expired entries or missing objects cannot always be recovered.

**Edit local commits…** prepares up to 100 commits from one linear sequence. Drag rows directly inside the sequence or use the move controls and Option-Up/Down (Alt+Up/Down on Linux) to reorder, and choose Pick, Reword, Edit, Squash, Fixup, or Drop. The reviewed plan pins the branch, base, commits, and clean work state; it warns about known remote-tracking containment. Message pauses, conflicts, Continue, and Abort use native workflows while preserving configured hooks/signing. Merge-preserving plans remain unsupported. See [interactive rebase](interactive-rebase.md) and [conflict blocks](conflict-blocks.md).

A missing LFS preview offers **Download Before…** or **Download After…**. Review the exact file, object, configured source, and size before downloading that one object. GitTurtle verifies size and SHA-256 before displaying it; the action leaves working files and the index unchanged. Resolved LFS text keeps whole-file staging because Git still stores its pointer. See [LFS previews and download limits](lfs-previews.md).

## Browse history, then open a comparison

History fills the center of the window. Repository navigation sits on the left; the right inspector holds the selected commit's details, parent choice, and changed-file list. Local and remote branch names form folders from their slash-separated prefixes, with remote names such as `origin` at the top of the remote tree. Filtering reveals matching branches without changing saved folder expansion.

The inspector shows the complete wrapped commit title and available body immediately, followed by author/date and parent details. **Copy message** copies the complete loaded title and body; **Hash** copies the full commit ID. Drag across the message, or on into the author, date and hash lines below it, to select text, double-click to select a word, and press Command-C (Ctrl+C on Linux) to copy exactly what is selected; Command-A (Ctrl+A) in the focused message selects the whole message. Long messages have their own scrollbar while changed files stay available, and a drag past the message's edge scrolls it. Focus the message to use arrow keys, Page Up/Down or Home/End. When the History list or the changed-file list has keyboard focus (click it or Tab to it) and no text is selected, Command-C copies its highlighted commit's full hash or file's repository path; a highlighted row in a list without focus is not enough. Compare/Back and retained tabs preserve the message position; choosing another commit starts at the top. File History uses the same message view and keeps revision controls and before/after paths; with its revision list focused, Command-C copies the highlighted revision's full hash.

Selecting a commit updates its details and file list while staying in History. Shift-click a second commit, or press Shift-Up/Down while the commit list has focus, to compare the two endpoints directly (`Comparing <old>..<new>`): the inspector shows the commit count, endpoint subjects, **Swap**, **Clear** (or Escape), and passive changed files between those revisions without opening Compare eagerly. Activating any changed file opens Compare across that exact range, and **Back** returns to History with the range retained; an ordinary click or Up/Down navigation returns seamlessly to single-commit inspection. Initially highlighting the preferred or first file does not prepare its preview. Click a changed file, or press Enter to open the highlighted file from History or the file list, to enter Compare: the file fills the center height, navigation collapses to a compact rail, and the same inspector and file list remain on the right. Select another file there to continue comparing.

**Back to history** returns to the retained graph, selected commit, scope, search, loaded history, and scroll position. Returning does not reopen the repository or reload its history. File content is loaded on explicit activation; revisiting content can reuse the bounded preview cache.

**Compare revisions…** (Command-Shift-C) accepts branch names, tags, hashes, and other local commit expressions. Choose **Endpoints** for Before → After, or **Changes since branching** for the unique merge base → After. Swap changes direction. The inspector shows resolved IDs; moving references do not silently change an open comparison. Refresh opens a new review. Missing objects, unrelated histories, and multiple merge bases are reported without fetching or switching branches.

**Quick Open File…** (Command-P) searches tracked paths in the current worktree or a chosen revision. Type a path fragment, use Up/Down, and press Return. Escape cancels; Back restores prior browsing. Revision results pin the resolved commit. Worktree scope includes tracked deleted paths, which report missing content. The search scans at most 100,000 entries or 16 MiB and returns at most 500 matches, with a visible limit message. The changed-file inspector also has its own path filter.

Text comparisons highlight intraline edits. **Hide whitespace** and **Context N +** change review presentation; **Reset review** restores the exact underlying snapshot. Partial staging is disabled while either review option is active, and whole-file actions still include every change. Previous/next buttons and Option-Up/Down navigate hunks. Context expands through 3, 12, 48, and 192 lines within preview bounds.

Ordinary history reads one captured traversal in pages of at most 500 commits. **Older** continues without rereading the loaded prefix. At 5,000 rows or 64 MiB of visible history, it advances to another bounded window; **Previous** revisits earlier windows. **Latest** reads current local tips and returns to the newest rows while retaining the selected inspector. At the top of History, new rows follow automatically. Older browsing, Compare and captured searches stay in place, and History's toolbar says how many new commits arrived beside its count, with a dot on **Latest**, which shows them; rewrites or uncertain counts say **History updated**. The selected immutable comparison survives outside the visible window. Refresh captures current local tips. Wide graphs keep their lane spacing and use explicit horizontal lane controls. [Release measurements](benchmarks/2026-09-10-history-pagination.md) distinguish core, graph, and native evidence.

History search matches literal text in messages, author names, and hashes beyond the loaded rows. It searches all locally available refs or the selected branch/worktree ancestry, pins that scope for consistent pages, and shows matches, scanned commits, and whether more work remains. Cancel keeps the results already found; Continue searches another bounded page. Restart searches the current tips in the same scope, and clearing the query restores ordinary history. Local automatic refresh and completed writes retain the pinned search until Restart.

**File history** opens a contextual revision list from a changed file. It follows renames along the first parent of each merge and compares each revision using its actual paths, including deleted files. Closing it restores the prior comparison and browsing context.

**Blame** in a text comparison attributes each line. Committed views use the selected revision; Working Changes uses the raw working file against HEAD, so staged-only and unstaged edits both appear as **Uncommitted**. Select a committed line to **Compare commit** or inspect **History of line**; Back restores the prior attribution and comparison. Line history follows first parents and rename heuristics, with a visible 100-change boundary. Copy and moved-line detection across files are excluded.

Image comparisons offer **Side by side**, **Overlay** and **Wipe**. Overlay adjusts After opacity; Wipe reveals Before on the left and After on the right. Zoom/pan and keyboard adjustment controls use shared source coordinates, retaining dimension differences and absent sides. The scale label distinguishes the bounded comparison preview from source resolution. [Feature semantics](macos-features.md) covers attribution, images and macOS conventions.

The application retains opaque theme surfaces after a real native Liquid Glass prototype exposed a GPUI compositing limitation. The [investigation and captured prototype](archive/2026-09/liquid-glass-investigation.md) explain that result; native Liquid Glass is not advertised as an implemented appearance.

## Run from source

Use Rust 1.100 or newer and an installed Git executable. On macOS, install Xcode and its Metal toolchain. Use the checked-in lockfile.

For Linux prerequisites and a user-local executable, icon and application launcher, see [Build and install locally on Linux](linux.md).

For local Apple Silicon `.app` bundles and optional archives, use [the macOS package procedure](benchmarks/ci-packages/macos-package-source.md). It records exact executable identity and local ad-hoc signing status; notarized distribution remains a separate release step.

```sh
cargo run --locked -p gitturtle -- /path/to/repository

# Use the optimized build when evaluating interaction performance.
cargo run --release --locked -p gitturtle -- /path/to/repository
```

Open an existing clone or linked worktree. With no path argument, the startup setting restores the selected tab from the saved session (falling back to the last remembered repository); otherwise it opens Projects. Up to eight tab identities are restored, and inactive tabs read nothing until selected. The bounded session is stored in `repository-session.json` alongside preferences. App settings are stored separately from repositories at `~/Library/Application Support/GitTurtle/preferences.json` on macOS. The Linux settings path is `$XDG_CONFIG_HOME/gitturtle/preferences.json`, falling back to `~/.config/gitturtle/preferences.json`.

## Package locally on macOS

```sh
./scripts/package-macos.sh
open dist/GitTurtle.app

# Package an existing release executable without rebuilding.
./scripts/package-macos.sh --no-build

# Build and package the debug profile instead.
./scripts/package-macos.sh --debug

# Pass a repository directly to the bundled executable.
dist/GitTurtle.app/Contents/MacOS/gitturtle /path/to/repository
```

This is local development packaging for native verification. The script runs only on an Apple Silicon Mac and refuses Intel or universal output; it includes the application assets and applies a local ad-hoc signature. `--debug --no-build` packages an existing debug executable. An optional final argument changes the output `.app` path. This development bundle is not notarized.

## Keyboard controls

Open **Help → Keyboard Shortcuts** on macOS or **Menu → Keyboard Shortcuts** on Linux to browse and search the current bindings. Linux's Menu is at the top left of the window and opens with **F10**. Menus and the command palette show the platform's shortcuts beside available commands; the [command guide](command-palette.md) describes navigation and contextual availability.

| macOS shortcut | Action |
| --- | --- |
| Command-O / Command-T | Open a repository tab |
| Control-Tab / Control-Shift-Tab | Next / previous repository tab |
| Command-Option-1 through 8 | Select a repository tab |
| Command-W / Command-Shift-W | Close repository tab / close window |
| Command-Shift-O | Open Projects |
| Command-P | Quick Open a tracked file |
| Command-Shift-P | Search available commands |
| Command-Shift-C | Compare local revisions |
| Command-Shift-A | Open local operation activity |
| Option-Up / Option-Down in a text preview | Previous / next change |
| Shift-Up / Shift-Down in History or the file list | Extend a History commit comparison range or Working Changes file selection |
| Command-A in the Working Changes file list | Select visible file rows |
| Space in a Working Changes diff | Select the changed line under the caret, or every changed line you selected, for **Stage N lines**; press again to clear them. Shift-Up / Shift-Down extend the selection, and Tab moves to the action |
| Command-1 / Command-2 | Open History / Working Changes |
| Command-, | Open Settings |
| Command-[ | Back through the current inspection; otherwise return to History without clearing the query |
| Command-R | Refresh the local snapshot |
| Command-Shift-H / Command-G | Jump to `HEAD` / jump to any branch, tag, or commit hash |
| Command-Return (Ctrl+Enter on Linux) | Commit staged changes from the Working Changes composer |
| Command-F in the history or file list | Focus repository history search |
| Command-F in a text preview | Open the editor's text search |
| Escape | Cancel an active row drag in Interactive Rebase or close the active transient view or editor search first; otherwise return from Compare to retained History, clear an active History commit range, or clear focused history search |
| Up / Down | Select the previous / next commit in history, or open the previous / next file in the focused file list |
| Home / End | Select the first / last commit in history, or open the first / last file in the focused file list |
| Enter | Open the highlighted file in Compare, from History or the file list |
| Option-Up / Option-Down in the rebase sequence | Move the selected commit up / down |
| P / R / S / F / D in the rebase sequence | Pick / Reword / Squash / Fixup / Drop |
| Up / Down / Home / End in the reflog's entries | Select the previous / next / first / last entry; the list is one Tab stop, so Tab moves on to the selected entry's details |
| Command-Option-Up / Command-Option-Down in the conflict viewer (Ctrl+Alt on Linux) | Previous / next unresolved block |
| Command-B | Show or hide expanded repository navigation in History |
| Command-Shift-B | Show or hide the project list |
| Command-? | Open Keyboard Shortcuts |
| Up / Down / Page Up / Page Down / Home / End in Keyboard Shortcuts | Select the previous / next entry, the entry a page above / below, or the first / last entry; the search field keeps focus |
| Command-M / Command-Shift-W | Minimize / Close the window |
| Command-H / Command-Option-H | Hide GitTurtle / Hide other applications |
| Command-Q | Quit |

For shared shortcuts, Linux uses **Ctrl** instead of **Command** and **Alt** instead of **Option**. Hide and Hide Other Applications are macOS-only. Linux Ctrl+Q and the visible window controls have [initial native evidence](validation/2026-09.md#september-14-linux-icon-and-window-control-correction); the [validation record](validation.md) identifies further keyboard coverage by build and session. Text previews support selection and copying without editing repository content.

## Repository operations

History, status, and previews read local objects, references, and files without changing the index or checkout. Passive reads disable external diff/text-conversion helpers and filters; working-file previews show raw content and do not follow stored symlinks.

**Refresh rereads local state only.** It resolves the selected branch or worktree's current tip from the new snapshot. Remote-tracking branches change after an explicit fetch in GitTurtle or another tool. Missing partial-clone objects and preview LFS content are not downloaded automatically.

Local filesystem notifications are coalesced before reading status and changed refs; returning focus also requests a local rescan. These updates retain selection, comparison context, scroll position, and drafts. They wait behind active operations and foreground reads. A watcher failure is visible, and manual Refresh remains available.

Staging, committing, switching branches, cloning, and network actions use a separate background executor. Real Git writes preserve configured hooks, identity, filters, signing, credential helpers, SSH agents and host verification. Existing helpers and askpass programs retain their roles; when Git requests credentials without a configured askpass program, GitTurtle provides a native prompt with masked secrets. Configured helpers may save credentials, for example in macOS Keychain on a Mac or a Secret Service keyring on Linux; GitTurtle does not save them. Progress and Cancel appear for explicit operations. Automatic maintenance and recursive submodule network operations are disabled. See [authentication behavior and fixture coverage](authentication.md); live-provider credentials and actual Keychain unlock have not been verified here.

An operation runs once. Cancellation, a timeout or a lost result can leave local or remote state changed; GitTurtle reports the uncertainty rather than retrying automatically. Refresh and inspect local state before retrying; checking a remote after an uncertain Push requires a separate explicit network action. Identity writes use worktree configuration when enabled, otherwise repository-local configuration shared by linked worktrees; global identity is not changed.

The [Git service documentation](../crates/git-core/README.md) describes passive-read safeguards, explicit operations, LFS compatibility, and backend measurements. Those measurements exclude the native UI and are not interaction-latency guarantees.

## Software updates

GitTurtle never performs background update checks before explicit user consent and never collects telemetry, system profiles, or tracking parameters. After you opt in (via the second-launch prompt or **Settings → Updates**), GitTurtle checks its static signed `stable` release feed at most once every 24 hours; window focus, repository opens, and filesystem events never trigger update checks.

- **Manual check:** Choose **GitTurtle → Check for Updates…** (macOS), **Menu → Check for Updates…** (Linux), run **Check for Updates…** from the Command Palette, or click **Check Now** in **Settings → Updates**.
- **macOS (Apple Silicon):** Packaged `GitTurtle.app` bundles embed Sparkle `2.10.1` (`SUVerifyUpdateBeforeExtraction`, `SURequireSignedFeed`, `sendsSystemProfile = NO`) with optional default-OFF silent background download and install on quit. Unpackaged development builds keep updates disabled with an explicit status message.
- **Linux (`x86_64` and `aarch64`):** Verifies prehashed Ed25519 minisign signatures (`allow_legacy = false`) over `linux.json` and release archives via fixed-arg HTTPS-only `curl` with strict per-hop host allowlists. Writable user-local installs (`~/.local/bin/gitturtle`) support one-click **Install & Restart** (and optional default-OFF install on quit) with atomic swap and automatic rollback. Package-managed and system/read-only installs (AUR/`pacman`, `.deb`/`dpkg`, Flatpak, Snap, Nix, `/usr/*`, `/opt/*`) are never self-modified and instead show the update command with a one-click copy button.
- **Safe write draining & recovery:** Before restarting or quitting for an update, GitTurtle latches a process-wide shutdown gate that finishes in-flight Git and GitHub writes, refuses new writes with a **Cancel**-able status banner, flushes unsaved session and draft buffers non-destructively, and stops Linux confined preview helpers. Durable anti-rollback state (`highest_seen_build`, advanced only on clean startup of a newly running binary) lives in a dedicated fail-closed `updater-state.json` store; if that file is malformed, it is preserved intact on disk and automatic checks pause until you inspect or explicitly reset it in **Settings → Updates**. See [updater.md](updater.md) for the full contract.

## Current limits

- Partial staging is available for supported raw text changes. Binary, oversized, filtered/normalized, renamed, and mode/type-changing files use whole-file operations. Ambiguous selections around a missing final newline require the complete replacement or hunk. Text previews and manual conflict drafts are limited to 2 MiB and 100,000 lines per side.
- Ordinary history traverses 500-commit pages with a visible window bounded to 5,000 rows or 64 MiB; Older and Previous navigate captured windows; Latest captures current local tips. Search separately scans repository history in bounded pages and retains up to 10,000 matches or 64 MiB of metadata. A scan, byte, or time limit means more may remain; the UI never treats that stop as an exhaustive result.
- Rename detection has a 1,000-candidate limit. File history uses 100-row pages and first-parent lineage, not every possible route through a merge. It replays the rename-following prefix to keep page boundaries correct; sufficiently deep histories can reach the 32 MiB or 15-second read limit and require an older revision as the anchor.
- Native interactive rebase supports up to 100 commits in a linear sequence after an exclusive base. Root/merge-preserving rewrites, apply-backend continuation, non-UTF-8 messages, and ambiguous external reword checkpoints require Git's configured tools. Rebase-message and conflict-result drafts persist within a 256-entry/64 MiB store and are restored only against their captured repository and source identity. [Rewritten-series publication](rewritten-series.md) provides a separate reviewed exact-lease push; ordinary Push remains unchanged. Submodule inspection and explicit init, update, and sync are supported in the UI; adding or removing submodules remains with Git's own tools. Undo requires a named local tip with exactly one parent and refuses commits contained in known remote-tracking refs; it cannot establish publication on remotes that have not been fetched.
- Conflict-block decisions support at most 4,096 recognized text blocks within the text preview bounds; unsupported or malformed markers retain manual/whole-file fallbacks. Review context expands to 192 lines; review variants are bounded to 100,000 combined source rows and disable partial staging until reset.
- Explicit LFS downloads require installed Git LFS and a configured source, and are capped at 32 MiB per object. Preview decoding limits still apply. Normal browsing never downloads missing Git or LFS objects.
- GIF previews provide bounded playback and frame stepping, respecting Reduce Motion. Other image previews are static. The app requests previews with a maximum edge of 1,600 pixels; **100% uses the bounded comparison preview scale**, which may be smaller than source resolution. The shared scale preserves original dimension ratios even when each side was downsampled differently. Source and decoded dimensions remain visible. Encoded input is limited to 32 MiB, with additional pixel and decoder limits. SVG filters and embedded/external images are unsupported and produce an explicit error.
- Histories exceeding the graph's lane or edge budget show isolated commit nodes with an explanation. Selecting a branch can reduce the graph size while preserving access to commits and file previews.
- Blame uses at most 2 MiB and 100,000 text lines; missing shallow history is marked, and unavailable objects never trigger a fetch. Working attribution includes the working file rather than an index-only snapshot.
- The tag browser loads at most 10,000 tags; large annotations above 256 KiB retain identity/actions with an unavailable-content message. Ignore destinations are limited to 1 MiB and cannot express filenames containing line breaks.
- Actual Ubuntu GNOME desktop acceptance, live-provider authentication, actual Keychain unlock and hardware-backed signing remain unverified here; local Linux build/test and initial Wayland startup evidence is recorded by source identity in the validation notes. Distribution packages, notarization and publishing are outside this milestone.

## Development and measurement

[The quality workflow](../.github/workflows/quality.yml) configures locked workspace tests (sharded across macOS 15, Ubuntu 24.04, and Arch Linux), strict all-target Clippy (macOS 15 and Ubuntu 24.04), release builds and package checks on macOS 26, Ubuntu 24.04 x86-64, and Ubuntu 24.04 ARM64, plus `package-transfer` artifact verification, using Rust 1.100.0. It retains diagnostics and withholds [binary artifacts](ci-artifacts.md) until complete-notice checks pass. See [docs/ci.md](ci.md) for current CI architecture and hosted run records; configured jobs and local passes do not establish physical desktop acceptance.

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo build --release --locked -p gitturtle
```

For optional application timing traces:

```sh
GITTURTLE_TRACE=1 cargo run --release --locked -p gitturtle -- /path/to/repository
```

Tracing separates `gitturtle.commit_files_frame_ms`, from commit selection to a GPUI frame callback after its changed-file list arrives, and `gitturtle.file_preview_frame_ms`, from file activation to a frame callback after the visible preview is prepared. Generation and mode checks suppress superseded callbacks. These traces exclude input delivery before the handler, OS display presentation, and GPU completion. The status bar's **content read** timing measures worker work only. None is a complete physical click-to-display measurement. Existing native measurements in [the validation record](validation.md) describe their recorded build and must not be treated as measurements of a later workspace revision.

The [September 9 review backend report](benchmarks/2026-09-09-review-backend.md) records thirteen passive paths with forty measured release calls each, raw tail latencies, source hashes, fixture preservation, and uncontrolled background-load context. It establishes backend costs for that recorded source, without a speedup or final-app latency claim.

History reading, search, preview decoding, graph layout, and cache management run on a replaceable background read queue. Search, file-history, blame and line-history cancellation can terminate the active Git process. Working status and explicit Git operations use a separate serialized executor; app preferences and coalesced commit drafts use their own serialized writer. The history worker retains the current worktree's Git session across local refreshes and scope changes, preserving its persistent object reader while rereading mutable refs and history. Lists render visible rows, and selection generations reject stale results. The [architecture](architecture.md) describes scheduling and bounds. Project agreements and code routing are in [AGENTS.md](../AGENTS.md); the [development agent guidance](agent-guidance.md) records the shared skills, review contracts and optional tool integrations.
