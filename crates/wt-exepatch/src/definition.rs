//! Exe patch definitions as stored on disk, one directory per change under
//! `patches/exe/<domain>/<name>/patch.jsonc`:
//!
//! ```text
//! id, title, features, requires   what the patch is
//! variants                        ways to make it, each written for one game build:
//!                                 where it goes ("locate") and what to write ("edit")
//! ```
//!
//! The engine tries every variant of a patch and requires that exactly one applies. Which game
//! builds a variant was checked on is recorded in `patches/versions/`, not here.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::captures::{capture_names, parse_capture_specs, RawCaptureSpec};
use crate::error::{Error, Result};
use crate::fixups::{parse_fixup_specs, FixupSpec, RawFixupSpec};
use crate::locate::{default_section, LocateContext, Method, SiteSpec};
use crate::pattern::BytePattern;

const PATCH_FILE: &str = "patch.jsonc";

#[derive(Debug, Clone)]
pub struct PatchEdit {
    /// Distance from the located site to the first byte written.
    pub offset: i64,
    /// The bytes to write; holes are filled by `fixups`.
    pub payload: BytePattern,
    pub fixups: Vec<FixupSpec>,
    /// The bytes that must be there; wildcards accept any byte.
    pub expect_original: BytePattern,
}

#[derive(Debug, Clone)]
pub struct PatchVariant {
    /// The game version this variant was written against; names the variant.
    pub written_for: String,
    pub locate: SiteSpec,
    pub edit: PatchEdit,
}

