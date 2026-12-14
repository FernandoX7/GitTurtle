//! Host wrapper around [`gitturtle_settings_ui::shortcuts`].

use crate::*;

#[cfg(test)]
pub(crate) use gitturtle_settings_ui::shortcuts::{
    COUNT_REST, DRAWN_COUNT, HelpRow, LEGEND_SEPARATOR, LIST_SPEAKS_SELECTION, OPENED_HELP,
    PAGE_KEYS, SHIFT_CLICK, counted_entries, dialog_help, dialog_help_by_phrase, entry_reading,
    help_keys, help_matches, host_os, list_height, listed_shortcuts, modifier_legend, resolve_key,
    resting_reading, shifted,
};
pub(crate) use gitturtle_settings_ui::shortcuts::{
    DialogHints, DialogKeys, ENTER, ESCAPE, KeyHints, ShortcutId, bind_keys, key_label, label,
    open_help_with_return, tab_label, tab_leaves,
};
#[cfg(target_os = "linux")]
pub(crate) use gitturtle_settings_ui::shortcuts::{SHORTCUTS, action};

pub(super) fn open_help(hints: &mut DialogHints, window: &mut Window, cx: &mut Context<GitTurtle>) {
    let return_focus =
        native_accessibility::pointer_menu_return(window, cx).unwrap_or_else(|| window.focused(cx));
    open_help_with_return(hints, return_focus, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// The listed key is the one the window binds: pressed from the window
    /// it turns the project list on and off, as the menu does.
    #[gpui::test]
    async fn the_project_list_key_turns_the_pane_on_and_off(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        cx.update(|window, cx| {
            bind_keys(cx);
            let focus = app.read(cx).app_focus.clone();
            window.focus(&focus, cx);
        });
        let key = resolve_key("primary-shift-b", cfg!(target_os = "macos"));
        let shown = app.read_with(cx, |app, _| app.settings.project_pane);
        cx.simulate_keystrokes(&key);
        assert_eq!(
            app.read_with(cx, |app, _| app.settings.project_pane),
            !shown,
            "the key turns the list over"
        );
        cx.simulate_keystrokes(&key);
        assert_eq!(
            app.read_with(cx, |app, _| app.settings.project_pane),
            shown,
            "and back"
        );
    }

    /// Quick Open's hint, laid out by phrase in a box swept from 461 px down to its widest
    /// run at 13 and 18 pt, never starts a line with its separator or breaks a key name, and
    /// reads as its text does inside the box, its accessible text the whole hint: it lays its
    /// phrases out as every line of phrases does (`crate::PhraseLine`).
    #[gpui::test]
    fn quick_opens_hint_keeps_its_key_names_and_separators_whole(cx: &mut TestAppContext) {
        let help = format!(
            "{} · ↑/↓ select · {ENTER} opens · {}",
            crate::counted(2, "match", "matches"),
            DialogKeys::QuickOpen.escape_help()
        );
        let keys = ["↑/↓".to_owned(), ENTER.to_owned(), "Escape".to_owned()];
        let runs: Vec<SharedString> = crate::phrase_runs(&help)
            .into_iter()
            .flat_map(|phrase| phrase.runs)
            .collect();
        let line = help.clone();
        crate::phrase_tests::sweep(
            cx,
            ("quick-open-help", "dialog-help-phrase"),
            &help,
            &keys,
            move |window| crate::phrase_tests::widest(&runs, appearance::ui_text(12.), window),
            move || {
                native_accessibility::static_text(
                    dialog_help_by_phrase(line.clone()).id("quick-open-help"),
                    line.clone(),
                )
                .text_size(appearance::ui_text(12.))
                .into_any_element()
            },
        );
    }

    /// Keyboard Shortcuts' inline help, swept as Quick Open's hint is, never breaks Page Up,
    /// Page Down, Home, End or Escape across two lines nor starts a line with its separator,
    /// and its accessible text is the whole help. Drawn as one wrapping text, it broke
    /// "Page Up" at its space and started lines with "/" and "·" (FU30-D6 design review).
    #[gpui::test]
    fn the_shortcut_helps_key_names_and_separators_stay_whole(cx: &mut TestAppContext) {
        let help = help_keys();
        let keys = [
            key_label("pageup"),
            key_label("pagedown"),
            key_label("home"),
            key_label("end"),
            "Escape".to_owned(),
        ];
        let runs: Vec<SharedString> = crate::phrase_runs(&help)
            .into_iter()
            .flat_map(|phrase| phrase.runs)
            .collect();
        crate::phrase_tests::sweep(
            cx,
            ("shortcut-help-keys", "shortcut-help-keys"),
            &help,
            &keys,
            move |window| crate::phrase_tests::widest(&runs, appearance::ui_text(11.), window),
            || {
                dialog_help("shortcut-help-keys", help_keys())
                    .text_size(appearance::ui_text(11.))
                    .into_any_element()
            },
        );
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;
    use crate::tags::tests::{draw, scroll_down, tagged_repository, window};
    use core::prelude::v1::test;

    /// Opens Keyboard Shortcuts at `text` pt in a `width` × `height` window.
    fn open(
        app: &Entity<GitTurtle>,
        cx: &mut VisualTestContext,
        text: u8,
        (width, height): (f32, f32),
    ) {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|window, cx| app.update(cx, |app, cx| app.shortcut_help(window, cx)));
        draw(cx);
    }

    /// Closes the dialog and restores the default text size.
    fn close(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// Keyboard Shortcuts names the keys its list takes wherever it names
    /// its own: its inline help names Page Up / Page Down and Home / End
    /// beside Up and Down, in the platform's key labels, and the status
    /// bar's hints, while its search holds focus, name PgUp / PgDn and
    /// Home / End where they have the room, at 13 pt in a 1200 × 800 window.
    /// Both named Up and Down alone.
    #[gpui::test]
    async fn the_help_and_the_status_bar_name_every_key_the_list_takes(cx: &mut TestAppContext) {
        use crate::native_accessibility::written;
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        written::forget();
        draw(cx);
        // Static text is read by its value, the words it draws.
        let help = written::get("shortcut-help-keys")
            .and_then(|line| line.node.value().map(str::to_owned))
            .expect("the inline help is written");
        let hints = cx
            .update(|window, cx| app.update(cx, |app, cx| app.status_hints(window, cx)))
            .expect("the status bar names the search's keys");
        for key in ["pageup", "pagedown", "home", "end"].map(key_label) {
            assert!(
                help.contains(&key),
                "{key} is named in the inline help, {help:?}"
            );
        }
        let ends = format!("{} / {}", key_label("home"), key_label("end"));
        for key in [PAGE_KEYS, &ends] {
            assert!(
                hints.contains(key),
                "{key} is named in the status bar, {hints:?}"
            );
        }
        close(cx);
    }

    /// The status bar's hints under Keyboard Shortcuts give way before the
    /// status line does: at 18 pt in 461 and 600 px wide windows, the wider
    /// one with room for every hint beside the line's ellipsis but not
    /// beside its whole text, they keep "↑↓ Browse · Esc Close" and the
    /// status line is drawn whole, and at 13 pt in a 1480 × 980 window, with
    /// room left after the whole status line, they name the page and end
    /// keys after Escape. Named with the rest, they took 358 px at 18 pt in a
    /// 461 × 490 window and cut the status line to about 53 px.
    #[gpui::test]
    async fn the_status_line_stays_whole_beside_the_lists_hints(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        // A status line the strip holds whole at 18 pt in a 461 × 490
        // window beside "↑↓ Browse · Esc Close", about 183 px of the 236 px
        // left to it there.
        app.update(cx, |app, cx| {
            app.status = "Up to date with origin".into();
            cx.notify();
        });
        let keys = DialogKeys::Shortcuts.key_hints();
        for (text, size, spare) in [
            (18, (461., 490.), false),
            // Room for every hint beside the line's ellipsis, not beside
            // its whole text.
            (18, (600., 490.), false),
            (13, (1480., 980.), true),
        ] {
            open(&app, cx, text, size);
            let at = format!("{text} pt in a {size:?} window");
            let (hints, line, whole) = cx.update(|window, cx| {
                let hints = app.update(cx, |app, cx| app.status_hints(window, cx));
                let line = app.read(cx).status_line().to_owned();
                let whole = crate::views::line_widths(&[(&line, appearance::ui_text(10.))], window);
                (hints, line, whole)
            });
            let drawn = cx.debug_bounds("status-line").expect("the status line");
            assert!(
                drawn.size.width >= whole - px(0.5),
                "{at}: the status line {line:?}, {whole:?} wide, is drawn whole: {drawn:?}"
            );
            let expected = if spare {
                keys.whole()
            } else {
                KeyHints::new(keys.keys.clone()).whole()
            };
            assert_eq!(hints, Some(expected), "{at}: the status bar's hints");
            close(cx);
        }
    }

    /// The way out is the last hint to go: under Keyboard Shortcuts at
    /// 18 pt in a 461 × 490 window, as a fresh outcome grows in the status
    /// line, the hints give way from "↑↓ Browse · Esc Close" to "↑↓ · Esc",
    /// then, where the room holds one key, to "Esc", which the bar draws,
    /// and then leave. They once gave way to "↑↓", Escape gone first,
    /// though the design keeps it longest.
    #[gpui::test]
    async fn escape_is_the_last_hint_to_go(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 18, (461., 490.));
        let path = app
            .read_with(cx, |app, _| app.path.clone())
            .expect("a repository");
        let keys = DialogKeys::Shortcuts.key_hints();
        let mut forms: Vec<Option<String>> = Vec::new();
        // The shortest outcome that leaves the hints one key.
        let mut one = None;
        for length in 0..400 {
            let hints = cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.record_outcome(&path, format!("Pushed {}", "e".repeat(length)), cx);
                    app.status_hints(window, cx)
                })
            });
            if one.is_none() && hints.as_ref().is_some_and(|hints| !hints.contains(" · ")) {
                one = Some(length);
            }
            if forms.last() != Some(&hints) {
                forms.push(hints);
            }
        }
        assert_eq!(
            forms,
            [
                Some(KeyHints::new(keys.keys.clone()).whole()),
                Some(format!("↑↓ · {ESCAPE}")),
                Some(ESCAPE.to_owned()),
                None,
            ],
            "the forms the hints give way through"
        );
        let length = one.expect("an outcome leaves the hints one key");
        app.update(cx, |app, cx| {
            app.record_outcome(&path, format!("Pushed {}", "e".repeat(length)), cx);
            cx.notify();
        });
        draw(cx);
        let drawn = cx.debug_bounds("status-hints").expect("the one hint");
        let [escape, browse] = cx.update(|window, _| {
            [ESCAPE, "↑↓"]
                .map(|key| crate::views::line_widths(&[(key, appearance::ui_text(10.))], window))
        });
        assert!(
            (drawn.size.width - escape).abs() < px(1.)
                && (drawn.size.width - browse).abs() >= px(1.),
            "the bar draws Escape, {escape:?} wide, not Up and Down, {browse:?}: {drawn:?}"
        );
        close(cx);
    }

    /// A write whose status the header draws leaves the status line its
    /// text, so Keyboard Shortcuts' spare hints stay beside it: at 13 pt in
    /// a 1480 × 980 window, once a Fetch looks busy, its status stands in
    /// the header and the bar still names the page and end keys. They once
    /// hid through every write, though only a write whose status takes the
    /// line's place ([`crate::views`]' `OperationPlace::StatusBar`) leaves
    /// them without the line's whole text.
    #[gpui::test]
    async fn the_spare_hints_stay_through_a_write_the_header_shows(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1480., 980.));
        let keys = DialogKeys::Shortcuts.key_hints();
        let hints = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.update(cx, |app, cx| app.status_hints(window, cx)))
        };
        assert_eq!(hints(cx), Some(keys.whole()), "at rest");
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        draw(cx);
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        draw(cx);
        let header = cx.debug_bounds("repository-header").expect("the header");
        let status = cx
            .debug_bounds("operation-status")
            .expect("the write looks busy");
        assert!(
            header.contains(&status.center()),
            "the header draws the write's status: {status:?} in {header:?}"
        );
        assert_eq!(
            hints(cx),
            Some(keys.whole()),
            "the spare hints stay beside the line's whole text"
        );
        let drawn = cx.debug_bounds("status-hints").expect("the hints");
        let whole = cx.update(|window, _| {
            crate::views::line_widths(&[(&keys.whole(), appearance::ui_text(10.))], window)
        });
        assert!(
            (drawn.size.width - whole).abs() < px(1.),
            "the bar draws them whole, {whole:?}: {drawn:?}"
        );
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        close(cx);
    }

    /// The status line's whole text, which the spare hints are fitted
    /// beside, is kept for each text drawn lately, so two windows under
    /// Keyboard Shortcuts, each with its own status line, measure their
    /// lines once each: at 13 pt in a 1480 × 980 window, two lines drawn in
    /// turn three times are measured twice in all, and each keeps the spare
    /// hints beside it. One slot, shared by every window, measured each line
    /// again whenever the other had been drawn. A line with parts is never
    /// measured whole on its own: its whole width is the last of those its
    /// parts are read from, one layout of it (`views::status_part_widths`);
    /// measured on its own as well, it was laid out twice.
    #[gpui::test]
    async fn two_status_lines_drawn_in_turn_are_measured_once_each(cx: &mut TestAppContext) {
        use crate::views::STATUS_TEXT_MEASURED;
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1480., 980.));
        let keys = DialogKeys::Shortcuts.key_hints();
        // Empty, as a GPUI test's seeds share the thread and its cache.
        crate::views::forget_status_text();
        let before = STATUS_TEXT_MEASURED.with(std::cell::Cell::get);
        for _ in 0..3 {
            for line in [
                "Up to date with origin",
                "2 commits ahead of origin",
                "Up to date with origin · nothing new",
            ] {
                app.update(cx, |app, cx| {
                    app.status = line.into();
                    cx.notify();
                });
                draw(cx);
                let hints =
                    cx.update(|window, cx| app.update(cx, |app, cx| app.status_hints(window, cx)));
                assert_eq!(hints, Some(keys.whole()), "{line:?}: the spare hints stay");
            }
        }
        assert_eq!(
            STATUS_TEXT_MEASURED.with(std::cell::Cell::get) - before,
            2,
            "each line is measured once"
        );
        close(cx);
    }

    /// What a screen reader hears from Keyboard Shortcuts, frame by frame:
    /// its status's name each time it changes while it is polite, as AT-SPI
    /// announces a live node whose name changes, and none it takes quietly;
    /// on Linux every announcement the window's AT-SPI adapter itself made,
    /// fed each frame's tree, so a second live node announcing beside the
    /// status is heard too, and the item a list holds selected each time it
    /// reported a change of its selection, which Orca speaks; and of both,
    /// what Orca 51.1's spam filter lets it speak
    /// (`atspi_state_tests::Bus::heard_by_orca`).
    struct Heard {
        named: Option<String>,
        heard: Vec<String>,
        /// The list's selected row's name as the window's tree last held it.
        row: Option<String>,
        #[cfg(target_os = "linux")]
        bus: crate::native_accessibility::atspi_state_tests::Bus,
        #[cfg(target_os = "linux")]
        adapter: Vec<String>,
        #[cfg(target_os = "linux")]
        listed: Vec<String>,
        #[cfg(target_os = "linux")]
        orca: Vec<String>,
        /// Orca's locus of focus, where a test follows it
        /// (`atspi_state_tests::Bus::heard_by_orca_from`).
        #[cfg(target_os = "linux")]
        locus: Option<Option<accesskit_atspi_common::NodeId>>,
    }

    impl Heard {
        /// The dialog's one status, by element ID.
        const STATUS: &str = "shortcut-help-status";

        /// Starts listening to the open dialog, as it opened already heard.
        fn new(cx: &mut VisualTestContext) -> Self {
            #[cfg(target_os = "linux")]
            let bus = crate::native_accessibility::atspi_state_tests::Bus::new(
                crate::native_accessibility::atspi_state_tests::next_frame(cx),
            );
            let mut heard = Self {
                named: None,
                heard: Vec::new(),
                row: None,
                #[cfg(target_os = "linux")]
                bus,
                #[cfg(target_os = "linux")]
                adapter: Vec::new(),
                #[cfg(target_os = "linux")]
                listed: Vec::new(),
                #[cfg(target_os = "linux")]
                orca: Vec::new(),
                #[cfg(target_os = "linux")]
                locus: None,
            };
            heard.frame(cx);
            heard.heard.clear();
            #[cfg(target_os = "linux")]
            {
                heard.adapter.clear();
                heard.listed.clear();
                heard.orca.clear();
            }
            heard
        }

        /// Draws a frame and records what it announces.
        fn frame(&mut self, cx: &mut VisualTestContext) {
            use crate::native_accessibility::written;
            #[cfg(target_os = "linux")]
            let tree = crate::native_accessibility::atspi_state_tests::next_frame(cx);
            #[cfg(not(target_os = "linux"))]
            {
                written::forget();
                draw(cx);
            }
            // A status added with a name is announced as it is added, as
            // the dialog opens; one no longer drawn is gone. It is polite,
            // or off for a change it takes quietly.
            let mut polite = true;
            let name = written::get(Self::STATUS).and_then(|status| {
                let live = written::announced(Self::STATUS).map(|live| live.live);
                polite = live == Some(gpui::accesskit::Live::Polite);
                assert!(
                    polite || live == Some(gpui::accesskit::Live::Off),
                    "the dialog's status is polite, or quiet: {live:?}"
                );
                status.node.label().map(str::to_owned)
            });
            if name != self.named {
                if polite {
                    self.heard.extend(name.clone());
                }
                self.named = name;
            }
            self.row = written::inside("shortcut-help-results")
                .into_iter()
                .find_map(|id| {
                    let row = written::get(&id)?;
                    (row.node.role() == Role::ListBoxOption && row.node.is_selected() == Some(true))
                        .then(|| row.node.label().map(str::to_owned))
                })
                .flatten();
            #[cfg(target_os = "linux")]
            {
                self.bus.update(tree);
                self.adapter.extend(self.bus.announced());
                self.listed.extend(self.bus.selection_changed());
                let now = cx.executor().now();
                let orca = match &mut self.locus {
                    Some(locus) => self.bus.heard_by_orca_from(now, locus),
                    None => self.bus.heard_by_orca(now),
                };
                self.orca.extend(orca);
            }
        }

        /// The list's selected row's name as the window's tree holds it.
        fn row_name(&self) -> Option<&str> {
            self.row.as_deref()
        }

        /// What Orca spoke since the last call, in order.
        #[cfg(target_os = "linux")]
        fn take_orca(&mut self) -> Vec<String> {
            std::mem::take(&mut self.orca)
        }

        /// Lets the test clock run `millis` and draws, recording what the
        /// frame announces.
        fn wait(&mut self, cx: &mut VisualTestContext, millis: u64) {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(millis));
            cx.run_until_parked();
            self.frame(cx);
        }

        /// What was announced since the last call, which on Linux is all the
        /// AT-SPI adapter announced, nothing besides it.
        fn take(&mut self) -> Vec<String> {
            let heard = std::mem::take(&mut self.heard);
            #[cfg(target_os = "linux")]
            assert_eq!(
                std::mem::take(&mut self.adapter),
                heard,
                "the AT-SPI adapter announces what the status's name says, and nothing else"
            );
            heard
        }

        /// The entries the list held selected each time the AT-SPI adapter
        /// reported a change of its selection since the last call, each of
        /// which Orca speaks.
        #[cfg(target_os = "linux")]
        fn take_listed(&mut self) -> Vec<String> {
            std::mem::take(&mut self.listed)
        }
    }

    /// What the status announces once a search for `query` rests: its count
    /// and its first entry, the one a search selects, in one reading.
    fn resting_for(query: &str) -> String {
        let rows = help_matches(query);
        format!("{} · {}", count_for(query), entry_reading(&rows, 1))
    }

    /// The count Keyboard Shortcuts draws above its list.
    fn drawn_count() -> String {
        DRAWN_COUNT.with_borrow(Clone::clone)
    }

    /// The count a search for `query` draws.
    fn count_for(query: &str) -> String {
        counted_entries(&help_matches(query)).to_string()
    }

    /// Typing "palette" into Keyboard Shortcuts' search 60 ms a key, as
    /// steady typing does, draws each key's count at once and makes one
    /// announcement, 500 ms after the last key ([`COUNT_REST`]), not at
    /// 499 ms and nothing more after it, which reads the count the search
    /// rests on and the entry it selected together, "1 shortcut · Command
    /// Palette: Ctrl+Shift+P". The status was named by each key's count, so
    /// each was announced, and Orca's echo of the next key cut it off: at
    /// 60 ms a key it spoke "34 shortcuts" and never the settled "1
    /// shortcut". The count and the entry were then two statuses announced
    /// a millisecond apart, and Orca dropped the second, the entry (QA-90).
    #[gpui::test]
    async fn a_burst_of_keys_announces_once_the_count_and_entry_it_rests_on(
        cx: &mut TestAppContext,
    ) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        let settled = count_for("palette");
        assert_ne!(count_for("p"), settled, "the first key counts more");
        let entry = format!("Command Palette: {}", label(ShortcutId::Palette));
        let mut typed = String::new();
        for key in "palette".chars() {
            typed.push(key);
            cx.simulate_input(&key.to_string());
            heard.frame(cx);
            assert_eq!(
                drawn_count(),
                count_for(&typed),
                "after {typed:?} the line draws its count at once"
            );
            heard.wait(cx, 60);
        }
        heard.wait(cx, 499 - 60);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced while the search has rested under 500 ms"
        );
        heard.wait(cx, 1);
        assert_eq!(
            heard.take(),
            [format!("{settled} · {entry}")],
            "one announcement: the settled count and its selected entry together"
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        assert_eq!(drawn_count(), settled, "the line draws the count announced");
        close(cx);
    }

    /// A pause after each key announces each key's count with its entry:
    /// "p", a rest, then "a" and a rest announce both. A count and entry the
    /// search comes back to within the rest are not announced again: "l" and
    /// Backspace inside the rest leave those announced for "pa", and nothing
    /// is said.
    #[gpui::test]
    async fn a_pause_after_each_key_announces_each_count_once(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        assert_ne!(
            count_for("p"),
            count_for("pa"),
            "the second key counts fewer"
        );
        assert_ne!(
            count_for("pal"),
            count_for("pa"),
            "and the third fewer still"
        );
        for (key, typed) in [("p", "p"), ("a", "pa")] {
            cx.simulate_input(key);
            heard.frame(cx);
            heard.wait(cx, COUNT_REST.as_millis() as u64);
            assert_eq!(
                heard.take(),
                [resting_for(typed)],
                "{typed:?} and a rest announce its count and entry"
            );
        }
        cx.simulate_input("l");
        heard.wait(cx, 100);
        cx.simulate_keystrokes("backspace");
        heard.wait(cx, COUNT_REST.as_millis() as u64);
        assert_eq!(drawn_count(), count_for("pa"), "back at \"pa\"");
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "the count and entry announced last are not announced again"
        );
        close(cx);
    }

    /// A search that rests announces its count and the entry it selected in
    /// one reading, 500 ms after its last key and not at 499. A move the
    /// person makes after it, by Down, Up, End, Home or a click on an entry,
    /// announces nothing of the app's own where the list speaks the entry it
    /// selects itself ([`LIST_SPEAKS_SELECTION`], Linux, where the AT-SPI
    /// adapter hears nothing from the dialog and the list reports each
    /// move's entry), and elsewhere the entry it reaches, alone and at once;
    /// nothing follows. The status announced each move's entry on Linux too,
    /// so Orca spoke Down's entry twice, from the status and from the list
    /// (QA-90).
    #[gpui::test]
    async fn a_move_after_the_rest_is_left_to_the_list_where_it_speaks_it(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        let view = OPENED_HELP
            .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
            .expect("the open view");
        let entries = |rows: &[HelpRow]| -> Vec<usize> {
            (0..rows.len())
                .filter(|&row| matches!(rows[row], HelpRow::Entry(_)))
                .collect()
        };
        // A search of two keys that finds three entries or more and selects
        // another first entry than the whole list's.
        let whole = entry_reading(&help_matches(""), 1);
        let query = ["ta", "hi", "br", "co", "st", "re"]
            .into_iter()
            .find(|query| {
                let rows = help_matches(query);
                entries(&rows).len() > 2 && entry_reading(&rows, 1) != whole
            })
            .expect("a two-key search selects another entry");
        let rows = help_matches(query);
        let found = entries(&rows);
        for key in query.chars() {
            let key = key.to_string();
            cx.simulate_input(&key);
            heard.frame(cx);
            heard.wait(cx, 60);
        }
        heard.wait(cx, 499 - 60);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced while the search has rested under 500 ms"
        );
        heard.wait(cx, 1);
        assert_eq!(
            heard.take(),
            [format!(
                "{} · {}",
                count_for(query),
                entry_reading(&rows, 1)
            )],
            "the count and the entry the search rests on, in one announcement"
        );
        #[cfg(target_os = "linux")]
        heard.take_listed();
        let moved = |cx: &mut VisualTestContext, heard: &mut Heard, how: &str, to: usize| {
            heard.frame(cx);
            assert_eq!(
                cx.update(|_, cx| view.read(cx).selected),
                to,
                "{how} selects row {to}"
            );
            let entry = entry_reading(&rows, to).to_string();
            #[cfg(target_os = "linux")]
            let listed_entry = entry.clone();
            let own = if LIST_SPEAKS_SELECTION {
                Vec::new()
            } else {
                vec![entry]
            };
            assert_eq!(
                heard.take(),
                own,
                "{how}: the app announces the entry only where the list does not"
            );
            #[cfg(target_os = "linux")]
            assert_eq!(
                heard.take_listed(),
                [listed_entry],
                "{how}: the list speaks it"
            );
        };
        let last = *found.last().unwrap();
        for (keys, to) in [
            ("down", found[1]),
            ("up", found[0]),
            ("end", last),
            ("home", found[0]),
        ] {
            cx.simulate_keystrokes(keys);
            moved(cx, &mut heard, keys, to);
        }
        let row = format!("shortcut-help-row-{}", found[1]).leak();
        let click = cx.debug_bounds(row).expect("the entry is drawn").center();
        cx.simulate_click(click, Modifiers::default());
        moved(cx, &mut heard, "a click", found[1]);
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        close(cx);
    }

    /// In a list longer than its view, each move is spoken once, also to a
    /// row the list had not drawn, which enters the window's tree already
    /// selected: End's, Home's from the list's foot and a second Page
    /// Down's, past the rows drawn. Where the list speaks a moved selection
    /// ([`LIST_SPEAKS_SELECTION`], Linux) the AT-SPI adapter reports a change
    /// of the list's selection for every move, that row's too, and the app
    /// announces nothing: the status announced End's and Home's entry, which
    /// Orca then spoke twice, from the status and from the list's
    /// `selection-changed` 10 to 30 ms later (QA-92). Elsewhere the status
    /// announces every move.
    #[gpui::test]
    async fn a_move_in_a_long_list_is_spoken_once(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        let view = OPENED_HELP
            .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
            .expect("the open view");
        let rows = help_matches("");
        let entries: Vec<usize> = (0..rows.len())
            .filter(|&row| matches!(rows[row], HelpRow::Entry(_)))
            .collect();
        let last = *entries.last().unwrap();
        let page = cx.update(|_, cx| view.read(cx).page());
        for (keys, to, shown) in [
            ("down", entries[1], true),
            ("end", last, false),
            ("up", entries[entries.len() - 2], true),
            ("home", entries[0], false),
            // The first page's entry is the one the list's foot cuts.
            ("pagedown", entries[page], true),
            ("pagedown", entries[2 * page], false),
        ] {
            let row = format!("shortcut-help-row-{to}").leak();
            assert_eq!(
                cx.debug_bounds(row).is_some(),
                shown,
                "{keys}: whether row {to} of {} is drawn before it",
                rows.len()
            );
            cx.simulate_keystrokes(keys);
            heard.frame(cx);
            assert_eq!(
                cx.update(|_, cx| view.read(cx).selected),
                to,
                "{keys} selects row {to}"
            );
            let entry = entry_reading(&rows, to).to_string();
            #[cfg(target_os = "linux")]
            let listed_entry = entry.clone();
            let own = if LIST_SPEAKS_SELECTION {
                Vec::new()
            } else {
                vec![entry]
            };
            assert_eq!(
                heard.take(),
                own,
                "{keys}: the app announces the entry only where the list does not"
            );
            #[cfg(target_os = "linux")]
            assert_eq!(
                heard.take_listed(),
                [listed_entry],
                "{keys}: the list reports its selection changed, and Orca speaks the entry"
            );
        }
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        close(cx);
    }

    /// The rows of `rows` that are entries, not group headings.
    fn entry_rows(rows: &[HelpRow]) -> Vec<usize> {
        (0..rows.len())
            .filter(|&row| matches!(rows[row], HelpRow::Entry(_)))
            .collect()
    }

    /// The entry a search for `query` selects, its first.
    fn first_entry(query: &str) -> String {
        entry_reading(&help_matches(query), 1).to_string()
    }

    /// A change of selection is heard once, made by Down or by a search
    /// typed 150 ms a key. The selected row's accessible name is its entry,
    /// "Command Palette: Ctrl+Shift+P", which the list speaks where it
    /// speaks a change of its selection itself ([`LIST_SPEAKS_SELECTION`],
    /// Linux): there a move announces nothing of the status's own, and the
    /// rest of a search whose change of selection Orca spoke announces only
    /// what the row does not say, the count ("3 shortcuts"), never the entry
    /// again. Elsewhere (macOS) the status announces the whole reading each
    /// time. A reading no change of selection led to stays whole on both: a
    /// search that keeps the selected entry and changes the count, and "0
    /// shortcuts". The status announced the count with the entry after Orca
    /// 51.1 had spoken the entry from the list, as the command palette's
    /// status did (QA-105).
    #[gpui::test]
    async fn a_change_of_selection_is_heard_once(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1480., 973.));
        let mut heard = Heard::new(cx);
        // Past the list's change of selection as the dialog opened.
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        let whole = help_matches("");
        let found = entry_rows(&whole);

        // Down twice, a second apart.
        for to in [found[1], found[2]] {
            cx.simulate_keystrokes("down");
            heard.frame(cx);
            let entry = entry_reading(&whole, to).to_string();
            assert_eq!(
                heard.row_name(),
                Some(entry.as_str()),
                "Down selects {entry:?}"
            );
            let own = if LIST_SPEAKS_SELECTION {
                Vec::new()
            } else {
                vec![entry.clone()]
            };
            assert_eq!(
                heard.take(),
                own,
                "Down to {entry:?}: the status announces it only where the list does not speak it"
            );
            #[cfg(target_os = "linux")]
            assert_eq!(
                heard.take_orca(),
                [entry],
                "Orca speaks the entry Down reaches, once"
            );
            heard.wait(cx, 1000);
            assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        }
        #[cfg(target_os = "linux")]
        heard.take_listed();

        // Keys typed 150 ms apart, each drawn at once, and then the rest.
        let typed = |cx: &mut VisualTestContext, heard: &mut Heard, keys: &str| {
            for key in keys.split_inclusive(|_| true) {
                cx.simulate_input(key);
                heard.frame(cx);
                heard.wait(cx, 150);
            }
            heard.wait(cx, 2000);
        };
        // What the rest of `query` is heard as: where its keys `changed` the
        // selection and the list speaks that (Linux), the entry and then the
        // status's count; otherwise the status's whole reading.
        let rests = |heard: &mut Heard, query: &str, changed: bool| {
            let entry = first_entry(query);
            let count = count_for(query);
            assert_eq!(
                heard.row_name(),
                Some(entry.as_str()),
                "{query:?} selects its first entry"
            );
            let said = if changed && LIST_SPEAKS_SELECTION {
                count
            } else {
                resting_reading(&count, &entry).to_string()
            };
            assert_eq!(
                heard.take(),
                std::slice::from_ref(&said),
                "{query:?}'s rest announces {said:?}, once"
            );
            assert_eq!(heard.named.as_ref(), Some(&said), "and the status reads it");
            #[cfg(target_os = "linux")]
            {
                let listed = heard.take_listed();
                let orca = heard.take_orca();
                if changed {
                    assert_eq!(
                        listed.last(),
                        Some(&entry),
                        "{query:?}: the list reports its change of selection to {entry:?}"
                    );
                    assert!(
                        orca.ends_with(&[entry, said]),
                        "{query:?}: Orca speaks the entry and then the count, the entry once: \
                         {orca:?}"
                    );
                } else {
                    assert_eq!(
                        listed,
                        Vec::<String>::new(),
                        "{query:?}: the list reports no change of selection"
                    );
                    assert_eq!(orca, [said], "{query:?}: Orca speaks the whole reading");
                }
            }
        };

        // A search of two keys that selects another entry than Down's.
        let selected = entry_reading(&whole, found[2]).to_string();
        let query = ["ta", "hi", "br", "co", "st", "re", "pa"]
            .into_iter()
            .find(|query| {
                entry_rows(&help_matches(query)).len() > 1 && first_entry(query) != selected
            })
            .expect("a two-key search selects another entry");
        typed(cx, &mut heard, query);
        rests(&mut heard, query, true);
        // One more key that keeps its entry selected and narrows the count.
        let kept = ('a'..='z')
            .flat_map(|key| [format!("{query}{key}"), format!("{query} {key}")])
            .find(|longer| {
                !entry_rows(&help_matches(longer)).is_empty()
                    && first_entry(longer) == first_entry(query)
                    && count_for(longer) != count_for(query)
            })
            .expect("a longer search keeps the entry and narrows the count");
        typed(cx, &mut heard, &kept[query.len()..]);
        rests(&mut heard, &kept, false);
        // One that matches none.
        let none = ["#", "9", "q", "z", "x"]
            .into_iter()
            .find(|key| entry_rows(&help_matches(&format!("{kept}{key}"))).is_empty())
            .expect("a key that matches nothing");
        typed(cx, &mut heard, none);
        let zero = count_for(&format!("{kept}{none}"));
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&zero),
            "a search that matches nothing is announced whole"
        );
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            assert_eq!(heard.take_orca(), [zero], "and Orca speaks it");
        }
        // Backspace brings back the entry, a change of selection.
        cx.simulate_keystrokes("backspace");
        heard.frame(cx);
        heard.wait(cx, 2000);
        rests(&mut heard, &kept, true);
        close(cx);
    }

    /// A move inside a search's rest is the change of selection the rest
    /// follows. A key that selects another entry, then Down 200 ms later,
    /// each drawn at once: Orca speaks both entries, and the rest says the
    /// count alone where the list speaks its selection (Linux), never
    /// Down's entry again; elsewhere Down announces its entry and the rest
    /// the count with it. Down 60 ms after the key, a change Orca 51.1 drops
    /// as one of a burst, leaves the rest the whole reading, Down's entry
    /// included, which Orca has not spoken.
    #[gpui::test]
    async fn a_move_inside_the_rest_is_heard_once(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        let key = ["t", "h", "b", "c", "s", "r", "p"]
            .into_iter()
            .find(|key| {
                entry_rows(&help_matches(key)).len() > 1 && first_entry(key) != first_entry("")
            })
            .expect("a key that selects another entry, of two or more");
        let rows = help_matches(key);
        let down = entry_reading(&rows, entry_rows(&rows)[1]).to_string();
        let count = count_for(key);
        for (after, spoken) in [(200, true), (60, false)] {
            open(&app, cx, 13, (1480., 973.));
            let mut heard = Heard::new(cx);
            heard.wait(cx, 1000);
            heard.take();
            #[cfg(target_os = "linux")]
            {
                heard.take_listed();
                heard.take_orca();
            }
            cx.simulate_input(key);
            heard.frame(cx);
            heard.wait(cx, after);
            cx.simulate_keystrokes("down");
            heard.frame(cx);
            assert_eq!(
                heard.row_name(),
                Some(down.as_str()),
                "Down selects {down:?}"
            );
            heard.wait(cx, 2000);
            let said = if spoken && LIST_SPEAKS_SELECTION {
                count.clone()
            } else {
                resting_reading(&count, &down).to_string()
            };
            let own = if LIST_SPEAKS_SELECTION {
                vec![said.clone()]
            } else {
                vec![down.clone(), said.clone()]
            };
            assert_eq!(
                heard.take(),
                own,
                "Down {after} ms after {key:?}: the rest says {said:?}"
            );
            #[cfg(target_os = "linux")]
            {
                let orca = heard.take_orca();
                let expected = if spoken {
                    vec![first_entry(key), down.clone(), said]
                } else {
                    vec![first_entry(key), said]
                };
                assert_eq!(
                    orca, expected,
                    "Down {after} ms after {key:?}: Orca speaks each entry it hears once"
                );
            }
            close(cx);
        }
    }

    /// A selected row the wheel brings back into the list is a change of
    /// selection: it enters the window's tree already selected, which the
    /// AT-SPI adapter reports as a change of the list's selection, and Orca
    /// speaks it. A key that selects another entry 50 ms after it makes a
    /// change Orca 51.1 drops as one of a burst, so the rest announces the
    /// count with the entry the search rests on. Untimed, the row's return
    /// left that key's change timed against the dialog's opening, and the
    /// rest said the count alone, the entry unheard.
    #[gpui::test]
    async fn a_selected_row_brought_back_into_the_list_is_a_change(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1480., 973.));
        let mut heard = Heard::new(cx);
        heard.wait(cx, 1000);
        heard.take();
        let first = first_entry("");
        let key = ["b", "t", "h", "c", "s", "r", "p"]
            .into_iter()
            .find(|key| first_entry(key) != first)
            .expect("a key that selects another entry");
        let centre = cx
            .debug_bounds("shortcut-help-results")
            .expect("the list")
            .center();
        let row = "shortcut-help-row-1";
        assert!(cx.debug_bounds(row).is_some(), "the selected row is drawn");
        scroll_down(cx, centre, ScrollDelta::Pixels(point(px(0.), px(-600.))));
        heard.frame(cx);
        assert!(
            cx.debug_bounds(row).is_none(),
            "the wheel takes the selected row out of the list"
        );
        heard.wait(cx, 1000);
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        scroll_down(cx, centre, ScrollDelta::Pixels(point(px(0.), px(600.))));
        heard.frame(cx);
        assert!(cx.debug_bounds(row).is_some(), "and brings it back");
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_listed(),
            std::slice::from_ref(&first),
            "the adapter reports the row's return as a change of the list's selection"
        );
        // A key that selects another entry 50 ms later.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.simulate_input(key);
        heard.frame(cx);
        heard.wait(cx, 2000);
        let whole = resting_reading(&count_for(key), &first_entry(key)).to_string();
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "the rest announces the count with the entry"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca(),
            [first, whole],
            "Orca speaks the returned row, drops the key's change 50 ms after it, and speaks \
             the status's reading"
        );
        close(cx);
    }

    /// A search that keeps the selected entry reads whole, even where a move
    /// outside any rest selected that entry: Down to the second entry, then,
    /// 5 s later, a key that keeps it first and narrows the count. The rest
    /// announces the count with the entry, on every platform; Down, heard
    /// from the list and taken quietly on Linux, led to no rest. Counted
    /// toward the search's rest, Down had the status say the count alone,
    /// "38 shortcuts", though no change of selection led to it.
    #[gpui::test]
    async fn a_search_that_keeps_a_moved_entry_reads_whole(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1480., 973.));
        let mut heard = Heard::new(cx);
        heard.wait(cx, 1000);
        heard.take();
        let whole = help_matches("");
        let found = entry_rows(&whole);
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        heard.wait(cx, 5000);
        heard.take();
        let down = entry_reading(&whole, found[1]).to_string();
        let label = match &whole[found[1]] {
            HelpRow::Entry(entry) => entry.label.to_lowercase(),
            HelpRow::Group(..) => unreachable!("an entry row"),
        };
        // The shortest part of Down's label that keeps it first.
        let query = (1..=label.len())
            .flat_map(|len| (0..=label.len() - len).map(move |at| (at, len)))
            .filter_map(|(at, len)| label.get(at..at + len).map(str::to_owned))
            .find(|query| first_entry(query) == down && count_for(query) != count_for(""))
            .expect("a search whose first entry is Down's");
        cx.simulate_input(&query);
        heard.frame(cx);
        heard.wait(cx, 2000);
        assert_eq!(
            heard.take(),
            [resting_reading(&count_for(&query), &down).to_string()],
            "{query:?}, which keeps {down:?} selected, reads whole"
        );
        close(cx);
    }

    /// Three keys after a rest, the second and third each selecting another
    /// entry: `(prefix, second, third)`.
    fn three_changes() -> (String, String, String) {
        let letters = || ('a'..='z').map(String::from);
        letters()
            .flat_map(|prefix| letters().map(move |second| (prefix.clone(), second)))
            .flat_map(|(prefix, second)| {
                letters().map(move |third| (prefix.clone(), second.clone(), third))
            })
            .find(|(prefix, second, third)| {
                let (two, three) = (
                    format!("{prefix}{second}"),
                    format!("{prefix}{second}{third}"),
                );
                !entry_rows(&help_matches(&three)).is_empty()
                    && first_entry(prefix) != first_entry(&two)
                    && first_entry(&two) != first_entry(&three)
            })
            .expect("three keys whose last two each select another entry")
    }

    /// A change of selection whose frame is drawn late, as on a loaded host,
    /// keeps the entry in the status's reading. The second key selects
    /// another entry and its frame is drawn 140 ms after it is handled; the
    /// third, handled 156 ms after the second, selects another in a frame
    /// drawn at once, so the AT-SPI adapter reports the two changes 16 ms
    /// apart and Orca 51.1 drops the second. The rest announces the count
    /// with the entry the search rests on, the last thing Orca says, and
    /// Orca never names that entry otherwise. Timed as their keys were
    /// handled, the third key's change would be taken as spoken, and the
    /// status would say the count alone after the entry Orca spoke for the
    /// second key, as the command palette's did before its frames timed it.
    #[gpui::test]
    async fn a_late_frame_keeps_the_entry_in_the_reading(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1480., 973.));
        let mut heard = Heard::new(cx);
        let (prefix, second, third) = three_changes();
        heard.wait(cx, 1000);
        cx.simulate_input(&prefix);
        heard.frame(cx);
        heard.wait(cx, 2000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        // The second key, whose frame is drawn 140 ms after it is handled.
        cx.simulate_input(&second);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(140));
        heard.frame(cx);
        let two = format!("{prefix}{second}");
        assert_eq!(heard.row_name(), Some(first_entry(&two).as_str()));
        // The third 16 ms after that frame, drawn at once.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.simulate_input(&third);
        heard.frame(cx);
        let three = format!("{two}{third}");
        let entry = first_entry(&three);
        assert_eq!(heard.row_name(), Some(entry.as_str()));
        heard.wait(cx, 2000);
        let whole = resting_reading(&count_for(&three), &entry).to_string();
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "the rest announces the count with the entry"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca(),
            [first_entry(&two), whole],
            "Orca speaks the second key's entry, drops the change the third made 16 ms after it, \
             and speaks the status's reading"
        );
        close(cx);
    }

    /// A change of selection reported soon after the one before it keeps the
    /// entry in the status's reading even where the frame after the one that
    /// drew it comes late, as behind a long task. The second key selects
    /// another entry, drawn and timed at once; the third, 60 ms later,
    /// selects another in a frame drawn at once, so the AT-SPI adapter
    /// reports it 60 ms after the second's and Orca 51.1 drops it, and the
    /// frame after that one comes 110 ms later. The rest announces the count
    /// with the entry. Timed by that late frame, 170 ms after the second
    /// key's, the change would be taken as spoken. The test's AT-SPI model
    /// sees the window's tree only with frames that also run the next
    /// frame's callbacks, so it hears the third key's change at 170 ms and
    /// cannot show Orca dropping it; the status is what this checks.
    #[gpui::test]
    async fn a_late_frame_after_a_change_keeps_the_entry_in_the_reading(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1480., 973.));
        let mut heard = Heard::new(cx);
        let (prefix, second, third) = three_changes();
        heard.wait(cx, 1000);
        cx.simulate_input(&prefix);
        heard.frame(cx);
        heard.wait(cx, 2000);
        heard.take();
        // The second key, drawn and timed at once.
        cx.simulate_input(&second);
        heard.frame(cx);
        // The third 60 ms later, drawn at once, and the frame after that one
        // 110 ms later.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(60));
        cx.simulate_input(&third);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(110));
        heard.frame(cx);
        let three = format!("{prefix}{second}{third}");
        let entry = first_entry(&three);
        assert_eq!(heard.row_name(), Some(entry.as_str()));
        heard.wait(cx, 2000);
        let whole = resting_reading(&count_for(&three), &entry).to_string();
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "the rest announces the count with the entry"
        );
        #[cfg(target_os = "linux")]
        {
            let orca = heard.take_orca();
            assert_eq!(
                orca.last(),
                Some(&whole),
                "Orca speaks the status's reading last: {orca:?}"
            );
        }
        close(cx);
    }

    /// The entry last spoken follows the selection on every platform: after
    /// a search for "p" rests, Down, then "a" and Backspace inside the next
    /// rest bring the search back to "p" and its first entry, which the rest
    /// announces with the count, as that entry differs from Down's, the last
    /// spoken. On Linux, where the list spoke Down's entry, the app kept the
    /// rest's entry as the last spoken, and the rest said nothing.
    #[gpui::test]
    async fn a_rest_after_a_move_announces_the_entry_it_comes_back_to(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        cx.simulate_input("p");
        heard.frame(cx);
        heard.wait(cx, COUNT_REST.as_millis() as u64);
        assert_eq!(
            heard.take(),
            [resting_for("p")],
            "\"p\" and a rest announce its count and entry"
        );
        let rows = help_matches("p");
        let next = (2..rows.len())
            .find(|&row| matches!(rows[row], HelpRow::Entry(_)))
            .expect("\"p\" finds a second entry");
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let own = if LIST_SPEAKS_SELECTION {
            Vec::new()
        } else {
            vec![entry_reading(&rows, next).to_string()]
        };
        assert_eq!(heard.take(), own, "Down is spoken once");
        cx.simulate_input("a");
        heard.wait(cx, 100);
        cx.simulate_keystrokes("backspace");
        heard.wait(cx, COUNT_REST.as_millis() as u64);
        assert_eq!(drawn_count(), count_for("p"), "back at \"p\"");
        assert_eq!(
            heard.take(),
            [resting_for("p")],
            "the rest announces the count with the entry it comes back to, which Down's had followed"
        );
        close(cx);
    }

    /// A search changed after a move takes rows away and adds others,
    /// renaming none: after "tab" rests and Down, Backspace ("ta") leaves
    /// each row node the window's tree holds before and after it with the
    /// name it had. On Linux the AT-SPI adapter then reports no list item
    /// or heading renamed, the list's change of selection reports the entry
    /// the search selects, once, the app says nothing at the key, and the
    /// rest announces the count with that entry. Each row was its place in
    /// the list, so Backspace renamed the node that had held Down's entry,
    /// and Orca spoke the entry now in its place, "not selected", before the
    /// one the search selected (QA-92).
    #[gpui::test]
    async fn a_search_changed_after_a_move_renames_no_row(cx: &mut TestAppContext) {
        use crate::native_accessibility::written;
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        // The rows the window's tree holds as last drawn, by node, with
        // their names.
        let rows = || -> std::collections::HashMap<String, Option<String>> {
            written::inside("shortcut-help-results")
                .into_iter()
                .filter_map(|id| {
                    let row = written::get(&id)?;
                    matches!(row.node.role(), Role::ListBoxOption | Role::Heading)
                        .then(|| (id, row.node.label().map(str::to_owned)))
                })
                .collect()
        };
        cx.simulate_input("tab");
        heard.frame(cx);
        heard.wait(cx, COUNT_REST.as_millis() as u64);
        assert_eq!(heard.take(), [resting_for("tab")], "\"tab\" rests");
        let found = help_matches("tab");
        let next = (2..found.len())
            .find(|&row| matches!(found[row], HelpRow::Entry(_)))
            .expect("\"tab\" finds a second entry");
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let own = if LIST_SPEAKS_SELECTION {
            Vec::new()
        } else {
            vec![entry_reading(&found, next).to_string()]
        };
        assert_eq!(heard.take(), own, "Down is spoken once");
        let before = rows();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.bus.renamed();
        }
        cx.simulate_keystrokes("backspace");
        heard.frame(cx);
        assert_eq!(drawn_count(), count_for("ta"), "Backspace leaves \"ta\"");
        let after = rows();
        let kept: Vec<_> = after
            .iter()
            .filter(|(id, _)| before.contains_key(*id))
            .collect();
        assert!(
            !kept.is_empty(),
            "rows of \"tab\" stay in the tree for \"ta\": {after:?}"
        );
        let renamed: Vec<_> = kept
            .iter()
            .filter(|(id, name)| before[*id] != **name)
            .map(|(id, name)| format!("{id}: {:?} → {name:?}", before[*id]))
            .collect();
        assert_eq!(
            renamed,
            Vec::<String>::new(),
            "a row node keeps its name across the search's change"
        );
        let selects = entry_reading(&help_matches("ta"), 1).to_string();
        #[cfg(target_os = "linux")]
        {
            use accesskit_atspi_common::Role as AtspiRole;
            let renamed: Vec<_> = heard
                .bus
                .renamed()
                .into_iter()
                .filter(|(role, _)| matches!(role, AtspiRole::ListItem | AtspiRole::Heading))
                .collect();
            assert_eq!(renamed, [], "the adapter reports no row renamed");
            assert_eq!(
                heard.take_listed(),
                std::slice::from_ref(&selects),
                "the list's change of selection reports the entry the search selects, once"
            );
        }
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing of the app's own at the key"
        );
        heard.wait(cx, COUNT_REST.as_millis() as u64);
        assert_eq!(
            heard.take(),
            [format!("{} · {selects}", count_for("ta"))],
            "the rest announces the count with the entry the search selects"
        );
        close(cx);
    }

    /// The first Down after a search took away the row Orca last spoke
    /// speaks only the entry it moves to. Orca keeps its locus on the row it
    /// last heard selected: typing "tab" 60 ms a key, the one "t" selects,
    /// since its spam filter drops the changes of selection of the keys
    /// after it. "a" takes that row out of the list, and at Down Orca asks
    /// the row for its parent. Answered nothing, it found no ancestor the
    /// two share and read the window, the dialog and the list first, then
    /// "Close Repository Tab: Ctrl+W" (QA-94); the row now answers the list
    /// it left. It also stays in libatspi's cache, which the vendored
    /// `accesskit_unix` now tells of every other removal: a row libatspi
    /// disposed would be dead to Orca, which then reads the dialog and the
    /// list (the vendored AT-SPI adapter's patches).
    #[cfg(target_os = "linux")]
    #[gpui::test]
    async fn the_first_down_after_a_search_took_the_heard_row_speaks_only_the_entry(
        cx: &mut TestAppContext,
    ) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        heard.locus = Some(None);
        let orca = |_: &mut VisualTestContext, heard: &mut Heard| heard.take_orca();
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let rows = help_matches("");
        let first = (2..rows.len())
            .find(|&row| matches!(rows[row], HelpRow::Entry(_)))
            .unwrap();
        let spoken = entry_reading(&rows, first).to_string();
        assert_eq!(
            orca(cx, &mut heard),
            std::slice::from_ref(&spoken),
            "Down speaks its entry"
        );
        heard.wait(cx, 1000);
        orca(cx, &mut heard);
        let mut typed = Vec::new();
        for key in ["t", "a", "b"] {
            cx.simulate_input(key);
            heard.frame(cx);
            typed.extend(orca(cx, &mut heard));
            heard.wait(cx, 60);
            typed.extend(orca(cx, &mut heard));
        }
        heard.wait(cx, 2000);
        typed.extend(orca(cx, &mut heard));
        assert!(
            !typed.iter().any(|said| said == "<context>"),
            "nothing of the window, the dialog or the list while typing: {typed:?}"
        );
        let entries: Vec<_> = (0..rows.len())
            .map(|row| entry_reading(&rows, row))
            .collect();
        let last = typed
            .iter()
            .rev()
            .find(|said| entries.iter().any(|entry| entry.as_ref() == said.as_str()))
            .unwrap_or(&spoken);
        let tab = help_matches("tab");
        assert!(
            (0..tab.len()).all(|row| entry_reading(&tab, row).as_ref() != last.as_str()),
            "the search takes away the row Orca last spoke, {last:?}"
        );
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let next = (2..tab.len())
            .find(|&row| matches!(tab[row], HelpRow::Entry(_)))
            .unwrap();
        assert_eq!(
            orca(cx, &mut heard),
            [entry_reading(&tab, next).to_string()],
            "only the entry, with nothing of the window, the dialog or the list before it"
        );
        close(cx);
    }

    /// Closing Keyboard Shortcuts while its count rests announces nothing:
    /// "p" typed and Escape pressed 100 ms later, the rest passes in silence,
    /// and the dialog opened again announces only its own whole count and
    /// first entry as it opens.
    #[gpui::test]
    async fn closing_while_the_count_rests_announces_nothing(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        open(&app, cx, 13, (1200., 800.));
        let mut heard = Heard::new(cx);
        let view = OPENED_HELP
            .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
            .expect("the open view");
        cx.simulate_input("p");
        heard.wait(cx, 100);
        assert!(
            cx.update(|_, cx| view.read(cx).settling.is_some()),
            "the count rests"
        );
        cx.simulate_keystrokes("escape");
        heard.frame(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "Escape closes the dialog"
        );
        // Held here past its close, the view no longer waits for the rest.
        assert!(
            cx.update(|_, cx| view.read(cx).settling.is_none()),
            "closing drops the count's rest"
        );
        drop(view);
        heard.wait(cx, 2000);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "the rest passes in silence"
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.shortcut_help(window, cx)));
        heard.frame(cx);
        heard.wait(cx, 2000);
        assert_eq!(
            drawn_count(),
            count_for(""),
            "the dialog opens on its whole list"
        );
        let whole = resting_for("");
        assert!(
            heard.take().iter().all(|said| *said == whole),
            "nothing of the closed search is announced"
        );
        close(cx);
    }
}
