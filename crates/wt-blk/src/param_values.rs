//! Turning a parameter record's 32-bit value field into a typed value, and back.
//!
//! A parameter record is 8 bytes: u32 (name index in the low 24 bits, type id in the high
//! 8 bits) and u32 `v`. For values of at most `INLINE_SIZE` bytes, `v` holds the value. For a
//! string, `v` is either a name-table index with the top bit set, or an offset of a
//! NUL-terminated UTF-8 string in the complex-data area. For any other larger value, `v` is
//! an offset in the complex-data area.

use crate::byte_io::ByteWriter;
use crate::error::{BlkError, Result};
use crate::model::BlkValue;
use crate::param_types::{is_inline, ParamType};
use crate::text::BlkText;

pub const NAME_TABLE_STRING_FLAG: u32 = 0x8000_0000;

pub struct DecodeContext<'a> {
    pub names: &'a [BlkText],
    pub complex: &'a [u8],
}

pub fn decode_value(type_id: u8, v: u32, context: &DecodeContext<'_>) -> Result<BlkValue> {
    let info = ParamType::from_id(type_id)?;
    if info == ParamType::String {
        return Ok(BlkValue::String(decode_string(v, context)?));
    }
    if is_inline(info) {
        return decode_inline(info, v);
    }

    let size = info.size();
    let start = v as usize;
    let end = start
        .checked_add(size)
        .filter(|end| *end <= context.complex.len())
        .ok_or_else(|| {
            BlkError::new(format!(
                "{} value at complex offset {start} runs past the end ({} bytes)",
                info.name(),
                context.complex.len()
            ))
        })?;
    let bytes = &context.complex[start..end];

    Ok(match info {
        ParamType::Point2 => BlkValue::Point2([read_f32(bytes, 0), read_f32(bytes, 4)]),
        ParamType::Point3 => {
            BlkValue::Point3([read_f32(bytes, 0), read_f32(bytes, 4), read_f32(bytes, 8)])
        }
        ParamType::Point4 => BlkValue::Point4([
            read_f32(bytes, 0),
            read_f32(bytes, 4),
            read_f32(bytes, 8),
            read_f32(bytes, 12),
        ]),
        ParamType::IPoint2 => BlkValue::IPoint2([read_i32(bytes, 0), read_i32(bytes, 4)]),
        ParamType::IPoint3 => {
            BlkValue::IPoint3([read_i32(bytes, 0), read_i32(bytes, 4), read_i32(bytes, 8)])
        }
        ParamType::IPoint4 => BlkValue::IPoint4([
            read_i32(bytes, 0),
            read_i32(bytes, 4),
            read_i32(bytes, 8),
            read_i32(bytes, 12),
        ]),
        ParamType::Matrix => {
            let mut values = [0f32; 12];
            for (index, value) in values.iter_mut().enumerate() {
                *value = read_f32(bytes, index * 4);
            }
            BlkValue::Matrix(values)
        }
        ParamType::Int64 => BlkValue::Int64(read_i64(bytes, 0)),
        other => {
            return Err(BlkError::new(format!(
                "no complex-data decoding for {}",
                other.name()
            )))
        }
    })
}

/// The value field for an inline value.
pub fn encode_inline(value: &BlkValue) -> Result<u32> {
    Ok(match value {
        BlkValue::Int(value) => *value as u32,
        BlkValue::Bool(value) => u32::from(*value),
        BlkValue::Color(value) => *value,
        BlkValue::Real(value) => value.to_bits(),
        other => {
            return Err(BlkError::new(format!(
                "{} is not stored inline",
                other.type_name()
            )))
        }
    })
}

pub fn stores_inline(value: &BlkValue) -> bool {
    is_inline(ParamType::from_value(value))
}

/// Append a string to the complex-data area; returns its offset.
pub fn append_string(complex: &mut ByteWriter, text: &BlkText) -> Result<u32> {
    let bytes = text.as_bytes();
    if bytes.contains(&0) {
        return Err(BlkError::new(
            "a string value cannot contain a NUL character",
        ));
    }
    let offset = u32::try_from(complex.len())
        .map_err(|_| BlkError::new("complex-data area is larger than 4 GiB"))?;
    complex.bytes(bytes);
    complex.u8(0);
    Ok(offset)
}

/// Append a non-string, non-inline value to the complex-data area; returns its offset.
pub fn append_complex(complex: &mut ByteWriter, value: &BlkValue) -> Result<u32> {
    let offset = u32::try_from(complex.len())
        .map_err(|_| BlkError::new("complex-data area is larger than 4 GiB"))?;
    match value {
        BlkValue::Point2(values) => {
            for item in values {
                complex.bytes(&item.to_le_bytes());
            }
        }
        BlkValue::Point3(values) => {
            for item in values {
                complex.bytes(&item.to_le_bytes());
            }
        }
        BlkValue::Point4(values) => {
            for item in values {
                complex.bytes(&item.to_le_bytes());
            }
        }
        BlkValue::Matrix(values) => {
            for item in values {
                complex.bytes(&item.to_le_bytes());
            }
        }
        BlkValue::IPoint2(values) => {
            for item in values {
                complex.bytes(&item.to_le_bytes());
            }
        }
        BlkValue::IPoint3(values) => {
            for item in values {
                complex.bytes(&item.to_le_bytes());
            }
        }
        BlkValue::IPoint4(values) => {
            for item in values {
                complex.bytes(&item.to_le_bytes());
            }
        }
        BlkValue::Int64(value) => complex.bytes(&value.to_le_bytes()),
        other => {
            return Err(BlkError::new(format!(
                "{} is not stored in the complex-data area",
                other.type_name()
            )))
        }
    }
    Ok(offset)
}

fn decode_string(v: u32, context: &DecodeContext<'_>) -> Result<BlkText> {
    if v & NAME_TABLE_STRING_FLAG != 0 {
        let index = (v & !NAME_TABLE_STRING_FLAG) as usize;
        return context.names.get(index).cloned().ok_or_else(|| {
            BlkError::new(format!(
                "string refers to name {index}, table has {}",
                context.names.len()
            ))
        });
    }
    let complex = context.complex;
    let start = v as usize;
    if start >= complex.len() {
        return Err(BlkError::new(format!(
            "string at complex offset {start} is not terminated"
        )));
    }
    let end = complex[start..]
        .iter()
        .position(|&byte| byte == 0)
        .map(|position| start + position)
        .ok_or_else(|| {
            BlkError::new(format!(
                "string at complex offset {start} is not terminated"
            ))
        })?;
    Ok(BlkText::from_bytes(complex[start..end].to_vec()))
}

fn decode_inline(info: ParamType, v: u32) -> Result<BlkValue> {
    Ok(match info {
        ParamType::Int => BlkValue::Int(v as i32),
        ParamType::Bool => BlkValue::Bool((v & 0xff) != 0),
        ParamType::Color => BlkValue::Color(v),
        ParamType::Real => BlkValue::Real(f32::from_bits(v)),
        other => {
            return Err(BlkError::new(format!(
                "{} is not stored inline",
                other.name()
            )))
        }
    })
}

fn read_f32(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("slice is 4 bytes"),
    )
}

fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("slice is 4 bytes"),
    )
}

fn read_i64(bytes: &[u8], offset: usize) -> i64 {
    i64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .expect("slice is 8 bytes"),
    )
}
