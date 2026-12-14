pub(crate) use gitturtle_preview_ui::markdown_view::*;

pub(crate) fn pause(content: Option<&crate::worker::Content>) {
    if let Some(crate::worker::Content::Text {
        markdown: Some(comparison),
        ..
    }) = content
    {
        pause_comparison(comparison);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use ::core::prelude::v1::test;

    #[gpui::test]
    fn captured_document_source_find_keeps_modal_focus_and_repository_context(
        cx: &mut TestAppContext,
    ) {
        use std::{cell::RefCell, rc::Rc};
        let find_shortcut = if cfg!(target_os = "macos") {
            "cmd-f"
        } else {
            "ctrl-f"
        };
        let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
        let output = captured.clone();
        crate::views::tests::init_app(cx);
        cx.update(|cx| {
            cx.bind_keys([
                KeyBinding::new(find_shortcut, Search, Some("GitTurtleList")),
                KeyBinding::new("escape", ClearSearch, Some("GitTurtle")),
            ]);
        });
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let app = cx.new(|cx| {
                let mut app = GitTurtle::new(
                    None,
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                );
                // Startup profile loading replies from the real preferences
                // worker. Let it answer before GPUI first polls the reply, so
                // no wake arrives from that thread.
                app.preferences_writer.drain();
                app.page = AppPage::Repository;
                app.mode = WorkspaceMode::Compare;
                app
            });
            *output.borrow_mut() = Some(app.clone());
            gpui_kit::component::Root::new(app, window, cx)
        });
        let app = captured.borrow().as_ref().unwrap().clone();
        let source: Arc<str> = "# Companion\r\n\r\nCaptured target λ.\r\n".into();
        let path = PathBuf::from("docs/companion.md");
        let markdown = Arc::new(Comparison {
            old: Arc::new(Document::notice(&path, false, "No file on this side")),
            new: Arc::new(prepare_document(&source, &path, true, &|| Ok(())).unwrap()),
        });
        let document = cx.update(|window, cx| {
            // The dialog slides in on a wall-clock animation, so under load a
            // toggle can move between reading its bounds and the click. Open
            // the dialog at rest instead.
            cx.set_reduce_motion(true);
            app.read(cx).file_focus.clone().focus(window, cx);
            open_local_document(path, source.clone(), Some(markdown), 1, None, window, cx)
        });
        fn settle(cx: &mut VisualTestContext) {
            for _ in 0..2 {
                cx.update(|window, cx| window.draw(cx).clear(cx));
                cx.run_until_parked();
            }
        }
        settle(cx);
        cx.update(|window, cx| {
            assert!(
                document
                    .read(cx)
                    .rendered
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .focus
                    .is_focused(window)
            );
            assert!(document.read(cx).editor.is_none());
            // Even a fall-through application action must not move the page
            // behind an open dialog or attach focus to background Search.
            app.update(cx, |app, cx| app.search(&Search, window, cx));
            assert!(matches!(app.read(cx).mode, WorkspaceMode::Compare));
            assert!(!app.read(cx).search.focus_handle(cx).is_focused(window));
        });
        let toggle = cx.debug_bounds("local-document-source-toggle").unwrap();
        cx.simulate_click(toggle.center(), Modifiers::default());
        settle(cx);
        let editor = cx.read(|cx| document.read(cx).editor.as_ref().unwrap().clone());
        cx.update(|window, cx| assert!(editor.focus_handle(cx).is_focused(window)));
        cx.simulate_keystrokes(find_shortcut);
        cx.simulate_input("Captured");
        settle(cx);
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            assert_eq!(editor.read(cx).search_session().query, "Captured");
            assert_eq!(editor.read(cx).value().as_str(), source.as_ref());
            assert!(crate::editor_find::panel_height(&editor, cx) > px(0.));
            assert!(app.read(cx).search.read(cx).value().is_empty());
            assert!(matches!(app.read(cx).mode, WorkspaceMode::Compare));
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            assert!(editor.focus_handle(cx).is_focused(window));
            assert_eq!(crate::editor_find::panel_height(&editor, cx), px(0.));
        });
        let toggle = cx.debug_bounds("local-document-rendered-toggle").unwrap();
        cx.simulate_click(toggle.center(), Modifiers::default());
        settle(cx);
        cx.update(|window, cx| {
            assert!(
                document
                    .read(cx)
                    .rendered
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .focus
                    .is_focused(window)
            )
        });
        let toggle = cx.debug_bounds("local-document-source-toggle").unwrap();
        cx.simulate_click(toggle.center(), Modifiers::default());
        settle(cx);
        cx.update(|window, cx| {
            assert_eq!(
                document.read(cx).editor.as_ref().unwrap().entity_id(),
                editor.entity_id()
            );
            assert!(editor.focus_handle(cx).is_focused(window));
            assert_eq!(editor.read(cx).search_session().query, "Captured");
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(matches!(app.read(cx).mode, WorkspaceMode::Compare));
            assert!(app.read(cx).search.read(cx).value().is_empty());
        });
    }
}
