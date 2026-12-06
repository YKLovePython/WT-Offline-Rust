//! Read-only view of a PE32+ executable: its sections, the RVA/file-offset mapping, the function
//! ranges of its exception directory, and a cache of rip-relative `lea` instructions.
//!
//! Only what locating and writing patches needs. Every read is bounds checked; a malformed file
//! returns an error instead of panicking.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::error::{Error, Result};

const SECTION_HEADER_SIZE: usize = 40;
const PE32_PLUS_MAGIC: u16 = 0x20b;
/// Offset of the data directories in a PE32+ optional header.
const DATA_DIRECTORIES: usize = 112;
const EXCEPTION_DIRECTORY: usize = 3;
const RUNTIME_FUNCTION_SIZE: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub rva: u32,
    pub virtual_size: u32,
    pub raw_offset: u32,
    pub raw_size: u32,
}

/// A function, or one part of a function, from the exception directory: `[begin, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionRange {
    pub begin: u32,
    pub end: u32,
}

pub struct PeImage<'a> {
    data: &'a [u8],
    sections: Vec<Section>,
    functions: OnceLock<Vec<FunctionRange>>,
    lea_index: OnceLock<HashMap<u32, Vec<u32>>>,
}

impl<'a> PeImage<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self> {
        let sections = read_sections(data)?;
        Ok(Self {
            data,
            sections,
            functions: OnceLock::new(),
            lea_index: OnceLock::new(),
        })
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn section(&self, name: &str) -> Result<&Section> {
        self.sections
            .iter()
            .find(|section| section.name == name)
            .ok_or_else(|| Error::format(format!("the executable has no {name} section")))
    }

    /// The bytes of a section that are present in the file.
    pub fn section_bytes(&self, name: &str) -> Result<&'a [u8]> {
        let section = self.section(name)?;
        let start = section.raw_offset as usize;
        let length = section.virtual_size.min(section.raw_size) as usize;
        let end = start
            .checked_add(length)
            .ok_or_else(|| Error::format("the section size overflows"))?;
        if end > self.data.len() {
            return Err(Error::format(format!(
                "the {name} section runs past the end of the file"
            )));
        }
        Ok(&self.data[start..end])
    }

    /// The file offset that holds the byte at `rva`.
    pub fn file_offset(&self, rva: u32) -> Result<usize> {
        let section = self
            .sections
            .iter()
            .find(|section| {
                let start = section.rva as u64;
                let end = start + section.virtual_size.max(section.raw_size) as u64;
                (rva as u64) >= start && (rva as u64) < end
            })
            .ok_or_else(|| Error::format(format!("RVA 0x{rva:x} is outside every section")))?;
        let within = rva - section.rva;
        if within >= section.raw_size {
            return Err(Error::format(format!("RVA 0x{rva:x} has no file bytes")));
        }
        let offset = section.raw_offset as usize + within as usize;
        if offset >= self.data.len() {
            return Err(Error::format(format!(
                "RVA 0x{rva:x} points past the end of the file"
            )));
        }
        Ok(offset)
    }

    pub fn read(&self, rva: u32, size: usize) -> Result<&'a [u8]> {
        let offset = self.file_offset(rva)?;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| Error::format("the read size overflows"))?;
        if end > self.data.len() {
            return Err(Error::format(format!(
                "reading {size} bytes at RVA 0x{rva:x} runs past the end of the file"
            )));
        }
        Ok(&self.data[offset..end])
    }

    /// The function range containing `rva`, or `None` when the exception directory has none.
    pub fn function_containing(&self, rva: u32) -> Result<Option<FunctionRange>> {
        let functions = self.functions()?;
        let mut low = 0usize;
        let mut high = functions.len();
        while low < high {
            let middle = (low + high) / 2;
            let range = functions[middle];
            if rva < range.begin {
                high = middle;
            } else if rva >= range.end {
                low = middle + 1;
            } else {
                return Ok(Some(range));
            }
        }
        Ok(None)
    }

    pub fn functions(&self) -> Result<&[FunctionRange]> {
        if let Some(functions) = self.functions.get() {
            return Ok(functions);
        }
        let parsed = self.parse_functions()?;
        let _ = self.functions.set(parsed);
        Ok(self.functions.get().expect("just set"))
    }

    fn parse_functions(&self) -> Result<Vec<FunctionRange>> {
        let pe_offset = pe_offset(self.data)?;
        let optional_header = pe_offset + 24;
        if read_u16(self.data, optional_header)? != PE32_PLUS_MAGIC {
            return Err(Error::format("the executable is not PE32+"));
        }
        let directory = optional_header + DATA_DIRECTORIES + EXCEPTION_DIRECTORY * 8;
        let rva = read_u32(self.data, directory)?;
        let size = read_u32(self.data, directory + 4)? as usize;
        if rva == 0 || size == 0 {
            return Ok(Vec::new());
        }
        let table = self.read(rva, size)?;
        let mut functions = Vec::with_capacity(size / RUNTIME_FUNCTION_SIZE);
        let mut at = 0usize;
        while at + RUNTIME_FUNCTION_SIZE <= size {
            functions.push(FunctionRange {
                begin: read_u32(table, at)?,
                end: read_u32(table, at + 4)?,
            });
            at += RUNTIME_FUNCTION_SIZE;
        }
        functions.sort_by_key(|range| range.begin);
        Ok(functions)
    }

    /// Every rip-relative `lea` in `.text`, by the address it loads.
    pub fn lea_index(&self) -> Result<&HashMap<u32, Vec<u32>>> {
        if let Some(index) = self.lea_index.get() {
            return Ok(index);
        }
        let index = self.build_lea_index()?;
        let _ = self.lea_index.set(index);
        Ok(self.lea_index.get().expect("just set"))
    }

    fn build_lea_index(&self) -> Result<HashMap<u32, Vec<u32>>> {
        let text = self.section_bytes(".text")?;
        let base = self.section(".text")?.rva as u64;
        let mut index: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut at = 0usize;
        while at + 7 <= text.len() {
            // REX.W (48) or REX.WR (4c), opcode 8d, ModRM with mod 00 and r/m 101 (rip-relative).
            let opcode = text[at] == 0x48 || text[at] == 0x4c;
            let rip_relative = text[at + 1] == 0x8d && (text[at + 2] & 0xc7) == 0x05;
            if opcode && rip_relative {
                let displacement =
                    i32::from_le_bytes([text[at + 3], text[at + 4], text[at + 5], text[at + 6]])
                        as i64;
                let address = base as i64 + at as i64 + 7 + displacement;
                if (0..=u32::MAX as i64).contains(&address) {
                    index
                        .entry(address as u32)
                        .or_default()
                        .push(base as u32 + at as u32);
                }
            }
            at += 1;
        }
        Ok(index)
    }
}

