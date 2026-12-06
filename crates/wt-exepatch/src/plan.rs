//! Work out every write first; nothing is written here.
//!
//! Per patch: choose the variant that fits (`variants`); for it, find the site, require exactly
//! one match, check the bytes there against the expected original, and fill the holes of the
//! bytes to write from the site's captures. A patch failing any of these gets a reason instead
//! of a write, and so does every patch that depends on it, so a game update yields a list of
//! unavailable patches and the features they cover rather than a broken executable.

use std::collections::{BTreeMap, BTreeSet};

use crate::definition::{PatchDefinition, PatchVariant};
use crate::error::{Error, Result};
use crate::fixups::resolve_payload;
use crate::locate::LocateContext;
use crate::pattern::format_bytes;
use crate::pe::PeImage;
use crate::variants::{choose_variant, Variant};

#[derive(Debug, Clone)]
pub struct PlannedWrite {
    pub patch_id: String,
    /// `written_for` of the variant that applies.
    pub variant: String,
    pub rva: u32,
    pub file_offset: usize,
    pub payload: Vec<u8>,
    /// The bytes found at the site when planning; writing requires they are still there.
    pub original: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PatchFailure {
    pub patch_id: String,
    pub features: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct PatchPlan {
    pub writes: Vec<PlannedWrite>,
    pub failures: Vec<PatchFailure>,
}

struct VariantWrite {
    rva: u32,
    file_offset: usize,
    payload: Vec<u8>,
    original: Vec<u8>,
}

pub fn plan_patches(image: &PeImage<'_>, definitions: &[PatchDefinition]) -> Result<PatchPlan> {
    let planned = plan_each(image, definitions);
    let mut failed: BTreeMap<String, String> = planned
        .iter()
        .filter_map(|(id, outcome)| match outcome {
            Outcome::Failed(reason) => Some((id.clone(), reason.clone())),
            Outcome::Planned(_) => None,
        })
        .collect();

    propagate_failures(definitions, &mut failed);

    let mut writes = Vec::new();
    for definition in definitions {
        if failed.contains_key(&definition.id) {
            continue;
        }
        if let Some(Outcome::Planned(write)) = planned.get(&definition.id) {
            writes.push(PlannedWrite {
                patch_id: definition.id.clone(),
                variant: write.variant.clone(),
                rva: write.write.rva,
                file_offset: write.write.file_offset,
                payload: write.write.payload.clone(),
                original: write.write.original.clone(),
            });
        }
    }
    reject_overlaps(&writes)?;

    let failures = definitions
        .iter()
        .filter_map(|definition| {
            failed.get(&definition.id).map(|reason| PatchFailure {
                patch_id: definition.id.clone(),
                features: definition.features.clone(),
                reason: reason.clone(),
            })
        })
        .collect();

    Ok(PatchPlan { writes, failures })
}

enum Outcome {
    Planned(PlannedVariant),
    Failed(String),
}

struct PlannedVariant {
    variant: String,
    write: VariantWrite,
}

/// Plan every definition, keyed by id. Definitions are already sorted by id.
fn plan_each(image: &PeImage<'_>, definitions: &[PatchDefinition]) -> BTreeMap<String, Outcome> {
    let context = LocateContext::default();
    definitions
        .iter()
        .map(|definition| {
            let outcome = match choose_variant(&definition.variants, |variant| {
                plan_variant(image, variant, &context)
            }) {
                Ok(chosen) => Outcome::Planned(PlannedVariant {
                    variant: chosen.variant.written_for.clone(),
                    write: chosen.value,
                }),
                Err(error) => Outcome::Failed(error.to_string()),
            };
            (definition.id.clone(), outcome)
        })
        .collect()
}

fn plan_variant(
    image: &PeImage<'_>,
    variant: &PatchVariant,
    context: &LocateContext,
) -> Result<VariantWrite> {
    let site = variant.locate.find(image, context)?;
    let edit = &variant.edit;

    let rva = site.rva as i64 + edit.offset;
    if !(0..=u32::MAX as i64).contains(&rva) {
        return Err(Error::format(format!(
            "the site at 0x{:x} plus offset {} is outside the address space",
            site.rva, edit.offset
        )));
    }
    let rva = rva as u32;

    let original = image.read(rva, edit.expect_original.len())?.to_vec();
    if !edit.expect_original.matches_at(&original, 0) {
        return Err(Error::verify(format!(
            "bytes at 0x{rva:x} are {}, expected {} (different game build, or already patched)",
            format_bytes(&original),
            edit.expect_original.format()
        )));
    }

    let payload = resolve_payload(&edit.payload, &edit.fixups, rva, &site.captures)?;
    Ok(VariantWrite {
        rva,
        file_offset: image.file_offset(rva)?,
        payload,
        original,
    })
}

/// A patch whose prerequisite is unavailable cannot be applied either.
fn propagate_failures(definitions: &[PatchDefinition], failed: &mut BTreeMap<String, String>) {
    loop {
        let mut changed = false;
        for definition in definitions {
            if failed.contains_key(&definition.id) {
                continue;
            }
            let blocking: Vec<&str> = definition
                .requires
                .iter()
                .map(String::as_str)
                .filter(|id| failed.contains_key(*id))
                .collect();
            if !blocking.is_empty() {
                failed.insert(
                    definition.id.clone(),
                    format!("depends on unavailable patch(es): {}", blocking.join(", ")),
                );
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn reject_overlaps(writes: &[PlannedWrite]) -> Result<()> {
    let mut sorted: Vec<&PlannedWrite> = writes.iter().collect();
    sorted.sort_by_key(|write| write.file_offset);
    for pair in sorted.windows(2) {
        let earlier = pair[0];
        let later = pair[1];
        if later.file_offset < earlier.file_offset + earlier.payload.len() {
            return Err(Error::definition(format!(
                "{} and {} write overlapping bytes at 0x{:x} and 0x{:x}",
                earlier.patch_id, later.patch_id, earlier.rva, later.rva
            )));
        }
    }
    Ok(())
}

impl Variant for PatchVariant {
    fn written_for(&self) -> &str {
        &self.written_for
    }
}

pub fn describe_plan(plan: &PatchPlan) -> String {
    let mut lines = vec![format!(
        "{} patch(es) ready, {} unavailable",
        plan.writes.len(),
        plan.failures.len()
    )];
    for write in &plan.writes {
        lines.push(format!(
            "  ready   {} at 0x{:x} (variant {})",
            write.patch_id, write.rva, write.variant
        ));
    }
    for failure in &plan.failures {
        lines.push(format!(
            "  FAILED  {}: {}",
            failure.patch_id, failure.reason
        ));
    }
    let features: BTreeSet<&str> = plan
        .failures
        .iter()
        .flat_map(|failure| failure.features.iter().map(String::as_str))
        .collect();
    if !plan.failures.is_empty() {
        let joined = if features.is_empty() {
            "none recorded".to_string()
        } else {
            features.into_iter().collect::<Vec<_>>().join(", ")
        };
        lines.push(format!("  features affected: {joined}"));
    }
    lines.join("\n")
}
