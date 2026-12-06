//! In-memory form of a BLK document.
//!
//! Every value keeps its BLK type, so a document read from the game can be written back
//! without the game reading a different type than it expects (an int stays an int even
//! when its value is 5, a real stays a real even when its value is 5.0).
//!
//! A block keeps its parameters and its sub-blocks as two ordered lists, because that is
//! what the binary format stores: the relative order of a parameter and a sub-block is not
//! recorded. Names may repeat; a repeated parameter is how BLK expresses a list.

use crate::text::BlkText;

#[derive(Debug, Clone, PartialEq)]
pub enum BlkValue {
    String(BlkText),
    Int(i32),
    Real(f32),
    Point2([f32; 2]),
    Point3([f32; 3]),
    Point4([f32; 4]),
    IPoint2([i32; 2]),
    IPoint3([i32; 3]),
    IPoint4([i32; 4]),
    Bool(bool),
    /// E3DCOLOR, stored as 0xAARRGGBB.
    Color(u32),
    /// A TMatrix: four rows of three reals.
    Matrix([f32; 12]),
    Int64(i64),
}

impl BlkValue {
    pub fn type_name(&self) -> &'static str {
        match self {
            BlkValue::String(_) => "string",
            BlkValue::Int(_) => "int",
            BlkValue::Real(_) => "real",
            BlkValue::Point2(_) => "point2",
            BlkValue::Point3(_) => "point3",
            BlkValue::Point4(_) => "point4",
            BlkValue::IPoint2(_) => "ipoint2",
            BlkValue::IPoint3(_) => "ipoint3",
            BlkValue::IPoint4(_) => "ipoint4",
            BlkValue::Bool(_) => "bool",
            BlkValue::Color(_) => "color",
            BlkValue::Matrix(_) => "matrix",
            BlkValue::Int64(_) => "int64",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlkParam {
    pub name: BlkText,
    pub value: BlkValue,
}

impl BlkParam {
    pub fn new(name: impl Into<BlkText>, value: BlkValue) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct BlkBlock {
    /// Empty for the root block.
    pub name: BlkText,
    pub params: Vec<BlkParam>,
    pub blocks: Vec<BlkBlock>,
}

impl BlkBlock {
    pub fn new(name: impl Into<BlkText>) -> Self {
        Self {
            name: name.into(),
            params: Vec::new(),
            blocks: Vec::new(),
        }
    }
}

pub fn empty_block(name: impl Into<BlkText>) -> BlkBlock {
    BlkBlock::new(name)
}
