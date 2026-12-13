//! Worker-prepared CommonMark/GFM blocks, painted by a bounded native list.
//! Source remains the only text used for copying and staging.
use crate::native_accessibility::LiveRegion as _;
use crate::{appearance::CodeFont, *};
use markdown::mdast::Node;
use std::ops::Range;

const MAX_SOURCE: usize = 256 * 1024;
const MAX_NODES: usize = 16_384;
const MAX_BLOCKS: usize = 2048;
const MAX_BLOCK_BYTES: usize = 16 * 1024;
/// The longer edge, in pixels, a document's local images are decoded to.
const IMAGE_EDGE: u32 = 1000;
/// The decoded RGBA, in bytes, a document's local images may hold together.
const PIXEL_BUDGET: usize = 16 * 1024 * 1024;
/// What an image says in its place once the others have used the budget.
const OVER_BUDGET: &str = "Markdown images exceed the 16 MiB decoded-pixel budget";

#[derive(Clone, Copy, Default)]
struct Style {
    strong: bool,
    emphasis: bool,
    code: bool,
    deleted: bool,
}
#[derive(Default)]
struct Prose {
    text: String,
    spans: Vec<(Range<usize>, Style)>,
    links: Vec<(String, String)>,
}
enum Kind {
    Prose(Prose),
    Code(String, String),
    Table(Vec<String>, bool),
    Diagram(Arc<rich_preview::Page>),
    Image {
        destination: String,
        alt: String,
        page: Option<Arc<rich_preview::Page>>,
        error: Option<String>,
    },
    Rule,
    Notice(String),
}
struct Block {
    kind: Kind,
    indent: usize,
    heading: u8,
    line: usize,
}
pub struct Document {
    blocks: Vec<Block>,
    pub present: bool,
    pub name: PathBuf,
    origin: Option<gitturtle_core::PreviewAssetScope>,
    repository: Option<GitRepository>,
    source: Arc<str>,
    navigation: std::sync::Mutex<Option<gitturtle_core::HistoryCancellation>>,
    /// What this side says for itself if it stays its literal Git LFS
    /// pointer, as a side kept literal says in the place of diagrams.
    pub(super) literal: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Origins {
    pub old: Option<gitturtle_core::PreviewAssetScope>,
    pub new: Option<gitturtle_core::PreviewAssetScope>,
}
impl Origins {
    pub fn revisions(old: Option<String>, new: Option<String>) -> Self {
        Self {
            old: old.map(gitturtle_core::PreviewAssetScope::Revision),
            new: new.map(gitturtle_core::PreviewAssetScope::Revision),
        }
    }
}
pub struct Comparison {
    pub old: Arc<Document>,
    pub new: Arc<Document>,
}

impl Document {
    fn image_identities(&self) -> impl Iterator<Item = (Option<&[u8]>, Option<&str>)> {
        self.blocks.iter().filter_map(|block| match &block.kind {
            Kind::Image { page, error, .. } => Some((
                page.as_ref()
                    .and_then(|page| page.render.as_ref())
                    .and_then(|render| render.as_bytes(0)),
                error.as_deref(),
            )),
            _ => None,
        })
    }
    fn notice(name: &std::path::Path, present: bool, message: &str) -> Self {
        Self {
            name: name.into(),
            present,
            origin: None,
            repository: None,
            source: Arc::from(""),
            navigation: std::sync::Mutex::new(None),
            literal: None,
            blocks: vec![Block {
                kind: Kind::Notice(message.into()),
                indent: 0,
                heading: 0,
                line: 1,
            }],
        }
    }
    /// What this side is called in its heading and accessible names: a side
    /// that stays its pointer is not Markdown.
    fn kind(&self) -> &'static str {
        if self.literal.is_some() {
            rich_preview::Literal::LfsPointer.format()
        } else {
            "Markdown"
        }
    }
    /// The caption over a code block in `language` at source `line`: a
    /// pointer's stored text is the whole file, not a block at a line of it.
    fn code_caption(&self, language: &str, line: usize) -> String {
        if self.literal.is_some() {
            language.to_owned()
        } else {
            format!("{language} · line {line}")
        }
    }
    /// The accessible value of the code block [`Self::code_caption`] heads.
    fn code_value(&self, language: &str, line: usize, source: &str) -> String {
        if self.literal.is_some() {
            format!("{language}.\n{source}")
        } else {
            format!("{language} code, source line {line}.\n{source}")
        }
    }
    /// A side that is a Git LFS pointer: its exact stored text, under the
    /// words saying why it stays literal, never parsed as Markdown.
    fn lfs_pointer(
        name: &std::path::Path,
        source: &str,
        failure: Option<gitturtle_core::LfsObjectFailure>,
    ) -> Self {
        let reason = rich_preview::Literal::LfsPointer.reason(failure);
        let block = |kind| Block {
            kind,
            indent: 0,
            heading: 0,
            line: 1,
        };
        Self {
            name: name.into(),
            present: true,
            origin: None,
            repository: None,
            source: Arc::from(source),
            navigation: std::sync::Mutex::new(None),
            literal: Some(reason.clone()),
            blocks: vec![
                block(Kind::Notice(reason)),
                block(Kind::Code("Git LFS pointer".into(), source.to_owned())),
            ],
        }
    }
    fn bytes(&self) -> usize {
        self.name.as_os_str().len()
            + self.source.len()
            + self
                .blocks
                .iter()
                .map(|block| {
                    std::mem::size_of::<Block>()
                        + match &block.kind {
                            Kind::Prose(prose) => {
                                prose.text.capacity()
                                    + prose.spans.capacity()
                                        * std::mem::size_of::<(Range<usize>, Style)>()
                                    + prose
                                        .links
                                        .iter()
                                        .map(|(a, b)| a.capacity() + b.capacity())
                                        .sum::<usize>()
                            }
                            Kind::Code(language, source) => language.capacity() + source.capacity(),
                            Kind::Table(cells, _) => cells.iter().map(String::capacity).sum(),
                            Kind::Diagram(page) => page_bytes(page),
                            Kind::Image {
                                destination,
                                alt,
                                page,
                                error,
                            } => {
                                destination.capacity()
                                    + alt.capacity()
                                    + page.as_ref().map_or(0, |page| page_bytes(page))
                                    + error.as_ref().map_or(0, String::capacity)
                            }
                            Kind::Notice(message) => message.capacity(),
                            Kind::Rule => 0,
                        }
                })
                .sum::<usize>()
    }
}
fn page_bytes(page: &rich_preview::Page) -> usize {
    page.render
        .as_ref()
        .and_then(|image| image.as_bytes(0))
        .map_or(0, <[u8]>::len)
        + page.error.as_ref().map_or(0, String::capacity)
}
impl Comparison {
    pub fn retained_bytes(&self) -> usize {
        self.old.bytes() + self.new.bytes()
    }
    pub fn cacheable(&self) -> bool {
        [&self.old, &self.new].into_iter().all(|document| {
            document
                .blocks
                .iter()
                .all(|block| !matches!(&block.kind, Kind::Image { error: Some(_), .. }))
        })
    }
    pub fn same_source(&self, other: &Self) -> bool {
        [&self.old, &self.new]
            .into_iter()
            .zip([&other.old, &other.new])
            .all(|(a, b)| {
                if a.source != b.source
                    || a.name != b.name
                    || a.origin != b.origin
                    || a.present != b.present
                {
                    return false;
                }
                a.image_identities().eq(b.image_identities())
            })
    }
    /// The diagrams-only surface shares the already prepared pixels with the
    /// integrated prose view; it never runs a second Mermaid layout/decoder.
    pub fn diagrams(&self) -> Option<rich_preview::Comparison> {
        let side = |document: &Document| {
            let mut side = rich_preview::Side::unavailable(&document.name, document.present, None);
            side.page_kind = "Diagram";
            side.metadata.format = "Mermaid diagrams".into();
            if document.present {
                if let Some(reason) = &document.literal {
                    // A literal side's text is not captured: capturing reads
                    // it to decide what another application could open it as.
                    side.literal = Some(rich_preview::Literal::LfsPointer);
                    side.metadata.format = rich_preview::Literal::LfsPointer.format().into();
                    side.metadata.details.push(reason.clone());
                } else {
                    // Called on the worker; text needs no cancellation point.
                    let _ = side.capture(Arc::from(document.source.as_bytes()), &|| Ok(()));
                }
                side.metadata.source = Some(document.source.clone());
            }
            side.pages = document
                .blocks
                .iter()
                .filter_map(|block| {
                    if let Kind::Diagram(page) = &block.kind {
                        Some(rich_preview::Page {
                            render: page.render.clone(),
                            width: page.width,
                            height: page.height,
                            caption: page.caption.clone(),
                            error: page.error.clone(),
                        })
                    } else {
                        None
                    }
                })
                .collect();
            side.page_count = side.pages.len();
            if document.literal.is_none() {
                side.metadata.details.push("Up to four bounded Mermaid blocks; Rendered includes surrounding prose and exact Source retains every block.".into());
            }
            Arc::new(side)
        };
        let old = side(&self.old);
        let new = side(&self.new);
        (!old.pages.is_empty() || !new.pages.is_empty())
            .then_some(rich_preview::Comparison { old, new })
    }
}

pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdown"
            )
        })
}

#[cfg(test)]
pub fn prepare(
    old: &str,
    new: &str,
    file: &FileChange,
    lfs_failed: [Option<gitturtle_core::LfsObjectFailure>; 2],
    stored_pointers: [bool; 2],
    check: impl Fn() -> anyhow::Result<()>,
) -> anyhow::Result<Option<Comparison>> {
    prepare_with_theme(
        old,
        new,
        file,
        lfs_failed,
        stored_pointers,
        gitturtle_preview::mermaid::MermaidTheme::Light,
        check,
    )
}

/// Prepares a bounded single-side rendered Markdown comparison from inline text
/// (such as a GitHub pull request description). Never fetches remote images.
pub fn prepare_inline(
    source: &str,
    mermaid_theme: gitturtle_preview::mermaid::MermaidTheme,
    check: impl Fn() -> anyhow::Result<()>,
) -> Option<Arc<Comparison>> {
    if source.trim().is_empty() || source.len() > gitturtle_preview::MAX_INPUT_BYTES {
        return None;
    }
    let synthetic = FileChange {
        old_path: None,
        new_path: Some(PathBuf::from("pull-request.md")),
        status: gitturtle_core::ChangeStatus::Added,
        old_oid: None,
        new_oid: None,
        old_mode: String::new(),
        new_mode: "100644".into(),
    };
    prepare_with_theme(
        "",
        source,
        &synthetic,
        [None, None],
        [false, false],
        mermaid_theme,
        check,
    )
    .ok()
    .flatten()
    .map(Arc::new)
}

pub fn prepare_with_theme(
    old: &str,
    new: &str,
    file: &FileChange,
    lfs_failed: [Option<gitturtle_core::LfsObjectFailure>; 2],
    stored_pointers: [bool; 2],
    mermaid_theme: gitturtle_preview::mermaid::MermaidTheme,
    check: impl Fn() -> anyhow::Result<()>,
) -> anyhow::Result<Option<Comparison>> {
    if ![file.old_path.as_deref(), file.new_path.as_deref()]
        .into_iter()
        .flatten()
        .any(is_markdown)
        || [file.old_mode.as_str(), file.new_mode.as_str()].contains(&"120000")
    {
        return Ok(None);
    }
    // A pointer side stays literal and only that side, as Diagrams keeps one
    // (`rich_preview::Literal`); with no regular side to render there is no
    // Rendered view.
    let old_present = file.old_path.is_some();
    let new_present = file.new_path.is_some();
    let old_pointer = old_present && rich_preview::Literal::of(&file.old_mode, old).is_some();
    let new_pointer = new_present && rich_preview::Literal::of(&file.new_mode, new).is_some();
    if !(old_present && !old_pointer) && !(new_present && !new_pointer) {
        return Ok(None);
    }
    // Stored as a pointer on both sides, with one still a pointer in the
    // text shown: `old` and `new` are the text a local object resolved to,
    // so what is stored is passed in. With both resolved it is Markdown.
    if stored_pointers == [true; 2] && (old_pointer || new_pointer) {
        return Ok(None);
    }
    let old_name = file.old_path.as_deref().unwrap_or_else(|| file.path());
    let new_name = file.new_path.as_deref().unwrap_or_else(|| file.path());
    let side = |source: &str,
                name: &std::path::Path,
                present: bool,
                pointer: bool,
                failure: Option<gitturtle_core::LfsObjectFailure>| {
        if pointer {
            Ok(Document::lfs_pointer(name, source, failure))
        } else {
            prepare_document_with_theme(source, name, present, mermaid_theme, &check)
        }
    };
    Ok(Some(Comparison {
        old: Arc::new(side(
            old,
            old_name,
            old_present,
            old_pointer,
            lfs_failed[0],
        )?),
        new: Arc::new(side(
            new,
            new_name,
            new_present,
            new_pointer,
            lfs_failed[1],
        )?),
    }))
}

