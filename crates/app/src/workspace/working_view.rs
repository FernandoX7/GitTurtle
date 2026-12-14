use super::*;
use gitturtle_core::{ChangeArea, WriteCommand};
use preferences::CommitDraft;
use std::cell::RefCell;

impl GitTurtle {
    /// Why a control the running busy spell refuses waits: for the request
    /// of the GitHub panel that runs as the spell, which gives its own
    /// reason (`github_view::RequestKind::reason`), for a review another
    /// tab dropped, whose wait says where it runs in any tab but the one
    /// that asked for it (`page_navigation::finishing_elsewhere_reason`),
    /// or else for the Git operation ([`BUSY_REASON`]). Projects' tooltip,
    /// the palette and the window's Close once said to wait for "the
    /// current Git operation" while the GitHub panel loaded a PR or sent a
    /// review, or while another tab's dropped review finished.
    pub(crate) fn busy_reason(&self) -> &'static str {
        self.operation_busy
            .and_then(|label| {
                crate::page_navigation::finishing_elsewhere_reason(label).or_else(|| {
                    crate::github_view::running_request(label)
                        .map(crate::github_view::RequestKind::reason)
                })
            })
            .unwrap_or(BUSY_REASON)
    }

    /// [`refusing`], with a tooltip that says why once the control looks
    /// refused, as the header's Projects and History's Back to Projects say
    /// why they wait for a write. `tooltip` reads from the app what the
    /// control says and whether it looks refused, as it is built and again
    /// each time its tooltip renders, so a pointer resting on it reads the
    /// reason as the busy look begins and loses it as the look ends. The kit
    /// keeps a text tooltip as the pointer enters it (`Button::tooltip`):
    /// resting on Projects through a write still read "Open Projects" beside
    /// the dimmed button, and the reason after the write. `key` names the
    /// control for tests (`refusals`), and its tooltip `‹key›/tooltip/‹text›`.
    pub(crate) fn refusing_with_reason(
        &self,
        control: Button,
        key: &'static str,
        refused: bool,
        tooltip: fn(&GitTurtle) -> WaitingTooltip,
        cx: &Context<Self>,
    ) -> Button {
        // Its parts as the control is built, held inline or shared: the text
        // is formatted only as the tooltip shows, from the window's state
        // then, or from these where the window is gone, so a frame formats
        // none of it (a test records the parts, and formats them as it reads
        // them).
        let built = tooltip(self);
        let reason = self.busy_reason();
        #[cfg(test)]
        refusals::record_tooltip(key.into(), tooltip(self), reason);
        let owner = cx.entity().downgrade();
        let dimmed = built.dimmed;
        refusing(control, || key.into(), refused, dimmed).tooltip_view(move |window, cx| {
            let text = owner.upgrade().map_or_else(
                || built.text(reason),
                |app| {
                    let app = app.read(cx);
                    tooltip(app).text(app.busy_reason())
                },
            );
            text_tooltip(SharedString::new_static(key), text, window, cx)
        })
    }
}

const UNSTAGED_HINT: &str = "Stage files to include in your commit";
const STAGED_HINT: &str = "Only staged changes will be committed";
pub(super) const DRAFT_SAVE_NOTE: &str =
    "Draft could not be saved on this computer. Keep the app open and retry.";
pub(super) const CONFLICT_NOTE: &str = "Resolve conflicted files before committing.";

thread_local! {
    static SELECTION_LABELS: crate::views::TextWidth = const { RefCell::new(None) };
    static CHANGES_COUNT: crate::views::TextWidth = const { RefCell::new(None) };
    static STAGED_BADGE: crate::views::TextWidth = const { RefCell::new(None) };
    static HEADING_MIN: crate::views::TextWidth = const { RefCell::new(None) };
    static CHANGES_LABEL: RefCell<Option<(crate::views::LineKey, Pixels)>> =
        const { RefCell::new(None) };
    static ACTIONS_LABEL: RefCell<Option<(crate::views::LineKey, Pixels)>> =
        const { RefCell::new(None) };
    static REFRESHING_LABEL: RefCell<Option<(crate::views::LineKey, Pixels)>> =
        const { RefCell::new(None) };
    static DIRECTORIES_LABEL: RefCell<Option<(crate::views::LineKey, Pixels)>> =
        const { RefCell::new(None) };
    /// The wrapped lines of the selection controls' texts, by text, size and
    /// width, so a steady render lays none of them out.
    static WRAPPED_LINES: RefCell<Vec<WrappedText>> = const { RefCell::new(Vec::new()) };
    /// "Staged", "Unstaged", "Unstage all" and "Stage all".
    static SECTION_LABELS: RefCell<Option<(crate::views::LineKey, [Pixels; 4])>> =
        const { RefCell::new(None) };
    static STAGED_HEADING_COUNT: crate::views::TextWidth = const { RefCell::new(None) };
    static UNSTAGED_HEADING_COUNT: crate::views::TextWidth = const { RefCell::new(None) };
    /// A file row's name floor and its widest status word.
    static FILE_ROW_TEXTS: RefCell<Option<(crate::views::LineKey, [Pixels; 2])>> =
        const { RefCell::new(None) };
    static TITLE_NAME: RefCell<Option<(crate::views::LineKey, Pixels)>> =
        const { RefCell::new(None) };
    static TITLE_COUNTER: crate::views::TextWidth = const { RefCell::new(None) };
    /// "Description" and "· optional".
    static DESCRIPTION_LABEL: RefCell<Option<(crate::views::LineKey, Pixels)>> =
        const { RefCell::new(None) };
    static COMMIT_LABEL: crate::views::TextWidth = const { RefCell::new(None) };
    static COMMIT_WORD: RefCell<Option<(crate::views::LineKey, Pixels)>> =
        const { RefCell::new(None) };
    pub(super) static CLEAR_FILTER_LABEL: crate::views::TextWidth = const { RefCell::new(None) };
    /// Each placeholder as it fits the width its field last painted at.
    pub(super) static TITLE_FIT: PlaceholderFit = const { RefCell::new(None) };
    pub(super) static DESCRIPTION_FIT: PlaceholderFit = const { RefCell::new(None) };
    static FILTER_FIT: PlaceholderFit = const { RefCell::new(None) };
}

/// A text's wrapped line count, with what it was laid out with: the font and
/// sizes, the text, its size and the width it wrapped in.
type WrappedText = (crate::views::LineKey, String, Pixels, Pixels, usize);

/// The lines `text` at `size` wraps to in `width`, laid out again only when
/// the text, the font, the sizes or the width change.
pub(super) fn wrapped_lines(text: &str, size: Pixels, width: Pixels, window: &Window) -> usize {
    let key = crate::views::LineKey::current(window);
    WRAPPED_LINES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(&(.., lines)) = cache
            .iter()
            .find(|(k, t, s, w, _)| *k == key && t == text && *s == size && *w == width)
        {
            return lines;
        }
        #[cfg(test)]
        crate::views::LINE_LAYOUTS.with(|count| count.set(count.get() + 1));
        let style = window.text_style();
        let lines = window
            .text_system()
            .shape_text(
                SharedString::from(text.to_owned()),
                size,
                &[style.to_run(text.len())],
                Some(width),
                None,
            )
            .map_or(1, |lines| {
                lines
                    .iter()
                    .map(|line| line.wrap_boundaries.len() + 1)
                    .sum()
            });
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push((key, text.to_owned(), size, width, lines));
        lines
    })
}

/// The status words a file row shows (`render_working_row`).
const FILE_STATUS_WORDS: [&str; 6] = ["Conflict", "New", "Modified", "Deleted", "Renamed", "Type"];

/// The name a file row keeps whole at least, whatever leaves beside it: a
/// short name that nearly every repository's root holds, its capitals wider
/// than a lowercase name such as "notes.txt".
const FILE_NAME_FLOOR: &str = "README.md";

/// A file row's forms, widest first, as (status word, status tile, Stage or
/// Unstage control, bare status glyph, the glyph `gap_1` from the name): see
/// `WorkingForms::file_status`. The word leaves first; then the tile gives
/// way to its glyph, so the control stays; then the control leaves, and the
/// tile returns where it fits without it; then the bare glyph comes a
/// `gap_1` from the name; last the glyph leaves, the folder below the name
/// with it (`WorkingForms::file_folder`), only where the name's floor needs
/// the glyph's room.
pub(crate) const FILE_FORMS: [(bool, bool, bool, bool, bool); 7] = [
    (true, true, true, false, false),
    (false, true, true, false, false),
    (false, false, true, true, false),
    (false, true, false, false, false),
    (false, false, false, true, false),
    (false, false, false, true, true),
    (false, false, false, false, false),
];

/// The Staged and Unstaged headings' forms, widest first, as
/// (labelled action, glyph, name): see `WorkingForms::section_action_label`.
const SECTION_FORMS: [(bool, bool, bool); 5] = [
    (true, true, true),
    (false, true, true),
    (false, false, true),
    (false, true, false),
    (false, false, false),
];

impl GitTurtle {
    /// The commit title's length in characters as committed, which its
    /// counter reads and its long-title note follows: its text without the
    /// part an input method is still composing, its marked range, which is
    /// not yet text (Pinyin's letters become one character as they are
    /// committed). The counter counted it: while fcitx5 composed "U+4e2d" in
    /// an empty title it read "6/72 suggested", for what was committed as
    /// "中", one character (QA-92). Read once a frame, as the inspector
    /// renders.
    pub(super) fn title_length(&self, window: &mut Window, cx: &mut App) -> usize {
        use gpui::EntityInputHandler as _;
        self.commit_title.update(cx, |title, cx| {
            let marked = title.marked_text_range(window, cx);
            committed_length(&title.value(), marked)
        })
    }

