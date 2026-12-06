//! Values read from the code at a located site: the target of a relative jump, call or
//! rip-relative operand, or an immediate or displacement such as a structure field offset.
//!
//! Positions are counted from the site. A capture must lie inside the bytes the locate method
//! checked, so its meaning is fixed by the surrounding code.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::error::{Error, Result};
use crate::pe::PeImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureType {
    Rel32,
    U8,
    U16,
    U32,
    I8,
    I16,
    I32,
}

impl CaptureType {
    fn parse(name: &str) -> Result<Self> {
        match name {
            "rel32" => Ok(Self::Rel32),
            "u8" => Ok(Self::U8),
            "u16" => Ok(Self::U16),
            "u32" => Ok(Self::U32),
            "i8" => Ok(Self::I8),
            "i16" => Ok(Self::I16),
            "i32" => Ok(Self::I32),
            other => Err(Error::definition(format!(
                "capture type must be rel32, u8, u16, u32, i8, i16 or i32, got {other:?}"
            ))),
        }
    }

    pub fn size(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::U16 | Self::I16 => 2,
            Self::Rel32 | Self::U32 | Self::I32 => 4,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawCaptureSpec {
    pub offset: i64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub end: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct CaptureSpec {
    pub name: String,
    pub offset: usize,
    pub kind: CaptureType,
    pub end: usize,
}

pub type Captures = BTreeMap<String, i64>;

pub fn parse_capture_specs(
    raw: &BTreeMap<String, RawCaptureSpec>,
    checked_length: usize,
) -> Result<Vec<CaptureSpec>> {
    let mut specs = Vec::with_capacity(raw.len());
    for (name, spec) in raw {
        if !valid_name(name) {
            return Err(Error::definition(format!(
                "capture name {name:?} must be lower case letters, digits and \"_\", starting with a letter"
            )));
        }
        if spec.offset < 0 {
            return Err(Error::definition(format!(
                "capture {name:?}: offset must not be negative"
            )));
        }
        let kind = CaptureType::parse(&spec.kind)?;
        let offset = spec.offset as usize;
        let size = kind.size();
        if offset + size > checked_length {
            return Err(Error::definition(format!(
                "capture {name:?}: bytes {offset}..{} are outside the {checked_length} checked bytes",
                offset + size
            )));
        }
        if spec.end.is_some() && kind != CaptureType::Rel32 {
            return Err(Error::definition(format!(
                "capture {name:?}: \"end\" applies to rel32 only"
            )));
        }
        let end = match spec.end {
            None => offset + size,
            Some(end) if end < 0 => {
                return Err(Error::definition(format!(
                    "capture {name:?}: end must not be negative"
                )))
            }
            Some(end) => end as usize,
        };
        if end < offset + size {
            return Err(Error::definition(format!(
                "capture {name:?}: the instruction cannot end before its displacement"
            )));
        }
        specs.push(CaptureSpec {
            name: name.clone(),
            offset,
            kind,
            end,
        });
    }
    Ok(specs)
}

pub fn capture_names(specs: &[CaptureSpec]) -> BTreeSet<String> {
    specs.iter().map(|spec| spec.name.clone()).collect()
}

pub fn read_captures(image: &PeImage<'_>, site: u32, specs: &[CaptureSpec]) -> Result<Captures> {
    let mut values = Captures::new();
    for spec in specs {
        values.insert(spec.name.clone(), read_capture(image, site, spec)?);
    }
    Ok(values)
}

fn read_capture(image: &PeImage<'_>, site: u32, spec: &CaptureSpec) -> Result<i64> {
    let start = site as u64 + spec.offset as u64;
    if start > u32::MAX as u64 {
        return Err(Error::format(format!(
            "capture {:?} points past the address space",
            spec.name
        )));
    }
    let bytes = image.read(start as u32, spec.kind.size())?;
    Ok(match spec.kind {
        CaptureType::Rel32 => {
            let displacement = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            site as i64 + spec.end as i64 + displacement as i64
        }
        CaptureType::U8 => bytes[0] as i64,
        CaptureType::U16 => u16::from_le_bytes([bytes[0], bytes[1]]) as i64,
        CaptureType::U32 => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64,
        CaptureType::I8 => i8::from_le_bytes([bytes[0]]) as i64,
        CaptureType::I16 => i16::from_le_bytes([bytes[0], bytes[1]]) as i64,
        CaptureType::I32 => i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64,
    })
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(byte) if byte.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}