#[cfg(test)]
fn prepare_document(
    source: &str,
    name: &std::path::Path,
    present: bool,
    check: &impl Fn() -> anyhow::Result<()>,
) -> anyhow::Result<Document> {
    prepare_document_with_theme(
        source,
        name,
        present,
        gitturtle_preview::mermaid::MermaidTheme::Light,
        check,
    )
}

fn prepare_document_with_theme(
    source: &str,
    name: &std::path::Path,
    present: bool,
    mermaid_theme: gitturtle_preview::mermaid::MermaidTheme,
    check: &impl Fn() -> anyhow::Result<()>,
) -> anyhow::Result<Document> {
    check()?;
    if !present {
        return Ok(Document::notice(name, false, "No file on this side"));
    }
    if source.len() > MAX_SOURCE {
        return Ok(Document::notice(
            name,
            true,
            "Rendered Markdown supports documents up to 256 KiB. Exact source and diff remain available.",
        ));
    }
    let tree = markdown::to_mdast(source, &markdown::ParseOptions::gfm())
        .map_err(|e| anyhow::anyhow!("Markdown: {e}"))?;
    check()?;
    let mut stack = vec![(&tree, 0usize)];
    let mut nodes = 0;
    let mut references = HashMap::new();
    while let Some((node, depth)) = stack.pop() {
        nodes += 1;
        if let Node::Definition(definition) = node {
            references
                .entry(definition.identifier.to_lowercase())
                .or_insert_with(|| definition.url.clone());
        }
        if nodes > MAX_NODES || depth > 64 {
            return Ok(Document::notice(
                name,
                true,
                "Rendered Markdown exceeds the 16,384-node / 64-level structure limit. Use exact Source.",
            ));
        }
        if nodes.is_multiple_of(256) {
            check()?;
        }
        if let Some(children) = node.children() {
            stack.extend(children.iter().map(|child| (child, depth + 1)));
        }
    }
    let mut builder = Builder {
        blocks: Vec::new(),
        diagrams: 0,
        mermaid_theme,
        check,
        source,
        references,
    };
    builder.blocks(&tree, 0, "")?;
    if builder.blocks.len() >= MAX_BLOCKS {
        builder.blocks.truncate(MAX_BLOCKS - 1);
        builder.push(
            Kind::Notice(
                "Rendered block limit reached (2,048). Source contains the complete document."
                    .into(),
            ),
            0,
            0,
            1,
        );
    }
    Ok(Document {
        blocks: builder.blocks,
        present,
        name: name.into(),
        origin: None,
        repository: None,
        source: Arc::from(source),
        navigation: std::sync::Mutex::new(None),
        literal: None,
    })
}

/// Called on the repository worker after parsing. Historical image lookup is
/// anchored to full commit identities, never to the current checkout.
pub fn capture_assets(
    comparison: &mut Comparison,
    repo: &GitRepository,
    file: &FileChange,
    origins: &Origins,
    cancellation: &gitturtle_core::HistoryCancellation,
) -> anyhow::Result<()> {
    let check = || {
        anyhow::ensure!(
            !cancellation.is_cancelled(),
            "Markdown local-image capture cancelled"
        );
        Ok::<_, anyhow::Error>(())
    };
    check()?;
    for (document, scope, expected) in [
        (&mut comparison.old, &origins.old, &file.old_oid),
        (&mut comparison.new, &origins.new, &file.new_oid),
    ] {
        check()?;
        let Some(document) = Arc::get_mut(document) else {
            continue;
        };
        document.origin = scope.clone();
        document.repository = Some(repo.clone());
        let all_indices: Vec<_> = document
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| matches!(block.kind, Kind::Image { .. }).then_some(index))
            .collect();
        if all_indices.is_empty() {
            continue;
        }
        for &index in all_indices.iter().skip(gitturtle_core::MAX_PREVIEW_ASSETS) {
            if let Kind::Image { page, error, .. } = &mut document.blocks[index].kind {
                *page = None;
                *error = Some(
                    "The 32 local-image limit was reached; exact source remains available.".into(),
                );
            }
        }
        let indices: Vec<_> = all_indices
            .into_iter()
            .take(gitturtle_core::MAX_PREVIEW_ASSETS)
            .collect();
        let Some(scope) = scope else {
            for index in indices {
                if let Kind::Image { page, error, .. } = &mut document.blocks[index].kind {
                    *page = None;
                    *error = Some(
                        "No captured revision/index scope is available for this local image."
                            .into(),
                    );
                }
            }
            continue;
        };
        let destinations: Vec<_> = indices
            .iter()
            .filter_map(|index| {
                if let Kind::Image { destination, .. } = &document.blocks[*index].kind {
                    Some(destination.clone())
                } else {
                    None
                }
            })
            .collect();
        let results = repo.capture_preview_assets(
            scope,
            &document.name,
            &destinations,
            expected.as_deref(),
            4 * 1024 * 1024,
            16 * 1024 * 1024,
            cancellation,
        );
        check()?;
        let mut pixel_budget = PIXEL_BUDGET;
        // Once one of this document's AVIF or JPEG 2000 images times out or
        // stops its helper, the rest are not sent to one (requirement 17).
        let mut images = gitturtle_helper::image_helper::DocumentImages::default();
        match results {
            Ok(results) => {
                for (index, result) in indices.into_iter().zip(results) {
                    check()?;
                    let Kind::Image { page, error, .. } = &mut document.blocks[index].kind else {
                        continue;
                    };
                    *page = None;
                    *error = result.error;
                    if let Some(asset) = result.asset {
                        let decoded = (|| {
                            check()?;
                            let decoded = decode_within(pixel_budget, &asset.bytes, || {
                                #[cfg(test)]
                                DECODED.with_borrow_mut(|decoded| {
                                    decoded.push(asset.path.to_string_lossy().into_owned());
                                });
                                // The document's own check kills a helper as
                                // soon as the document is closed or replaced.
                                images.decode(
                                    &asset.bytes,
                                    &asset.path.to_string_lossy(),
                                    IMAGE_EDGE,
                                    &check,
                                )
                            })?;
                            check()?;
                            let bytes = decoded.rgba.len();
                            let (width, height) = (decoded.width, decoded.height);
                            let render = worker::render_image(decoded)?;
                            check()?;
                            pixel_budget -= bytes;
                            Ok::<_, anyhow::Error>(rich_preview::Page {
                                render: Some(render),
                                width,
                                height,
                                caption: None,
                                error: None,
                            })
                        })();
                        check()?;
                        match decoded {
                            Ok(decoded) => {
                                *page = Some(Arc::new(decoded));
                                *error = None;
                            }
                            Err(failure) => *error = Some(format!("{failure:#}")),
                        }
                    }
                }
            }
            Err(failure) => {
                for index in indices {
                    if let Kind::Image { page, error, .. } = &mut document.blocks[index].kind {
                        *page = None;
                        *error = Some(format!("{failure:#}"));
                    }
                }
            }
        }
        if *scope == gitturtle_core::PreviewAssetScope::Worktree
            && document.blocks.len() < MAX_BLOCKS
        {
            document.blocks.push(Block {kind:Kind::Notice("Local images are captured from tracked working files now; this is not an atomic snapshot of the whole worktree.".into()),indent:0,heading:0,line:1});
        }
    }
    check()
}

/// One of a document's local images, `bytes`, decoded by `decode` within
/// the `remaining` bytes of its decoded-pixel budget. The size the image's
/// header declares (`gitturtle_preview::declared_dimensions`), at the edge
/// it is decoded to, bounds the work before it starts: an image that cannot
/// fit is refused without being decoded, where QA-93's document of 32 JPEG
/// 2000 images spent about 8 s decoding the images it then refused. A
/// header can lie, so the decoded pixels are checked again; an image whose
/// header is not read here is decoded as before.
fn decode_within(
    remaining: usize,
    bytes: &[u8],
    decode: impl FnOnce() -> anyhow::Result<gitturtle_preview::ImagePreview>,
) -> anyhow::Result<gitturtle_preview::ImagePreview> {
    anyhow::ensure!(remaining > 0, OVER_BUDGET);
    if let Some((width, height)) = gitturtle_preview::declared_dimensions(bytes) {
        let (width, height) = gitturtle_preview::scaled_dimensions(width, height, IMAGE_EDGE);
        anyhow::ensure!(
            u64::from(width) * u64::from(height) * 4 <= remaining as u64,
            OVER_BUDGET
        );
    }
    let decoded = decode()?;
    anyhow::ensure!(decoded.rgba.len() <= remaining, OVER_BUDGET);
    Ok(decoded)
}