    /// `WorkingForms` for an inspector `width` wide, whose list and composer
    /// lay their rows out as if `body` wide: less what the scroll cue's
    /// gutter takes beyond their trailing inset where they keep it, which
    /// the rows keep at their right (`WorkingForms::trailing`). Each text is
    /// laid out again only when it, the font or the sizes change, so a
    /// steady render asks the text system nothing.
    /// `short` is the composer's short form, whose heading names the branch,
    /// and `title_length` the title's committed length (`title_length`).
    pub(super) fn working_forms(
        &self,
        width: Pixels,
        body: Pixels,
        short: bool,
        title_length: usize,
        window: &Window,
        cx: &App,
    ) -> WorkingForms {
        use crate::appearance::{ui_size, ui_text};
        use crate::views::{LineKey, cached_text_width, cached_width, shaped_width};
        let key = LineKey::current(window);
        let rem = window.rem_size();
        let regular = window.text_style().font_weight;
        let measure = |text: &str, size: Pixels, weight: FontWeight| {
            shaped_width(text, size, weight, window).ceil()
        };
        let (gap, tight) = (rem * 0.5, rem * 0.25);
        // Every row's `px_3`, the inspector's one leading inset.
        let room = width - rem * 0.75 * 2.;
        // The same inset inside the body, beside any gutter it keeps.
        let body_room = body - rem * 0.75 * 2.;
        let control = ui_size(28.);
        let sum = |items: &[Pixels], gap: Pixels| {
            items.iter().copied().sum::<Pixels>() + gap * items.len().saturating_sub(1) as f32
        };

        // Directories, Stage and Unstage. Stage and Unstage wrap together,
        // below Directories, before they keep only their icons.
        let (staged, unstaged) = self.selection_counts();
        let (stage, unstage) = (format!("Stage {unstaged}"), format!("Unstage {staged}"));
        let pair = cached_text_width(
            &SELECTION_LABELS,
            &format!("{stage}\n{unstage}"),
            window,
            || measure(&stage, ui_text(12.), regular) + measure(&unstage, ui_text(12.), regular),
        );
        let compact_selection = ui_size(10.) * 4. + pair + tight > room;
        let directories = cached_width(&DIRECTORIES_LABEL, &key, || {
            measure("Directories", ui_text(12.), regular)
        }) + ui_size(10.) * 2.;
        let selection_rows = if compact_selection
            || directories + tight + ui_size(10.) * 4. + pair + tight <= room
        {
            1
        } else {
            2
        };
        // The tight row: the filter, then Actions' caret and Refresh, each a
        // 28 px control a `gap_1` apart.
        let toolbar_refresh = room - (control + tight) * 2. >= ui_size(80.);

        // The Changes header: its icon, label and count, then Actions and
        // Refresh at the trailing edge. The count is the one drawn, of the
        // status the shown rows index, and none on a marked tab or before a
        // status is read, where it takes no room and no gap: measured from
        // the status from before, or as "0", it gave Actions' label up
        // before the header was full.
        let chip = (self.shown_working_status())
            .filter(|_| !self.shown_tab_unavailable())
            .map_or(px(0.), |status| {
                let count = status.entries.len().to_string();
                gap + rem * 0.5 * 2.
                    + cached_text_width(&CHANGES_COUNT, &count, window, || {
                        measure(&count, ui_text(11.), FontWeight::MEDIUM)
                    })
            });
        let label = cached_width(&CHANGES_LABEL, &key, || {
            measure("Changes", ui_text(13.), FontWeight::SEMIBOLD)
        });
        let icon = px(17.);
        // The labelled compact helper: its padding either side, its label,
        // its 6 px gap and the caret, 0.875 rem square.
        let actions = (cached_width(&ACTIONS_LABEL, &key, || {
            shaped_width("Actions", ui_text(12.), regular, window)
        }) + ui_size(10.) * 2.
            + ui_size(6.)
            + rem * 0.875)
            .ceil();
        let refreshing = if self.status_task.is_some() {
            cached_width(&REFRESHING_LABEL, &key, || {
                measure("Refreshing…", ui_text(10.), regular)
            }) + gap
        } else {
            px(0.)
        };
        // `chip` carries the gap before it.
        let full = sum(&[icon, label], gap) + chip + gap + refreshing + actions + gap + control;
        let compact_actions = full > room;
        let (mut header_icon, mut header_label) = (true, true);
        if compact_actions {
            let trailing = control * 2. + tight;
            let fits = |leading: Pixels| leading + gap + trailing <= room;
            if !fits(sum(&[icon, label], gap) + chip) {
                header_icon = false;
                header_label = fits(label + chip);
            }
        }

        // The Staged and Unstaged headings, inside the file list's border and
        // its 1 px margin: the glyph, the group's name and count, and Unstage
        // all or Stage all at the trailing edge. Both take the first form in
        // which each fits.
        let (mut section_action_label, mut section_icon, mut section_label) = (true, true, true);
        if let Some((staged_rows, unstaged_rows)) = self.section_counts() {
            let [staged_name, unstaged_name, unstage_all, stage_all] =
                cached_width(&SECTION_LABELS, &key, || {
                    let name = |text| measure(text, ui_text(12.), FontWeight::SEMIBOLD);
                    let action = |text| measure(text, ui_text(12.), regular);
                    [
                        name("Staged"),
                        name("Unstaged"),
                        action("Unstage all"),
                        action("Stage all"),
                    ]
                });
            let count = |cache, rows: usize| {
                let text = rows.to_string();
                cached_text_width(cache, &text, window, || {
                    measure(&text, ui_text(11.), regular)
                })
            };
            // The labelled helper: its padding either side, icon and gap.
            let labelled = |text: Pixels| ui_size(10.) * 2. + ui_size(16.) + ui_size(6.) + text;
            let rows = [
                (
                    staged_name,
                    count(&STAGED_HEADING_COUNT, staged_rows),
                    labelled(unstage_all),
                ),
                (
                    unstaged_name,
                    count(&UNSTAGED_HEADING_COUNT, unstaged_rows),
                    labelled(stage_all),
                ),
            ];
            let section_room = body_room - px(3.);
            let fits = |(action_label, glyph, label): (bool, bool, bool)| {
                rows.iter().all(|&(name, count, action)| {
                    let glyph = if glyph { px(15.) + gap } else { px(0.) };
                    let name = if label { name + gap } else { px(0.) };
                    glyph + name + count + gap + if action_label { action } else { control }
                        <= section_room
                })
            };
            (section_action_label, section_icon, section_label) = SECTION_FORMS
                .into_iter()
                .find(|&form| fits(form))
                .unwrap_or((false, false, false));
        }

        // A file row, inside the list's 1 px margin and its border either
        // side: its leading inset, the list's (`PANE_INSET` scaled: its `pl`
        // and the 2 px selection marker), the 26 px status tile, the name,
        // then the status word and the Stage or Unstage control, and `pr_3`.
        // So the name keeps its floor, the row takes the first of
        // `FILE_FORMS` that fits: decoration gives way before an action,
        // and the name, the content, last.
        let [name_floor, status_word] = cached_width(&FILE_ROW_TEXTS, &key, || {
            let widest = FILE_STATUS_WORDS
                .iter()
                .map(|word| measure(word, ui_text(10.), regular))
                .fold(px(0.), Pixels::max);
            [
                measure(FILE_NAME_FLOOR, ui_text(12.), FontWeight::MEDIUM),
                widest,
            ]
        });
        let file_room = body - px(3.) - ui_size(crate::appearance::PANE_INSET) - rem * 0.75;
        let fits = |(word, tile, action, glyph, close): (bool, bool, bool, bool, bool)| {
            let lead = if tile {
                px(26.) + gap
            } else if glyph {
                px(16.) + if close { tight } else { gap }
            } else {
                px(0.)
            };
            let word = if word { gap + status_word } else { px(0.) };
            let action = if action { gap + control } else { px(0.) };
            lead + name_floor + word + action <= file_room
        };
        let (file_status, file_tile, file_action, file_glyph, file_glyph_close) = FILE_FORMS
            .into_iter()
            .find(|&form| fits(form))
            .unwrap_or((false, false, false, false, false));

        // The composer heading: "Commit to" and at least the branch's first
        // character and ellipsis, a truncated line keeping the characters
        // that fit strictly before its ellipsis, as `scope_name_min_width`
        // measures a cut scope name.
        // A marked tab's composer, and one whose status is not read yet,
        // has no staged count to show, and the heading measures only what it
        // draws.
        let branch = self.composer_branch();
        let (mut heading_icon, mut heading_badge) = (true, self.composer_counted());
        if short {
            let heading = branch.heading();
            let heading_min = cached_text_width(&HEADING_MIN, &heading, window, || {
                let size = ui_text(13.);
                let whole = shaped_width(&heading, size, FontWeight::SEMIBOLD, window).ceil();
                branch
                    .name()
                    .and_then(|branch| branch.chars().next())
                    .map_or(whole, |first| {
                        let cut = format!("Commit to {first}…");
                        (shaped_width(&cut, size, FontWeight::SEMIBOLD, window).floor() + px(1.))
                            .min(whole)
                    })
            });
            if heading_badge {
                let text = format!("{} staged", self.working_paths.staged_count);
                let badge = rem * 0.375 * 2.
                    + cached_text_width(&STAGED_BADGE, &text, window, || {
                        measure(&text, ui_text(10.), FontWeight::MEDIUM)
                    });
                if sum(&[px(16.), heading_min, badge], gap) > body_room {
                    heading_icon = false;
                    heading_badge = sum(&[heading_min, badge], gap) <= body_room;
                }
            } else if sum(&[px(16.), heading_min], gap) > body_room {
                heading_icon = false;
            }
        }

        // The title's line: "Title", then its counter at the trailing edge.
        let title = cached_width(&TITLE_NAME, &key, || {
            measure("Title", ui_text(11.), FontWeight::MEDIUM)
        });
        let counter = title_counter(title_length);
        let counter = cached_text_width(&TITLE_COUNTER, &counter, window, || {
            measure(&counter, ui_text(11.), regular)
        });
        let counter_word = title + gap + counter <= body_room;
        // The description's label: "Description", `gap_1`, "· optional".
        let description_note = cached_width(&DESCRIPTION_LABEL, &key, || {
            measure("Description", ui_text(11.), FontWeight::MEDIUM)
                + tight
                + measure("· optional", ui_text(11.), regular)
        }) <= body_room;

        // The commit action, as wide as the composer: the kit's Button at its
        // default size, `px_2p5` either side, its 16 px icon, `gap_2` and its
        // label at 1 rem, inside the 1 px edge a disabled action keeps.
        let label = self.commit_action_label(cx);
        let label = cached_text_width(&COMMIT_LABEL, &label, window, || {
            measure(&label, rem, regular)
        });
        let compact_commit = rem * 0.625 * 2. + px(16.) + gap + label + px(2.) > body_room;
        let word = cached_width(&COMMIT_WORD, &key, || measure("Commit", rem, regular));
        let commit_icon =
            !compact_commit || rem * 0.625 * 2. + px(16.) + gap + word + px(2.) <= body_room;
        WorkingForms {
            compact_selection,
            selection_rows,
            toolbar_refresh,
            compact_actions,
            header_icon,
            header_label,
            section_action_label,
            section_icon,
            section_label,
            file_status,
            file_tile,
            file_action,
            file_glyph,
            file_glyph_close,
            file_folder: file_tile || file_glyph,
            heading_icon,
            heading_badge,
            counter_word,
            description_note,
            compact_commit,
            commit_icon,
            trailing: width - body,
        }
    }

    /// The Changes filter's placeholder fitted to its field, for the field's
    /// positioned wrapper in either form: the one row of the tight form,
    /// where the field can be 86 px at 18 pt, or its own row above the
    /// selection controls.
    pub(crate) fn fit_filter_placeholder(&self) -> impl IntoElement {
        placeholder_fit(
            self.working_filter.clone(),
            &FILTER_FIT,
            &[FILTER_PLACEHOLDER, FILTER_SHORT_PLACEHOLDER],
            12.,
        )
    }

    /// The branch the composer commits to, as the branch picker reads it:
    /// the one checked out, or "detached HEAD"; while the status is not read
    /// yet ([`Self::working_status_unread`]), the one the accepted snapshot
    /// found checked out, or no claim where it found none, as no status read
    /// says yet whether HEAD is detached. Unavailable where the shown tab is
    /// marked, whose branch would be the one from the last read
    /// ([`GitTurtle::header_status`]). With no status read yet, it said
    /// "Commit to detached HEAD" while the picker named the branch.
    pub(super) fn composer_branch(&self) -> ComposerBranch<'_> {
        if self.shown_tab_unavailable() {
            return ComposerBranch::Unavailable;
        }
        match (self.header_status())
            .and_then(|status| status.branch.as_deref())
            .or_else(|| self.unread_branch())
        {
            Some(branch) => ComposerBranch::Named(branch),
            None if self.working_status_unread() => ComposerBranch::Reading,
            None if self.working_status_not_read() => ComposerBranch::NotRead,
            None => ComposerBranch::Named("detached HEAD"),
        }
    }

    /// Whether the composer's staged count is read: none on a marked tab,
    /// whose count would be the last read's, nor while the status is not
    /// read, being read or not, which it once counted as "0 staged".
    pub(super) fn composer_counted(&self) -> bool {
        !self.shown_tab_unavailable()
            && !self.working_status_unread()
            && !self.working_status_not_read()
    }

    /// The commit action's label: what it commits, or why it cannot. It
    /// reads "Working…" only once a write looks busy (`BusyLook`), as the
    /// action dims only then: it read so the moment any write started, a
    /// quick Stage's too, for the one frame before its rows landed.
    pub(crate) fn commit_action_label(&self, cx: &App) -> String {
        let staged = self.working_paths.staged_count;
        if self.operation_shown().is_some() {
            "Working…".to_owned()
        } else if self.shown_tab_unavailable() {
            // Whatever is read or kept is from before the mark.
            "Changes unavailable".to_owned()
        } else if self.work_status.is_none()
            || self.working_filter_waiting()
            || self.working_paths.error.is_some()
        {
            // Rows kept while new ones are prepared keep their counts, and
            // the action keeps its label (disabled until they land).
            if self.working_filter_waiting() {
                "Filtering working paths…"
            } else if self.working_read_pending() || self.working_status_unread() {
                READING_WORKING_TREE
            } else {
                "Changes unavailable"
            }
            .to_owned()
        } else if self.working_paths.conflicted {
            "Resolve conflicts to commit".to_owned()
        } else if !self
            .profile
            .as_ref()
            .is_some_and(|p| !p.name.is_empty() && !p.email.is_empty())
        {
            "Set your commit identity".to_owned()
        } else if staged == 0 {
            "Stage files to commit".to_owned()
        } else if self.commit_title.read(cx).value().trim().is_empty() {
            "Write a commit title".to_owned()
        } else {
            format!("Commit {}", crate::counted(staged, "file", "files"))
        }
    }

    /// The full selection controls' height at the inspector's `width`, as
    /// `render_working_selection` lays them out: its padding, the filter's
    /// field, the selection rows, the selection count's wrapped lines and any
    /// filtering notice, each a `gap_1` apart.
    pub(super) fn working_controls_height(
        &self,
        forms: WorkingForms,
        width: Pixels,
        window: &Window,
    ) -> f32 {
        use crate::appearance::{ui_size, ui_text};
        let rem = window.rem_size();
        let room = width - rem * 0.75 * 2.;
        let gap = rem * 0.25;
        let line = |size: Pixels| window.text_style().line_height.to_pixels(size.into(), rem);
        let rows = forms.selection_rows as f32;
        let mut height = rem * 0.5 * 2. + rem * 2. + gap + ui_size(28.) * rows + gap * (rows - 1.);
        let (staged, unstaged) = self.selection_counts();
        let count = format!(
            "{} selected · filtering clears selection",
            staged + unstaged
        );
        let mut texts = vec![(count, ui_text(10.))];
        if self.working_filter_waiting() {
            texts.push(("Filtering working paths…".into(), ui_text(11.)));
        }
        if let Some(error) = &self.working_paths.error {
            texts.push((error.clone(), ui_text(11.)));
        }
        if self
            .shown_working_status()
            .is_some_and(|status| status.untracked_directories_collapsed)
        {
            texts.push((
                crate::working_selection::COLLAPSED_UNTRACKED_NOTE.into(),
                ui_text(11.),
            ));
        }
        for (text, size) in texts {
            height += gap + line(size) * wrapped_lines(&text, size, room, window) as f32;
        }
        f32::from(height)
    }

    /// The inspector's `WorkingFit` at its measured `height` and `width`,
    /// where the list/composer body needs `body`: the list's floor and, with
    /// the composer, the composer's least height with its heading
    /// (`ComposerMetrics::least`).
    pub(super) fn working_fit(
        &self,
        forms: WorkingForms,
        height: Pixels,
        width: Pixels,
        body: f32,
        window: &Window,
    ) -> WorkingFit {
        let height = f32::from(height);
        let full = self.working_controls_height(forms, width, window) + WORKING_HEADER;
        if full + body <= height {
            return WorkingFit {
                tight: false,
                heading: true,
            };
        }
        WorkingFit {
            tight: true,
            heading: working_toolbar_height(window) + body <= height,
        }
    }

    /// The height the composer's scrolling fields take, `width` wide, but for
    /// the description's field: the title's rows and any note below them,
    /// the Description section's label and hint with the gaps around its
    /// field (`description_section`), the guidance after it, and the gap
    /// above the commit action, wrapped texts laid out once per text, size
    /// and width (`wrapped_lines`), and where among them the stops below the
    /// title begin. `shown`: the list shows a status's rows, its own or
    /// those kept while a newer one's are prepared. `title_length`: the
    /// title's committed length (`title_length`).
    pub(super) fn composer_rows(
        &self,
        metrics: &ComposerMetrics,
        width: Pixels,
        identity_ready: bool,
        shown: bool,
        title_length: usize,
        window: &Window,
    ) -> (Pixels, ComposerStops) {
        use crate::appearance::{ui_size, ui_text};
        let rem = window.rem_size();
        let gap = metrics.gap;
        // Every row's `px_3`, the inspector's one leading inset.
        let room = width - rem * 0.75 * 2.;
        let lines =
            |text: &str, size: Pixels, room: Pixels| wrapped_lines(text, size, room, window) as f32;
        let mut rows = metrics.title_rows();
        if title_length > 72 {
            rows += gap + metrics.small * lines(LONG_TITLE_NOTE, ui_text(10.), room);
        }
        let description = rows;
        rows += self.description_section(metrics, width, window);
        let retry = rows;
        // The guidance after it, which the section leaves room for.
        if self.draft_save_error.is_some() {
            rows += gap
                + metrics.small * lines(DRAFT_SAVE_NOTE, ui_text(10.), room)
                + rem * 0.25
                + ui_size(28.);
        }
        let identity = rows;
        if !identity_ready && shown {
            rows += gap + ui_size(28.);
        }
        if self.working_paths.conflicted {
            let text = room - px(15.) - rem * 0.5;
            rows += gap + px(15.).max(metrics.label * lines(CONFLICT_NOTE, ui_text(11.), text));
        }
        let stops = ComposerStops {
            description,
            retry,
            identity,
        };
        (rows + metrics.gap, stops)
    }

    /// The Description section's rows in the composer's fields, `width`
    /// wide, but for its field: the gap that leads it, its label, and the
    /// hint, a gap either side of the field.
    pub(super) fn description_section(
        &self,
        metrics: &ComposerMetrics,
        width: Pixels,
        window: &Window,
    ) -> Pixels {
        let gap = metrics.gap;
        // Every row's `px_3`, the inspector's one leading inset.
        let room = width - window.rem_size() * 0.75 * 2.;
        let size = crate::appearance::ui_text(10.);
        gap + metrics.label
            + gap
            + gap
            + metrics.small * wrapped_lines(self.description_hint(), size, room, window) as f32
    }

    /// The hint below the commit's Description, which is also that field's
    /// accessible description.
    pub(super) fn description_hint(&self) -> &'static str {
        if self.working_paths.staged_count == 0 {
            UNSTAGED_HINT
        } else {
            STAGED_HINT
        }
    }

    /// The counts the Staged and Unstaged headings show, the first row and
    /// the first Unstaged one, found by bisection: the rows hold every Staged
    /// row before every Unstaged one.
    pub(super) fn section_counts(&self) -> Option<(usize, usize)> {
        let area = |row: &WorkingRow| match row {
            WorkingRow::Heading(area, _)
            | WorkingRow::Directory(_, area)
            | WorkingRow::File(_, area) => *area,
        };
        let unstaged = self
            .working_rows
            .partition_point(|row| area(row) == ChangeArea::Staged);
        match (self.working_rows.first(), self.working_rows.get(unstaged)) {
            (Some(WorkingRow::Heading(_, staged)), Some(WorkingRow::Heading(_, unstaged))) => {
                Some((*staged, *unstaged))
            }
            _ => None,
        }
    }

    /// Brings the heading whose Stage all or Unstage all confirms its write
    /// into the list's view once the rows that write produced arrive
    /// (`schedule_working_filter` after the explicit refresh that follows
    /// it), so its Staged or Unstaged is seen on the control that was
    /// pressed. Stage all moves every file into Staged above its own
    /// heading, which went past the viewport's foot with its confirmation
    /// still on it, and centring a selected file could carry Unstage all's
    /// heading above the top. The list moves in one frame, the least that
    /// shows the heading whole, and only so far as `selected`, the selected
    /// file's row, stays in view, as it does when lists change: where the
    /// two cannot be seen together, the selected file keeps the place the
    /// refresh gives it, and the outcome is still announced and kept in the
    /// status line.
    pub(crate) fn reveal_confirming_heading(
        &self,
        selected: Option<usize>,
        window: &Window,
        cx: &App,
    ) {
        let Some(heading) = self.confirming_heading(cx) else {
            return;
        };
        // A list never laid out has no viewport to reveal anything in.
        let Some(size) = self.working_scroll.0.borrow().last_item_size else {
            return;
        };
        reveal_heading(
            &self.working_scroll,
            size.item.height,
            window.pixel_snap(px(self.settings.density.file_row_height())),
            self.working_rows.len(),
            selected,
            heading,
        );
    }

    /// The row of the heading whose Stage all or Unstage all reads its
    /// confirmation now, if any. After Stage all moves every unstaged change
    /// into Staged, keep the Staged (N) · Unstage all heading visible.
    pub(super) fn confirming_heading(&self, cx: &App) -> Option<usize> {
        let exact = [ChangeArea::Staged, ChangeArea::Unstaged]
            .into_iter()
            .filter(|area| copy_feedback::confirmed(&confirmations::all(&self.path, *area), cx))
            .find_map(|confirming| {
                self.working_rows.iter().position(
                    |row| matches!(row, WorkingRow::Heading(area, _) if *area == confirming),
                )
            });
        if exact.is_some() {
            return exact;
        }
        // When Stage all clears the Unstaged group completely, reveal the Staged
        // heading so the user immediately sees Staged (N) · Unstage all.
        if copy_feedback::confirmed(&confirmations::all(&self.path, ChangeArea::Unstaged), cx) {
            return self.working_rows.iter().position(
                |row| matches!(row, WorkingRow::Heading(ChangeArea::Staged, count) if *count > 0),
            );
        }
        None
    }
}

