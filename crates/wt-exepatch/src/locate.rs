//! Ways to find a site in the executable. Each method returns every RVA it matched; it never
//! picks a winner among several matches, the caller requires exactly one.
//!
//! - `signature`: a byte pattern with wildcards in a section
//! - `string_ref`: the code that loads the address of a given string
//! - `within`: a byte pattern inside the function of an already located site

use std::collections::HashMap;

use crate::captures::{read_captures, CaptureSpec, Captures};
use crate::error::{Error, Result};
use crate::pattern::{find_all, BytePattern};
use crate::pe::PeImage;

const DEFAULT_SIGNATURE_SECTION: &str = ".text";
const DEFAULT_STRING_SECTION: &str = ".rdata";
const LEA_SIZE: u32 = 7;
const HIT_LIMIT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Signature,
    StringRef,
    Within,
}

/// Sites located before this one, by name, for methods that search relative to them.
#[derive(Debug, Default)]
pub struct LocateContext {
    pub sites: HashMap<String, u32>,
}

#[derive(Debug, Clone)]
pub struct SiteSpec {
    pub method: Method,
    pub section: String,
    pub pattern: Option<BytePattern>,
    pub string: Option<String>,
    pub target_function: bool,
    pub lea_at: u32,
    pub within: Option<String>,
    pub captures: Vec<CaptureSpec>,
    /// Number of bytes from the site that the method checked; captures lie inside them.
    pub checked_length: usize,
}

#[derive(Debug)]
pub struct FoundSite {
    pub rva: u32,
    pub captures: Captures,
}

impl SiteSpec {
    /// The single place the spec matches, with its captures; anything else is an error.
    pub fn find(&self, image: &PeImage<'_>, context: &LocateContext) -> Result<FoundSite> {
        let hits = self.locate(image, context)?;
        if hits.is_empty() {
            return Err(Error::locate(
                "site not found: this game build differs from the verified ones, or the executable is already patched",
            ));
        }
        if hits.len() > 1 {
            return Err(Error::locate(format!(
                "site found in {} places, so it is ambiguous: {}",
                hits.len(),
                hits.iter()
                    .map(|rva| format!("0x{rva:x}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        let rva = hits[0];
        Ok(FoundSite {
            rva,
            captures: read_captures(image, rva, &self.captures)?,
        })
    }

    pub fn locate(&self, image: &PeImage<'_>, context: &LocateContext) -> Result<Vec<u32>> {
        match self.method {
            Method::Signature => self.locate_signature(image),
            Method::StringRef => self.locate_string_reference(image),
            Method::Within => self.locate_within(image, context),
        }
    }

    fn locate_signature(&self, image: &PeImage<'_>) -> Result<Vec<u32>> {
        let pattern = self
            .pattern
            .as_ref()
            .ok_or_else(|| Error::definition("a signature site needs a pattern"))?;
        let data = image.section_bytes(&self.section)?;
        let base = image.section(&self.section)?.rva;
        let (anchor_at, anchor) = pattern.longest_fixed_run()?;

        let mut hits = Vec::new();
        for found in find_all(data, anchor) {
            if found < anchor_at {
                continue;
            }
            let start = found - anchor_at;
            if pattern.matches_at(data, start) {
                hits.push(base + start as u32);
                if hits.len() >= HIT_LIMIT {
                    break;
                }
            }
        }
        Ok(hits)
    }

    fn locate_string_reference(&self, image: &PeImage<'_>) -> Result<Vec<u32>> {
        let text = self
            .string
            .as_ref()
            .ok_or_else(|| Error::definition("a string_ref site needs a string"))?;
        let data = image.section_bytes(&self.section)?;
        let base = image.section(&self.section)?.rva;

        let mut needle = text.as_bytes().to_vec();
        needle.push(0);
        let addresses: Vec<u32> = find_all(data, &needle)
            .into_iter()
            .map(|at| base + at as u32)
            .collect();

        let lea_index = image.lea_index()?;
        let mut references: Vec<u32> = Vec::new();
        for address in addresses {
            if let Some(list) = lea_index.get(&address) {
                references.extend(list);
            }
        }
        references.sort_unstable();
        references.dedup();

        if let Some(pattern) = &self.pattern {
            let mut starts = Vec::new();
            for reference in references {
                if reference < self.lea_at {
                    continue;
                }
                let start = reference - self.lea_at;
                if let Ok(bytes) = image.read(start, pattern.len()) {
                    if pattern.matches_at(bytes, 0) {
                        starts.push(start);
                    }
                }
            }
            return Ok(starts);
        }

        if self.target_function {
            let mut starts = Vec::new();
            for reference in references {
                match image.function_containing(reference)? {
                    Some(range) => starts.push(range.begin),
                    None => {
                        return Err(Error::locate(format!(
                            "string_ref {text:?}: the reference at 0x{reference:x} is in no known function"
                        )))
                    }
                }
            }
            starts.sort_unstable();
            starts.dedup();
            return Ok(starts);
        }
        Ok(references)
    }

    fn locate_within(&self, image: &PeImage<'_>, context: &LocateContext) -> Result<Vec<u32>> {
        let name = self.within.as_ref().ok_or_else(|| {
            Error::definition("a within site needs the name of a located site in \"in\"")
        })?;
        let anchor = context.sites.get(name).ok_or_else(|| {
            Error::locate(format!(
                "site {name:?} that this one is searched in is unavailable"
            ))
        })?;
        let range = image.function_containing(*anchor)?.ok_or_else(|| {
            Error::locate(format!(
                "site {name:?} at 0x{anchor:x} is in no known function"
            ))
        })?;
        let pattern = self
            .pattern
            .as_ref()
            .ok_or_else(|| Error::definition("a within site needs a pattern"))?;
        let code = image.read(range.begin, (range.end - range.begin) as usize)?;
        if code.len() < pattern.len() {
            return Ok(Vec::new());
        }
        let mut hits = Vec::new();
        for at in 0..=code.len() - pattern.len() {
            if pattern.matches_at(code, at) {
                hits.push(range.begin + at as u32);
            }
        }
        Ok(hits)
    }
}

pub fn default_section(method: Method) -> &'static str {
    match method {
        Method::Signature => DEFAULT_SIGNATURE_SECTION,
        Method::StringRef => DEFAULT_STRING_SECTION,
        Method::Within => "",
    }
}

pub const LEA_BYTES: u32 = LEA_SIZE;