#[cfg(test)]
thread_local! {
    /// The local images this thread's captures sent to their decoder, by
    /// path, in order.
    static DECODED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct Builder<'a, F> {
    blocks: Vec<Block>,
    diagrams: usize,
    mermaid_theme: gitturtle_preview::mermaid::MermaidTheme,
    check: &'a F,
    source: &'a str,
    references: HashMap<String, String>,
}
impl<F: Fn() -> anyhow::Result<()>> Builder<'_, F> {
    fn push(&mut self, kind: Kind, indent: usize, heading: u8, line: usize) {
        if self.blocks.len() < MAX_BLOCKS {
            self.blocks.push(Block {
                kind,
                indent: indent.min(8),
                heading,
                line,
            });
        }
    }
    fn blocks(&mut self, node: &Node, indent: usize, prefix: &str) -> anyhow::Result<()> {
        (self.check)()?;
        if self.blocks.len() >= MAX_BLOCKS {
            return Ok(());
        }
        let line = node.position().map_or(1, |position| position.start.line);
        match node {
            Node::Root(root) => {
                for child in &root.children {
                    self.blocks(child, indent, "")?;
                }
            }
            Node::Heading(heading) => self.prose(node, indent, heading.depth, prefix, line),
            Node::Paragraph(_) => self.prose(node, indent, 0, prefix, line),
            Node::Blockquote(quote) => {
                for child in &quote.children {
                    self.blocks(child, indent + 1, "▎ ")?;
                }
            }
            Node::List(list) => {
                for (index, item) in list.children.iter().enumerate() {
                    let prefix = if let Node::ListItem(item) = item
                        && let Some(checked) = item.checked
                    {
                        if checked {
                            "☑ ".into()
                        } else {
                            "☐ ".into()
                        }
                    } else if list.ordered {
                        format!("{}. ", list.start.unwrap_or(1) as usize + index)
                    } else {
                        "• ".into()
                    };
                    if let Some(children) = item.children() {
                        for (index, child) in children.iter().enumerate() {
                            self.blocks(child, indent + 1, if index == 0 { &prefix } else { "" })?;
                        }
                    }
                }
            }
            Node::Code(code) => {
                let language = code.lang.clone().unwrap_or_default();
                // A blank fence is no diagram: it takes no slot and, past the
                // last slot, says no limit.
                if language.eq_ignore_ascii_case("mermaid") && !code.value.trim().is_empty() {
                    if self.diagrams < gitturtle_preview::mermaid::MAX_DIAGRAMS {
                        if let Some(document) = gitturtle_preview::mermaid::preview_with_theme(
                            &code.value,
                            std::path::Path::new("diagram.mmd"),
                            1200,
                            self.mermaid_theme,
                            self.check,
                        )? {
                            // A render error still takes a slot, which is
                            // what bounds the work.
                            self.diagrams += 1;
                            for diagram in document.diagrams {
                                let (render, width, height) = if let Some(image) = diagram.image {
                                    let (width, height) = (image.width, image.height);
                                    (Some(worker::render_image(image)?), width, height)
                                } else {
                                    (None, 1, 1)
                                };
                                self.push(
                                    Kind::Diagram(Arc::new(rich_preview::Page {
                                        render,
                                        width,
                                        height,
                                        caption: Some(format!("Mermaid · source line {line}")),
                                        error: diagram.error,
                                    })),
                                    indent,
                                    0,
                                    line,
                                );
                            }
                        }
                    } else {
                        self.push(Kind::Notice("Mermaid rendering is limited to four diagrams per side; this block is shown as source.".into()),indent,0,line);
                    }
                }
                for (offset, chunk) in code
                    .value
                    .lines()
                    .collect::<Vec<_>>()
                    .chunks(40)
                    .enumerate()
                {
                    self.push(
                        Kind::Code(language.clone(), bounded(&chunk.join("\n"))),
                        indent,
                        0,
                        line + offset * 40,
                    );
                }
            }
            Node::Table(table) => {
                for (index, row) in table.children.iter().enumerate() {
                    if let Some(cells) = row.children() {
                        self.push(
                            Kind::Table(
                                cells
                                    .iter()
                                    .take(12)
                                    .map(|cell| bounded(&cell.to_string()))
                                    .collect(),
                                index == 0,
                            ),
                            indent,
                            0,
                            line + index,
                        );
                    }
                    if row.children().is_some_and(|cells| cells.len() > 12) {
                        self.push(
                            Kind::Notice(
                                "Table columns beyond twelve are available in Source.".into(),
                            ),
                            indent,
                            0,
                            line + index,
                        );
                    }
                }
            }
            Node::ThematicBreak(_) => self.push(Kind::Rule, indent, 0, line),
            Node::Definition(_) => {}
            Node::Html(html) => self.push(
                Kind::Code("HTML shown literally".into(), bounded(&html.value)),
                indent,
                0,
                line,
            ),
            _ => self.push(
                Kind::Notice(format!(
                    "Source construct: {}",
                    bounded(
                        node.position()
                            .and_then(|p| self.source.get(p.start.offset..p.end.offset))
                            .unwrap_or("Use Source to inspect this construct")
                    )
                )),
                indent,
                0,
                line,
            ),
        }
        Ok(())
    }
    fn prose(&mut self, node: &Node, indent: usize, heading: u8, prefix: &str, line: usize) {
        let mut prose = Prose {
            text: prefix.into(),
            ..Default::default()
        };
        let mut images = Vec::new();
        inline(
            node,
            Style::default(),
            &mut prose,
            &mut images,
            &self.references,
        );
        if !prose.text.is_empty() {
            self.push(Kind::Prose(prose), indent, heading, line);
        }
        for (destination, alt) in images {
            self.push(Kind::Image {destination,alt,page:None,error:Some("Local image is unavailable without a captured revision target. Remote resources are never loaded automatically.".into())},indent,0,line);
        }
    }
}
fn bounded(text: &str) -> String {
    if text.len() <= MAX_BLOCK_BYTES {
        return text.into();
    }
    let mut end = MAX_BLOCK_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[Long block continues in Source]", &text[..end])
}
fn inline(
    node: &Node,
    mut style: Style,
    prose: &mut Prose,
    images: &mut Vec<(String, String)>,
    references: &HashMap<String, String>,
) {
    if prose.text.len() >= MAX_BLOCK_BYTES {
        return;
    }
    let text = match node {
        Node::Text(text) => Some(text.value.as_str()),
        Node::InlineCode(code) => {
            style.code = true;
            Some(code.value.as_str())
        }
        Node::Break(_) => Some("\n"),
        Node::Html(html) => Some(html.value.as_str()),
        Node::Strong(_) => {
            style.strong = true;
            None
        }
        Node::Emphasis(_) => {
            style.emphasis = true;
            None
        }
        Node::Delete(_) => {
            style.deleted = true;
            None
        }
        Node::Link(link) => {
            prose
                .links
                .push((bounded(&node.to_string()), link.url.clone()));
            None
        }
        Node::Image(image) => {
            images.push((image.url.clone(), image.alt.clone()));
            Some(image.alt.as_str())
        }
        Node::ImageReference(image) => {
            images.push((
                references
                    .get(&image.identifier.to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| {
                        format!("[unresolved image reference: {}]", image.identifier)
                    }),
                image.alt.clone(),
            ));
            Some(image.alt.as_str())
        }
        Node::LinkReference(link) => {
            prose.links.push((
                node.to_string(),
                references
                    .get(&link.identifier.to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| format!("[unresolved link reference: {}]", link.identifier)),
            ));
            None
        }
        _ => None,
    };
    if let Some(text) = text {
        let start = prose.text.len();
        prose.text.push_str(&bounded(text));
        prose.spans.push((start..prose.text.len(), style));
    }
    if let Some(children) = node.children() {
        for child in children {
            inline(child, style, prose, images, references);
        }
    }
}