/// Scrolls `scroll`, a list of `rows` rows `row` tall in a `viewport` tall
/// view, to show row `heading` as [`heading_reveal`] decides, beside the
/// `selected` row. The move replaces any scroll the list was about to make,
/// such as the refresh's centring of the selected row, which the decision
/// accounts for, and lands when the list is next laid out, with its viewport
/// then.
pub(super) fn reveal_heading(
    scroll: &UniformListScrollHandle,
    viewport: Pixels,
    row: Pixels,
    rows: usize,
    selected: Option<usize>,
    heading: usize,
) {
    let top = -scroll.0.borrow().base_handle.offset().y;
    match heading_reveal(top, viewport, row, rows, selected, heading) {
        Some(Reveal::Nearest) => scroll.scroll_to_item(heading, ScrollStrategy::Nearest),
        Some(Reveal::Edge(strategy)) => scroll.scroll_to_item_strict(heading, strategy),
        None => {}
    }
}

/// The look of a row's control drawn as a picture of itself
/// (`render_working_row` without `RowControls`): its resting
/// label, and a pressed fill that is its resting fill, so a press on the row
/// in flight lights nothing. The kit applies a Button's pressed style to any
/// Button that is not disabled, the picture's among them, and the still
/// pointer's variant keeps the shared pressed fill: its control acts on the
/// keyboard's press, and on the pointer's once the pointer has moved.
pub(super) fn picture_control_variant(
    p: appearance::Palette,
    cx: &App,
) -> gpui_kit::component::button::ButtonVariant {
    gpui_kit::component::button::ButtonVariant::Custom(
        gpui_kit::component::button::ButtonCustomVariant::new(cx)
            .foreground(rgb(p.control_label()).into()),
    )
}

/// A Working list control whose pointer presses can be passed over
/// (`GitTurtle::passes_over_press`): a row's Stage or Unstage, a heading's
/// Stage all or Unstage all.
pub(super) trait PressedThrough {
    /// The control with `press` as its click and, where `assistive`, as an
    /// assistive technology's Click too, which `press` is given as the
    /// keyboard's click is. Left to GPUI, that Click is a pointer's press and
    /// release made up at the control's centre, with no move before it: it
    /// would be passed over wherever the rows had moved under the pointer it
    /// stands in for, as after the Click before it, though it names its
    /// control and so aims at it. `assistive` only where the control is not
    /// refused, so one announced unavailable offers no Click.
    fn pressed_through(
        self,
        assistive: bool,
        press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self;
}

impl PressedThrough for Button {
    fn pressed_through(
        self,
        assistive: bool,
        press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let press = Rc::new(press);
        let control = self.on_click({
            let press = press.clone();
            move |event, window, cx| press(event, window, cx)
        });
        if !assistive {
            return control;
        }
        control.on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
            press(&ClickEvent::default(), window, cx)
        })
    }
}

/// How the Working list scrolls to show a confirming heading whole
/// ([`GitTurtle::reveal_confirming_heading`]). The list places the heading
/// when it is next laid out, with the viewport it is drawn in then, which
/// the frames around a write change from the one last drawn: the busy
/// composer and the controls above the list are measured again, and a
/// 1000 × 1400 test window's list went from 681 to 660 px as Stage all's
/// rows arrived.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reveal {
    /// The least move that shows it, which keeps a selected file the list
    /// shows now in view.
    Nearest,
    /// The edge of the viewport on the selected file's side, `Bottom` below
    /// it or `Top` above it, for a selected file the list does not show
    /// now and would centre.
    Edge(ScrollStrategy),
}

/// How a list of `rows` rows `row` tall, last drawn `viewport` tall and
/// scrolled to `top`, shows row `heading`: where no file is selected, by
/// the least move; with the `selected` row, only where the two fit in the
/// viewport together with half a row to spare for the viewport's next
/// height, by the least move where the list shows that row now and
/// otherwise with the heading at the edge beside it. `None` leaves the
/// selected row where the refresh puts it.
fn heading_reveal(
    top: Pixels,
    viewport: Pixels,
    row: Pixels,
    rows: usize,
    selected: Option<usize>,
    heading: usize,
) -> Option<Reveal> {
    let Some(selected) = selected else {
        return Some(Reveal::Nearest);
    };
    let span = row * (heading.abs_diff(selected) + 1) as f32;
    if span > viewport - row / 2. {
        return None;
    }
    let top = top.clamp(
        Pixels::ZERO,
        (row * rows as f32 - viewport).max(Pixels::ZERO),
    );
    let start = row * selected as f32;
    // Within a hundredth of a pixel, as layout rounds.
    if start >= top - px(0.01) && start + row <= top + viewport + px(0.01) {
        Some(Reveal::Nearest)
    } else if heading > selected {
        Some(Reveal::Edge(ScrollStrategy::Bottom))
    } else {
        Some(Reveal::Edge(ScrollStrategy::Top))
    }
}

/// The tight form's one row: the filter's field beside 28 px controls, with
/// a `py_1` above and below that holds a focused control's ring.
fn working_toolbar_height(window: &Window) -> f32 {
    let rem = window.rem_size();
    f32::from(rem * 0.25 * 2. + (rem * 2.).max(crate::appearance::ui_size(28.)))
}

/// The title counter's whole text, for a title `length` characters long.
pub(super) fn title_counter(length: usize) -> String {
    format!("{length}/72 suggested")
}

/// How many characters of `text` lie outside `marked`, the UTF-16 range an
/// input method is composing in it, if any: the text as committed.
fn committed_length(text: &str, marked: Option<std::ops::Range<usize>>) -> usize {
    let Some(marked) = marked else {
        return text.chars().count();
    };
    let mut at = 0;
    text.chars()
        .filter(|character| {
            let start = at;
            at += character.len_utf16();
            !marked.contains(&start)
        })
        .count()
}

pub(super) fn commit_composer_height(available: f32, row_height: f32, preferred: f32) -> f32 {
    let available = available.max(0.);
    // Reserve several visible rows at ordinary sizes and share very short
    // bodies equally. The scrolling composer must never consume the list.
    let list_reserve = (row_height * 3.5)
        .max(available * 0.30)
        .min(available * 0.50);
    // The cap scales with the interface size, as the composer's rows do.
    preferred
        .min(f32::from(crate::appearance::ui_size(440.)))
        .min(available - list_reserve)
}

fn split_commit_template(text: &str) -> (String, String) {
    let mut lines = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .skip_while(|line| line.trim().is_empty());
    let title = lines
        .next()
        .map(|l| l.trim().to_owned())
        .unwrap_or_default();
    let body_lines: Vec<&str> = lines.skip_while(|line| line.trim().is_empty()).collect();
    let body = body_lines.join("\n").trim_end().to_owned();
    (title, body)
}

impl GitTurtle {
    pub(crate) fn current_commit_draft(&self, cx: &App) -> CommitDraft {
        CommitDraft {
            title: self.commit_title.read(cx).value().to_string(),
            description: self.commit_message.read(cx).value().to_string(),
        }
    }

