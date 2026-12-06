//! Write a BLK document in the engine's text syntax, for people to read (request logs, save
//! inspection). The game reads binary BLK from us, so this module only writes text.
//!
//! Syntax source: DagorEngine `blk_writer.cpp` (type suffixes, `~` escapes inside quoted
//! strings, `yes`/`no` booleans).

use crate::model::{BlkBlock, BlkValue};
use crate::text::BlkText;

const INDENT: &str = "  ";

pub fn format_blk_text(root: &BlkBlock) -> String {
    let mut lines = Vec::new();
    write_body(root, "", &mut lines);
    if lines.is_empty() {
        String::new()
    } else {
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}

fn write_body(block: &BlkBlock, indent: &str, lines: &mut Vec<String>) {
    for param in &block.params {
        lines.push(format!(
            "{indent}{}:{}",
            name(&param.name),
            format_value(&param.value)
        ));
    }
    for child in &block.blocks {
        lines.push(format!("{indent}{}{{", name(&child.name)));
        write_body(child, &format!("{indent}{INDENT}"), lines);
        lines.push(format!("{indent}}}"));
    }
}

fn format_value(value: &BlkValue) -> String {
    match value {
        BlkValue::String(text) => format!("t={}", quote(&text.to_string_lossy())),
        BlkValue::Int(value) => format!("i={value}"),
        BlkValue::Real(value) => format!("r={}", real(*value)),
        BlkValue::Point2(values) => format!("p2={}", reals(values)),
        BlkValue::Point3(values) => format!("p3={}", reals(values)),
        BlkValue::Point4(values) => format!("p4={}", reals(values)),
        BlkValue::IPoint2(values) => format!("ip2={}", ints(values)),
        BlkValue::IPoint3(values) => format!("ip3={}", ints(values)),
        BlkValue::IPoint4(values) => format!("ip4={}", ints(values)),
        BlkValue::Bool(value) => format!("b={}", if *value { "yes" } else { "no" }),
        BlkValue::Color(value) => format!("c={}", color(*value)),
        BlkValue::Matrix(values) => format!("m={}", matrix(values)),
        BlkValue::Int64(value) => format!("i64={value}"),
    }
}

fn reals(values: &[f32]) -> String {
    values
        .iter()
        .map(|value| real(*value))
        .collect::<Vec<_>>()
        .join(", ")
}

fn ints(values: &[i32]) -> String {
    values
        .iter()
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// E3DCOLOR is stored as 0xAARRGGBB; the text form is r, g, b, a.
fn color(packed: u32) -> String {
    let channel = |shift: u32| (packed >> shift) & 0xff;
    format!(
        "{}, {}, {}, {}",
        channel(16),
        channel(8),
        channel(0),
        channel(24)
    )
}

/// A TMatrix is four rows of three reals.
fn matrix(values: &[f32; 12]) -> String {
    let rows: Vec<String> = values
        .chunks_exact(3)
        .map(|row| format!("[{}]", reals(row)))
        .collect();
    format!("[{}]", rows.join(" "))
}

fn real(value: f32) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

fn name(text: &BlkText) -> String {
    let text = text.to_string_lossy();
    if !text.is_empty()
        && text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-')
    {
        text.into_owned()
    } else {
        quote(text.as_ref())
    }
}

fn quote(text: &str) -> String {
    let escaped = text
        .replace('~', "~~")
        .replace('"', "~\"")
        .replace('\r', "~r")
        .replace('\n', "~n")
        .replace('\t', "~t");
    format!("\"{escaped}\"")
}