pub struct View {
    comparison: Arc<Comparison>,
    lists: [ListState; 2],
    quick: bool,
    focus: FocusHandle,
    active_side: usize,
    linked: bool,
    link_task: Option<Task<()>>,
    depth: usize,
    notice: Option<String>,
    /// The window's keyboard ring, which the view draws on its own edge
    /// while it holds focus; none where nothing gave it one.
    ring: Option<crate::focus_ring::FocusRing>,
    /// Whether each side's blocks had room below its heading as the last
    /// frame laid them out, where the active side's ring lies; a heading
    /// wrapped past the pane, as at 18 pt in a 461 × 490 half tile, leaves
    /// them none, and the ring then lies on the whole side.
    blocks_room: std::rc::Rc<std::cell::Cell<[bool; 2]>>,
}
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Bookmark {
    positions: [(usize, f32); 2],
    linked: bool,
}
impl View {
    /// The view drawing `ring`, the window's keyboard ring, on its edge
    /// while it holds focus.
    pub(crate) fn with_ring(mut self, ring: crate::focus_ring::FocusRing) -> Self {
        self.ring = Some(ring);
        self
    }
    /// The rendered text's focus handle, its own stop, which a change of
    /// Quick source's mode moves focus from to what the new mode shows
    /// (`GitTurtle::quick_source_text_pane_is_focused`).
    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }
    /// Whether the view draws its keyboard ring this frame.
    pub(crate) fn ring_shows(&self) -> bool {
        self.ring
            .as_ref()
            .is_some_and(|ring| ring.shows(&self.focus))
    }
    pub fn bookmark(&self) -> Bookmark {
        Bookmark {
            positions: self.lists.each_ref().map(|list| {
                let offset = list.logical_scroll_top();
                (offset.item_ix, f32::from(offset.offset_in_item))
            }),
            linked: self.linked,
        }
    }
    pub fn restore(&mut self, bookmark: Bookmark, cx: &mut Context<Self>) {
        self.linked = bookmark.linked;
        for (side, (index, offset)) in bookmark.positions.into_iter().enumerate() {
            let count = if side == 0 {
                self.comparison.old.blocks.len()
            } else {
                self.comparison.new.blocks.len()
            };
            self.lists[side].scroll_to(ListOffset {
                item_ix: index.min(count.saturating_sub(1)),
                offset_in_item: px(if offset.is_finite() {
                    offset.clamp(0., 10000.)
                } else {
                    0.
                }),
            });
        }
        cx.notify();
    }
    pub fn replace(&mut self, comparison: Arc<Comparison>, cx: &mut Context<Self>) {
        if Arc::ptr_eq(&comparison, &self.comparison) {
            return;
        }
        for document in [&self.comparison.old, &self.comparison.new] {
            if let Some(control) = document
                .navigation
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                control.cancel();
            }
        }
        self.link_task = None;
        let bookmark = self.bookmark();
        self.comparison = comparison;
        self.lists[0].reset(self.comparison.old.blocks.len());
        self.lists[1].reset(self.comparison.new.blocks.len());
        self.restore(bookmark, cx);
    }
    fn follow_link(
        &mut self,
        document: Arc<Document>,
        destination: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if destination.starts_with("https://") || destination.starts_with("http://") {
            open_link(destination, window, cx);
            return;
        }
        if let Some(anchor) = destination.strip_prefix('#') {
            let anchor = anchor.to_lowercase();
            if let Some(index)=document.blocks.iter().position(|block|block.heading>0 && matches!(&block.kind,Kind::Prose(prose) if prose.text.to_lowercase().replace(' ',"-")==anchor)) {
                let side=usize::from(Arc::ptr_eq(&document,&self.comparison.new));self.jump(side,index);
            } else {self.notice=Some("This heading anchor is unavailable in the rendered blocks. Exact Source remains available.".into());}
            cx.notify();
            return;
        }
        if self.depth >= 4 {
            self.notice = Some(
                "Four local documents are open. Close one before following another link.".into(),
            );
            cx.notify();
            return;
        }
        let (Some(repo), Some(scope)) = (document.repository.clone(), document.origin.clone())
        else {
            self.notice=Some("This local link has no captured repository revision. Open it from repository History or Changes.".into());
            cx.notify();
            return;
        };
        let cancellation = gitturtle_core::HistoryCancellation::default();
        if let Some(previous) = document
            .navigation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(cancellation.clone())
        {
            previous.cancel();
        }
        let destination = destination.to_owned();
        let path = document.name.clone();
        let control = cancellation.clone();
        let mermaid_theme = if gpui_kit::component::Theme::global(cx).mode.is_dark() {
            gitturtle_preview::mermaid::MermaidTheme::Dark
        } else {
            gitturtle_preview::mermaid::MermaidTheme::Light
        };
        static LINKS: std::sync::OnceLock<SerialExecutor> = std::sync::OnceLock::new();
        let response=LINKS.get_or_init(||SerialExecutor::new("gitturtle-markdown-links")).submit_read(move|| {
            let mut assets=repo.capture_preview_assets(&scope,&path,&[destination],None,MAX_SOURCE,MAX_SOURCE,&control)?;
            let result=assets.pop().ok_or_else(||anyhow::anyhow!("Local link did not resolve"))?;
            let asset=result.asset.ok_or_else(||anyhow::anyhow!(result.error.unwrap_or_else(||"Local link unavailable".into())))?;
            let source=std::str::from_utf8(&asset.bytes).map_err(|_|anyhow::anyhow!("This local link is not a UTF-8 text document. Use Quick Open for other file types."))?;
            anyhow::ensure!(!source.contains('\0'),"This local link is a binary file. Use Quick Open to inspect it.");
            let check=||{anyhow::ensure!(!control.is_cancelled(),"Local document request cancelled");Ok(())};
            check()?;
            let markdown=if is_markdown(&asset.path) {
                let mut comparison=Comparison {old:Arc::new(Document::notice(&asset.path,false,"No file on this side")),new:Arc::new(prepare_document_with_theme(source,&asset.path,true,mermaid_theme,&check)?)};
                let file=FileChange {old_oid:None,new_oid:asset.blob_oid.clone(),old_path:None,new_path:Some(asset.path.clone()),old_mode:"000000".into(),new_mode:asset.mode.clone(),status:gitturtle_core::ChangeStatus::Added};
                capture_assets(&mut comparison,&repo,&file,&Origins {old:None,new:Some(scope)},&control)?;
                Some(Arc::new(comparison))
            }else{None};
            check()?;
            Ok((asset.path,Arc::<str>::from(source),markdown))
        });
        self.notice = Some("Opening captured local document…".into());
        let depth = self.depth + 1;
        let ring = self.ring.clone();
        self.link_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Local document read ended without a result"
                ))
            });
            if cancellation.is_cancelled() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.link_task = None;
                match result {
                    Ok((path, source, markdown)) => {
                        this.notice = None;
                        open_local_document(path, source, markdown, depth, ring, window, cx);
                    }
                    Err(error) => this.notice = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    /// Whether the two sides' blocks can scroll together: a side that stays
    /// its pointer holds no blocks that correspond to the other's.
    fn linkable(&self) -> bool {
        self.comparison.old.literal.is_none() && self.comparison.new.literal.is_none()
    }
    /// Moves the other side to where the wheel took `side`, where the two
    /// are linked. A restored bookmark can say linked beside a pointer, with
    /// no control left to turn it off, so it is checked here as in a jump.
    fn follow_scroll(&mut self, side: usize, cx: &mut Context<Self>) {
        // The toolkit event's visible_range describes the position before
        // this wheel delta. Read its committed offset after the list
        // releases its mutable scroll-state borrow.
        if self.linked && self.linkable() {
            let offset = self.lists[side].logical_scroll_top();
            let count = if side == 0 {
                self.comparison.new.blocks.len()
            } else {
                self.comparison.old.blocks.len()
            };
            self.lists[1 - side].scroll_to(ListOffset {
                item_ix: offset.item_ix.min(count.saturating_sub(1)),
                offset_in_item: offset.offset_in_item,
            });
            cx.notify();
        }
    }
    fn jump(&mut self, side: usize, index: usize) {
        for target in 0..2 {
            if target == side || (self.linked && self.linkable()) {
                let count = if target == 0 {
                    self.comparison.old.blocks.len()
                } else {
                    self.comparison.new.blocks.len()
                };
                self.lists[target].scroll_to(ListOffset {
                    item_ix: index.min(count.saturating_sub(1)),
                    offset_in_item: px(0.),
                });
            }
        }
    }
    pub fn new(comparison: Arc<Comparison>, quick: bool, cx: &mut Context<Self>) -> Self {
        let lists = [
            ListState::new(comparison.old.blocks.len(), ListAlignment::Top, px(240.)),
            ListState::new(comparison.new.blocks.len(), ListAlignment::Top, px(240.)),
        ];
        for (side, list) in lists.iter().enumerate() {
            let owner = cx.entity().downgrade();
            list.set_scroll_handler(move |_, _, cx| {
                cx.defer({
                    let owner = owner.clone();
                    move |cx| {
                        let _ = owner.update(cx, |this, cx| this.follow_scroll(side, cx));
                    }
                });
            });
        }
        Self {
            comparison,
            lists,
            quick,
            // The rendered text is a Tab stop: GPUI ignores the `tab_stop`
            // of the div that tracks this handle, so the handle carries it.
            focus: cx.focus_handle().tab_stop(true),
            active_side: 1,
            linked: false,
            link_task: None,
            depth: 0,
            notice: None,
            ring: None,
            blocks_room: std::rc::Rc::new(std::cell::Cell::new([true; 2])),
        }
    }
    fn block(&mut self, side: usize, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let document = if side == 0 {
            self.comparison.old.clone()
        } else {
            self.comparison.new.clone()
        };
        let block = &document.blocks[index];
        let side_label = if side == 0 {
            "Before"
        } else if self.quick {
            "Source"
        } else {
            "After"
        };
        let mut row = div()
            .id((
                if side == 0 {
                    "markdown-before-block"
                } else {
                    "markdown-after-block"
                },
                index,
            ))
            .debug_selector(move || {
                format!(
                    "markdown-{}-block-{index}",
                    if side == 0 { "before" } else { "after" }
                )
            })
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .pl(px(12. + block.indent as f32 * 12.))
            .text_size(appearance::ui_text(14.))
            .text_color(rgb(colors.text));
        match &block.kind {
            Kind::Prose(prose) => {
                if block.heading > 0 {
                    row = row
                        .font_weight(FontWeight::BOLD)
                        .text_size(appearance::ui_text(match block.heading {
                            1 => 26.,
                            2 => 22.,
                            3 => 18.,
                            _ => 16.,
                        }));
                }
                let spans = prose.spans.iter().map(|(range, style)| {
                    (
                        range.clone(),
                        HighlightStyle {
                            font_weight: style.strong.then_some(FontWeight::BOLD),
                            font_style: style.emphasis.then_some(FontStyle::Italic),
                            background_color: style.code.then_some(rgb(colors.panel).into()),
                            strikethrough: style.deleted.then_some(StrikethroughStyle {
                                thickness: px(1.),
                                color: None,
                            }),
                            ..Default::default()
                        },
                    )
                });
                // StyledText has no accessible node in this toolkit version.
                // Keep the bounded prose on a named child so its link buttons
                // remain separately reachable in the same block.
                let mut text = div()
                    .id("markdown-prose")
                    .role(if block.heading > 0 {
                        Role::Heading
                    } else {
                        Role::Label
                    })
                    .child(StyledText::new(prose.text.clone()).with_highlights(spans));
                // A heading is named by its label, a label by its value, as
                // AccessKit's adapters read each.
                if block.heading > 0 {
                    text = text
                        .aria_label(prose.text.clone())
                        .aria_level(block.heading as usize);
                } else {
                    text = text.aria_value(prose.text.clone());
                }
                row = row.child(text);
                if !prose.links.is_empty() {
                    row = row.child(div().mt_1().flex().flex_wrap().gap_2().children(
                        prose.links.iter().take(32).enumerate().map(
                            |(link_index, (label, destination))| {
                                let destination = destination.clone();
                                let document = document.clone();
                                button(
                                    ("markdown-link", index * 1024 + link_index),
                                    format!("Open link: {label}"),
                                    "external-link",
                                    false,
                                )
                                .accessibility_label(format!(
                                    "{side_label}: Open link {label}, {destination}"
                                ))
                                .tooltip(destination.clone())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.follow_link(document.clone(), &destination, window, cx)
                                    },
                                ))
                            },
                        ),
                    ));
                }
            }
            Kind::Code(language, source) => {
                row = row
                    .role(Role::Label)
                    .aria_value(document.code_value(language, block.line, source))
                    .bg(rgb(colors.panel))
                    .child(
                        div()
                            .text_size(appearance::ui_text(10.))
                            .text_color(rgb(colors.muted))
                            .child(document.code_caption(language, block.line)),
                    )
                    .child(code_block(index, source, cx));
            }
            Kind::Table(cells, header) => {
                row = row
                    .role(Role::Label)
                    .aria_value(format!(
                        "Table {}, {}",
                        if *header { "column headings" } else { "row" },
                        cells.join("; ")
                    ))
                    .flex()
                    .p_0()
                    .border_b_1()
                    .border_color(rgb(colors.border));
                for cell in cells {
                    let mut cell = div()
                        .flex_1()
                        .min_w_0()
                        .p_2()
                        .border_r_1()
                        .border_color(rgb(colors.border))
                        .child(cell.clone());
                    if *header {
                        cell = cell.font_weight(FontWeight::BOLD).bg(rgb(colors.panel));
                    }
                    row = row.child(cell);
                }
            }
            Kind::Diagram(page) => {
                row = row
                    .role(Role::Image)
                    .aria_label(format!(
                        "Mermaid diagram, source line {}. {} The diagram source follows below.",
                        block.line,
                        page.error.as_deref().unwrap_or("Rendered diagram.")
                    ))
                    .child(
                        div()
                            .text_size(appearance::ui_text(11.))
                            .child(format!("Mermaid diagram · source line {}", block.line)),
                    );
                if let Some(render) = &page.render {
                    row = row.child(
                        div()
                            .w_full()
                            .aspect_ratio(page.width as f32 / page.height as f32)
                            .child(gif_playback::static_image(render.clone())),
                    );
                }
                if let Some(error) = &page.error {
                    row = row.child(error.clone());
                }
            }
            Kind::Image {
                destination,
                alt,
                page,
                error,
            } => {
                let label = if alt.is_empty() { destination } else { alt };
                row = row
                    .role(Role::Image)
                    .aria_label(format!(
                        "{side_label} image: {label}. {}",
                        error.as_deref().unwrap_or("")
                    ))
                    .child(
                        div()
                            .text_size(appearance::ui_text(11.))
                            .child(format!("Image: {alt}")),
                    );
                if let Some(page) = page
                    && let Some(render) = &page.render
                {
                    row = row.child(
                        div()
                            .w_full()
                            .aspect_ratio(page.width as f32 / page.height as f32)
                            .child(gif_playback::static_image(render.clone())),
                    );
                } else {
                    row = row.child(format!(
                        "{destination} · {}",
                        error.as_deref().unwrap_or("Image unavailable")
                    ));
                }
            }
            Kind::Rule => {
                row = row
                    .role(Role::Label)
                    .aria_value("Section break")
                    .child(div().w_full().h(px(1.)).bg(rgb(colors.border)));
            }
            Kind::Notice(message) => {
                row = row
                    .role(Role::Label)
                    .aria_value(message.clone())
                    .text_color(rgb(colors.muted))
                    .child(message.clone());
            }
        }
        row.into_any_element()
    }
}
fn code_block(index: usize, source: &str, cx: &App) -> Stateful<Div> {
    div()
        .id(("markdown-code", index))
        .overflow_x_scroll()
        .code_font(cx)
        .text_size(appearance::code_text())
        .child(source.to_owned())
}
impl Drop for View {
    fn drop(&mut self) {
        for document in [&self.comparison.old, &self.comparison.new] {
            if let Some(control) = document
                .navigation
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                control.cancel();
            }
        }
    }
}
pub(super) fn pause(content: Option<&Content>) {
    if let Some(Content::Text {
        markdown: Some(comparison),
        ..
    }) = content
    {
        for document in [&comparison.old, &comparison.new] {
            if let Some(control) = document
                .navigation
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                control.cancel();
            }
        }
    }
}
fn open_local_document(
    path: PathBuf,
    source: Arc<str>,
    markdown: Option<Arc<Comparison>>,
    depth: usize,
    ring: Option<crate::focus_ring::FocusRing>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<LocalDocument> {
    let view = cx.new(|cx| LocalDocument {
        depth,
        source,
        editor: None,
        rendered: markdown.map(|markdown| {
            cx.new(|cx| {
                let mut view = View::new(markdown, true, cx);
                view.depth = depth;
                view.ring = ring;
                view
            })
        }),
        show_rendered: true,
    });
    let document = view.clone();
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        dialog
            .title(local_document_title(
                &path.display().to_string(),
                window,
                cx,
            ))
            .width(appearance::dialog_width(LOCAL_DOCUMENT_WIDTH, window))
            .max_h(appearance::dialog_max_height(window))
            .child(document.clone())
            .footer(gpui_kit::component::dialog::DialogFooter::new().child(
                button("close-local-markdown", "Back to document", "", false).on_click(
                    |_, window, cx| {
                        window.close_dialog(cx);
                        window.refresh();
                    },
                ),
            ))
    });
    let focus = view.clone();
    window.defer(cx, move |window, cx| {
        focus.update(cx, |this, cx| this.focus_visible(window, cx));
    });
    view
}
/// Opens a captured local document's dialog for `path`, as a link in a
/// rendered Markdown opens one, `depth` documents deep, its Markdown rendered
/// and drawing the window's keyboard `ring`, and hands back the rendered
/// text's focus handle.
#[cfg(test)]
pub(crate) fn open_local_markdown(
    path: &str,
    depth: usize,
    ring: crate::focus_ring::FocusRing,
    window: &mut Window,
    cx: &mut App,
) -> FocusHandle {
    let source: Arc<str> = "# Companion\n\nCaptured target.\n".into();
    let path = PathBuf::from(path);
    let markdown = Arc::new(Comparison {
        old: Arc::new(Document::notice(&path, false, "No file on this side")),
        new: Arc::new(prepare_document(&source, &path, true, &|| Ok(())).unwrap()),
    });
    let document = open_local_document(path, source, Some(markdown), depth, Some(ring), window, cx);
    let rendered = document.read(cx).rendered.clone().expect("rendered");
    rendered.read(cx).focus.clone()
}
/// The widest the captured local document's dialog is.
const LOCAL_DOCUMENT_WIDTH: Pixels = px(900.);
/// What the kit takes off a nested dialog's height cap for each layer under
/// it (`LAYER_OFFSET` in `gpui_kit::component::dialog`).
const DIALOG_LAYER_OFFSET: Pixels = px(16.);
/// The words before the path in the captured local document's title.
const LOCAL_DOCUMENT_TITLE: &str = "Captured local document · ";

