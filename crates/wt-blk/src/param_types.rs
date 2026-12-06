//! Parameter type ids and value sizes of the binary format.
//!
//! Source: DagorEngine `prog/dagorInclude/ioSys/dag_dataBlock.h` (`DataBlock::ParamType`)
//! and `dblk::get_type_size`. A value of at most `INLINE_SIZE` bytes is stored inside the
//! parameter record itself; a larger one is stored in the complex-data area and the
//! record holds its offset. Strings are always referenced, never inline.

use crate::error::{BlkError, Result};
use crate::model::BlkValue;

pub const INLINE_SIZE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamType {
    String,
    Int,
    Real,
    Point2,
    Point3,
    Point4,
    IPoint2,
    IPoint3,
    IPoint4,
    Bool,
    Color,
    Matrix,
    Int64,
}

impl ParamType {
    pub fn from_id(id: u8) -> Result<Self> {
        Ok(match id {
            1 => ParamType::String,
            2 => ParamType::Int,
            3 => ParamType::Real,
            4 => ParamType::Point2,
            5 => ParamType::Point3,
            6 => ParamType::Point4,
            7 => ParamType::IPoint2,
            8 => ParamType::IPoint3,
            9 => ParamType::Bool,
            10 => ParamType::Color,
            11 => ParamType::Matrix,
            12 => ParamType::Int64,
            13 => ParamType::IPoint4,
            other => return Err(BlkError::new(format!("unknown parameter type id {other}"))),
        })
    }

    pub fn id(self) -> u8 {
        match self {
            ParamType::String => 1,
            ParamType::Int => 2,
            ParamType::Real => 3,
            ParamType::Point2 => 4,
            ParamType::Point3 => 5,
            ParamType::Point4 => 6,
            ParamType::IPoint2 => 7,
            ParamType::IPoint3 => 8,
            ParamType::Bool => 9,
            ParamType::Color => 10,
            ParamType::Matrix => 11,
            ParamType::Int64 => 12,
            ParamType::IPoint4 => 13,
        }
    }

    /// Bytes of the value; 0 for strings, whose length varies.
    pub fn size(self) -> usize {
        match self {
            ParamType::String => 0,
            ParamType::Int | ParamType::Real | ParamType::Color => 4,
            ParamType::Point2 | ParamType::IPoint2 => 8,
            ParamType::Point3 | ParamType::IPoint3 => 12,
            ParamType::Point4 | ParamType::IPoint4 => 16,
            ParamType::Bool => 1,
            ParamType::Matrix => 48,
            ParamType::Int64 => 8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ParamType::String => "string",
            ParamType::Int => "int",
            ParamType::Real => "real",
            ParamType::Point2 => "point2",
            ParamType::Point3 => "point3",
            ParamType::Point4 => "point4",
            ParamType::IPoint2 => "ipoint2",
            ParamType::IPoint3 => "ipoint3",
            ParamType::IPoint4 => "ipoint4",
            ParamType::Bool => "bool",
            ParamType::Color => "color",
            ParamType::Matrix => "matrix",
            ParamType::Int64 => "int64",
        }
    }

    pub fn from_value(value: &BlkValue) -> Self {
        match value {
            BlkValue::String(_) => ParamType::String,
            BlkValue::Int(_) => ParamType::Int,
            BlkValue::Real(_) => ParamType::Real,
            BlkValue::Point2(_) => ParamType::Point2,
            BlkValue::Point3(_) => ParamType::Point3,
            BlkValue::Point4(_) => ParamType::Point4,
            BlkValue::IPoint2(_) => ParamType::IPoint2,
            BlkValue::IPoint3(_) => ParamType::IPoint3,
            BlkValue::IPoint4(_) => ParamType::IPoint4,
            BlkValue::Bool(_) => ParamType::Bool,
            BlkValue::Color(_) => ParamType::Color,
            BlkValue::Matrix(_) => ParamType::Matrix,
            BlkValue::Int64(_) => ParamType::Int64,
        }
    }
}

pub fn is_inline(info: ParamType) -> bool {
    info != ParamType::String && info.size() <= INLINE_SIZE
}
