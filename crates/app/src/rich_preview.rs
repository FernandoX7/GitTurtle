pub(crate) use gitturtle_preview_ui::rich_preview::*;

use crate::*;

impl GitTurtle {
    /// The comparison in Compare's preview column, `width` wide in the frame
    /// it is drawn.
    pub(super) fn render_rich_preview(
        &self,
        preview: &Comparison,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let opener = crate::system_preview::opener(cx.entity().downgrade(), self.preview_showing)
            .ringed_by(self.focus_ring.clone());
        render_comparison(preview, self.is_quick_source(), opener, width, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;

    #[gpui::test]
    async fn a_pointer_beside_an_oversize_blob_offers_no_open(cx: &mut TestAppContext) {
        use crate::views::tests::{draw, history_window_from, settle};
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
            "b".repeat(64)
        );
        let oversize = gitturtle_preview::MAX_INPUT_BYTES + 1;
        let mut input = format!("blob\nmark :1\ndata {oversize}\n").into_bytes();
        input.resize(input.len() + oversize, b'\n');
        input.push(b'\n');
        for (index, files) in [
            [
                ("notes.txt", Some(pointer.as_str())),
                ("plain.txt", Some("small text\n")),
            ],
            [("notes.txt", None), ("plain.txt", None)],
        ]
        .into_iter()
        .enumerate()
        {
            input.extend_from_slice(
                format!(
                    "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata 7\nchange\n",
                    1_700_000_000 + index
                )
                .as_bytes(),
            );
            for (path, text) in files {
                input.extend_from_slice(
                    &match text {
                        Some(text) => {
                            format!("M 100644 inline {path}\ndata {}\n{text}\n", text.len())
                        }
                        None => format!("M 100644 :1 {path}\n"),
                    }
                    .into_bytes(),
                );
            }
        }
        input.extend_from_slice(b"done\n");
        let (_fixture, app, cx) = history_window_from(cx, &input).await;
        cx.simulate_resize(size(px(1480.), px(973.)));
        for (path, before_offers) in [("plain.txt", true), ("notes.txt", false)] {
            let index = app.read_with(cx, |app, _| {
                app.files
                    .iter()
                    .position(|file| file.path() == std::path::Path::new(path))
                    .expect("the commit changes it")
            });
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
            app.read_with(cx, |app, _| app.worker.wait_idle());
            settle(&app, cx).await;
            draw(cx);
            let (before_text, before_offer) =
                app.read_with(cx, |app, _| match app.content.as_deref() {
                    Some(Content::Rich(preview)) => {
                        assert!(
                            preview.new.captured.is_none() && preview.new.error.is_some(),
                            "{path}: After is over the limit and captures nothing"
                        );
                        (
                            preview.old.metadata.source.clone(),
                            preview.old.system_preview.is_some(),
                        )
                    }
                    _ => panic!("{path}: the captured comparison"),
                });
            assert!(
                before_text.is_some(),
                "{path}: Before's text stays copyable"
            );
            assert_eq!(before_offer, before_offers, "{path}: Before's offer");
            assert!(
                cx.debug_bounds("rich-side-header-0").is_some(),
                "{path}: Before is drawn"
            );
            assert_eq!(
                cx.debug_bounds("system-preview-0").is_some(),
                before_offers,
                "{path}: Before draws the open action only where it offers it"
            );
            assert!(
                cx.debug_bounds("system-preview-1").is_none(),
                "{path}: the oversize side offers nothing"
            );
        }
    }
}