/// The title's line in `available`, as `width` measures text: its words
/// whole and the path elided in the room they leave, a pixel of it spare for
/// layout's rounding, as the GitHub panel's path line is
/// (`views::location_tail`).
fn local_document_title_line(
    path: &str,
    available: Pixels,
    width: impl Fn(&str) -> Pixels + Copy,
) -> String {
    let room = (available - px(1.) - width(LOCAL_DOCUMENT_TITLE)).max(Pixels::ZERO);
    let path = crate::views::location_tail(path, room, width);
    format!("{LOCAL_DOCUMENT_TITLE}{path}")
}

/// The dialog's title on one line, so a long path takes no height from the
/// document below it (DESIGN.md's responsive order: content stays whole
/// first). Its tooltip and its accessible name, which names the dialog, keep
/// the whole path. Elided to fit, it needs no clip, which at the title's
/// line height of one would cut its descenders.
fn local_document_title(path: &str, window: &Window, cx: &App) -> Stateful<Div> {
    let whole: SharedString = format!("{LOCAL_DOCUMENT_TITLE}{path}").into();
    let tooltip = whole.clone();
    let side = gpui_kit::component::dialog::dialog_side_padding(window, cx);
    let available = appearance::dialog_width(LOCAL_DOCUMENT_WIDTH, window) - px(2.) - side * 2.;
    let line = local_document_title_line(path, available, |text| {
        crate::views::laid_out_text_width(
            crate::views::shaped_width(text, window.rem_size(), FontWeight::SEMIBOLD, window),
            window,
        )
    });
    div()
        .id("local-document-title")
        .debug_selector(|| "local-document-title".into())
        .role(Role::Label)
        .aria_label(whole.clone())
        .aria_value(whole)
        .whitespace_nowrap()
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .child(line)
}

