//! GUI script patch definitions as stored on disk, one folder per change under
//! `patches/gui/<domain>/<name>/`:
//!
//! - `patch.jsonc`: id, title, features, and the variants; comments explain the change.
//! - `<name>.nut`: the edit fragments a variant names (stock text to find, text to put there).
//!
//! A variant is the change written for one game build: the target script and its edits. Most
//! patches have one; when an update changes the stock text, a variant with its own fragment
//! files is added, and exactly one variant must apply (the same rule as exe patches).
//!
//! Fragment files hold the exact script text followed by one terminating newline, which is not
//! part of the fragment. Line endings are normalised to `\n` here; applying matches regardless
//! of the script's line endings (stock scripts mix `\r\n` and `\n`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{PatcherError, Result};

const PATCH_FILE: &str = "patch.jsonc";

#[derive(Debug, Clone)]
pub struct GuiScriptEdit {
    /// Stock text that must occur exactly once in the target script, with `\n` line endings.
    pub find: String,
    /// Text written in its place, with `\n` line endings.
    pub replace: String,
}

#[derive(Debug, Clone)]
pub struct GuiScriptVariant {
    /// The game version this variant was written against; names the variant.
    pub written_for: String,
    /// Script path inside gui.vromfs.bin.
    pub file: String,
    pub edits: Vec<GuiScriptEdit>,
}

#[derive(Debug, Clone)]
pub struct GuiScriptPatch {
    pub id: String,
    pub title: String,
    pub features: Vec<String>,
    pub variants: Vec<GuiScriptVariant>,
    pub directory: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPatch {
    id: String,
    title: String,
    #[serde(default)]
    features: Vec<String>,
    variants: Vec<RawVariant>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVariant {
    written_for: String,
    file: String,
    edits: Vec<RawEdit>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEdit {
    find: String,
    replace: String,
}

/// Every definition under `root`, sorted by id.
pub fn load_gui_patches(root: &Path) -> Result<Vec<GuiScriptPatch>> {
    let mut directories = Vec::new();
    find_definition_directories(root, &mut directories)?;
    directories.sort();

    let mut patches = Vec::with_capacity(directories.len());
    for directory in directories {
        patches.push(read_definition(&directory)?);
    }
    reject_duplicate_ids(&patches)?;
    patches.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(patches)
}

fn find_definition_directories(root: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    let entries = fs::read_dir(root).map_err(|error| {
        PatcherError::definition(format!(
            "cannot read the GUI patch folder {}: {error}",
            root.display()
        ))
    })?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.join(PATCH_FILE).is_file() {
            found.push(path);
        } else {
            find_definition_directories(&path, found)?;
        }
    }
    Ok(())
}

fn read_definition(directory: &Path) -> Result<GuiScriptPatch> {
    let path = directory.join(PATCH_FILE);
    let text = fs::read_to_string(&path).map_err(|error| {
        PatcherError::definition(format!("cannot read {}: {error}", path.display()))
    })?;
    let stripped = wt_jsonc::strip_comments(&text);
    let raw: RawPatch = serde_json::from_str(&stripped)
        .map_err(|error| PatcherError::definition(format!("{}: {error}", path.display())))?;

    if raw.id.trim().is_empty() {
        return Err(PatcherError::definition(format!(
            "{}: id must not be empty",
            path.display()
        )));
    }
    if raw.title.trim().is_empty() {
        return Err(PatcherError::definition(format!(
            "{}: title must not be empty",
            path.display()
        )));
    }
    if raw.variants.is_empty() {
        return Err(PatcherError::definition(format!(
            "{}: variants must not be empty",
            path.display()
        )));
    }

    let mut variants = Vec::with_capacity(raw.variants.len());
    let mut written_for: BTreeSet<String> = BTreeSet::new();
    for variant in raw.variants {
        let where_ = format!("{} variant {}", path.display(), variant.written_for);
        if !written_for.insert(variant.written_for.clone()) {
            return Err(PatcherError::definition(format!(
                "{}: two variants are written for {}",
                path.display(),
                variant.written_for
            )));
        }
        if variant.file.trim().is_empty() {
            return Err(PatcherError::definition(format!(
                "{where_}: file must not be empty"
            )));
        }
        if variant.edits.is_empty() {
            return Err(PatcherError::definition(format!(
                "{where_}: edits must not be empty"
            )));
        }
        let mut edits = Vec::with_capacity(variant.edits.len());
        for (index, edit) in variant.edits.iter().enumerate() {
            let label = format!("{where_}: edits[{index}]");
            let find = read_fragment(directory, &edit.find)
                .map_err(|error| PatcherError::definition(format!("{label}: {error}")))?;
            if find.is_empty() {
                return Err(PatcherError::definition(format!("{label}: find is empty")));
            }
            let replace = read_fragment(directory, &edit.replace)
                .map_err(|error| PatcherError::definition(format!("{label}: {error}")))?;
            edits.push(GuiScriptEdit { find, replace });
        }
        variants.push(GuiScriptVariant {
            written_for: variant.written_for,
            file: variant.file,
            edits,
        });
    }

    Ok(GuiScriptPatch {
        id: raw.id,
        title: raw.title,
        features: raw.features,
        variants,
        directory: directory.to_path_buf(),
    })
}

/// Fragment text with `\n` line endings and the file's terminating newline removed.
pub fn read_fragment(directory: &Path, name: &str) -> Result<String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
    {
        return Err(PatcherError::definition(format!(
            "fragment {name:?} must be a file name in the patch folder, not a path"
        )));
    }
    let path = directory.join(name);
    let bytes = fs::read(&path).map_err(|error| {
        PatcherError::definition(format!("cannot read {}: {error}", path.display()))
    })?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let normalized = text.replace("\r\n", "\n");
    Ok(normalized
        .strip_suffix('\n')
        .unwrap_or(&normalized)
        .to_string())
}

fn reject_duplicate_ids(patches: &[GuiScriptPatch]) -> Result<()> {
    let mut seen: std::collections::BTreeMap<&str, &Path> = std::collections::BTreeMap::new();
    for patch in patches {
        if let Some(previous) = seen.insert(&patch.id, &patch.directory) {
            return Err(PatcherError::definition(format!(
                "two GUI patches use id {:?}: {} and {}",
                patch.id,
                previous.display(),
                patch.directory.display()
            )));
        }
    }
    Ok(())
}
