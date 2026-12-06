use wt_blk::{
    append_param, decode_blk, encode_blk, find_block, find_param, format_blk_text, set_param,
    BlkBlock, BlkParam, BlkText, BlkValue,
};

fn sample() -> BlkBlock {
    let mut root = BlkBlock::new("");
    root.params.push(BlkParam::new(
        "title",
        BlkValue::String(BlkText::from("hello ~ world")),
    ));
    root.params.push(BlkParam::new("count", BlkValue::Int(-7)));
    root.params
        .push(BlkParam::new("scale", BlkValue::Real(1.5)));
    root.params
        .push(BlkParam::new("flag", BlkValue::Bool(true)));
    root.params
        .push(BlkParam::new("color", BlkValue::Color(0xAABB_CCDD)));
    root.params
        .push(BlkParam::new("p2", BlkValue::Point2([1.0, 2.5])));
    root.params
        .push(BlkParam::new("p3", BlkValue::Point3([1.0, 2.0, 3.0])));
    root.params
        .push(BlkParam::new("p4", BlkValue::Point4([1.0, 2.0, 3.0, 4.0])));
    root.params
        .push(BlkParam::new("ip2", BlkValue::IPoint2([-1, 2])));
    root.params
        .push(BlkParam::new("ip3", BlkValue::IPoint3([-1, 2, -3])));
    root.params
        .push(BlkParam::new("ip4", BlkValue::IPoint4([-1, 2, -3, 4])));
    root.params.push(BlkParam::new(
        "m",
        BlkValue::Matrix([
            1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0,
        ]),
    ));
    root.params
        .push(BlkParam::new("big", BlkValue::Int64(-9_000_000_000)));

    let mut child = BlkBlock::new("child block");
    child.params.push(BlkParam::new(
        "name",
        BlkValue::String(BlkText::from("value")),
    ));
    child.params.push(BlkParam::new("n", BlkValue::Int(42)));

    let mut grandchild = BlkBlock::new("grandchild");
    grandchild
        .params
        .push(BlkParam::new("deep", BlkValue::Bool(false)));
    child.blocks.push(grandchild);

    root.blocks.push(child);
    root
}

#[test]
fn self_contained_roundtrip_preserves_every_type() {
    let root = sample();
    let bytes = encode_blk(&root).expect("encode");
    assert_eq!(bytes[0], wt_blk::LABEL_SELF_CONTAINED);

    let back = decode_blk(&bytes, None).expect("decode");
    assert_eq!(root, back);
}

#[test]
fn text_format_is_readable() {
    let text = format_blk_text(&sample());
    assert!(text.contains("title:t=\"hello ~~ world\""));
    assert!(text.contains("count:i=-7"));
    assert!(text.contains("scale:r=1.5"));
    assert!(text.contains("flag:b=yes"));
    assert!(text.contains("\"child block\"{"));
    assert!(text.contains("  grandchild{"));
}

#[test]
fn tree_helpers_work() {
    let mut root = sample();
    assert!(find_block(&root, "child block").is_some());
    assert!(find_param(&root, "count").is_some());

    set_param(&mut root, "count", BlkValue::Int(1));
    // A duplicate the user adds later is kept by append_param ...
    append_param(&mut root, "count", BlkValue::Int(2));
    // ... and set_param collapses all duplicates to the first value.
    set_param(&mut root, "count", BlkValue::Int(1));
    let values: Vec<i32> = root
        .params
        .iter()
        .filter(|param| param.name == "count")
        .map(|param| match param.value {
            BlkValue::Int(value) => value,
            _ => panic!("wrong type"),
        })
        .collect();
    assert_eq!(values, vec![1]);

    append_param(&mut root, "dup", BlkValue::Int(1));
    append_param(&mut root, "dup", BlkValue::Int(2));
    let count = root
        .params
        .iter()
        .filter(|param| param.name == "dup")
        .count();
    assert_eq!(count, 2);
}

#[test]
fn invalid_utf8_names_survive() {
    let mut root = BlkBlock::new("");
    root.params.push(BlkParam::new(
        BlkText::from_bytes(vec![b'a', 0xff, b'b']),
        BlkValue::String(BlkText::from_bytes(vec![b'x', 0x80, b'y'])),
    ));
    let bytes = encode_blk(&root).expect("encode");
    let back = decode_blk(&bytes, None).expect("decode");
    assert_eq!(root, back);
}
