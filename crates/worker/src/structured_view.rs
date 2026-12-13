//! Bounded tabular (CSV/TSV) and structured (JSON/TOML/YAML) preview models.

use gitturtle_core::FileChange;
use gitturtle_preview::{
    structured::{self, StructuredFormat},
    tabular::{self, TabularPreview},
};
use gitturtle_preview_ui::rich_preview;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct TabularComparison {
    pub old: Option<TabularPreview>,
    pub new: Option<TabularPreview>,
}

impl TabularComparison {
    pub fn prepare(old: &str, new: &str, file: &FileChange) -> Option<Self> {
        if [file.old_mode.as_str(), file.new_mode.as_str()].contains(&"120000") {
            return None;
        }
        let old_name = file.old_path.as_deref().unwrap_or_else(|| file.path());
        let new_name = file.new_path.as_deref().unwrap_or_else(|| file.path());
        let old_table = (file.old_path.is_some()
            && rich_preview::Literal::of(&file.old_mode, old).is_none())
        .then(|| tabular::parse_tabular(old, old_name))
        .flatten();
        let new_table = (file.new_path.is_some()
            && rich_preview::Literal::of(&file.new_mode, new).is_none())
        .then(|| tabular::parse_tabular(new, new_name))
        .flatten();
        if old_table.is_none() && new_table.is_none() {
            return None;
        }
        Some(Self {
            old: old_table,
            new: new_table,
        })
    }

    pub fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.old.as_ref().map_or(0, TabularPreview::retained_bytes)
            + self.new.as_ref().map_or(0, TabularPreview::retained_bytes)
    }
}

#[derive(Debug, Clone)]
pub struct StructuredComparison {
    pub format: StructuredFormat,
    pub old: Option<Result<String, String>>,
    pub new: Option<Result<String, String>>,
}

impl StructuredComparison {
    pub fn prepare(old: &str, new: &str, file: &FileChange) -> Option<Self> {
        if [file.old_mode.as_str(), file.new_mode.as_str()].contains(&"120000") {
            return None;
        }
        let old_name = file.old_path.as_deref().unwrap_or_else(|| file.path());
        let new_name = file.new_path.as_deref().unwrap_or_else(|| file.path());
        let format = structured::structured_format(new_name)
            .or_else(|| structured::structured_format(old_name))?;
        let side = |source: &str, name: &Path, present: bool, mode: &str| {
            if !present || rich_preview::Literal::of(mode, source).is_some() {
                return None;
            }
            structured::pretty_print(source, name).map(|res| res.map(|p| p.formatted))
        };
        let old_fmt = side(old, old_name, file.old_path.is_some(), &file.old_mode);
        let new_fmt = side(new, new_name, file.new_path.is_some(), &file.new_mode);
        if old_fmt.is_none() && new_fmt.is_none() {
            return None;
        }
        Some(Self {
            format,
            old: old_fmt,
            new: new_fmt,
        })
    }

    pub fn display_text(&self) -> Result<&str, &str> {
        match (&self.new, &self.old) {
            (Some(Ok(text)), _) => Ok(text.as_str()),
            (Some(Err(err)), _) => Err(err.as_str()),
            (None, Some(Ok(text))) => Ok(text.as_str()),
            (None, Some(Err(err))) => Err(err.as_str()),
            (None, None) => Err("No structured content available."),
        }
    }

    pub fn retained_bytes(&self) -> usize {
        let side = |s: &Option<Result<String, String>>| match s {
            Some(Ok(text)) | Some(Err(text)) => text.capacity(),
            None => 0,
        };
        std::mem::size_of::<Self>() + side(&self.old) + side(&self.new)
    }
}