/// The executable's `major.minor.build.revision` file version, from its version resource.
pub fn executable_version(data: &[u8]) -> Option<String> {
    let image = PeImage::new(data).ok()?;
    let resources = image.section_bytes(".rsrc").ok()?;
    let mut offset = 0usize;
    while offset + 16 <= resources.len() {
        if read_u32(resources, offset).ok()? == 0xfeef_04bd
            && read_u32(resources, offset + 4).ok()? == 0x0001_0000
        {
            let high = read_u32(resources, offset + 8).ok()?;
            let low = read_u32(resources, offset + 12).ok()?;
            return Some(format!(
                "{}.{}.{}.{}",
                high >> 16,
                high & 0xffff,
                low >> 16,
                low & 0xffff
            ));
        }
        offset += 4;
    }
    None
}

fn pe_offset(data: &[u8]) -> Result<usize> {
    if data.len() < 0x40 || read_u16(data, 0)? != 0x5a4d {
        return Err(Error::format("the file has no MZ header"));
    }
    let offset = read_u32(data, 0x3c)? as usize;
    if offset + 24 > data.len() || read_u32(data, offset)? != 0x0000_4550 {
        return Err(Error::format("the file has no PE signature"));
    }
    Ok(offset)
}

fn read_sections(data: &[u8]) -> Result<Vec<Section>> {
    let pe_offset = pe_offset(data)?;
    let count = read_u16(data, pe_offset + 6)? as usize;
    let optional_size = read_u16(data, pe_offset + 20)? as usize;
    let table = pe_offset + 24 + optional_size;
    let end = table
        .checked_add(count * SECTION_HEADER_SIZE)
        .ok_or_else(|| Error::format("the section table size overflows"))?;
    if end > data.len() {
        return Err(Error::format(
            "the section table runs past the end of the file",
        ));
    }

    let mut sections = Vec::with_capacity(count);
    for index in 0..count {
        let at = table + index * SECTION_HEADER_SIZE;
        let raw_name = &data[at..at + 8];
        let name_end = raw_name.iter().position(|byte| *byte == 0).unwrap_or(8);
        let name = raw_name[..name_end]
            .iter()
            .map(|byte| char::from(*byte))
            .collect::<String>();
        sections.push(Section {
            name,
            virtual_size: read_u32(data, at + 8)?,
            rva: read_u32(data, at + 12)?,
            raw_size: read_u32(data, at + 16)?,
            raw_offset: read_u32(data, at + 20)?,
        });
    }
    Ok(sections)
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| Error::format("a 16-bit field runs past the end of the file"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| Error::format("a 32-bit field runs past the end of the file"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}