struct LocalDocument {
    /// How many local documents deep this one is, the first being 1: each
    /// one under it is a dialog layer the kit takes off its height cap.
    depth: usize,
    source: Arc<str>,
    editor: Option<Entity<EditorState>>,
    rendered: Option<Entity<View>>,
    show_rendered: bool,
}
impl LocalDocument {
    /// The height the document takes in `window`: 65% of the window's, at
    /// most 700 px, and at most what this dialog's height cap, less the
    /// kit's offset for each layer under it, leaves below its chrome, as the
    /// GitHub panel's body is capped (`github_view::body_max_height`).
    /// Taller than that, the dialog's body cut the view and the ring on its
    /// edge as the dialog opened, at 13 pt in a 461 × 490 window. It has no
    /// floor, as that body has: a floor past the room would cut the ring
    /// again.
    fn height(&self, window: &Window) -> Pixels {
        let cap = appearance::dialog_max_height(window)
            - crate::github_view::dialog_chrome(window)
            - DIALOG_LAYER_OFFSET * self.depth.saturating_sub(1) as f32;
        (window.viewport_size().height * 0.65)
            .min(px(700.))
            .min(cap)
            .max(Pixels::ZERO)
    }
    fn focus_visible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_rendered
            && let Some(rendered) = &self.rendered
        {
            rendered.read(cx).focus.clone().focus(window, cx);
        } else {
            let editor = self
                .editor
                .get_or_insert_with(|| text::editor(&self.source, "markdown", None, window, cx));
            editor.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }
    fn show_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_rendered = false;
        self.focus_visible(window, cx);
    }
    fn show_rendered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_rendered = true;
        self.focus_visible(window, cx);
    }
}
impl Render for LocalDocument {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let source = !self.show_rendered || self.rendered.is_none();
        if source && self.editor.is_none() {
            self.editor = Some(text::editor(&self.source, "markdown", None, window, cx));
        }
        // The dialog body clips at this row's top, so the row keeps its
        // toggles' ring room there; its sides have the body's own padding.
        let room = appearance::button_ring_room(cx);
        let height = self.height(window);
        div()
            .h(height)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .pt(room)
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .debug_selector(|| "local-document-source-toggle".into())
                            .child(
                                button("local-document-source", "Exact source", "", source)
                                    .toggled(source)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_source(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "local-document-rendered-toggle".into())
                            .child(
                                button("local-document-rendered", "Rendered", "", !source)
                                    .toggled(!source)
                                    .disabled(self.rendered.is_none())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_rendered(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().child(if source {
                crate::editor_find::Editor::new(self.editor.as_ref().unwrap())
                    .readonly(true)
                    .aria_label("Captured local document exact source")
                    .h_full()
                    .into_any_element()
            } else {
                self.rendered.as_ref().unwrap().clone().into_any_element()
            }))
    }
}
fn open_link(destination: &str, window: &mut Window, cx: &mut App) {
    let external = destination.starts_with("https://") || destination.starts_with("http://");
    let destination = destination.to_owned();
    window.open_alert_dialog(cx,move|dialog,window,_| {
        let target=destination.clone();dialog.max_h(appearance::dialog_max_height(window)).title(if external {"Open external link"}else{"Local Markdown link"}).child(destination.clone())
            .child(if external {"This opens your browser."}else{"This destination is local to the captured document. Use Quick Open to inspect repository files; no external application will be opened."})
            .footer(gpui_kit::component::dialog::DialogFooter::new().child(button("cancel-markdown-link","Close","",false).on_click(|_,window,cx|window.close_dialog(cx)))
                .child(button("open-markdown-link","Open in browser","external-link",true).disabled(!external).on_click(move|_,window,cx| {cx.open_url(&target);window.close_dialog(cx);})))
    });
}
impl Render for View {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div()
            .id("markdown-comparison")
            .role(Role::Group)
            .aria_label("Rendered Markdown preview")
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let modifiers = &event.keystroke.modifiers;
                if modifiers.platform || modifiers.control || modifiers.alt { return; }
                let side = this.active_side;
                let current = this.lists[side].logical_scroll_top().item_ix;
                let count = if side == 0 { this.comparison.old.blocks.len() } else { this.comparison.new.blocks.len() };
                let index = match event.keystroke.key.as_str() {
                    "up" => current.saturating_sub(1),
                    "down" => current.saturating_add(1),
                    "pageup" => current.saturating_sub(6),
                    "pagedown" => current.saturating_add(6),
                    "home" => 0,
                    "end" => count.saturating_sub(1),
                    _ => return,
                };
                this.jump(side, index);
                cx.stop_propagation();
                cx.notify();
            }))
            .flex()
            .flex_col()
            .child({
                let sides: Vec<usize> = (0..2).filter(|side| !self.quick || *side == 1).collect();
                // Hoist both side headers into one shared flex row so Before and
                // After share one continuous bottom divider even when one side
                // wraps an extra status chip or longer format label.
                div()
                    .w_full()
                    .flex()
                    .border_b_1()
                    .border_color(rgb(colors.border))
                    .children(sides.into_iter().map(|side| {
                        let document = if side == 0 {
                            &self.comparison.old
                        } else {
                            &self.comparison.new
                        };
                        let label = if side == 0 {
                            "Before"
                        } else if self.quick {
                            "Source"
                        } else {
                            "After"
                        };
                        let kind = document.kind();
                        let mut header = div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .p_2()
                            .child(crate::native_accessibility::text(
                                SharedString::from(format!("markdown-heading-{side}")),
                                format!("{label} · {kind}"),
                            ))
                            .child(button(("markdown-read", side), "Read", "", false)
                                .accessibility_label(format!("Read {label} {kind}. Arrow keys move blocks; Page Up and Page Down move six blocks; Home and End move to the document boundaries."))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.active_side = side;
                                    this.focus.focus(window, cx);
                                    cx.notify();
                                })));
                        for (name, last) in [("Top", false), ("End", true)] {
                            header = header.child(
                                button(
                                    ("markdown-edge", side * 2 + usize::from(last)),
                                    name,
                                    "",
                                    false,
                                )
                                .accessibility_label(format!("{label}: {name}"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let index = if last {
                                        if side == 0 {
                                            this.comparison.old.blocks.len()
                                        } else {
                                            this.comparison.new.blocks.len()
                                        }
                                        .saturating_sub(1)
                                    } else {
                                        0
                                    };
                                    this.jump(side, index);
                                    cx.notify();
                                })),
                            );
                        }
                        if !self.quick && self.linkable() {
                            header = header.child(
                                div()
                                    .debug_selector(move || format!("markdown-link-scroll-{side}"))
                                    .child(
                                        button(
                                            ("markdown-link-scroll", side),
                                            if self.linked {
                                                "Linked blocks"
                                            } else {
                                                "Independent scroll"
                                            },
                                            "",
                                            self.linked,
                                        )
                                        .toggled(self.linked)
                                        .accessibility_label(format!(
                                            "{label}: Link Markdown block scrolling"
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.linked = !this.linked;
                                            if this.linked {
                                                this.jump(
                                                    side,
                                                    this.lists[side].logical_scroll_top().item_ix,
                                                );
                                            }
                                            cx.notify();
                                        })),
                                    ),
                            );
                        }
                        if let Some(notice) = &self.notice {
                            header = header.child(
                                div()
                                    .id(("markdown-notice", side))
                                    .role(Role::Status)
                                    .aria_label(notice.clone())
                                    .polite()
                                    .text_size(appearance::ui_text(11.))
                                    .child(notice.clone()),
                            );
                        }
                        if !document.present {
                            header = header.child("Absent");
                        }
                        div()
                            .flex_1()
                            .min_w_0()
                            .border_r_1()
                            .border_color(rgb(colors.border))
                            .child(header)
                    }))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .children((0..2).filter(|side| !self.quick || *side == 1).map(|side| {
                        let document = if side == 0 {
                            &self.comparison.old
                        } else {
                            &self.comparison.new
                        };
                        let label = if side == 0 {
                            "Before"
                        } else if self.quick {
                            "Source"
                        } else {
                            "After"
                        };
                        let kind = document.kind();
                        let ring = (!self.quick && side == self.active_side)
                            .then(|| {
                                self.ring
                                    .as_ref()
                                    .and_then(|ring| ring.edge(&self.focus, rgb(colors.accent)))
                            })
                            .flatten();
                        let room = self.blocks_room.get()[side];
                        let blocks_ring = room.then_some(ring).flatten();
                        let blocks_room = self.blocks_room.clone();
                        let view = cx.entity().downgrade();
                        let owner = cx.entity().downgrade();
                        let list = gpui_kit::list(self.lists[side].clone(), move |index, _, cx| {
                            owner
                                .update(cx, |this, cx| this.block(side, index, cx))
                                .unwrap_or_else(|_| div().into_any_element())
                        })
                        .size_full();
                        div()
                            .on_children_prepainted(move |children, window, _| {
                                let Some(blocks) = children.first() else {
                                    return;
                                };
                                let mut rooms = blocks_room.get();
                                let has_room = blocks.size.height >= px(2.);
                                if rooms[side] != has_room {
                                    rooms[side] = has_room;
                                    blocks_room.set(rooms);
                                    let view = view.clone();
                                    window.on_next_frame(move |_, cx| {
                                        view.update(cx, |_, cx| cx.notify()).ok();
                                    });
                                }
                            })
                            .id(("markdown-side", side))
                            .role(Role::Document)
                            .aria_label(format!(
                                "{label} {kind}: {}{}",
                                document.name.display(),
                                if document.present {
                                    ""
                                } else {
                                    ". File absent"
                                }
                            ))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .border_r_1()
                            .border_color(rgb(colors.border))
                            .relative()
                            .child(
                                div()
                                    .debug_selector(move || format!("markdown-side-{side}-blocks"))
                                    .flex_1()
                                    .min_h_0()
                                    .relative()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            this.active_side = side;
                                            this.focus.focus(window, cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child(list)
                                    .children(blocks_ring),
                            )
                    })),
            )
            // Quick Open's one side, or a split view whose headers leave the
            // active side's blocks no room: its keyboard ring on the view's own
            // edge, over the whole comparison, so nothing moves.
            .children(
                (self.quick || !self.blocks_room.get()[self.active_side])
                    .then(|| {
                        self.ring
                            .as_ref()
                            .and_then(|ring| ring.edge(&self.focus, rgb(colors.accent)))
                    })
                    .flatten(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// The title keeps its words and the path's end in the room it has, and
    /// a path that fits is left whole.
    #[test]
    fn the_local_document_s_title_elides_only_its_path() {
        let width = |text: &str| px(text.chars().count() as f32 * 7.);
        let path =
            "a-very-long-directory/another-long-directory/yet-another-directory/companion.md";
        let room = px(400.);
        let line = local_document_title_line(path, room, width);
        assert!(line.starts_with(LOCAL_DOCUMENT_TITLE), "{line}");
        assert!(line.ends_with("companion.md"), "{line}");
        assert!(line.contains('…'), "{line}");
        assert!(width(&line) <= room, "{line} fits {room:?}");
        assert_eq!(
            local_document_title_line("docs/a.md", px(900.), width),
            format!("{LOCAL_DOCUMENT_TITLE}docs/a.md"),
        );
    }

    #[gpui::test]
    fn markdown_code_blocks_use_the_code_font(cx: &mut TestAppContext) {
        let font = shaped_code_font(cx, |probe, cx| {
            code_block(0, "a != b -> c", cx)
                .child(probe)
                .into_any_element()
        });
        assert_eq!(font.family, "Desktop Mono");
        assert_eq!(font.features.is_calt_enabled(), Some(false));
        assert!(font.features.tag_value_list().contains(&("liga".into(), 0)));
    }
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
    fn git(path: &std::path::Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(path)
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().into()
    }
    fn image_file(path: &std::path::Path, color: [u8; 4]) {
        image::RgbaImage::from_pixel(3, 2, image::Rgba(color))
            .save(path)
            .unwrap();
    }
    #[test]
    fn historical_assets_use_each_captured_tree_and_mutable_assets_invalidate_content() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path();
        git(path, &["init", "-q", "-b", "main"]);
        git(path, &["config", "user.name", "Markdown Fixture"]);
        git(path, &["config", "user.email", "fixture@example.invalid"]);
        std::fs::create_dir(path.join("docs")).unwrap();
        let source = "# Captured image\n\n![Figure][figure]\n\n[figure]: figure.png\n";
        std::fs::write(path.join("docs/readme.md"), source).unwrap();
        image_file(&path.join("docs/figure.png"), [255, 0, 0, 255]);
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "red"]);
        let before = git(path, &["rev-parse", "HEAD"]);
        image_file(&path.join("docs/figure.png"), [0, 0, 255, 255]);
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "blue"]);
        let after = git(path, &["rev-parse", "HEAD"]);
        image_file(&path.join("docs/figure.png"), [0, 255, 0, 255]);
        let index = std::fs::read(path.join(".git/index")).unwrap();
        let repo = GitRepository::open(path).unwrap();
        let oid = git(path, &["rev-parse", "HEAD:docs/readme.md"]);
        let file = FileChange {
            old_oid: Some(oid.clone()),
            new_oid: Some(oid),
            old_path: Some("docs/readme.md".into()),
            new_path: Some("docs/readme.md".into()),
            old_mode: "100644".into(),
            new_mode: "100644".into(),
            status: gitturtle_core::ChangeStatus::Modified,
        };
        let control = gitturtle_core::HistoryCancellation::default();
        let mut comparison = prepare(source, source, &file, [None; 2], [false; 2], || Ok(()))
            .unwrap()
            .unwrap();
        capture_assets(
            &mut comparison,
            &repo,
            &file,
            &Origins::revisions(Some(before), Some(after)),
            &control,
        )
        .unwrap();
        let pixel = |document: &Document| {
            document.image_identities().next().unwrap().0.unwrap()[..4].to_vec()
        };
        assert_eq!(pixel(&comparison.old), [0, 0, 255, 255]);
        assert_eq!(pixel(&comparison.new), [255, 0, 0, 255]);
        let origins = Origins {
            old: Some(gitturtle_core::PreviewAssetScope::Index),
            new: Some(gitturtle_core::PreviewAssetScope::Worktree),
        };
        let mut first = prepare(source, source, &file, [None; 2], [false; 2], || Ok(()))
            .unwrap()
            .unwrap();
        capture_assets(&mut first, &repo, &file, &origins, &control).unwrap();
        assert_eq!(pixel(&first.new), [0, 255, 0, 255]);
        image_file(&path.join("docs/figure.png"), [255, 255, 0, 255]);
        let mut next = prepare(source, source, &file, [None; 2], [false; 2], || Ok(()))
            .unwrap()
            .unwrap();
        capture_assets(&mut next, &repo, &file, &origins, &control).unwrap();
        assert!(!first.same_source(&next));
        assert_eq!(std::fs::read(path.join(".git/index")).unwrap(), index);
        control.cancel();
        assert!(capture_assets(&mut next, &repo, &file, &origins, &control).is_err());
    }
    /// A raw JPEG 2000 codestream of one 8-bit component sampled every
    /// `sampling` columns and rows that declares `width` × `height` in its
    /// SIZ marker and holds nothing after it.
    fn codestream_declaring(width: u32, height: u32, sampling: (u8, u8)) -> Vec<u8> {
        let mut bytes = vec![0xff, 0x4f, 0xff, 0x51, 0, 41, 0, 0];
        for value in [width, height, 0, 0, width, height, 0, 0] {
            bytes.extend(value.to_be_bytes());
        }
        bytes.extend([0, 1, 7, sampling.0, sampling.1]);
        bytes
    }
    /// QA-93: a document's image is refused before it is decoded once the
    /// size its header declares, at the 1,000-pixel edge images are decoded
    /// to, would take more than is left of the decoded-pixel budget. Four
    /// 1,000 × 1,000 PNGs take 16,000,000 of its 16,777,216 bytes, so a
    /// fifth, and a JPEG 2000 codestream declaring 2,000 × 1,500 (1,000 ×
    /// 750 at that edge, as QA-93's were), each say the budget is spent
    /// without reaching a decoder, while a 10 × 10 PNG after them still fits
    /// and renders. The 32 JPEG 2000 images of QA-93's document were each
    /// decoded, about 8 s, before 28 of them were refused.
    #[test]
    fn images_past_the_pixel_budget_are_refused_before_they_are_decoded() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path();
        git(path, &["init", "-q", "-b", "main"]);
        git(path, &["config", "user.name", "Markdown Fixture"]);
        git(path, &["config", "user.email", "fixture@example.invalid"]);
        std::fs::create_dir(path.join("docs")).unwrap();
        // JPEG 2000's size is read where the confined helper decodes it
        // (Linux): macOS's ImageIO may draw any size up to the grid.
        let helper = cfg!(all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ));
        let mut names = vec!["a.png", "b.png", "c.png", "d.png", "e.png"];
        names.extend(helper.then_some("f.j2k"));
        names.push("g.png");
        let source = names
            .iter()
            .map(|name| format!("![{name}]({name})\n\n"))
            .collect::<String>();
        std::fs::write(path.join("docs/readme.md"), &source).unwrap();
        for (shade, name) in (0_u8..).zip(&names[..5]) {
            image::RgbaImage::from_pixel(1000, 1000, image::Rgba([shade * 40, 0, 0, 255]))
                .save(path.join("docs").join(name))
                .unwrap();
        }
        if helper {
            std::fs::write(
                path.join("docs/f.j2k"),
                codestream_declaring(2000, 1500, (1, 1)),
            )
            .unwrap();
        }
        image::RgbaImage::from_pixel(10, 10, image::Rgba([0, 255, 0, 255]))
            .save(path.join("docs/g.png"))
            .unwrap();
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "figures"]);
        let head = git(path, &["rev-parse", "HEAD"]);
        let oid = git(path, &["rev-parse", "HEAD:docs/readme.md"]);
        let repo = GitRepository::open(path).unwrap();
        let file = FileChange {
            old_oid: None,
            new_oid: Some(oid),
            old_path: None,
            new_path: Some("docs/readme.md".into()),
            old_mode: "000000".into(),
            new_mode: "100644".into(),
            status: gitturtle_core::ChangeStatus::Added,
        };
        let control = gitturtle_core::HistoryCancellation::default();
        let mut comparison = prepare(&source, &source, &file, [None; 2], [false; 2], || Ok(()))
            .unwrap()
            .unwrap();
        DECODED.take();
        capture_assets(
            &mut comparison,
            &repo,
            &file,
            &Origins::revisions(None, Some(head)),
            &control,
        )
        .unwrap();
        assert_eq!(
            comparison
                .new
                .image_identities()
                .map(|(pixels, error)| (pixels.is_some(), error))
                .collect::<Vec<_>>(),
            [
                [(true, None); 4].as_slice(),
                &[(false, Some(OVER_BUDGET))],
                if helper {
                    &[(false, Some(OVER_BUDGET))]
                } else {
                    &[]
                },
                &[(true, None)],
            ]
            .concat()
        );
        let decoded = DECODED.take();
        assert_eq!(
            decoded
                .iter()
                .map(|path| path.rsplit('/').next().unwrap())
                .collect::<Vec<_>>(),
            ["a.png", "b.png", "c.png", "d.png", "g.png"],
            "the images past the budget never reach a decoder"
        );
    }
    /// A header can lie, so the pixels a decode returns are checked against
    /// what is left of the budget too: an image whose header declares 10 ×
    /// 10 but decodes to 1,000 × 1,000 is refused once decoded, as is one
    /// whose header is not read here (an SVG), while a header that declares
    /// more than is left is refused before its decoder runs.
    #[test]
    fn a_lying_header_still_meets_the_decoded_pixel_check() {
        let png = |side| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::RgbaImage::new(side, side)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        let decodes = std::cell::Cell::new(0);
        let large = || {
            decodes.set(decodes.get() + 1);
            Ok(gitturtle_preview::ImagePreview {
                width: 1000,
                height: 1000,
                original_width: 1000,
                original_height: 1000,
                rgba: vec![0; 4_000_000],
                format: "PNG".into(),
            })
        };
        let small = png(10);
        let error = decode_within(1_000_000, &small, large).unwrap_err();
        assert_eq!(error.to_string(), OVER_BUDGET);
        assert_eq!(decodes.get(), 1, "the lying header's image was decoded");
        assert!(decode_within(4_000_000, &small, large).is_ok());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#;
        let error = decode_within(1_000_000, svg, large).unwrap_err();
        assert_eq!(error.to_string(), OVER_BUDGET);
        assert_eq!(decodes.get(), 3);
        let error = decode_within(1_000_000, &png(1000), large).unwrap_err();
        assert_eq!(error.to_string(), OVER_BUDGET);
        assert_eq!(
            decodes.get(),
            3,
            "a declared size past the budget is not decoded"
        );
    }
    /// The size read before decoding is never more than the decode: a JPEG
    /// 2000 codestream of 4,000 × 1,000 whose one component samples every
    /// fourth row decodes on Linux to 4,000 × 250, 1,000 × 63 at the edge
    /// (252,000 bytes), which fits the 300,000 left, so it is decoded. Read
    /// at its default size, 4,000 × 1,000 (1,000,000 bytes at the edge), it
    /// was refused undecoded with room for its decode. Where no header
    /// bounds the decode (JPEG 2000 on macOS) it is decoded and checked.
    #[test]
    fn a_subsampled_image_is_budgeted_at_the_size_it_decodes_to() {
        let decodes = std::cell::Cell::new(0);
        let decoded = decode_within(300_000, &codestream_declaring(4000, 1000, (1, 4)), || {
            decodes.set(decodes.get() + 1);
            Ok(gitturtle_preview::ImagePreview {
                width: 1000,
                height: 63,
                original_width: 4000,
                original_height: 250,
                rgba: vec![0; 252_000],
                format: "JPEG 2000 / J2K codestream".into(),
            })
        });
        assert!(decoded.is_ok(), "{:#}", decoded.unwrap_err());
        assert_eq!(decodes.get(), 1, "the image is decoded");
    }
    /// Requirement 17: once one of a document's AVIF or JPEG 2000 images
    /// runs past its helper's deadline, the document's later ones start no
    /// helper and each says why in the image's place, while a PNG after them
    /// still renders. Three confined images start exactly one helper.
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    fn a_documents_confined_images_stop_at_the_first_that_times_out() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path();
        git(path, &["init", "-q", "-b", "main"]);
        git(path, &["config", "user.name", "Markdown Fixture"]);
        git(path, &["config", "user.email", "fixture@example.invalid"]);
        std::fs::create_dir(path.join("docs")).unwrap();
        let source = "# Figures\n\n![one](one.avif)\n\n![two](two.jp2)\n\n![three](three.avif)\n\n![four](four.png)\n";
        std::fs::write(path.join("docs/readme.md"), source).unwrap();
        let avif = include_bytes!("../../preview/tests/fixtures/half-red-blue.avif").as_slice();
        let jp2 = include_bytes!("../../preview/tests/fixtures/half-red-blue.jp2").as_slice();
        // Each image its own bytes, and so its own helper, each of which
        // writes its pid and sleeps past a 200 ms deadline.
        let pids = tempfile::tempdir().unwrap();
        for (name, base) in [("one.avif", avif), ("two.jp2", jp2), ("three.avif", avif)] {
            let bytes = [base, name.as_bytes()].concat();
            std::fs::write(path.join("docs").join(name), &bytes).unwrap();
            let script = format!(
                "PATH=/usr/bin:/bin; printf %s $$ > '{}'; exec sleep 30",
                pids.path().join(name).display()
            );
            gitturtle_helper::image_helper::named::name(
                &bytes,
                gitturtle_helper::pdf_helper::HelperCommand::new(
                    "/bin/sh",
                    ["-c", script.as_str()],
                ),
                std::time::Duration::from_millis(200),
            );
        }
        image_file(&path.join("docs/four.png"), [0, 255, 0, 255]);
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "figures"]);
        let head = git(path, &["rev-parse", "HEAD"]);
        let oid = git(path, &["rev-parse", "HEAD:docs/readme.md"]);
        let repo = GitRepository::open(path).unwrap();
        let file = FileChange {
            old_oid: None,
            new_oid: Some(oid),
            old_path: None,
            new_path: Some("docs/readme.md".into()),
            old_mode: "000000".into(),
            new_mode: "100644".into(),
            status: gitturtle_core::ChangeStatus::Added,
        };
        let control = gitturtle_core::HistoryCancellation::default();
        let mut comparison = prepare(source, source, &file, [None; 2], [false; 2], || Ok(()))
            .unwrap()
            .unwrap();
        capture_assets(
            &mut comparison,
            &repo,
            &file,
            &Origins::revisions(None, Some(head)),
            &control,
        )
        .unwrap();
        let images: Vec<_> = comparison.new.image_identities().collect();
        let stopped = gitturtle_helper::image_helper::AFTER_EARLIER_IMAGES;
        assert_eq!(
            images
                .iter()
                .map(|(pixels, error)| (pixels.is_some(), *error))
                .collect::<Vec<_>>(),
            [
                (
                    false,
                    Some("The image took longer than 10 seconds to decode and was stopped.")
                ),
                (false, Some(stopped)),
                (false, Some(stopped)),
                (true, None),
            ]
        );
        let started: Vec<_> = ["one.avif", "two.jp2", "three.avif"]
            .into_iter()
            .filter(|name| pids.path().join(name).exists())
            .collect();
        assert_eq!(started, ["one.avif"], "exactly one helper started");
    }
    /// A document's images pass the document's own check: closing or
    /// replacing it (its cancellation, set here from another thread) while
    /// an AVIF decodes kills and reaps that image's helper at once rather
    /// than at its deadline, and the capture fails with the check's error.
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    fn closing_a_document_kills_the_helper_of_the_image_it_decodes() {
        use crate::worker::helper_image_tests::{BLOCKS, PROMPTLY, pid_in, reaped_within};
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path();
        git(path, &["init", "-q", "-b", "main"]);
        git(path, &["config", "user.name", "Markdown Fixture"]);
        git(path, &["config", "user.email", "fixture@example.invalid"]);
        std::fs::create_dir(path.join("docs")).unwrap();
        let source = "# Figure\n\n![slow](slow.avif)\n";
        std::fs::write(path.join("docs/readme.md"), source).unwrap();
        let avif = include_bytes!("../../preview/tests/fixtures/half-red-blue.avif").as_slice();
        let bytes = [avif, b"closing a document"].concat();
        std::fs::write(path.join("docs/slow.avif"), &bytes).unwrap();
        // A helper that writes its pid and never answers, with a deadline
        // ten times the time the test allows its reap.
        let pids = tempfile::tempdir().unwrap();
        let started = pids.path().join("slow");
        let script = format!(
            "PATH=/usr/bin:/bin; printf %s $$ > '{}'; {BLOCKS}",
            started.display()
        );
        gitturtle_helper::image_helper::named::name(
            &bytes,
            gitturtle_helper::pdf_helper::HelperCommand::new("/bin/sh", ["-c", script.as_str()]),
            PROMPTLY * 10,
        );
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "figure"]);
        let head = git(path, &["rev-parse", "HEAD"]);
        let oid = git(path, &["rev-parse", "HEAD:docs/readme.md"]);
        let repo = GitRepository::open(path).unwrap();
        let file = FileChange {
            old_oid: None,
            new_oid: Some(oid),
            old_path: None,
            new_path: Some("docs/readme.md".into()),
            old_mode: "000000".into(),
            new_mode: "100644".into(),
            status: gitturtle_core::ChangeStatus::Added,
        };
        let control = gitturtle_core::HistoryCancellation::default();
        let mut comparison = prepare(source, source, &file, [None; 2], [false; 2], || Ok(()))
            .unwrap()
            .unwrap();
        let origins = Origins::revisions(None, Some(head));
        std::thread::scope(|scope| {
            let capture =
                scope.spawn(|| capture_assets(&mut comparison, &repo, &file, &origins, &control));
            let helper = pid_in(&started);
            control.cancel();
            assert!(
                reaped_within(helper, std::time::Instant::now()),
                "closing the document kills and reaps its image's helper"
            );
            let error = capture.join().unwrap().unwrap_err();
            assert_eq!(error.to_string(), "Markdown local-image capture cancelled");
        });
    }
    fn markdown_change(old: bool, new: bool) -> FileChange {
        FileChange {
            old_path: old.then(|| "README.md".into()),
            new_path: new.then(|| "README.md".into()),
            old_oid: None,
            new_oid: None,
            status: gitturtle_core::ChangeStatus::Modified,
            old_mode: "100644".into(),
            new_mode: "100644".into(),
        }
    }
    fn lfs_pointer() -> String {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12\n",
            "a".repeat(64)
        )
    }
    /// The pointer side's words and exact text, drawn in that order.
    fn literal_parts(document: &Document) -> (&str, &str) {
        let [
            Block {
                kind: Kind::Notice(words),
                ..
            },
            Block {
                kind: Kind::Code(language, text),
                ..
            },
        ] = document.blocks.as_slice()
        else {
            panic!("a literal side is its words and its text");
        };
        assert_eq!(language, "Git LFS pointer");
        (words, text)
    }
    /// Only the side that is a Git LFS pointer stays literal: the regular
    /// side still renders, and the pointer side shows its exact text under
    /// the words saying why, what is wrong with it where it failed. With no
    /// regular side left to render there is no Rendered view, as before.
    #[test]
    fn a_pointer_side_stays_literal_and_only_that_side() {
        const MISSING: &str = "This side's Git LFS object is not in the local store, and no \
                               download was attempted; its stored text is below.";
        let pointer = lfs_pointer();
        let regular = "# Regular side\n";
        let both = markdown_change(true, true);
        let prepared = |old: &str, new: &str, file: &FileChange, failed| {
            prepare(old, new, file, failed, [false; 2], || Ok(())).unwrap()
        };
        for (name, old, new, literal_side) in [
            ("the new side a pointer", regular, pointer.as_str(), 1),
            ("the old side a pointer", pointer.as_str(), regular, 0),
        ] {
            let comparison = prepared(old, new, &both, [None; 2]).expect(name);
            let [regular_side, literal] = if literal_side == 1 {
                [&comparison.old, &comparison.new]
            } else {
                [&comparison.new, &comparison.old]
            };
            assert!(
                regular_side
                    .blocks
                    .iter()
                    .any(|block| matches!(block.kind, Kind::Prose(_))),
                "{name}: the regular side renders"
            );
            assert!(regular_side.literal.is_none(), "{name}");
            assert_eq!(literal.literal.as_deref(), Some(MISSING), "{name}");
            assert_eq!(
                literal_parts(literal),
                (MISSING, pointer.as_str()),
                "{name}"
            );
            assert_eq!(literal.source.as_ref(), pointer.as_str(), "{name}");
        }
        // A side that failed says what is wrong with it.
        let comparison = prepared(
            regular,
            &pointer,
            &both,
            [None, Some(gitturtle_core::LfsObjectFailure::Corrupt)],
        )
        .unwrap();
        assert_eq!(
            literal_parts(&comparison.new).0,
            "The local copy of this Git LFS object is damaged; its stored text is below."
        );
        // Stored as a pointer on both sides: none while either is still a
        // pointer in the text shown, and with both resolved it renders.
        let stored_both = |old: &str, new: &str| {
            prepare(old, new, &both, [None; 2], [true; 2], || Ok(())).unwrap()
        };
        assert!(stored_both(regular, &pointer).is_none());
        assert!(stored_both(&pointer, regular).is_none());
        assert!(stored_both(regular, regular).is_some());
        // Nothing regular to render keeps today's source tabs alone.
        assert!(prepared(&pointer, &pointer, &both, [None; 2]).is_none());
        assert!(prepared("", &pointer, &markdown_change(false, true), [None; 2]).is_none());
        // A stored link is still refused whole, whichever side it is.
        let mut link = both.clone();
        link.old_mode = "120000".into();
        assert!(prepared(regular, regular, &link, [None; 2]).is_none());
    }
    /// Markdown's Diagrams view shares the document's sides, so a literal
    /// pointer side stays one there too: it says why, captures nothing for
    /// another application and still offers its exact text, while the
    /// regular side draws.
    #[test]
    fn a_literal_pointer_side_stays_literal_in_diagrams() {
        let pointer = lfs_pointer();
        let regular = "# Title\n\n```mermaid\nflowchart LR\n  A --> B\n```\n";
        let comparison = prepare(
            regular,
            &pointer,
            &markdown_change(true, true),
            [None; 2],
            [false; 2],
            || Ok(()),
        )
        .unwrap()
        .unwrap();
        let diagrams = comparison.diagrams().expect("the regular side draws");
        assert_eq!(diagrams.old.pages.len(), 1);
        assert!(diagrams.old.pages[0].render.is_some());
        let literal = &diagrams.new;
        assert_eq!(literal.literal, Some(rich_preview::Literal::LfsPointer));
        assert_eq!(literal.metadata.format, "Git LFS pointer");
        assert_eq!(
            literal.metadata.details,
            [
                "This side's Git LFS object is not in the local store, and no download was \
              attempted; its stored text is below."
            ]
        );
        assert!(literal.captured.is_none());
        assert_eq!(literal.metadata.source.as_deref(), Some(pointer.as_str()));
        assert!(literal.pages.is_empty());
    }
    /// A pointer side is headed and named for what it is, where its heading
    /// and its accessible name once called it Markdown. The regular side
    /// beside it still is.
    #[gpui::test]
    fn a_pointer_side_is_named_for_what_it_is(cx: &mut TestAppContext) {
        use crate::native_accessibility::written;
        crate::views::tests::init_app(cx);
        let comparison = Arc::new(
            prepare(
                "# Regular side\n",
                &lfs_pointer(),
                &markdown_change(true, true),
                [None; 2],
                [false; 2],
                || Ok(()),
            )
            .unwrap()
            .unwrap(),
        );
        assert_eq!(comparison.old.kind(), "Markdown");
        assert_eq!(comparison.new.kind(), "Git LFS pointer");
        written::forget();
        let (_, cx) = cx.add_window_view(|_, cx| View::new(comparison, false, cx));
        crate::tags::tests::draw(cx);
        for (id, heading) in [
            ("markdown-heading-0", "Before · Markdown"),
            ("markdown-heading-1", "After · Git LFS pointer"),
        ] {
            assert_eq!(
                written::get(id).map(|line| line.node.value().map(str::to_owned)),
                Some(Some(heading.to_owned())),
            );
        }
    }
    /// A pointer's stored text is the whole file, not a block at a line of
    /// it, so its caption and accessible value carry no source line, as a
    /// rendered side's code block still does.
    #[test]
    fn a_pointer_sides_text_has_no_source_line() {
        let pointer = lfs_pointer();
        let comparison = prepare(
            "# Regular side\n",
            &pointer,
            &markdown_change(true, true),
            [None; 2],
            [false; 2],
            || Ok(()),
        )
        .unwrap()
        .unwrap();
        let literal = &comparison.new;
        assert_eq!(
            literal.code_caption("Git LFS pointer", 1),
            "Git LFS pointer"
        );
        assert_eq!(
            literal.code_value("Git LFS pointer", 1, &pointer),
            format!("Git LFS pointer.\n{pointer}")
        );
        let regular = &comparison.old;
        assert_eq!(regular.code_caption("rust", 3), "rust · line 3");
        assert_eq!(
            regular.code_value("rust", 3, "fn a() {}"),
            "rust code, source line 3.\nfn a() {}"
        );
    }
    /// Linked blocks ties the two sides' lists together, and a pointer's
    /// side has nothing to tie to: beside one the control is gone and a
    /// jump on one side leaves the other where it is, even if the two were
    /// linked before.
    #[gpui::test]
    fn linked_blocks_is_offered_only_between_two_rendered_sides(cx: &mut TestAppContext) {
        crate::views::tests::init_app(cx);
        let document = "# One\n\nTwo\n\nThree\n\nFour\n";
        let file = markdown_change(true, true);
        let open = |new: &str| {
            Arc::new(
                prepare(document, new, &file, [None; 2], [false; 2], || Ok(()))
                    .unwrap()
                    .unwrap(),
            )
        };
        let (regular, literal) = (open(document), open(&lfs_pointer()));
        let (view, regular_cx) = cx.add_window_view(|_, cx| View::new(regular, false, cx));
        crate::tags::tests::draw(regular_cx);
        assert!(
            regular_cx.debug_bounds("markdown-link-scroll-0").is_some(),
            "two rendered sides can be linked"
        );
        let linked_top = |view: &Entity<View>, cx: &mut VisualTestContext| {
            // Read as the jump asks, before a layout clamps a short list.
            view.update_in(cx, |view, _, _| {
                view.linked = true;
                view.jump(0, 2);
                view.lists[1].logical_scroll_top().item_ix
            })
        };
        assert_eq!(
            linked_top(&view, regular_cx),
            2,
            "linked sides move together"
        );
        // The wheel's own path, as a restored bookmark can reach it.
        let wheeled_top = |view: &Entity<View>, cx: &mut VisualTestContext| {
            view.update_in(cx, |view, _, cx| {
                view.linked = true;
                for (list, item_ix) in view.lists.iter().zip([2, 0]) {
                    list.scroll_to(ListOffset {
                        item_ix,
                        offset_in_item: px(0.),
                    });
                }
                view.follow_scroll(0, cx);
                view.lists[1].logical_scroll_top().item_ix
            })
        };
        assert_eq!(wheeled_top(&view, regular_cx), 2, "the wheel moves both");
        let (view, literal_cx) = cx.add_window_view(|_, cx| View::new(literal, false, cx));
        crate::tags::tests::draw(literal_cx);
        assert!(
            literal_cx.debug_bounds("markdown-link-scroll-0").is_none(),
            "nothing to link beside a pointer"
        );
        assert_eq!(
            linked_top(&view, literal_cx),
            0,
            "a pointer's side stays where it is"
        );
        assert_eq!(
            wheeled_top(&view, literal_cx),
            0,
            "the wheel leaves a pointer's side where it is"
        );
    }
    /// Rendered draws both sides of a mixed file: the regular side's blocks
    /// and the pointer's words and literal text, each row laid out inside
    /// the window and each side named for what it is, at the default size
    /// and at 18 pt in a 461 × 490 window.
    #[gpui::test]
    fn a_mixed_markdown_file_draws_the_regular_side_and_the_literal_pointer(
        cx: &mut TestAppContext,
    ) {
        use crate::native_accessibility::written;
        crate::views::tests::init_app(cx);
        let comparison = Arc::new(
            prepare(
                "# Regular side\n\nBody text.\n",
                &lfs_pointer(),
                &markdown_change(true, true),
                [None; 2],
                [false; 2],
                || Ok(()),
            )
            .unwrap()
            .unwrap(),
        );
        let (_, cx) = cx.add_window_view(|_, cx| View::new(comparison, false, cx));
        for (text, room) in [(13, None), (18, Some((461., 490.)))] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            if let Some((width, height)) = room {
                cx.simulate_resize(size(px(width), px(height)));
            }
            written::forget();
            crate::tags::tests::draw(cx);
            let window = cx.update(|window, _| window.viewport_size());
            for selector in [
                "markdown-before-block-0",
                "markdown-before-block-1",
                "markdown-after-block-0",
                "markdown-after-block-1",
            ] {
                let bounds = cx
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{text} pt: {selector} is drawn"));
                assert!(
                    bounds.size.height > px(0.),
                    "{text} pt: {selector}: {bounds:?}"
                );
                assert!(
                    bounds.right() <= window.width + px(1.),
                    "{text} pt: {selector} ends inside the window: {bounds:?}"
                );
            }
            for (id, heading) in [
                ("markdown-heading-0", "Before · Markdown"),
                ("markdown-heading-1", "After · Git LFS pointer"),
            ] {
                assert_eq!(
                    written::get(id).map(|line| line.node.value().map(str::to_owned)),
                    Some(Some(heading.to_owned())),
                    "{text} pt"
                );
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }
    /// A blank Mermaid fence in a Markdown preview is no diagram: no page
    /// and no error page, where a fence with no text once parsed as an empty
    /// diagram and drew a render error. With nothing else in the document to
    /// draw, Diagrams has nothing for it either.
    #[test]
    fn a_blank_mermaid_fence_draws_no_page_and_no_error_page() {
        let prepared = |source: &str, present: bool| {
            prepare_document(source, std::path::Path::new("README.md"), present, &|| {
                Ok(())
            })
            .unwrap()
        };
        for (name, source) in [
            ("an empty fence", "```mermaid\n```\n"),
            ("a fence of blank lines", "```mermaid\n\n\n```\n"),
            ("a fence of spaces and tabs", "```mermaid\n \t\n```\n"),
        ] {
            let document = prepared(source, true);
            assert!(
                !document
                    .blocks
                    .iter()
                    .any(|block| matches!(block.kind, Kind::Diagram(_) | Kind::Notice(_))),
                "{name} draws no page, no error page and no notice"
            );
            let comparison = Comparison {
                old: Arc::new(prepared("", false)),
                new: Arc::new(document),
            };
            assert!(
                comparison.diagrams().is_none(),
                "{name} leaves Diagrams nothing to show"
            );
        }
    }
    /// A blank fence draws nothing, so it leaves all four diagram slots to
    /// the fences that draw, and the fifth real fence is where the notice
    /// lands. A fence that fails to render still takes its slot, so the
    /// bound on diagram work holds.
    #[test]
    fn only_a_fence_that_draws_uses_a_diagram_slot() {
        let fence = |source: &str| format!("```mermaid\n{source}```\n\n");
        let prepared = |source: &str| {
            prepare_document(source, std::path::Path::new("README.md"), true, &|| Ok(())).unwrap()
        };
        // The lines of a document's diagram pages, those of its pages that
        // draw an error, and those of its notices.
        let read = |document: &Document| {
            let (mut pages, mut failed, mut notices) = (Vec::new(), Vec::new(), Vec::new());
            for block in &document.blocks {
                match &block.kind {
                    Kind::Diagram(page) => {
                        pages.push(block.line);
                        if page.error.is_some() {
                            failed.push(block.line);
                        }
                    }
                    Kind::Notice(_) => notices.push(block.line),
                    _ => {}
                }
            }
            (pages, failed, notices)
        };
        let real = fence("flowchart LR\n  A --> B\n");
        let (pages, failed, notices) =
            read(&prepared(&format!("{}{}", fence("\n"), real.repeat(5))));
        assert_eq!(
            pages,
            [5, 10, 15, 20],
            "after a blank fence, the first four real fences draw"
        );
        assert!(failed.is_empty(), "the real fences render");
        assert_eq!(notices, [25], "the fifth real fence shows the notice");
        let (pages, failed, notices) =
            read(&prepared(&format!("{}{}", real.repeat(4), fence("\n"))));
        assert_eq!(pages, [1, 6, 11, 16], "the four real fences draw");
        assert!(failed.is_empty(), "the real fences render");
        assert!(
            notices.is_empty(),
            "a blank fence past the last slot shows no notice"
        );
        let broken = fence("not a diagram\n");
        let (pages, failed, notices) = read(&prepared(&format!("{}{real}", broken.repeat(4))));
        assert_eq!(
            pages,
            [1, 5, 9, 13],
            "four broken fences each draw their error"
        );
        assert_eq!(failed, pages, "and each reads as a render error");
        assert_eq!(notices, [17], "a render error still takes its slot");
    }
    #[test]
    fn gfm_structure_preserves_text_and_never_executes_html() {
        let source = "# Heading\n\nA **bold** and *italic* paragraph.\n\n- [x] Task\n\n| Name | Value |\n| --- | --- |\n| one | two |\n\n<script>alert(1)</script>";
        let document =
            prepare_document(source, std::path::Path::new("README.md"), true, &|| Ok(())).unwrap();
        assert!(document.blocks.iter().any(|b| b.heading == 1));
        assert!(document.blocks.iter().any(|b|matches!(&b.kind,Kind::Prose(p) if p.text.contains("bold") && p.spans.iter().any(|(_,s)|s.strong))));
        assert!(
            document
                .blocks
                .iter()
                .any(|b| matches!(&b.kind,Kind::Table(cells,false) if cells==&["one","two"]))
        );
        assert!(
            document
                .blocks
                .iter()
                .any(|b| matches!(&b.kind,Kind::Code(_,literal) if literal.contains("<script>")))
        );
    }
    #[test]
    fn bounded_documents_keep_unavailable_assets_explicit() {
        let source = "![remote](https://example.invalid/image.png)\n\n![escape](../../outside.png)";
        let document = prepare_document(
            source,
            std::path::Path::new("docs/README.md"),
            true,
            &|| Ok(()),
        )
        .unwrap();
        assert_eq!(
            document
                .blocks
                .iter()
                .filter(|b| matches!(&b.kind, Kind::Image { page: None, .. }))
                .count(),
            2
        );
        let document = prepare_document(
            &"a".repeat(MAX_SOURCE + 1),
            std::path::Path::new("large.md"),
            true,
            &|| Ok(()),
        )
        .unwrap();
        assert!(matches!(&document.blocks[0].kind, Kind::Notice(_)));
        assert!(
            prepare_document(
                "# test",
                std::path::Path::new("x.md"),
                true,
                &|| anyhow::bail!("cancelled")
            )
            .is_err()
        );
    }
}
