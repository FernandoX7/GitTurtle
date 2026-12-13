pub(crate) use gitturtle_preview_ui::pdf_view::*;

pub(crate) fn pause(content: Option<&crate::worker::Content>) {
    if let Some(crate::worker::Content::Rich(comparison)) = content {
        pause_comparison(comparison);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[cfg(target_os = "linux")]
    use super::*;
    #[cfg(target_os = "linux")]
    pub(crate) use gitturtle_preview_ui::pdf_view::test_support::*;

    #[cfg(target_os = "linux")]
    pub(crate) fn paged(
        document: &std::sync::Arc<Document>,
        count: usize,
    ) -> crate::worker::Content {
        crate::worker::Content::Rich(paged_comparison(document, count))
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn paged_at(
        document: &std::sync::Arc<Document>,
        count: usize,
        page: usize,
    ) -> crate::worker::Content {
        crate::worker::Content::Rich(paged_comparison_at(document, count, page))
    }

    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    pub(crate) mod linux {
        use super::*;
        use crate::*;
        pub(crate) use gitturtle_preview_ui::pdf_view::test_support::linux::*;

        fn window(
            cx: &mut gpui_kit::TestAppContext,
            content: crate::worker::Content,
        ) -> (gpui_kit::Entity<Pages>, &mut gpui_kit::VisualTestContext) {
            let crate::worker::Content::Rich(comparison) = content else {
                panic!("a document comparison");
            };
            gitturtle_preview_ui::pdf_view::test_support::linux::window(cx, comparison)
        }

        fn commits(documents: &[&[u8]]) -> Vec<u8> {
            let mut input = Vec::new();
            for (index, document) in documents.iter().enumerate() {
                input.extend_from_slice(
                    format!(
                        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata 8\nrevision\nM 100644 inline document.pdf\ndata {}\n",
                        1_700_000_000 + index,
                        document.len()
                    )
                    .as_bytes(),
                );
                input.extend_from_slice(document);
                input.push(b'\n');
            }
            input.extend_from_slice(b"done\n");
            input
        }

        /// Back while a changed PDF's first page is still being prepared,
        /// on the repository worker before any page view exists, cancels
        /// that read: Before's helper is killed and reaped then rather than
        /// at its deadline, and After's helper never starts. Back once only
        /// paused the documents, which did not exist yet, and both helpers
        /// ran on to their deadlines in turn, each holding one of the app's
        /// two helper slots.
        #[gpui::test]
        async fn back_during_a_first_page_kills_its_helper_and_starts_no_other(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            let fakes = tempfile::tempdir().unwrap();
            let before = pdf("Back during a first page: Before");
            let after = pdf("Back during a first page: After");
            let (started, other) = (fakes.path().join("before"), fakes.path().join("after"));
            name_helper(&before, &started, BLOCKS, LONG);
            name_helper(&after, &other, BLOCKS, LONG);
            let input = commits(&[&before, &after]);
            let (_fixture, app, cx) = crate::views::tests::history_window_from(cx, &input).await;
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
            let first = pid_in(&started);
            cx.update(|window, cx| app.update(cx, |app, cx| app.back_to_history(window, cx)));
            // The read ends once its check fails, which kills the helper.
            app.read_with(cx, |app, _| app.worker.wait_idle());
            assert!(
                reaped(first),
                "Before's helper is killed and reaped on Back"
            );
            assert!(!other.exists(), "After's helper never starts");
            // Nothing is left loading, and no comparison arrives.
            assert_eq!(app.read_with(cx, |app, _| app.loading), None);
            assert!(app.read_with(cx, |app, _| app.content.is_none()));
        }
        /// Nothing already drawn in a side's header moves while a page is
        /// prepared, in a linked comparison whose later pages are slow: Read
        /// page text keeps its place and width, disabled with its reason,
        /// until the page's text arrives; a failure brings Retry page in the
        /// same place; and Previous, Next, the page number, the link and the
        /// zooms keep their bounds throughout, before the page change, while
        /// the page prepares, once it fails and once a retry brings it, at
        /// 1480 × 973 and 461 × 490, at 13 and 18 pt. Read page text once
        /// left its place while the next page prepared, Next moved about
        /// 75 px left at 13 pt in 1480 × 973 and the link under the pointer,
        /// so a second click on Next unlinked the pages.
        #[gpui::test]
        async fn a_side_s_controls_keep_their_places_while_a_page_prepares(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            let fakes = tempfile::tempdir().unwrap();
            let sides = [
                pdf("controls keep their places: Before"),
                pdf("controls keep their places: After"),
            ];
            // Each side's first page answers at once, with its text.
            for (index, bytes) in sides.iter().enumerate() {
                let first = printing(&page_frame(0, 3, Some("the first page")));
                name_helper(
                    bytes,
                    &fakes.path().join(format!("first-{index}")),
                    &first,
                    LONG,
                );
            }
            let input = commits(&[&sides[0], &sides[1]]);
            // A page answers on the render lane's thread, which wakes the
            // view's task from there.
            cx.executor().allow_parking();
            let (_fixture, app, cx) = crate::views::tests::history_window_from(cx, &input).await;
            cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
            app.read_with(cx, |app, _| app.worker.wait_idle());
            crate::views::tests::settle(&app, cx).await;
            let documents = app.read_with(cx, |app, _| {
                let Some(crate::worker::Content::Rich(comparison)) = app.content.as_deref() else {
                    panic!("a changed PDF is a document comparison");
                };
                [&comparison.old, &comparison.new]
                    .map(|side| side.pdf.clone().expect("each side has its pages"))
            });
            // Linked, as a click on either side's link does.
            for document in &documents {
                flip_link(document);
            }
            let redraw = |cx: &mut gpui_kit::VisualTestContext| {
                app.update(cx, |_, cx| cx.notify());
                crate::views::tests::draw(cx);
            };
            // Whether side `side` offers its page's own control reading
            // `reading`: drawn in the full header, and in the compact forms
            // held by the "more" menu, whose tooltip lists what it holds
            // after its reading.
            let offers = |cx: &mut gpui_kit::VisualTestContext, side: usize, reading: &str| {
                let selector = match reading {
                    "Retry page" => format!("pdf-retry-{side}"),
                    _ => format!("pdf-read-text-{side}"),
                };
                let more = format!("pdf-more-{side}");
                cx.debug_bounds(selector.leak()).is_some()
                    || (cx.debug_bounds(more.clone().leak()).is_some()
                        && crate::system_preview::DRAWN_CONTROLS.with_borrow(|drawn| {
                            drawn.get(&more).is_some_and(|more| {
                                more.tooltip.as_deref().is_some_and(|tip| {
                                    tip.rsplit_once(" · ").is_some_and(|(_, held)| {
                                        held.split(", ").any(|item| item == reading)
                                    })
                                })
                            })
                        }))
            };
            for (width, height) in [(1480., 973.), (461., 490.)] {
                for text in [13, 18] {
                    let at = format!("{width} × {height} at {text} pt");
                    cx.simulate_resize(size(px(width), px(height)));
                    cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                    // Both sides on their first page, the second not yet
                    // prepared.
                    documents[0].select(0, Some(&documents[1]));
                    for document in &documents {
                        let mut state = document.state.lock().unwrap();
                        state.cache.pages.retain(|(page, _, _)| *page == 0);
                        state.cache.bytes = state.cache.pages.iter().map(|page| page.2).sum();
                    }
                    redraw(cx);
                    let before = page_controls(cx);
                    assert!(
                        offers(cx, 0, "Read page text"),
                        "{at}: the first page offers Read page text"
                    );
                    // Next on Before, which moves both linked sides, each
                    // of whose second page is then being prepared: its
                    // request is pending, as the page lane holds it while
                    // a slow helper works. The states are set here rather
                    // than by helpers that block the page lane: once one
                    // lane for the whole test process, held while bounds
                    // were read, it refused other tests' pages as busy.
                    documents[0].select(1, Some(&documents[1]));
                    for document in &documents {
                        document.state.lock().unwrap().pending = true;
                    }
                    redraw(cx);
                    assert_eq!(
                        page_controls(cx),
                        before,
                        "{at}: nothing in either header moves while the page prepares"
                    );
                    // Each side's page fails, as a stopped helper's does.
                    for document in &documents {
                        let mut state = document.state.lock().unwrap();
                        state.pending = false;
                        state.error = Some("The PDF renderer stopped on this page.".into());
                    }
                    redraw(cx);
                    assert!(
                        offers(cx, 0, "Retry page") && offers(cx, 1, "Retry page"),
                        "{at}: each failed page offers Retry page"
                    );
                    assert_eq!(
                        page_controls(cx),
                        before,
                        "{at}: nothing in either header moves when the page fails"
                    );
                    // A retry brings each page with its text.
                    for document in &documents {
                        let mut state = document.state.lock().unwrap();
                        state.error = None;
                        let text = gitturtle_preview::PdfPageText {
                            text: Some("the second page".into()),
                            truncated: false,
                        };
                        state.cache.insert(1, PreparedPage::new(page(), Ok(text)));
                    }
                    redraw(cx);
                    assert!(
                        offers(cx, 0, "Read page text") && offers(cx, 1, "Read page text"),
                        "{at}: each side's second page offers Read page text"
                    );
                    assert_eq!(
                        page_controls(cx),
                        before,
                        "{at}: nothing in either header moves when the page arrives"
                    );
                }
            }
        }
        /// While its page is prepared, Read page text reaches an AT-SPI
        /// client disabled, neither enabled nor sensitive, as Previous page
        /// on the first page does, its name saying why; once the page has
        /// arrived it is enabled and sensitive. Its look, place and width
        /// are the ones `read_page_text_is_recorded_as_drawn_while_its_page_prepares`
        /// and `a_side_s_controls_keep_their_places_while_a_page_prepares`
        /// pin.
        #[gpui::test]
        fn read_page_text_is_reported_disabled_while_its_page_prepares(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
            use accesskit_atspi_common::State;
            let (content, document) = before_only(&pdf("Read page text reported disabled"), 3, 1);
            // Being prepared, as the page lane holds its request; set here,
            // so the lane is never asked for it.
            document.state.lock().unwrap().pending = true;
            let (_view, cx) = window(cx, content);
            let usable = State::Enabled | State::Sensitive;
            let state = |cx: &mut gpui_kit::VisualTestContext, name: &str| {
                reached(next_frame(cx))
                    .into_iter()
                    .find(|node| node.name == name)
                    .unwrap_or_else(|| panic!("an AT-SPI client reaches {name:?}"))
                    .state
            };
            let waiting = format!("Before: read extracted text from page 2 · {PREPARING}");
            let state_now = state(cx, &waiting);
            assert!(
                !state_now.contains(State::Enabled) && !state_now.contains(State::Sensitive),
                "while its page is prepared: {state_now:?}"
            );
            {
                let mut state = document.state.lock().unwrap();
                state.cache.insert(1, PreparedPage::from(page()));
                state.pending = false;
            }
            let state_now = state(cx, "Before: read extracted text from page 2");
            assert!(
                state_now.contains(usable),
                "once its page has arrived: {state_now:?}"
            );
        }
        /// Why a side shows no pages is static text that an AT-SPI client
        /// reaches: a password-protected PDF's sentence, which its helper
        /// reports for the first page, and an absent side's "No file on this
        /// side". Neither side has pages, so Compare draws them on the
        /// generic document surface, which drew both as plain text that no
        /// assistive technology reached, while the page view's messages were
        /// static text.
        #[gpui::test]
        fn a_locked_pdf_and_an_absent_side_say_why_to_assistive_technology(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use crate::native_accessibility::{
                atspi_state_tests::{next_frame, reached},
                written,
            };
            let fakes = tempfile::tempdir().unwrap();
            let bytes = pdf("a password-protected PDF");
            // The helper's answer for a locked document (kind 6).
            name_helper(
                &bytes,
                &fakes.path().join("pid"),
                &printing(&error_frame(6, 0)),
                LONG,
            );
            let name = Path::new("locked.pdf");
            let after = rich_preview::Side::prepare(bytes, name, || Ok(())).unwrap();
            assert!(after.pdf.is_none(), "a locked PDF has no pages");
            let locked = "PDF is password protected; use explicit external inspection to unlock it";
            let content = crate::worker::Content::Rich(rich_preview::Comparison {
                old: Arc::new(rich_preview::Side::unavailable(name, false, None)),
                new: Arc::new(after),
            });
            let (_view, cx) = window(cx, content);
            let found = reached(next_frame(cx));
            for sentence in ["No file on this side", locked] {
                assert!(
                    found.iter().any(|node| node.name == sentence),
                    "an AT-SPI client reaches {sentence:?}"
                );
            }
            let labels = written::labels();
            for (id, sentence) in [
                ("rich-side-absent-0", "No file on this side"),
                ("rich-side-message-1", locked),
            ] {
                assert!(
                    labels.contains(&(id.to_owned(), Some(sentence.to_owned()))),
                    "{id} reads {sentence:?} as static text: {labels:?}"
                );
            }
        }
    }
}
