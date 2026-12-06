//! Filling the holes (`??`) in the bytes an edit writes. A fixup computes the value from a
//! capture at the site, so an edit that jumps to existing code names that code instead of
//! storing a distance that changes between game builds.
//!
//! Every hole must be filled by exactly one fixup, and a fixup may only write into holes.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::captures::Captures;
use crate::error::{Error, Result};
use crate::pattern::BytePattern;

const REL32_SIZE: usize = 4;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawFixupSpec {
    pub at: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub target: String,
    #[serde(default)]
    pub end: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct FixupSpec {
    /// Position of the hole in the written bytes.
    pub at: usize,
    /// Name of the capture whose value is written.
    pub target: String,
    /// Where the written instruction ends; defaults to right after the displacement.
    pub end: usize,
}

pub fn parse_fixup_specs(
    raw: &[RawFixupSpec],
    payload: &BytePattern,
    capture_names: &BTreeSet<String>,
    where_: &str,
) -> Result<Vec<FixupSpec>> {
    let mut fixups = Vec::with_capacity(raw.len());
    for (index, spec) in raw.iter().enumerate() {
        let at_where = format!("{where_} fixups[{index}]");
        if spec.kind != "rel32" {
            return Err(Error::definition(format!(
                "{at_where}: \"type\" must be rel32"
            )));
        }
        if !capture_names.contains(&spec.target) {
            return Err(Error::definition(format!(
                "{at_where}: no capture named {:?} in this variant",
                spec.target
            )));
        }
        if spec.at < 0 {
            return Err(Error::definition(format!(
                "{at_where}: \"at\" must not be negative"
            )));
        }
        let at = spec.at as usize;
        if at + REL32_SIZE > payload.len() {
            return Err(Error::definition(format!(
                "{at_where}: the displacement runs past the end of \"bytes\""
            )));
        }
        let end = match spec.end {
            None => at + REL32_SIZE,
            Some(end) if end < 0 => {
                return Err(Error::definition(format!(
                    "{at_where}: \"end\" must not be negative"
                )))
            }
            Some(end) => end as usize,
        };
        if end < at + REL32_SIZE {
            return Err(Error::definition(format!(
                "{at_where}: \"end\" must be after the displacement"
            )));
        }
        fixups.push(FixupSpec {
            at,
            target: spec.target.clone(),
            end,
        });
    }
    require_holes_filled_once(payload, &fixups, where_)?;
    Ok(fixups)
}

fn require_holes_filled_once(
    payload: &BytePattern,
    fixups: &[FixupSpec],
    where_: &str,
) -> Result<()> {
    let mut filled = vec![0u8; payload.len()];
    for fixup in fixups {
        for index in fixup.at..fixup.at + REL32_SIZE {
            if index >= filled.len() || payload.fixed[index] {
                return Err(Error::definition(format!(
                    "{where_}: a fixup at {} writes over fixed bytes or past the end",
                    fixup.at
                )));
            }
            filled[index] += 1;
        }
    }
    if let Some(index) = filled
        .iter()
        .zip(&payload.fixed)
        .position(|(count, is_fixed)| !*is_fixed && *count != 1)
    {
        return Err(Error::definition(format!(
            "{where_}: byte {index} of \"bytes\" is a hole that no fixup fills"
        )));
    }
    Ok(())
}

/// The bytes to write at `rva`, with every hole filled from `captures`.
pub fn resolve_payload(
    payload: &BytePattern,
    fixups: &[FixupSpec],
    rva: u32,
    captures: &Captures,
) -> Result<Vec<u8>> {
    let mut bytes = payload.bytes.clone();
    for fixup in fixups {
        let target = *captures.get(&fixup.target).ok_or_else(|| {
            Error::definition(format!(
                "fixup at {}: the capture {:?} is missing",
                fixup.at, fixup.target
            ))
        })?;
        let displacement = target - (rva as i64 + fixup.end as i64);
        if !(i32::MIN as i64..=i32::MAX as i64).contains(&displacement) {
            return Err(Error::definition(format!(
                "fixup at {}: target 0x{target:x} is out of rel32 range",
                fixup.at
            )));
        }
        bytes[fixup.at..fixup.at + REL32_SIZE]
            .copy_from_slice(&(displacement as i32).to_le_bytes());
    }
    Ok(bytes)
}