    pub(crate) fn persist_commit_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(worktree) = self.draft_repository.clone() else {
            return;
        };
        let draft = self.current_commit_draft(cx);
        self.save_commit_draft(worktree, draft, window, cx);
        cx.notify();
    }

    pub(super) fn save_commit_draft(
        &mut self,
        worktree: PathBuf,
        draft: CommitDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if draft.is_empty() {
            self.commit_drafts.remove(&worktree);
        } else {
            self.commit_drafts.insert(worktree.clone(), draft.clone());
        }
        let Some(response) =
            self.draft_saver
                .queue(&self.preferences_writer, worktree.clone(), draft)
        else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // A save that ends as the last did draws nothing new: each
                // tab switch saves the draft it leaves, and its end drew the
                // tab shown again once more.
                let error = match result {
                    Ok(()) => None,
                    Err(commit_drafts::DraftSaveFailure::Busy) => {
                        this.ask_again_to_save_commit_draft(worktree, window, cx);
                        return;
                    }
                    Err(commit_drafts::DraftSaveFailure::Failed(error)) => Some(error),
                };
                if this.draft_save_error != error {
                    this.draft_save_error = error;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Asks again, after the wait, for the drafts a full queue refused: the
    /// person typed them but asked for no save, so a writer that is merely
    /// behind is not a failure. Asking for `worktree`'s newest draft schedules
    /// every other draft still waiting.
    pub(super) fn ask_again_to_save_commit_draft(
        &mut self,
        worktree: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_saver.retry.is_some() {
            return;
        }
        let retry = self.retry_refused_save(window, cx, move |this, window, cx| {
            this.draft_saver.retry = None;
            if !this.draft_saver.is_pending() {
                return;
            }
            let draft = this
                .commit_drafts
                .get(&worktree)
                .cloned()
                .unwrap_or_default();
            this.save_commit_draft(worktree, draft, window, cx);
        });
        self.draft_saver.retry = Some(retry);
    }

    pub(crate) fn restore_commit_draft(
        &mut self,
        worktree: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_repository.as_ref() == Some(&worktree) {
            return;
        }
        self.persist_commit_draft(window, cx);
        let draft = self
            .commit_drafts
            .get(&worktree)
            .cloned()
            .unwrap_or_default();
        self.draft_repository = Some(worktree);
        self.commit_title
            .update(cx, |input, cx| input.set_value(draft.title, window, cx));
        self.commit_message.update(cx, |input, cx| {
            input.set_value(draft.description, window, cx)
        });
    }

    pub(super) fn clear_committed_draft(
        &mut self,
        worktree: &PathBuf,
        submitted_message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_repository.as_ref() == Some(worktree) {
            if self.current_commit_draft(cx).message() != submitted_message {
                return;
            }
            self.commit_title
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.commit_message
                .update(cx, |input, cx| input.set_value("", window, cx));
        } else if self
            .commit_drafts
            .get(worktree)
            .is_none_or(|draft| draft.message() != submitted_message)
        {
            return;
        }
        self.save_commit_draft(worktree.clone(), CommitDraft::default(), window, cx);
    }

    pub(crate) fn commit_staged_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != AppPage::Repository
            || self.mode != WorkspaceMode::Working
            || window.has_active_dialog(cx)
            || self.shown_tab_unavailable()
            || self.integration_state.is_some()
            || self.refuse_busy_press(cx)
        {
            return;
        }
        let Some(status) = self.work_status.as_ref() else {
            return;
        };
        let has_staged = status.entries.iter().any(|entry| entry.staged.is_some());
        let has_conflicts = status.entries.iter().any(|entry| entry.conflicted);
        let draft = self.current_commit_draft(cx);
        if !has_staged || has_conflicts || draft.title.trim().is_empty() {
            return;
        }
        let message = draft.message();
        self.write(
            WriteCommand::Commit { message },
            "Creating commit…",
            window,
            cx,
        );
    }

    pub(crate) fn commit_and_push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != AppPage::Repository
            || self.shown_tab_unavailable()
            || self.integration_state.is_some()
            || self.refuse_busy_press(cx)
        {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        let Some(status) = self.work_status.as_ref() else {
            return;
        };
        let has_staged = status.entries.iter().any(|entry| entry.staged.is_some());
        let has_conflicts = status.entries.iter().any(|entry| entry.conflicted);
        let draft = self.current_commit_draft(cx);
        if !has_staged || has_conflicts || draft.title.trim().is_empty() {
            return;
        }
        let remote = self.remote_name.read(cx).value().trim().to_owned();
        let remote_branch = self.remote_branch.read(cx).value().trim().to_owned();
        let local_branch = status.branch.clone().unwrap_or_default();
        if remote.is_empty() || remote_branch.is_empty() || local_branch.is_empty() {
            self.operation_error = Some(
                "Configure a branch and remote target in Targets before using Commit & Push."
                    .into(),
            );
            cx.notify();
            return;
        }
        self.pending_push_after_commit = Some((path, remote, local_branch, remote_branch));
        let message = draft.message();
        self.write(
            WriteCommand::Commit { message },
            "Creating commit…",
            window,
            cx,
        );
        // If `self.write` declined early (for example, missing/bare repo), clear
        // the armed follow-up push so a later ordinary Commit never pushes unexpectedly.
        if self.operation_busy.is_none() {
            self.pending_push_after_commit = None;
        }
    }

    pub(crate) fn insert_signoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.profile.as_ref() else {
            self.operation_error =
                Some("Git identity has not loaded yet. Wait a moment and try again.".into());
            cx.notify();
            return;
        };
        let name = profile.name.trim();
        let email = profile.email.trim();
        if name.is_empty() || email.is_empty() {
            self.operation_error = Some(
                "Set user.name and user.email in Git identity before adding Signed-off-by.".into(),
            );
            cx.notify();
            return;
        }
        let trailer = format!("Signed-off-by: {name} <{email}>");
        let existing = self.commit_message.read(cx).value().to_string();
        if existing.lines().any(|line| line.trim() == trailer) {
            return;
        }
        let trimmed = existing.trim_end();
        let updated = if trimmed.is_empty() {
            trailer
        } else {
            format!("{trimmed}\n\n{trailer}")
        };
        self.commit_message
            .update(cx, |input, cx| input.set_value(updated, window, cx));
        self.persist_commit_draft(window, cx);
    }

    pub(crate) fn apply_commit_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repository.clone() else {
            return;
        };
        let path = repo.path().to_owned();
        let response = self
            .operations
            .submit_read(move || repo.commit_template_text());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = response.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.path.as_ref() != Some(&path) {
                    return;
                }
                match result {
                    Ok(Some(template)) => {
                        let (title, body) = split_commit_template(&template);
                        if this.commit_title.read(cx).value().trim().is_empty() && !title.is_empty()
                        {
                            this.commit_title
                                .update(cx, |input, cx| input.set_value(title, window, cx));
                        }
                        if !body.is_empty() {
                            let existing = this.commit_message.read(cx).value().to_string();
                            let updated = if existing.trim().is_empty() {
                                body
                            } else {
                                format!("{}\n\n{body}", existing.trim_end())
                            };
                            this.commit_message
                                .update(cx, |input, cx| input.set_value(updated, window, cx));
                        }
                        this.persist_commit_draft(window, cx);
                    }
                    Ok(None) => {
                        this.operation_notice =
                            Some("No commit.template is configured for this repository.".into());
                        cx.notify();
                    }
                    Err(error) => {
                        this.operation_error = Some(crate::views::OperationFailure::of(&error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_recent_commit_messages(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repository.clone() else {
            return;
        };
        let path = repo.path().to_owned();
        let response = self
            .operations
            .submit_read(move || repo.recent_commit_messages(20));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = response.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.path.as_ref() != Some(&path) || this.page != AppPage::Repository {
                    return;
                }
                match result {
                    Ok(messages) => {
                        let owner = cx.entity().downgrade();
                        let messages = Arc::new(messages);
                        window.open_dialog(cx, move |dialog, window, cx| {
                            let p = palette(cx);
                            let owner = owner.clone();
                            let messages = Arc::clone(&messages);
                            let list = if messages.is_empty() {
                                native_accessibility::text(
                                    "recent-commit-messages-empty",
                                    "No recent commits found on this branch.",
                                )
                                .text_size(crate::appearance::ui_text(12.))
                                .text_color(rgb(p.muted))
                                .into_any_element()
                            } else {
                                native_accessibility::clips_children(
                                    div()
                                        .id("recent-commit-messages-list")
                                        .max_h(px(340.))
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .children(messages.iter().enumerate().map(|(ix, item)| {
                                            let subject = item.subject.clone();
                                            let body = item.body.clone();
                                            let short = short_oid(&item.oid);
                                            let owner = owner.clone();
                                            let path = path.clone();
                                            let label = format!("{} · {short}", item.subject);
                                            let accessible = format!(
                                                "Use commit message from {short}: {}",
                                                item.subject
                                            );
                                            button(("recent-commit-msg", ix), label, "", false)
                                                .debug_selector(move || {
                                                    format!("recent-commit-msg-{ix}")
                                                })
                                                .accessibility_label(accessible)
                                                .w_full()
                                                .on_click(move |_, window, cx| {
                                                    let subject = subject.clone();
                                                    let body = body.clone();
                                                    let path = path.clone();
                                                    let _ = owner.update(cx, |this, cx| {
                                                        if this.path.as_ref() == Some(&path) {
                                                            this.commit_title.update(
                                                                cx,
                                                                |input, cx| {
                                                                    input.set_value(
                                                                        subject, window, cx,
                                                                    )
                                                                },
                                                            );
                                                            this.commit_message.update(
                                                                cx,
                                                                |input, cx| {
                                                                    input
                                                                        .set_value(body, window, cx)
                                                                },
                                                            );
                                                            this.persist_commit_draft(window, cx);
                                                        }
                                                    });
                                                    window.close_dialog(cx);
                                                })
                                        })),
                                )
                                .into_any_element()
                            };
                            dialog
                                .title("Recent commit messages")
                                .width(appearance::dialog_width(px(540.), window))
                                .max_h(appearance::dialog_max_height(window))
                                .child(list)
                                .footer(crate::tags::dialog_dismiss_footer("Close"))
                        });
                    }
                    Err(error) => {
                        this.operation_error = Some(crate::views::OperationFailure::of(&error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn prefill_squash_message(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repository.clone() else {
            return;
        };
        if repo.path() != path {
            return;
        }
        let response = self.operations.submit_read(move || repo.squash_message());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(text))) = response.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.path.as_ref() != Some(&path) || !this.current_commit_draft(cx).is_empty() {
                    return;
                }
                let (title, body) = split_commit_template(&text);
                if !title.is_empty() {
                    this.commit_title
                        .update(cx, |input, cx| input.set_value(title, window, cx));
                }
                if !body.is_empty() {
                    this.commit_message
                        .update(cx, |input, cx| input.set_value(body, window, cx));
                }
                this.persist_commit_draft(window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn open_pull_options_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation_busy.is_some() || self.shown_tab_unavailable() {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        let remote = self.remote_name.read(cx).value().trim().to_owned();
        let branch = self.remote_branch.read(cx).value().trim().to_owned();
        if remote.is_empty() || branch.is_empty() {
            self.operation_error =
                Some("Configure a remote and remote branch in Targets before pulling.".into());
            cx.notify();
            return;
        }
        let strategy = std::rc::Rc::new(std::cell::Cell::new(
            gitturtle_core::PullStrategy::FastForwardOnly,
        ));
        let owner = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let p = palette(cx);
            let strategy = std::rc::Rc::clone(&strategy);
            let submit_strategy = std::rc::Rc::clone(&strategy);
            let owner = owner.clone();
            let path = path.clone();
            let remote_title = format!("Pull from {remote}/{branch}");
            let remote_submit = remote.clone();
            let branch_submit = branch.clone();
            let selected = strategy.get();
            dialog
                .title(remote_title)
                .width(appearance::dialog_width(px(480.), window))
                .max_h(appearance::dialog_max_height(window))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(crate::appearance::ui_text(12.))
                                .text_color(rgb(p.muted))
                                .child("Choose how Git should integrate upstream commits into the current branch."),
                        )
                        .children(gitturtle_core::PullStrategy::ALL.into_iter().map(|choice| {
                            let is_selected = selected == choice;
                            let strategy = std::rc::Rc::clone(&strategy);
                            button(
                                ("pull-strategy", choice as usize),
                                choice.label(),
                                if is_selected { "check" } else { "" },
                                is_selected,
                            )
                            .toggled(is_selected)
                            .accessibility_label(format!("Pull strategy: {}", choice.label()))
                            .debug_selector(move || format!("pull-strategy-{}", choice as usize))
                            .w_full()
                            .on_click(move |_, window, _| {
                                strategy.set(choice);
                                window.refresh();
                            })
                        })),
                )
                .footer(crate::tags::dialog_footer("Pull", Some("Cancel")))
                .on_ok(move |_, window, cx| {
                    let chosen = submit_strategy.get();
                    let remote = remote_submit.clone();
                    let branch = branch_submit.clone();
                    let path = path.clone();
                    let _ = owner.update(cx, |this, cx| {
                        if this.path.as_ref() != Some(&path) || this.operation_busy.is_some() {
                            return;
                        }
                        let origin = confirmations::sync("pull", &this.path, &[&remote, &branch]);
                        let label = match chosen {
                            gitturtle_core::PullStrategy::FastForwardOnly => {
                                "Pulling fast-forward…"
                            }
                            gitturtle_core::PullStrategy::Merge => "Pulling with merge…",
                            gitturtle_core::PullStrategy::Rebase => "Pulling with rebase…",
                            gitturtle_core::PullStrategy::RebaseAutostash => {
                                "Pulling with rebase + autostash…"
                            }
                        };
                        this.write_from(
                            WriteCommand::PullWithStrategy {
                                remote,
                                branch,
                                strategy: chosen,
                            },
                            label,
                            Some(origin.into()),
                            window,
                            cx,
                        );
                    });
                    true
                })
        });
    }

    pub(crate) fn project_event(
        &mut self,
        event: &projects::ProjectEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Naming a project changes app data only, so it stays available while
        // a Git operation runs on some repository.
        if let projects::ProjectEvent::Rename(path) = event {
            self.open_rename_project(path.clone(), window, cx);
            return;
        }
        // Choosing a folder starts nothing, so a running write leaves it
        // available as it leaves naming a project.
        if matches!(event, projects::ProjectEvent::ChooseFolder) {
            self.choose_project_folder(window, cx);
            return;
        }
        if self.operation_busy.is_some() {
            return;
        }
        match event {
            projects::ProjectEvent::ChooseFolder | projects::ProjectEvent::Rename(_) => {}
            projects::ProjectEvent::Open(path) => {
                // A marked tab's row reads its folder afresh, as Open and the
                // Local workspaces row do: through `open` it was a switch or
                // a return to the tab, which never clears the mark.
                if self.repository_tabs.is_marked(path) {
                    self.open_repository_tab(path.clone(), window, cx);
                } else if self
                    .repository
                    .as_ref()
                    .is_some_and(|repo| repo.path() == path)
                {
                    self.return_from_page(window, cx);
                } else {
                    self.limit = 500;
                    self.open(path.clone(), None, window, cx);
                }
            }
            projects::ProjectEvent::Back => self.return_from_page(window, cx),
            projects::ProjectEvent::Clone {
                source,
                destination,
                options,
            } => {
                if self.refuse_project_at_tab_limit(cx) {
                    return;
                }
                let source = source.clone();
                let destination = destination.clone();
                let options = options.clone();
                self.create_project(
                    "Cloning repository…",
                    destination.clone(),
                    move || {
                        GitRepository::clone_repository_with_options(
                            &source,
                            &destination,
                            &options,
                        )
                    },
                    window,
                    cx,
                );
            }
            projects::ProjectEvent::Create {
                destination,
                branch,
            } => {
                if self.refuse_project_at_tab_limit(cx) {
                    return;
                }
                let destination = destination.clone();
                let branch = branch.clone();
                self.create_project(
                    "Creating repository…",
                    destination.clone(),
                    move || GitRepository::init(&destination, &branch),
                    window,
                    cx,
                );
            }
        }
    }

    pub(super) fn create_project(
        &mut self,
        label: &'static str,
        destination: PathBuf,
        operation: impl FnOnce() -> anyhow::Result<GitRepository> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let accepted_path = self.path.clone();
        let accepted_page = self.page;
        self.operation_repository = Some(destination.clone());
        self.operation_busy = Some(label);
        self.operation_error = None;
        self.operation_notice = None;
        self.hub.update(cx, |hub, cx| hub.set_busy(true, cx));
        let activity_id =
            self.activity
                .begin(&destination, label, &destination.display().to_string());
        self.save_activity(window, cx);
        let control = self.begin_operation_control(window, cx);
        let activity_control = control.clone();
        let response = self.operations.submit_controlled(control, operation);
        self.operation_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| Err(anyhow::anyhow!("Repository operation stopped without a result. Inspect the destination before retrying.")));
            let _ = this.update_in(cx, |this, window, cx| {
                let explanation = result.as_ref().map(|_| "Repository operation completed.".into()).unwrap_or_else(|error| format!("{error:#}"));
                this.activity.finish(activity_id, result.is_ok(), activity_control.is_cancelled(), explanation.contains("without a result") || explanation.contains("timed out"), &explanation);
                this.save_activity(window, cx);
                this.operation_busy = None;
                this.operation_repository = None;
                this.finish_operation_control(window, cx);
                // The repository opened below reads afresh: `open` drops a
                // working read noted meanwhile, and would cancel at once a
                // quiet refresh started here.
                let opening = result.is_ok() && this.path == accepted_path && this.page == accepted_page;
                if !opening {
                    this.read_deferred_working(window, cx);
                }
                this.hub.update(cx, |hub, cx| hub.set_busy(false, cx));
                match result {
                    Ok(repo) => {
                        let done = if label.starts_with("Cloning") { "Repository cloned" } else { "Repository created" };
                        let name = this.project_name(repo.path());
                        if opening {
                            this.limit = 500; this.open(repo.path().to_owned(), None, window, cx);
                            this.operation_notice = Some(format!("{done} · {name}"));
                        } else {
                            this.register_completed_repository(repo.path().to_owned(), done, &name, window, cx);
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        this.hub.update(cx, |hub, cx| hub.set_error(Some(message.clone()), cx));
                        if this.path == accepted_path && this.page == accepted_page {
                            this.operation_error = Some(views::OperationFailure::of(&error));
                            this.operation_notice = None;
                        } else {
                            // One part: the path and Git's message are the user's and can hold " · ".
                            this.set_status_parts(&[&format!("Repository operation failed in {}: {message}", destination.display())]);
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn show_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_image_drag();
        // Cancels every review being prepared, which are reads, ended
        // rather than waited for, and runs the read Changes asked for
        // meanwhile, which their ends would have run.
        self.end_preparations(page_navigation::PageSwitch::Away, window, cx);
        if self.operation_busy.is_some() {
            return;
        }
        self.capture_page_return_focus(window, cx);
        self.page = AppPage::Projects;
        self.page_origin = AppPage::Repository;
        self.hub.update(cx, |hub, cx| {
            hub.set_busy(false, cx);
            hub.set_error(None, cx);
            hub.set_can_go_back(self.repository.is_some(), cx);
        });
        // Focus opens on the selected action tab, with its ring, inside the
        // page so the application's keys still reach the window's handlers.
        self.hub
            .update(cx, |hub, cx| hub.focus_selected_mode(window, cx));
        self.repaint_page(window, cx);
    }

    pub(crate) fn remember_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        #[cfg(not(test))]
        cx.add_recent_document(&path);
        let recent = self.begin_recent_project_save(&path);
        self.queue_recent_project_save(path, recent, window, cx);
    }

    /// Runs `retry` once [`REFUSED_SAVE_RETRY`] has passed, for a save the
    /// person did not ask for that the preference writer's full queue
    /// refused. The returned task ends the wait when it drops.
    pub(crate) fn retry_refused_save(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        retry: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(REFUSED_SAVE_RETRY).await;
            let _ = this.update_in(cx, retry);
        })
    }

    /// The UI generation rejects late replies, while the worker cancellation
    /// also bounds obsolete computation when no replacement preview is needed.
    pub(crate) fn invalidate_read(&mut self) {
        self.pause_history_search_for_read();
        self.cancel_automatic_read();
        self.generation = self.generation.wrapping_add(1);
        self.worker.cancel();
        self.task = None;
        self.loading = None;
    }

    /// Reads the shown repository's working state on the operation
    /// executor, in place of any status read in flight. While a write or a
    /// review's preparation runs there, in this repository or another tab's,
    /// a clone or a create included, the read waits for it to end instead
    /// ([`Self::read_deferred_working`]): queued behind it, each read only
    /// waited, each opening of Changes queued another, and once the
    /// executor's bounded queue was full the next was refused as busy, which
    /// took the shown rows away until something read again. One that
    /// replaces the read a write asked for as it ended
    /// (`status_after_write`), as Refresh or showing Working Changes then
    /// does, reads for that write in its place, so menus keep waiting for it
    /// (`write_unsettled`): replaced unmarked, the write's read was no longer
    /// counted, and a Working row's open menu was built again from the
    /// status the write had just changed before the new read landed.
    ///
    /// Behind a read the window no longer waits for, as Settings and
    /// Projects end the wait for a review's preparation whose read never
    /// ends, the read asked for waits in the executor's queue, and one asked
    /// for again while it waits, by whichever route, takes it over rather
    /// than queue another
    /// ([`operations::SerialExecutor::submit_read_once`]), so each
    /// repository keeps one slot at most: Projects, Back and Refresh pressed
    /// again and again during such a read once queued a read at each
    /// Refresh, until one was refused as busy and Changes lost its rows.
    pub(crate) fn refresh_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation_busy.is_some() {
            self.working_read_deferred = self.path.clone();
            return;
        }
        self.working_read_deferred = None;
        let Some(repo) = self.repository.clone() else {
            return;
        };
        self.cancel_automatic_read();
        self.ensure_local_watcher(true, window, cx);
        if self.mode == WorkspaceMode::Working {
            self.invalidate_read();
            // A partial write's diff stays shown while the status after it
            // is read ([`Self::land_partial_write`]).
            if !self.lands_partial_write(cx) {
                self.clear_preview();
                self.files.clear();
                self.file_paths.reset();
                self.selected_file = None;
            }
        }
        let for_write =
            self.status_task.is_some() && self.status_after_write == Some(self.work_generation);
        self.work_generation = self.work_generation.wrapping_add(1);
        let generation = self.work_generation;
        if for_write {
            self.status_after_write = Some(generation);
        }
        let path = repo.path().to_owned();
        self.status_task = None;
        let requested = self.request_status_read();
        // Marked already, a read that fails says what an Open would say
        // now, so the mark can state the current reason (`tab_mark_restated`).
        let marked = self
            .shown_tab_unavailable()
            .then(|| {
                self.repository_tabs
                    .reopen_root(&path, self.scope.as_ref().map(|scope| &scope.1))
            })
            .flatten();
        let response =
            self.operations
                .submit_read_once(&mut self.status_reads, path.clone(), move || {
                    worker::WorkingState::read(&repo).map_err(|error| match &marked {
                        Some((root, git_dir)) => worker::with_current_mark_reason(
                            error,
                            repo.path(),
                            root,
                            git_dir.as_ref(),
                        ),
                        None => error,
                    })
                });
        self.status_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Working-copy refresh ended without a result"
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.work_generation != generation || this.path.as_ref() != Some(&path) {
                    return;
                }
                this.status_task = None;
                match result {
                    Ok(state) => {
                        let from_write = this.status_after_write == Some(generation);
                        this.apply_worktree_state(state, false, from_write, requested, window, cx);
                    }
                    Err(error) => {
                        this.work_status = None;
                        // Said by the branch picker while no status is read
                        // (`working_status_not_read`).
                        this.working_read_failure =
                            Some(views::OperationFailure::of_read("Working tree", &error).banner());
                        this.working_paths.reset();
                        this.integration_state = None;
                        this.clear_working_rows(window, cx);
                        this.follow_working_menu(window, cx);
                        this.working_travel = Default::default();
                        this.working_selected = None;
                        if this.mode == WorkspaceMode::Working {
                            this.invalidate_read();
                            this.clear_preview();
                            this.files.clear();
                            this.file_paths.reset();
                            this.selected_file = None;
                        }
                        this.working_read_failed(error, window, cx);
                    }
                }
                this.try_automatic_refresh(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// What a failed working read says. Changes' Refresh is a passive reopen
    /// too: its repository gone from its root, the tab is read as History's
    /// Refresh reads it, whose failed Open marks it and says why, never as
    /// the work tree enclosing it. A tab marked already says why in its mark
    /// and the preview, and the read adds nothing beside it, as a quiet read
    /// adds nothing: with no repository found there, those say the reasons
    /// any folder that is not one gets, and this once said "is gone" beside
    /// them. Where the read found a reason of its own, the mark takes it in
    /// those same words, and where the mark has gone meanwhile the read's
    /// own failure says what it did.
    pub(crate) fn working_read_failed(
        &mut self,
        error: anyhow::Error,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let error = match error.downcast::<worker::MarkedReadFailed>() {
            Ok(failed) => {
                if self.tab_mark_restated(failed.reason, cx) {
                    return;
                }
                failed.read
            }
            Err(error) => error,
        };
        if error.is::<worker::RepositoryGone>() {
            self.tab_repository_gone(window, cx);
        } else {
            self.operation_error
                .get_or_insert_with(|| views::OperationFailure::of_read("Working tree", &error));
        }
    }

    /// Numbers a working-state read as it is asked for, the explicit read
    /// (`refresh_worktree`) and the quiet one (`try_automatic_refresh`)
    /// alike: its reply carries the number to [`Self::apply_worktree_state`],
    /// so a read asked for before a recovery review was refused, which may
    /// have read the working state before what the core refused for came,
    /// cannot say it has gone ([`Self::conflicts_ended`]).
    pub(crate) fn request_status_read(&mut self) -> u64 {
        self.status_requests += 1;
        self.status_requests
    }

    /// Applies a working-state read asked for as the `requested`th
    /// ([`Self::request_status_read`]), and returns whether its entries
    /// differ from those shown. `from_write` says a write asked for it as
    /// it ended, rather than Refresh or the local watcher.
    pub(crate) fn apply_worktree_state(
        &mut self,
        state: worker::WorkingState,
        quiet: bool,
        from_write: bool,
        requested: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let worker::WorkingState {
            status,
            profile,
            remotes,
            operation,
            bisect,
            read_from,
        } = state;
        let path = self.path.clone();
        // A paused integration read again as ended: a recovery refusal that
        // read the pause no longer holds.
        let ended = self.integration_state.is_some() && matches!(operation, Ok(None));
        self.integration_state = match operation {
            Ok(state) => state,
            Err(error) => {
                self.operation_error.get_or_insert_with(|| {
                    views::OperationFailure::of_read("Operation state", &error)
                });
                None
            }
        };
        self.bisect_state = bisect.ok().flatten();
        if ended {
            self.integration_ended(window, cx);
        }
        // A refusal for conflicts alone, which a pause's end keeps since it
        // resolves none of them (`integration_ended`), goes in the frame a
        // read finds none left, the window's and the recovery forms' alike
        // (`conflicts_ended`): it once stayed in the window's error until
        // dismissed, saying conflicts remained after they were resolved. A
        // read asked for before the refusal leaves it.
        if !status.entries.iter().any(|entry| entry.conflicted) {
            self.conflicts_ended(requested, window, cx);
        }
        let preferred = self.working_selected.and_then(|(index, area)| {
            self.work_status
                .as_ref()?
                .entries
                .get(index)
                .map(|entry| (entry.path.clone(), area))
        });
        if !quiet {
            self.conflict_drafts.retain(|(repository, file), _| {
                Some(repository) != path.as_ref()
                    || status
                        .entries
                        .iter()
                        .any(|entry| entry.conflicted && &entry.path == file)
            });
        }
        let entries_changed = self
            .work_status
            .as_ref()
            .is_none_or(|previous| previous.entries != status.entries);
        // The rows being read hold their place through a read from outside
        // the app and a write's quiet one. A write's own read centres its
        // row as it lands instead.
        let working_anchor = if entries_changed && (quiet || !from_write) {
            self.working_scroll_anchor(window)
        } else {
            None
        };
        if entries_changed {
            // The shown rows index the earlier status; they stay on screen,
            // with the cursor among them, until the new status's land.
            let shown = self
                .work_status
                .clone()
                .filter(|_| !self.working_rows.is_empty())
                .map(|status| (status, self.working_selected));
            self.working_paths.supersede(shown);
            self.working_selected = preferred.as_ref().and_then(|(path, area)| {
                status.entries.iter().enumerate().find_map(|(i, entry)| {
                    if !crate::working_selection::same_path(&entry.path, path) {
                        return None;
                    }
                    retained_area(
                        *area,
                        entry.staged.is_some(),
                        entry.unstaged.is_some() || entry.untracked || entry.conflicted,
                    )
                    .map(|area| (i, area))
                })
            });
        }
        let remotes = match remotes {
            Ok(remotes) => remotes,
            Err(error) => {
                self.operation_error.get_or_insert_with(|| {
                    views::OperationFailure::of_read("Remote configuration", &error)
                });
                Vec::new()
            }
        };
        let branch_changed = self.work_status.as_ref().is_none_or(|previous| {
            previous.branch != status.branch || previous.upstream != status.upstream
        });
        let (default_remote, default_branch) = remote_defaults(&status, &remotes);
        // A field given the value it holds only draws the window again, as
        // `set_value` notifies: a repository without a remote gave its empty
        // remote field an empty value on every quiet read, and a tab shown
        // again drew once more as its rescan landed.
        let defaults = |input: &Entity<InputState>, default: &str, cx: &App| {
            let value = input.read(cx).value();
            (branch_changed || value.is_empty()) && value.as_ref() != default
        };
        if defaults(&self.remote_name, &default_remote, cx) {
            self.remote_name
                .update(cx, |input, cx| input.set_value(default_remote, window, cx));
        }
        if defaults(&self.remote_branch, &default_branch, cx) {
            self.remote_branch
                .update(cx, |input, cx| input.set_value(default_branch, window, cx));
        }
        self.profile = match profile {
            Ok(profile) => Some(profile),
            Err(error) => {
                self.operation_error.get_or_insert_with(|| {
                    views::OperationFailure::of_read("Git identity", &error)
                });
                None
            }
        };
        self.work_status = Some(Arc::new(status));
        // The repository the status and remotes are of, which every capture
        // accepted later is compared with (`shows_another_repository`): the
        // one whose handle read them, as the window held it when it asked,
        // explicit and quiet reads alike. Taken from the handle held as the
        // read lands, a status read of one repository that landed after the
        // handle had moved to another was labelled with that other.
        self.working_identity = Some(read_from);
        self.working_read_failure = None;
        // A quiet refresh that changed nothing leaves the line to whatever it
        // last reported, an operation's outcome included.
        if self.mode == WorkspaceMode::Working && (entries_changed || !quiet) {
            self.status = self.working_summary();
        }
        if entries_changed {
            self.schedule_working_filter(
                working_anchor,
                !quiet,
                working_follow(quiet, from_write),
                crate::working_selection::Preparation::Status,
                window,
                cx,
            );
        } else if !self.working_paths.pending {
            // No new rows: a departed row whose write has finished did not
            // move. Rows still being prepared for an earlier status, as a
            // quiet refresh's after the write's own can find, may yet land
            // it, and they settle the departure when they do.
            self.land_working_row(None, cx);
        }
        self.remotes = remotes;
        if !quiet && self.mode == WorkspaceMode::Working {
            self.invalidate_read();
            // History's read in place, owed behind Changes, goes with the
            // rest and is asked for again.
            self.read_owed_history_in_place(window, cx);
            if let Some((index, area)) = self.working_selected {
                if self.shows_written_diff(index, area, cx) {
                    self.read_written_diff(index, area, window, cx);
                } else {
                    self.select_working(index, area, window, cx);
                }
            } else {
                self.clear_preview();
                self.files.clear();
                self.file_paths.reset();
                self.selected_file = None;
            }
        }
        entries_changed
    }

    /// Opens Working Changes. Switching pages only reads, so it stays
    /// available while a write runs, as History does: the page then shows
    /// the write's own busy look on its write controls, and its read waits
    /// for the write to end ([`Self::refresh_worktree`]). The switch once
    /// returned while any write ran, from the toggle drawn and announced
    /// available, its shortcut and the palette alike.
    ///
    /// Leaving History or Compare ends the reviews being prepared there, as
    /// every page switch does ([`Self::end_preparations`]): nothing they
    /// bring opens over the working list, while their read still ends, the
    /// window busy until then, and then reads the working state this page
    /// asked for ([`Self::dismiss_history_plans`]). Their forms and dialogs
    /// once opened over the working list.
    pub(crate) fn show_working(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_inspections(window, cx);
        self.forget_page_return();
        if self.repository.is_none() {
            self.show_projects(window, cx);
            return;
        }
        if self.mode != WorkspaceMode::Working {
            self.end_preparations(page_navigation::PageSwitch::ToChanges, window, cx);
            if self.mode == WorkspaceMode::History {
                self.history_sidebar = self.sidebar;
            }
            self.retained_history_files =
                Some((std::mem::take(&mut self.files), self.selected_file.take()));
            self.invalidate_read();
            self.clear_preview();
        }
        self.mode = WorkspaceMode::Working;
        self.status = self.working_summary();
        self.page = AppPage::Repository;
        self.sidebar = false;
        self.pane = Pane::Files;
        window.focus(&self.file_focus, cx);
        self.refresh_worktree(window, cx);
        cx.notify();
    }

    /// Drops the plans a recovery, rebase or branch action brings when
    /// its preparation, started in History or Compare, ends, as Changes
    /// opens over the view that asked for them ([`Self::show_working`]), or,
    /// `dismissed` false as History shows again before the preparation ends
    /// (`back_to_history`), wants them again, so the plan opens there. Kept
    /// dropped, History's action did nothing. Each preparation's start wants
    /// its plan again too (`cancel_recovery_read`,
    /// `cancel_interactive_rebase_action`, `cancel_branch_action`), so one
    /// Changes asks for opens there. Part of every page switch's set
    /// ([`Self::end_preparations`]).
    pub(crate) fn dismiss_history_plans(&mut self, dismissed: bool) {
        self.dismiss_recovery_read(dismissed);
        self.dismiss_interactive_rebase_action(dismissed);
        self.dismiss_branch_action(dismissed);
    }

    /// Reads the shown repository's working state if it asked for a read
    /// while a write or a review's preparation ran
    /// ([`Self::refresh_worktree`]) and none runs now. Every write, clone,
    /// create and preparation calls it as it ends, whichever repository it
    /// ran in: Changes may have been opened in another tab meanwhile, whose
    /// rows the write's own reads never touch. A clone or create that opens
    /// its repository leaves both to `open`, which drops the read, and whose
    /// snapshot reads afresh. Whatever cancels a preparation, whose end then
    /// never runs, reads it too: a form's Cancel, and Settings and Projects
    /// through [`Self::read_noted_working`] ([`Self::end_preparations`]),
    /// while a switch between History and Changes waits for the cancelled
    /// read to end and reads then. A tab switch or close drops the
    /// read instead (`retain_active_tab`, `close_repository_tab`), the tab
    /// reading quietly when it is shown again, and so does `open`, as
    /// History's Refresh calls it, whose snapshot reads the working state
    /// itself. A read another tab asked for is dropped too, as the shown one
    /// did not ask. A cancel once left the read noted, so Refresh never ran,
    /// or ran unasked at the end of a later preparation.
    ///
    /// Then the quiet refresh the running write or preparation refused
    /// starts ([`Self::try_automatic_refresh`]), or, behind a read just
    /// asked for here, starts as that read lands. A change reported during
    /// a review's preparation, or a tab restored during a Fetch in another
    /// with no watch registered behind it, once kept the history and rows
    /// last read after the end, until something else read them.
    pub(crate) fn read_deferred_working(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_noted_working(window, cx);
        self.try_automatic_refresh(window, cx);
    }

    /// The working read of [`Self::read_deferred_working`] without its
    /// quiet refresh, for Settings and Projects as they cancel a
    /// preparation ([`Self::end_preparations`]): off the repository page a
    /// quiet refresh is refused, and the return there starts it
    /// (`return_from_page`).
    pub(crate) fn read_noted_working(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation_busy.is_none() && self.working_read_deferred.is_some() {
            if self.working_read_deferred == self.path {
                self.refresh_worktree(window, cx);
            } else {
                self.working_read_deferred = None;
            }
        }
    }

    /// Whether the shown repository's working state is being read, or is to
    /// be read once a running write or preparation ends: by a status read,
    /// or by a quiet read, as Commit and Fetch refresh as they end
    /// (`read_after_write`), but for one an open inspection holds back
    /// ([`Self::quiet_read_reads_working`]). Changes once said "Changes
    /// unavailable" while such a read ran with no status shown, as if
    /// nothing would read it.
    pub(crate) fn working_read_pending(&self) -> bool {
        self.status_task.is_some()
            || self.quiet_read_reads_working()
            || (self.working_read_deferred.is_some() && self.working_read_deferred == self.path)
    }

    /// Whether the shown tab's working status is not read yet: none read,
    /// the tab not marked, and its read running, or the Open's snapshot
    /// read before it, with no repository installed yet, as on every Open
    /// until the status read lands. The branch picker then names the branch
    /// the accepted snapshot found checked out ([`Self::unread_branch`]),
    /// or reads "Reading…" before there is one, and Fetch, Pull and Push
    /// wait for the read, saying it as Changes does
    /// ([`READING_WORKING_TREE`]). With no status they once read a
    /// detached HEAD and no remote: "Detached HEAD", "Switch to a local
    /// branch before pulling or pushing" and "No configured remote
    /// selected · Check Targets", and until the snapshot landed they still
    /// did, its status read not yet started.
    pub(crate) fn working_status_unread(&self) -> bool {
        self.work_status.is_none()
            && !self.shown_tab_unavailable()
            && (self.working_read_pending()
                || (self.loading.is_some() && self.repository.is_none()))
    }

    /// The local branch the accepted snapshot found checked out, while the
    /// working status is not read yet ([`Self::working_status_unread`]),
    /// if it found one.
    pub(crate) fn unread_branch(&self) -> Option<&str> {
        if !self.working_status_unread() {
            return None;
        }
        (self.branches.iter())
            .find(|branch| branch.current && !branch.remote)
            .map(|branch| branch.name.as_str())
    }

    /// Whether the shown repository's working status is not read and no
    /// read of it runs: none read, a repository shown, the tab not marked
    /// and not reading ([`Self::working_status_unread`]), as after a
    /// working read that failed, a folder that lost its search permission
    /// among them (`gitturtle_core::CouldNotCheck`). Nothing then claims a
    /// branch or a detached HEAD: the branch picker reads "Not read" with
    /// the failure and offers no menu, the composer names no branch, and
    /// Fetch, Pull and Push refuse ([`NOT_READ_REASON`]). With no status
    /// they once fell to "Detached HEAD", "Switch to a local branch before
    /// pulling or pushing" and "No configured remote selected", while
    /// Changes said "Changes unavailable".
    pub(crate) fn working_status_not_read(&self) -> bool {
        self.work_status.is_none()
            && self.repository.is_some()
            && !self.shown_tab_unavailable()
            && !self.working_status_unread()
    }

    /// What the branch picker says of a working status not read
    /// ([`Self::working_status_not_read`]): the last working read's failure,
    /// where one is known, else that it is not read.
    pub(crate) fn working_read_failure(&self) -> &str {
        (self.working_read_failure.as_deref()).unwrap_or(crate::branch_actions::NOT_READ_SUBJECT)
    }

    /// Follows the working status not read as each frame is built, as
    /// [`Self::track_busy_look`] follows the busy spell: Fetch, Pull and Push
    /// refuse at once while it is read, and look refused only once the read
    /// has lasted [`BUSY_LOOK_DELAY`], so a read that lands sooner, as most
    /// do, never dims the bar; they dimmed the moment any read started. Not
    /// read with no read running, the look is shown at once, and a Refresh
    /// from there keeps it until its read lands, so the bar does not light
    /// up for the read only to dim again.
    pub(crate) fn track_unread_look(&mut self, cx: &mut Context<Self>) {
        if !self.working_status_unread() {
            self.unread_look = BusyLook {
                shown: self.working_status_not_read(),
                reveal: None,
            };
            return;
        }
        if self.unread_look.shown || self.unread_look.reveal.is_some() {
            return;
        }
        self.unread_look.reveal = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_LOOK_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.unread_look.shown = true;
                cx.notify();
            });
        }));
    }

    /// Whether what the working status not read refuses looks refused: at
    /// once where no read of it runs ([`Self::working_status_not_read`]),
    /// and once its read has lasted [`BUSY_LOOK_DELAY`] or a press it
    /// refused showed the look ([`Self::refuse_unread_press`]).
    pub(crate) fn unread_shown(&self) -> bool {
        self.working_status_not_read() || (self.unread_look.shown && self.working_status_unread())
    }

    pub(crate) fn fetch_remote_with_prune(
        &mut self,
        prune: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_unread_press(cx) {
            return;
        }
        let configured = self.remote_name.read(cx).value().trim().to_owned();
        let remote = if !configured.is_empty() {
            configured
        } else if let Some(first) = self.remotes.first() {
            first.name.clone()
        } else {
            "origin".to_owned()
        };
        self.write(
            WriteCommand::Fetch { remote, prune },
            if prune {
                "Fetching remote (prune)…"
            } else {
                "Fetching remote…"
            },
            window,
            cx,
        );
    }

    pub(crate) fn fetch_all_remotes(
        &mut self,
        prune: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_unread_press(cx) {
            return;
        }
        self.write(
            WriteCommand::FetchAll { prune },
            if prune {
                "Fetching all remotes (prune)…"
            } else {
                "Fetching all remotes…"
            },
            window,
            cx,
        );
    }

    /// Refuses a press of Fetch, Pull or Push while the working status is
    /// not read ([`Self::working_status_unread`],
    /// [`Self::working_status_not_read`]), showing the look at once, so the
    /// refusal and the look that says why come in the same frame, as
    /// [`Self::show_busy_look`] does for a write; returns whether it
    /// refused. Through the look's delay they took the press, as nothing
    /// refused it before they dimmed.
    pub(super) fn refuse_unread_press(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.working_status_unread() && !self.working_status_not_read() {
            return false;
        }
        if !self.unread_look.shown {
            self.unread_look.shown = true;
            self.unread_look.reveal = None;
            cx.notify();
        }
        true
    }

    /// Records `notice`, the outcome Git reported for a write in
    /// `repository`, in the status line, which keeps it for
    /// [`copy_feedback::RESTORE_AFTER`], the time the control that asked
    /// reads its confirmation, over what the reads after the write report:
    /// the refresh that follows it once wrote Changes' working summary over
    /// "Staged notes.txt" before the row's Staged had gone. Then the line
    /// reads what they reported. A newer outcome replaces it and restarts the
    /// time, and a write submitted ends it.
    pub(crate) fn record_outcome(
        &mut self,
        repository: &std::path::Path,
        notice: String,
        cx: &mut Context<Self>,
    ) {
        self.status = notice.clone();
        let expiry = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(copy_feedback::RESTORE_AFTER)
                .await;
            let _ = this.update(cx, |this, cx| {
                this.status_outcome = None;
                cx.notify();
            });
        });
        self.status_outcome = Some(StatusOutcome {
            repository: repository.to_owned(),
            text: notice,
            _expiry: expiry,
        });
    }

    /// The status bar's line on the Repository page: a read's error, else a
    /// write's outcome while it lasts and its repository is shown
    /// ([`Self::record_outcome`]), else the label of a read in progress,
    /// else the status.
    pub(crate) fn status_line(&self) -> &str {
        let outcome = self
            .status_outcome
            .as_ref()
            .filter(|outcome| self.path.as_ref() == Some(&outcome.repository))
            .map(|outcome| outcome.text.as_str());
        self.error
            .as_deref()
            .or(outcome)
            .or(self.loading)
            .unwrap_or(&self.status)
    }

    /// The write's outcome the status line reads while it is fresh, if it
    /// reads one ([`Self::status_line`]): the keyboard hints beside it give
    /// it their room (`GitTurtle::fit_status_bar`).
    pub(crate) fn fresh_outcome(&self) -> Option<&str> {
        let outcome = self.status_outcome.as_ref()?;
        (self.page == AppPage::Repository
            && self.error.is_none()
            && self.path.as_ref() == Some(&outcome.repository))
        .then_some(outcome.text.as_str())
    }

    /// The status bar's account of the working tree. Changes sets it when it
    /// is shown, refreshed or previewed, because History's figures describe a
    /// commit's files and a working preview holds only the previewed one.
    pub(crate) fn working_summary(&self) -> String {
        let Some(status) = &self.work_status else {
            return "Reading working changes…".into();
        };
        let changes = status.entries.len();
        let staged = status
            .entries
            .iter()
            .filter(|entry| entry.staged.is_some())
            .count();
        let said = crate::counted(changes, "working change", "working changes");
        match (changes, staged) {
            (0, _) => "No working changes".into(),
            (_, 0) => said,
            _ => format!("{said} · {staged} staged"),
        }
    }

    /// Selects the working row of `index` in `area` and reads its preview.
    /// Selecting activates nothing: a conflicted file's view opens with
    /// focus left where it is, unless the person's choice of the row asks
    /// for its draft ([`Self::activate_working_preview`]).
    pub(crate) fn select_working(
        &mut self,
        index: usize,
        area: ChangeArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_working_row(index, area, false, window, cx);
    }

    /// [`Self::select_working`] for a revision inspection's close, which
    /// restores Changes with this row selected and no preview: under an
    /// open dialog or sheet, the row's list becomes the modal's return
    /// target (`return_modal_to`), as the modal's captured opener belonged
    /// to the inspection that closed.
    pub(crate) fn select_restored_working(
        &mut self,
        index: usize,
        area: ChangeArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_working_row(index, area, true, window, cx);
    }

    pub(super) fn select_working_row(
        &mut self,
        index: usize,
        area: ChangeArea,
        restored: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() {
            return;
        }
        self.close_blame(window, cx);
        let (Some(repo), Some(status)) = (&self.repository, &self.work_status) else {
            return;
        };
        let Some(entry) = status.entries.get(index).cloned() else {
            return;
        };
        let available = if area == ChangeArea::Staged {
            entry.staged.is_some()
        } else {
            entry.unstaged.is_some() || entry.untracked || entry.conflicted
        };
        if !available {
            self.invalidate_read();
            self.working_selected = None;
            self.clear_preview();
            self.files.clear();
            self.file_paths.reset();
            self.selected_file = None;
            // The stopped read puts a running quiet read back to wait, and
            // with nothing of its own to read this starts it again: a
            // write's reload once waited for the next local change, every
            // menu that follows writes refused.
            self.try_automatic_refresh(window, cx);
            return;
        }
        let repo = repo.clone();
        self.mode = WorkspaceMode::Working;
        self.working_selected = Some((index, area));
        self.clear_preview();
        self.files.clear();
        self.file_paths.reset();
        self.selected_file = None;
        self.zoom = 0.;
        self.image_scroll.set_offset(point(px(0.), px(0.)));
        self.interaction_started = Some(Instant::now());
        // The list's keyboard menu, open on the row as a write's status read
        // selects it again, keeps focus and returns it here as it closes:
        // focused away, it closed as each write ended rather than being
        // built again ([`native_accessibility::KeyboardMenu`]). Open on
        // another row, as a read that finds the file staged moves the
        // selection to the Staged group, it closes: kept focused, it stayed
        // over a row the selection had left, its items for that row.
        let menus_row = self.file_menu_row.as_ref().is_some_and(|followed| {
            followed.target.area() == area
                && crate::working_selection::same_path(&followed.target.entry.path, &entry.path)
        });
        if !(menus_row
            && self
                .file_menu
                .as_ref()
                .is_some_and(|menu| menu.has_focus(window, cx)))
        {
            self.dismiss_file_menu(window, cx);
            // A status read landing while Settings or Projects shows selects
            // the row again for its preview, and leaves focus on that page:
            // it once moved to the hidden list, away from the control the
            // page opened on. Under a dialog or sheet focus stays in the
            // modal, which it once left for the list behind it: a read
            // landing there leaves the modal returning to the control it
            // was opened from, and only a revision inspection closed there,
            // whose restore replaced that control, returns to the list
            // (`select_restored_working`).
            if self.page == AppPage::Repository {
                if !(window.has_active_dialog(cx) || window.has_active_sheet(cx)) {
                    window.focus(&self.file_focus, cx);
                } else if restored {
                    self.return_modal_to(Some(self.file_focus.clone()));
                }
            }
        }
        self.request(
            Job::WorkingPreview {
                repo,
                entry,
                area,
                head: self
                    .work_status
                    .as_ref()
                    .and_then(|status| status.head.clone()),
                prepare_split: self.text_mode == TextMode::Split,
            },
            "Reading working comparison…",
            window,
            cx,
        );
    }

    /// Whether the shown diff is a partial write's own, the write running or
    /// its reads yet to land there ([`crate::diff_view::DiffView::awaits_write`]):
    /// the window keeps it shown through them.
    pub(crate) fn lands_partial_write(&self, cx: &App) -> bool {
        self.mode == WorkspaceMode::Working
            && (self
                .patch_view
                .as_ref()
                .is_some_and(|view| view.read(cx).awaits_write())
                || self
                    .split_view
                    .as_ref()
                    .is_some_and(|view| view.read(cx).awaits_write()))
    }

    /// Whether the working row of `index` in `area` is the file and side of
    /// the partial write's diff still shown ([`Self::lands_partial_write`]):
    /// a status read after the write that leaves the file in that area reads
    /// its diff again in place ([`Self::read_written_diff`]). One that finds
    /// the file gone from the area, every changed line staged or unstaged,
    /// selects where the selection followed the file, its other group
    /// (`retained_area`), as any write that moves a file does: that row's
    /// preview, with focus on the list that shows it selected.
    pub(super) fn shows_written_diff(&self, index: usize, area: ChangeArea, cx: &App) -> bool {
        let Some(Content::Text {
            partial: Some(partial),
            ..
        }) = self.content.as_deref()
        else {
            return false;
        };
        self.lands_partial_write(cx)
            && partial.diff.area == area
            && self
                .work_status
                .as_ref()
                .and_then(|status| status.entries.get(index))
                .is_some_and(|entry| {
                    crate::working_selection::same_path(&entry.path, &partial.diff.path)
                })
    }

    /// Reads the diff of the working row of `index` in `area` again for the
    /// partial write whose diff is still shown, leaving that diff, and
    /// focus, where they are: the read lands in place
    /// ([`Self::land_partial_write`]). [`Self::select_working`] clears the
    /// preview and focuses the list for the read, as a row chosen there
    /// wants.
    pub(super) fn read_written_diff(
        &mut self,
        index: usize,
        area: ChangeArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(repo), Some(status)) = (self.repository.clone(), self.work_status.as_ref())
        else {
            return;
        };
        let Some(entry) = status.entries.get(index).cloned() else {
            return;
        };
        let head = status.head.clone();
        self.working_selected = Some((index, area));
        self.interaction_started = Some(Instant::now());
        self.request(
            Job::WorkingPreview {
                repo,
                entry,
                area,
                head,
                prepare_split: self.text_mode == TextMode::Split,
            },
            "Reading working comparison…",
            window,
            cx,
        );
    }

    /// Ends the landing of a partial write whose diff read failed or was
    /// dropped unanswered ([`Self::read_written_diff`]), returning whether
    /// one was waiting: nothing is left to land in the view, which goes,
    /// the read's failure said in its place ("Preview unavailable" and why,
    /// [`LANDING_INTERRUPTED`] for a dropped read), and focus held anywhere
    /// in the view, its text or its bar's action or Clear
    /// ([`crate::diff_view::DiffView::holds_focus`]), goes to the list,
    /// where [`Self::select_working`] puts it for a read of the row, never
    /// to the window frame. Kept, the view waited on with its controls
    /// refused, focus fell to the window frame as the failure took the
    /// view's place, and the next Refresh landed in it; focus on the bar,
    /// reached by Tab during the write, fell there still.
    pub(crate) fn end_partial_landing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.lands_partial_write(cx) {
            return false;
        }
        let focused = self
            .patch_view
            .as_ref()
            .is_some_and(|view| view.read(cx).holds_focus(window, cx))
            || self
                .split_view
                .as_ref()
                .is_some_and(|view| view.read(cx).holds_focus(window, cx));
        self.clear_preview();
        if focused
            && self.page == AppPage::Repository
            && !(window.has_active_dialog(cx) || window.has_active_sheet(cx))
        {
            window.focus(&self.file_focus, cx);
        }
        true
    }

    /// Lands `content`, the diff read again after a partial write, in the
    /// Diff view the write was made in, before the window takes it as its
    /// content: the text replaced in place, its caret, first visible line,
    /// selection and focus kept as [`crate::diff_view::DiffView::land`]
    /// says, and the other editors already built given their new text, as a
    /// quiet read's changed preview is (`replace_quiet_preview`). Content
    /// that is no longer text is shown afresh. Does nothing for any other
    /// read.
    pub(crate) fn land_partial_write(
        &mut self,
        content: &Arc<Content>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.lands_partial_write(cx) {
            return;
        }
        let Content::Text {
            patch,
            old,
            new,
            presentation,
            partial,
            split,
            split_partial,
            structured,
            ..
        } = content.as_ref()
        else {
            self.clear_preview();
            return;
        };
        let patch_view = self.patch_view.clone();
        let split_view = self.split_view.clone();
        if patch_view.is_none() && split_view.is_none() {
            self.clear_preview();
            return;
        }
        self.review = crate::text_review::State::default();
        if let Some(editor) = &self.before_editor {
            crate::text::refresh_editor(editor, old, None, window, cx);
        }
        if let Some(editor) = &self.after_editor {
            crate::text::refresh_editor(editor, new, None, window, cx);
        }
        if let Some(editor) = &self.formatted_editor {
            if let Some(formatted) = structured.as_ref().and_then(|s| s.display_text().ok()) {
                crate::text::refresh_editor(editor, formatted, None, window, cx);
            } else {
                self.formatted_editor = None;
            }
        }
        if let Some(split_view) = split_view {
            if let Some(split) = split {
                split_view.update(cx, |split_view, cx| {
                    split_view.refresh_with_partial(
                        Arc::clone(split),
                        split_partial.clone(),
                        window,
                        cx,
                    )
                });
            } else {
                self.split_view = None;
                self.split_partial_subscription = None;
            }
        }
        if let Some(view) = patch_view {
            let decorations = self.patch_decoration.clone();
            view.update(cx, |view, cx| {
                view.land(
                    patch,
                    decorations.as_ref(),
                    presentation,
                    partial.clone(),
                    window,
                    cx,
                )
            });
        }
    }

    /// The person's explicit choice of the selected working file, a click on
    /// its row or Enter on it: its conflict's result draft takes focus, at
    /// once where its view is open, else as the preview read under way lands
    /// ([`GitTurtle::preview_activation`]). Selecting a row is not choosing
    /// it: an arrow key, a write's status read or a refresh selects it and
    /// leaves focus where it is (`select_working`). While the list refuses
    /// a choice ([`Self::working_list_refuses`]), neither a click on the
    /// selected row nor Enter chooses it: both once focused its conflict's
    /// draft, the click though the list had refused it. Returns whether
    /// anything was activated.
    pub(crate) fn activate_working_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mode != WorkspaceMode::Working
            || self.working_selected.is_none()
            || self.working_list_refuses()
        {
            return false;
        }
        if self.activate_conflict_view(window, cx) {
            return true;
        }
        if self.task.is_some() {
            self.preview_activation = Some(self.generation);
            return true;
        }
        false
    }

    /// Whether focus is on a control inside Working Changes' list, such as
    /// Clear filter or a row's Stage, rather than on the list itself. Enter
    /// is then that control's, which acts on it as Space or a click does:
    /// the list's Enter (`NextPane`) once took the key from every control
    /// inside the list, so Enter on a focused Clear filter did nothing.
    pub(crate) fn working_control_focused(&self, window: &Window, cx: &App) -> bool {
        !self.file_focus.is_focused(window) && self.file_focus.contains_focused(window, cx)
    }

    /// Whether a handle the Working list keeps for its rows' controls holds
    /// focus (`RowControls`), as no control of a row's travelling copy can.
    pub(crate) fn row_control_focused(&self, window: &Window, cx: &App) -> bool {
        let layout = self.working_layout.take();
        let focused = layout
            .as_ref()
            .is_some_and(|layout| layout.read(cx).row_controls.hold_focus(window));
        self.working_layout.set(layout);
        focused
    }

    /// The row control holding focus, by its selector
    /// (`RowControls::focused_selector`).
    #[cfg(test)]
    pub(crate) fn focused_row_control(&self, window: &Window, cx: &App) -> Option<String> {
        let layout = self.working_layout.take();
        let focused = layout
            .as_ref()
            .and_then(|layout| layout.read(cx).row_controls.focused_selector(window));
        self.working_layout.set(layout);
        focused
    }

    /// Whether the shown rows still list the row a row control stands in
    /// (`RowControls`): a heading's area, or a file's path in its area. The
    /// row at `drawn`, where the list last drew it, is asked first, and the
    /// other rows only where that one is another now, so a control holding
    /// focus costs a frame one row's check while its rows stay put.
    pub(super) fn lists_row_control(&self, control: &RowControl, drawn: usize) -> bool {
        let status = self.shown_working_status();
        let stands_in = |row: &WorkingRow| match (control, row) {
            (RowControl::Heading(area), WorkingRow::Heading(at, _)) => at == area,
            (RowControl::File(path, area), WorkingRow::File(index, at)) => {
                at == area
                    && status
                        .and_then(|status| status.entries.get(*index))
                        .is_some_and(|entry| crate::working_selection::same_path(&entry.path, path))
            }
            _ => false,
        };
        self.working_rows.get(drawn).is_some_and(stands_in)
            || self.working_rows.iter().any(stands_in)
    }

    /// Gives focus to the list itself where a row control holds it whose row
    /// the shown rows no longer list, as the rows that took that row away
    /// land, as a row's Stage after Enter or Space sends its file to the
    /// other group, or as a failed status read or a failed preparation of
    /// the rows takes every row away (`clear_working_rows`): the frame that
    /// first draws the list without that row then draws the list's ring.
    /// Left to that frame's render (`RowControls::begin`), the hand-off
    /// waited for its deferred work, and the frame was drawn with focus on a
    /// handle no element drew, with no ring. Only Changes draws those
    /// controls and that list.
    pub(crate) fn release_departed_row_control(&self, window: &mut Window, cx: &mut App) {
        if self.mode != WorkspaceMode::Working {
            return;
        }
        let Some(layout) = self.working_layout.take() else {
            return;
        };
        self.working_layout.set(Some(layout.clone()));
        let departed = layout.read(cx).row_controls.departed(
            |control, drawn| self.lists_row_control(control, drawn),
            window,
        );
        if departed {
            window.focus(&self.file_focus, cx);
        }
    }

    /// The handles the Working list keeps for its rows' controls, once the
    /// inspector has been drawn.
    pub(super) fn working_row_controls(&self, cx: &App) -> Option<RowControls> {
        let layout = self.working_layout.take();
        let controls = layout
            .as_ref()
            .map(|layout| layout.read(cx).row_controls.clone());
        self.working_layout.set(layout);
        controls
    }

    /// Whether a section heading's Stage all or Unstage all, over `count`
    /// files, has nothing it could act on.
    pub(super) fn working_heading_empty(&self, count: usize, cx: &App) -> bool {
        count == 0
            || self.working_paths.error.is_some()
            || !self.working_filter.read(cx).value().is_empty()
    }

    /// Whether a section heading's Stage all or Unstage all over `count`
    /// files looks unavailable: it then takes no focus.
    pub(super) fn working_heading_unavailable(&self, count: usize, cx: &App) -> bool {
        ((self.operation_busy.is_some() || self.working_paths.pending) && self.busy_shown())
            || self.working_heading_empty(count, cx)
    }

    /// The Working list's Tab stops past the list itself, in Tab's order:
    /// the selected row's Stage or Unstage, then each group heading's Stage
    /// all or Unstage all in the list's order. The list is one stop, so no
    /// other row's control is among them. Left out too is a control that
    /// cannot take focus: a file row's where the rows' form draws none
    /// (`file_action`), one the busy look has dimmed, which the toolkit takes
    /// out of the Tab order, and one in the row landing from a flight, where
    /// the list draws an empty slot.
    pub(super) fn working_row_stops(&self, cx: &App) -> Vec<RowStop> {
        let dimmed = self.operation_busy.is_some() && self.busy_shown();
        let landing = self.working_flight(cx).map(|flight| flight.position);
        let file_action = self
            .working_row_controls(cx)
            .is_some_and(|controls| controls.file_action());
        let selected = self
            .shown_working_cursor()
            .filter(|_| file_action && !dimmed)
            .and_then(|(index, area)| {
                let position = self.shown_cursor_row()?;
                let entry = self.shown_working_status()?.entries.get(index)?;
                Some(RowStop {
                    id: self.working_row_key(index, area),
                    row: RowControl::File(entry.path.clone(), area),
                    position,
                })
            });
        let headings =
            self.working_rows
                .iter()
                .enumerate()
                .filter_map(|(position, row)| match row {
                    WorkingRow::Heading(area, count)
                        if !self.working_heading_unavailable(*count, cx) =>
                    {
                        Some(RowStop {
                            id: heading_control(*area).into(),
                            row: RowControl::Heading(*area),
                            position,
                        })
                    }
                    _ => None,
                });
        selected
            .into_iter()
            .chain(headings)
            .filter(|stop| Some(stop.position) != landing)
            .collect()
    }

    /// Gives `stop`'s control focus, revealed whole with its ring room in
    /// the frame that first draws the focus. The row's control lies inside
    /// its row, so the least scroll that shows the row whole shows the ring
    /// (`ScrollStrategy::Nearest`); where the list and the composer scroll
    /// together, the list stands at the top of the body, so only the body's
    /// top shows it whole. The handle is made here where no frame has drawn
    /// the row, and the scroll asked for lands as the next frame lays the
    /// list out, in the frame that draws the focus, so focus never rests on
    /// a control the frame does not draw.
    pub(super) fn focus_row_stop(&self, stop: &RowStop, window: &mut Window, cx: &mut App) {
        let Some(controls) = self.working_row_controls(cx) else {
            return;
        };
        let handle = controls.focus(stop.id.clone(), || stop.row.clone(), stop.position, cx);
        window.focus(&handle, cx);
        self.working_scroll
            .scroll_to_item(stop.position, ScrollStrategy::Nearest);
        self.working_body.scroll().set_offset(Point::default());
    }

    /// Tab (`forward`) or Shift+Tab on the Working page: moves focus through
    /// the list's stops (`working_row_stops`), and leaves any other press to
    /// the window's own order, where every row control is out of the Tab
    /// order. From the list Tab reaches the first stop, and from the last
    /// stop the stop after the list in the window's order, the composer's
    /// first or, with an operation in progress, whichever comes next outside
    /// the body; Shift+Tab walks back the same way, from that stop onto the
    /// last control and from the first control onto the list. A row's
    /// control still holding focus after the selection has left its row
    /// counts as standing in the list, so Tab goes to the first stop and
    /// Shift+Tab to the list; a press on one takes no focus, as no Button's
    /// does.
    pub(crate) fn tab_working_row_stops(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The dialog layer is a child of the root this binding stands on, so
        // the action fires inside a dialog or a sheet ahead of the toolkit's
        // focus trap, and it lands a frame after the page or mode has
        // changed: both go on to the window's own order, as the root's
        // `NextPane` checks.
        if self.page != AppPage::Repository
            || self.mode != WorkspaceMode::Working
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            cx.propagate();
            return;
        }
        let stops = self.working_row_stops(cx);
        let held = self
            .working_row_controls(cx)
            .and_then(|controls| controls.holding(window));
        let on_list = self.file_focus.is_focused(window);
        if !on_list && held.is_none() {
            // Shift+Tab from the stop Tab from the list lands on comes back
            // through the controls, not straight to the list.
            if !forward && !stops.is_empty() && self.stop_after_working_list(window, cx) {
                self.focus_row_stop(stops.last().expect("not empty"), window, cx);
            } else {
                cx.propagate();
            }
            return;
        }
        let at = held
            .as_ref()
            .and_then(|id| stops.iter().position(|stop| stop.id == *id));
        if forward {
            match stops.get(at.map_or(0, |index| index + 1)) {
                Some(stop) => self.focus_row_stop(stop, window, cx),
                // Every row control is out of the window's order, so from
                // the list it goes on past all of them.
                None => {
                    self.show_cursor_row(cx);
                    window.focus(&self.file_focus, cx);
                    window.focus_next(cx);
                }
            }
        } else if let Some(previous) = at.and_then(|index| index.checked_sub(1)) {
            self.focus_row_stop(&stops[previous], window, cx);
        } else if on_list {
            cx.propagate();
        } else {
            self.show_cursor_row(cx);
            window.focus(&self.file_focus, cx);
        }
    }

    /// The selected row's place among the shown rows.
    pub(crate) fn shown_cursor_row(&self) -> Option<usize> {
        let (index, area) = self.shown_working_cursor()?;
        self.working_rows
            .iter()
            .position(|row| matches!(row, WorkingRow::File(i, a) if (*i, *a) == (index, area)))
    }

    /// Scrolls the selected row into view by the least scroll, as focus
    /// leaves the list's stops, a heading's reveal having taken it out of
    /// view. Only while the control holding focus was in the last frame's
    /// drawn rows: a wheel that took it out of them said where the person
    /// is reading, and a reveal never undoes manual scrolling. A key that
    /// lands before the next frame may skip one reveal.
    pub(super) fn show_cursor_row(&self, cx: &App) {
        let drawn = self
            .working_row_controls(cx)
            .is_some_and(|controls| controls.focused().is_some());
        if drawn && let Some(position) = self.shown_cursor_row() {
            self.working_scroll
                .scroll_to_item(position, ScrollStrategy::Nearest);
        }
    }

    /// Whether the focus holder is the stop the window's own Tab reaches
    /// from the Working list, the composer's first where the composer is
    /// drawn: the one Shift+Tab walks back through the list's stops from.
    /// Asks the order by moving focus, which GPUI reports only once a frame
    /// ends, and puts it back.
    pub(super) fn stop_after_working_list(&self, window: &mut Window, cx: &mut App) -> bool {
        let here = window.focused(cx);
        window.focus(&self.file_focus, cx);
        window.focus_next(cx);
        let next = window.focused(cx);
        match &here {
            Some(here) => window.focus(here, cx),
            None => window.blur(cx),
        }
        next.is_some() && next == here
    }

    /// Moves focus onto the row at `position`'s control if a row's or a
    /// heading's control held it before the selection moved there
    /// (`was_on_stop`): the roving stop moves with the selection, so the
    /// ring and Enter stay on the row the person is on, as the Reflog's
    /// entries take focus from the arrow keys. Where that row's control is
    /// no stop (`working_row_stops`), as where the rows draw none or it is
    /// landing from a flight, focus returns to the list, the row's own stop:
    /// a heading's control the arrow's scroll took out of view is not drawn
    /// either.
    pub(crate) fn follow_selection_with_row_stop(
        &self,
        was_on_stop: bool,
        position: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !was_on_stop {
            return;
        }
        match self
            .working_row_stops(cx)
            .iter()
            .find(|stop| stop.position == position)
        {
            Some(stop) => self.focus_row_stop(stop, window, cx),
            None => window.focus(&self.file_focus, cx),
        }
    }

    pub(crate) fn move_working_selection(
        &mut self,
        direction: i32,
        edge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // With no file drawn the arrow has nowhere to go and refuses
        // nothing, so it shows no busy look: one there once showed it at
        // once during a write. Refused, it selects and scrolls nothing, and
        // the busy look says why at once: it once scrolled the list to the
        // row it would have selected, the selection left behind.
        if !self.working_files_drawn() || self.refuse_working_press(cx) {
            return;
        }
        let files: Vec<_> = self
            .actionable_working_rows()
            .iter()
            .enumerate()
            .filter_map(|(position, row)| match row {
                WorkingRow::File(i, area) => Some((position, *i, *area)),
                _ => None,
            })
            .collect();
        if files.is_empty() {
            return;
        }
        let current = files
            .iter()
            .position(|(_, i, area)| Some((*i, *area)) == self.working_selected)
            .unwrap_or(0);
        let next = if edge {
            if direction < 0 { 0 } else { files.len() - 1 }
        } else {
            (current as i32 + direction).clamp(0, files.len() as i32 - 1) as usize
        };
        let (position, index, area) = files[next];
        let on_stop = self.row_control_focused(window, cx);
        // An arrow that cannot move anything, Down on the last file or Up on
        // the first with no other selected, leaves focus where it is and the
        // list where it stands: it moved focus to the row's control and
        // recentred the list. One that collapses a multiselection moves it.
        if on_stop && !self.working_choice_moves(index, area, false) {
            return;
        }
        self.choose_working_selection(index, area, false, false, window, cx);
        self.working_scroll
            .scroll_to_item(position, ScrollStrategy::Center);
        self.follow_selection_with_row_stop(on_stop, position, window, cx);
    }

    /// One file row's Stage, or Unstage where `staged`, from its control or,
    /// where the control has left a narrow row, its menu. `path`, the row's
    /// file, confirms on its row's control in the area it moves to.
    pub(super) fn stage_working_paths(
        &mut self,
        paths: Vec<PathBuf>,
        path: &std::path::Path,
        staged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (command, label, arrives) = if staged {
            (
                WriteCommand::Unstage { paths },
                "Unstaging file…",
                ChangeArea::Unstaged,
            )
        } else {
            (
                WriteCommand::Stage { paths },
                "Staging file…",
                ChangeArea::Staged,
            )
        };
        let origin = confirmations::file(&self.path, path, arrives);
        self.write_from(command, label, Some(origin.into()), window, cx);
    }

    /// Submits `command` with no control to confirm it: its outcome reaches
    /// the window-wide notice, or the operation error.
    pub(crate) fn write(
        &mut self,
        command: WriteCommand,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.write_from(command, label, None, window, cx);
    }

    /// Whether the window is busy: a write in flight, a status read, or a
    /// list's rows being prepared. A write's own read and rows follow it
    /// without a gap, so its spell runs from the press to the rows' landing.
    pub(super) fn busy_spell(&self) -> bool {
        self.operation_busy.is_some() || self.status_task.is_some() || self.working_paths.pending
    }

    /// Follows the busy spell as each frame is built: one that begins asks
    /// for a frame [`BUSY_LOOK_DELAY`] later, which shows its look if it
    /// still runs, and one that ends drops its look.
    pub(crate) fn track_busy_look(&mut self, cx: &mut Context<Self>) {
        self.track_busy_spell(cx);
        // The shown diff's partial controls, which its write refuses, look
        // it only with the window ([`crate::diff_view::DiffView::dimmed`]).
        let shown = self.busy_shown();
        if let Some(view) = &self.patch_view {
            view.update(cx, |view, _| view.follow_busy_look(shown));
        }
        if let Some(view) = &self.split_view {
            view.update(cx, |view, cx| view.follow_busy_look(shown, cx));
        }
    }

    pub(super) fn track_busy_spell(&mut self, cx: &mut Context<Self>) {
        if !self.busy_spell() {
            self.busy_look = BusyLook::default();
            return;
        }
        if self.busy_look.shown || self.busy_look.reveal.is_some() {
            return;
        }
        self.busy_look.reveal = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_LOOK_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.busy_look.shown = true;
                cx.notify();
            });
        }));
    }

    /// Shows the busy spell's look at once, before [`BUSY_LOOK_DELAY`], as a
    /// press the spell refuses asks: a click, Enter, an arrow or Select All
    /// on the Working list while it refuses a choice
    /// ([`Self::refuse_working_press`]). The delay keeps a quick write from
    /// dimming controls the person did not touch; a refused press touched
    /// one, and the refusal and the look that says why then come in the
    /// same frame. A press refused in the delay once changed nothing and
    /// showed nothing, at the start of a write and while a quiet refresh's
    /// rows were prepared.
    pub(crate) fn show_busy_look(&mut self, cx: &mut Context<Self>) {
        if self.busy_spell() && !self.busy_look.shown {
            self.busy_look.shown = true;
            self.busy_look.reveal = None;
            cx.notify();
        }
    }

    /// Whether the busy spell has lasted [`BUSY_LOOK_DELAY`], or a press it
    /// refused has shown its look ([`Self::show_busy_look`]), so what it
    /// makes unavailable looks unavailable.
    pub(crate) fn busy_shown(&self) -> bool {
        self.busy_look.shown && self.busy_spell()
    }

    /// The write in flight, once its spell looks busy: the progress label,
    /// Cancel and the tab's "· working" wait for it.
    pub(crate) fn operation_shown(&self) -> Option<&'static str> {
        self.operation_busy.filter(|_| self.busy_shown())
    }

    /// Whether Projects is refused now, and whether it looks it, wherever it
    /// is offered: the header's Projects, History's Back to Projects, File ▸
    /// Projects…, the palette and the Linux Main Menu. Refused while the
    /// busy spell runs, since each action Projects offers starts another
    /// operation, and dimmed once that spell looks busy, as everywhere else,
    /// but neither while the window waits only for a review being prepared
    /// or for a dropped preparation's read ([`Self::projects_ends_busy`]),
    /// which `show_projects` ends as it opens: the button and its shortcut
    /// do the same thing, and Projects is the way out of a read that never
    /// ends, so it is never refused for one, as its shortcut never was.
    /// Through that wait, and while a review was prepared, it once looked
    /// and was announced unavailable, giving the wait's reason, while its
    /// shortcut opened it.
    pub(crate) fn projects_refusal(&self) -> (bool, bool) {
        let refused = self.operation_busy.is_some() && !self.projects_ends_busy();
        (refused, refused && self.operation_shown().is_some())
    }

    /// Whether a dialog's actions on the repository at `path` are refused
    /// now, and whether they look it: refused while that repository is no
    /// longer the one shown or a write runs, and dimmed for a write only
    /// once it looks busy ([`BusyLook`]), as everywhere else. A dialog's
    /// own review closes it before its write submits, so a write it sees is
    /// never its own.
    pub(crate) fn dialog_refusal(&self, path: Option<&std::path::Path>) -> (bool, bool) {
        let elsewhere = self.path.as_deref() != path || self.page != AppPage::Repository;
        (
            elsewhere || self.operation_busy.is_some(),
            elsewhere || self.operation_shown().is_some(),
        )
    }
}
