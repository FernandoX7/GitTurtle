//! Reusable GPUI UI views for Projects hub, Project pane, Profiles, and Worktrees.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod profiles;
pub mod project_pane;
pub mod projects;
pub mod worktrees;

/// Default gap above a dialog footer, matching `gitturtle_ui` dialog spacing.
pub(crate) const DIALOG_FOOTER_GAP: gpui_kit::Pixels = gpui_kit::px(16.);

pub(crate) fn set_error_line(
    slot: &mut Option<String>,
    text: impl Into<String>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let text = text.into();
    let text = match gitturtle_core::strip_bidi_controls(&text) {
        std::borrow::Cow::Borrowed(_) => text,
        std::borrow::Cow::Owned(stripped) => stripped,
    };
    let _ = gitturtle_ui::copy_feedback::alert(
        window,
        cx,
        gitturtle_ui::a11y::bounded_accessible_text(text.as_str()),
    );
    *slot = Some(text);
}

pub(crate) fn error_line(
    id: &'static str,
    text: &str,
    text_size: Option<gpui_kit::Pixels>,
    _window: &mut gpui_kit::Window,
    _cx: &mut gpui_kit::App,
) -> gitturtle_ui::a11y::StaticText<gpui_kit::Stateful<gpui_kit::Div>> {
    use gpui_kit::*;
    let text_size = text_size.unwrap_or_else(|| gitturtle_ui::appearance::ui_text(13.));
    let text = text.to_owned();
    gitturtle_ui::a11y::static_text(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .text_size(text_size)
            .line_clamp(3)
            .text_ellipsis()
            .child(text.clone()),
        text,
    )
}

#[cfg(test)]
pub(crate) mod test_helpers {
    use gpui_kit::*;

    /// A held Return's repeats after its first key-down.
    pub(crate) const REPEATS: [(&str, &[Option<bool>]); 4] = [
        ("an X11 repeat", &[Some(false)]),
        ("another X11 repeat", &[Some(false)]),
        ("a release and its press", &[None, Some(false)]),
        ("a held repeat", &[Some(true)]),
    ];

    /// The accessibility node `field`'s editing element writes, built inside
    /// a draw so GPUI allocates its elements in the app's own arena.
    pub(crate) fn input_node<S: Render>(
        cx: &mut VisualTestContext,
        field: &Entity<S>,
    ) -> gpui::accesskit::Node {
        use gpui::Element as _;
        let mut written = None;
        let viewport = cx.update(|window, _| window.viewport_size());
        cx.draw(point(px(0.), px(0.)), viewport, |window, cx| {
            field.update(cx, |state, cx| {
                let element = Render::render(state, window, cx).into_element();
                let mut node = gpui::accesskit::Node::new(
                    element.a11y_role().expect("input accessibility role"),
                );
                element.write_a11y_info(&mut node);
                written = Some(node);
            });
            div()
        });
        written.expect("the field's element was built")
    }
}
