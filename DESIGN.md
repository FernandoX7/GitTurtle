# GitTurtle design system

GitTurtle is a dense, full-height native Rust/GPUI desktop workspace for Git history and everyday Git work. Repository content fills the window without decorative chrome; executable contrast, token, layout, focus, and accessibility invariants live in `crates/theme`, `crates/ui`, and `crates/app` `#[gpui::test]` suites. Native visual verification belongs in [docs/validation.md](docs/validation.md#current-validation-guidance).

## Shared control contract

- Use the shared compact control helpers with fixed hit targets across resting, hover, pressed, and focused states; one glyph stands for one meaning everywhere.
- Fill at most one primary action per surface; keep hover nearer the canvas than selection; keep disabled controls visibly distinct and inert.

## Semantic palette ownership

- `crates/theme` owns built-in, custom, and live Linux Omarchy palettes; `crates/ui` applies `ThemeTokens` and `ThemeColor` together before `Theme::sync_base` and applies More contrast at apply time without mutating saved themes.

## Typography and density

- Scale interface and code text independently via Settings while keeping sibling controls in a row at one consistent height and grammatical singular/plural counts.

## One responsive order

- Compute responsive layout strictly from current-frame bounds (`in_frame`), never previous-frame scroll feedback. Degrade in order: supplementary notes -> optional metadata -> icon-only controls with accessible names -> compact menus sized to their widest item -> optional footers before primary content drops below usable minimums.

## One left edge

- Align panel headings, inputs, toolbars, and content rows to one shared inset (`PANE_INSET`), compensating transparent leading controls so visible edges line up.

## Working changes

- Single-row staging animates briefly (`Reduce motion` disables all transitions immediately); suppress accidental clicks on newly shifted controls until the pointer moves; keep conflict-block choices above an editable result draft.

## Custom theme editor

- Show live advisory WCAG readability diagnostics without silently mutating saved drafts; keep keyboard-accessible color pickers and HSLA controls.

## Selection, focus, and feedback

- Paint a whole accent focus ring outside focused controls with device-pixel clip clearance; keep lists one Tab stop in visual order; trap modal Tab focus and hide background nodes from assistive technology; surface explicit write progress and outcomes.

## Text and image comparison

- Unified Diff is the default mode alongside Split, Before, and After; preserve selection, scroll, and line-staging state across mode switches; share one Find bar across Split sides; label absent image sides honestly.

### Documents, media, and exact source

- Keep exact literal source accessible beside rendered PDF, Markdown/Mermaid, GIF, and 3D/CAD views; pause animations when hidden or under Reduce motion.

## Keyboard contract

- Route platform shortcuts through `crates/settings-ui`/`crates/ui` (`Cmd` on macOS, `Ctrl` on Linux). Destructive and write-triggering keyboard/pointer activations fire once per physical press, suppressing held-key repeats and stale releases.