#[derive(Debug, Clone)]
pub struct PatchDefinition {
    pub id: String,
    pub title: String,
    pub features: Vec<String>,
    pub requires: Vec<String>,
    pub variants: Vec<PatchVariant>,
    pub directory: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPatch {
    id: String,
    title: String,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    requires: Vec<String>,
    variants: Vec<RawVariant>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVariant {
    written_for: String,
    locate: RawSite,
    edit: RawEdit,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSite {
    method: String,
    #[serde(default)]
    captures: BTreeMap<String, RawCaptureSpec>,
    #[serde(default)]
    section: Option<String>,
    #[serde(default)]
    pattern: Option<String>,
    #[serde(default)]
    string: Option<String>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    lea_at: Option<i64>,
    #[serde(default, rename = "in")]
    within: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEdit {
    #[serde(default)]
    offset: i64,
    #[serde(default)]
    #[allow(dead_code)]
    asm: Option<serde_json::Value>,
    #[serde(default)]
    #[allow(dead_code)]
    data: Option<serde_json::Value>,
    bytes: String,
    expect_original: String,
    #[serde(default)]
    fixups: Vec<RawFixupSpec>,
}

/// Every definition under `root`, sorted by id.
pub fn load_patches(root: &Path) -> Result<Vec<PatchDefinition>> {
    let mut directories = Vec::new();
    find_definition_directories(root, &mut directories)?;
    directories.sort();

    let mut definitions = Vec::with_capacity(directories.len());
    for directory in directories {
        definitions.push(read_definition(&directory)?);
    }
    reject_duplicate_ids(&definitions)?;
    reject_unknown_requirements(&definitions)?;
    definitions.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(definitions)
}

fn find_definition_directories(root: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    let entries = fs::read_dir(root).map_err(|error| {
        Error::definition(format!(
            "cannot read the patch folder {}: {error}",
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

fn read_definition(directory: &Path) -> Result<PatchDefinition> {
    let path = directory.join(PATCH_FILE);
    let text = fs::read_to_string(&path)
        .map_err(|error| Error::definition(format!("cannot read {}: {error}", path.display())))?;
    let stripped = wt_jsonc::strip_comments(&text);
    let raw: RawPatch = serde_json::from_str(&stripped)
        .map_err(|error| Error::definition(format!("{}: {error}", path.display())))?;

    if raw.id.trim().is_empty() {
        return Err(Error::definition(format!(
            "{}: id must not be empty",
            path.display()
        )));
    }
    if raw.title.trim().is_empty() {
        return Err(Error::definition(format!(
            "{}: title must not be empty",
            path.display()
        )));
    }
    if raw.variants.is_empty() {
        return Err(Error::definition(format!(
            "{}: variants must not be empty",
            path.display()
        )));
    }

    let mut variants = Vec::with_capacity(raw.variants.len());
    let mut written_for: BTreeSet<String> = BTreeSet::new();
    for variant in raw.variants {
        let where_ = format!("{} variant {}", path.display(), variant.written_for);
        if !written_for.insert(variant.written_for.clone()) {
            return Err(Error::definition(format!(
                "{}: two variants are written for {}",
                path.display(),
                variant.written_for
            )));
        }
        let locate = read_site(&variant.locate, &where_)?;
        let edit = read_edit(&variant.edit, &locate, &where_)?;
        variants.push(PatchVariant {
            written_for: variant.written_for,
            locate,
            edit,
        });
    }

    Ok(PatchDefinition {
        id: raw.id,
        title: raw.title,
        features: raw.features,
        requires: raw.requires,
        variants,
        directory: directory.to_path_buf(),
    })
}

/// Parse a `locate` site specification from a JSON value, for definitions outside the patch
/// folders (the native network-hook modules use the same locate format).
pub fn parse_site_spec(value: &serde_json::Value, where_: &str) -> Result<SiteSpec> {
    let raw: RawSite = serde_json::from_value(value.clone())
        .map_err(|error| Error::definition(format!("{where_}: {error}")))?;
    read_site(&raw, where_)
}

fn read_site(raw: &RawSite, where_: &str) -> Result<SiteSpec> {
    let method = match raw.method.as_str() {
        "signature" => Method::Signature,
        "string_ref" => Method::StringRef,
        "within" => Method::Within,
        other => {
            return Err(Error::definition(format!(
                "{where_}: unknown locate method {other:?}; known: signature, string_ref, within"
            )))
        }
    };

    let mut section = default_section(method).to_string();
    let mut pattern = None;
    let mut string = None;
    let mut target_function = false;
    let mut lea_at = 0u32;
    let mut within = None;
    let checked_length;

    match method {
        Method::Signature => {
            reject_keys(
                where_,
                &[
                    ("string", raw.string.is_some()),
                    ("target", raw.target.is_some()),
                    ("lea_at", raw.lea_at.is_some()),
                    ("in", raw.within.is_some()),
                ],
            )?;
            let text = raw
                .pattern
                .as_deref()
                .ok_or_else(|| Error::definition(format!("{where_}: signature needs a pattern")))?;
            let parsed = BytePattern::parse(text)
                .map_err(|error| Error::definition(format!("{where_}: {error}")))?;
            checked_length = parsed.len();
            pattern = Some(parsed);
            if let Some(name) = &raw.section {
                section = name.clone();
            }
        }
        Method::StringRef => {
            reject_keys(where_, &[("in", raw.within.is_some())])?;
            let text = raw
                .string
                .as_deref()
                .ok_or_else(|| Error::definition(format!("{where_}: string_ref needs a string")))?;
            if text.is_empty() {
                return Err(Error::definition(format!(
                    "{where_}: string_ref needs a non-empty string"
                )));
            }
            string = Some(text.to_string());
            if let Some(name) = &raw.section {
                section = name.clone();
            }
            target_function = match raw.target.as_deref() {
                None | Some("reference") => false,
                Some("function") => true,
                Some(other) => {
                    return Err(Error::definition(format!(
                        "{where_}: string_ref target must be reference or function, got {other:?}"
                    )))
                }
            };
            match raw.pattern.as_deref() {
                None => {
                    if raw.lea_at.is_some() {
                        return Err(Error::definition(format!(
                            "{where_}: string_ref lea_at needs a pattern"
                        )));
                    }
                    checked_length = if target_function { 0 } else { 7 };
                }
                Some(text) => {
                    if target_function {
                        return Err(Error::definition(format!(
                            "{where_}: string_ref with a pattern locates the pattern, so target must be reference"
                        )));
                    }
                    let parsed = BytePattern::parse(text)
                        .map_err(|error| Error::definition(format!("{where_}: {error}")))?;
                    let position = raw.lea_at.unwrap_or(0);
                    if position < 0 || (position as usize) + 7 > parsed.len() {
                        return Err(Error::definition(format!(
                            "{where_}: lea_at must be the position of a 7-byte lea inside the pattern"
                        )));
                    }
                    lea_at = position as u32;
                    checked_length = parsed.len();
                    pattern = Some(parsed);
                }
            }
        }
        Method::Within => {
            reject_keys(
                where_,
                &[
                    ("section", raw.section.is_some()),
                    ("string", raw.string.is_some()),
                    ("target", raw.target.is_some()),
                    ("lea_at", raw.lea_at.is_some()),
                ],
            )?;
            within = Some(
                raw.within
                    .clone()
                    .ok_or_else(|| Error::definition(format!("{where_}: within needs \"in\"")))?,
            );
            let text = raw
                .pattern
                .as_deref()
                .ok_or_else(|| Error::definition(format!("{where_}: within needs a pattern")))?;
            let parsed = BytePattern::parse(text)
                .map_err(|error| Error::definition(format!("{where_}: {error}")))?;
            checked_length = parsed.len();
            pattern = Some(parsed);
        }
    }

    let captures = parse_capture_specs(&raw.captures, checked_length)
        .map_err(|error| Error::definition(format!("{where_}: {error}")))?;

    Ok(SiteSpec {
        method,
        section,
        pattern,
        string,
        target_function,
        lea_at,
        within,
        captures,
        checked_length,
    })
}

fn read_edit(raw: &RawEdit, site: &SiteSpec, where_: &str) -> Result<PatchEdit> {
    let payload = BytePattern::parse(&raw.bytes)
        .map_err(|error| Error::definition(format!("{where_}: bytes: {error}")))?;
    let expect_original = BytePattern::parse(&raw.expect_original)
        .map_err(|error| Error::definition(format!("{where_}: expect_original: {error}")))?;
    if payload.len() != expect_original.len() {
        return Err(Error::definition(format!(
            "{where_}: bytes is {} bytes but expect_original is {}",
            payload.len(),
            expect_original.len()
        )));
    }
    let names = capture_names(&site.captures);
    let fixups = parse_fixup_specs(&raw.fixups, &payload, &names, where_)?;
    Ok(PatchEdit {
        offset: raw.offset,
        payload,
        fixups,
        expect_original,
    })
}

/// Reject keys that belong to another locate method, so a typo does not silently change the
/// search.
fn reject_keys(where_: &str, keys: &[(&str, bool)]) -> Result<()> {
    for (name, present) in keys {
        if *present {
            return Err(Error::definition(format!(
                "{where_}: {name:?} does not apply to this locate method"
            )));
        }
    }
    Ok(())
}

fn reject_duplicate_ids(definitions: &[PatchDefinition]) -> Result<()> {
    let mut seen: BTreeMap<&str, &Path> = BTreeMap::new();
    for definition in definitions {
        if let Some(previous) = seen.insert(&definition.id, &definition.directory) {
            return Err(Error::definition(format!(
                "two definitions use id {:?}: {} and {}",
                definition.id,
                previous.display(),
                definition.directory.display()
            )));
        }
    }
    Ok(())
}

fn reject_unknown_requirements(definitions: &[PatchDefinition]) -> Result<()> {
    let known: BTreeSet<&str> = definitions.iter().map(|item| item.id.as_str()).collect();
    for definition in definitions {
        let unknown: Vec<&str> = definition
            .requires
            .iter()
            .map(String::as_str)
            .filter(|id| !known.contains(id))
            .collect();
        if !unknown.is_empty() {
            return Err(Error::definition(format!(
                "{} requires unknown patch(es): {}",
                definition.id,
                unknown.join(", ")
            )));
        }
    }
    Ok(())
}

/// Sites of `definitions` located once, for `within` sites that refer to another one.
pub fn locate_named_sites(
    image: &crate::pe::PeImage<'_>,
    definitions: &[PatchDefinition],
) -> Result<LocateContext> {
    let mut context = LocateContext::default();
    for definition in definitions {
        for variant in &definition.variants {
            if let Ok(site) = variant.locate.find(image, &context) {
                context
                    .sites
                    .entry(definition.id.clone())
                    .or_insert(site.rva);
            }
        }
    }
    Ok(context)
}
