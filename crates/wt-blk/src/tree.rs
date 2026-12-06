//! Small helpers for reading and editing a block tree in place.

use crate::model::{BlkBlock, BlkParam, BlkValue};
use crate::text::BlkText;

pub fn find_block<'a>(block: &'a BlkBlock, name: &str) -> Option<&'a BlkBlock> {
    block.blocks.iter().find(|child| child.name == name)
}

pub fn find_block_mut<'a>(block: &'a mut BlkBlock, name: &str) -> Option<&'a mut BlkBlock> {
    block.blocks.iter_mut().find(|child| child.name == name)
}

pub fn find_param<'a>(block: &'a BlkBlock, name: &str) -> Option<&'a BlkParam> {
    block.params.iter().find(|param| param.name == name)
}

pub fn find_param_mut<'a>(block: &'a mut BlkBlock, name: &str) -> Option<&'a mut BlkParam> {
    block.params.iter_mut().find(|param| param.name == name)
}

/// Return the first sub-block called `name`, adding an empty one if there is none.
pub fn ensure_block<'a>(block: &'a mut BlkBlock, name: &str) -> &'a mut BlkBlock {
    if let Some(index) = block.blocks.iter().position(|child| child.name == name) {
        return &mut block.blocks[index];
    }
    block.blocks.push(BlkBlock::new(name));
    block.blocks.last_mut().expect("just pushed")
}

/// Give the first parameter called `name` this value, or append one; later duplicates are removed.
pub fn set_param(block: &mut BlkBlock, name: impl Into<BlkText>, value: BlkValue) {
    let name = name.into();
    if let Some(index) = block.params.iter().position(|param| param.name == name) {
        block.params[index] = BlkParam {
            name: name.clone(),
            value,
        };
        let mut position = index + 1;
        while position < block.params.len() {
            if block.params[position].name == name {
                block.params.remove(position);
            } else {
                position += 1;
            }
        }
    } else {
        block.params.push(BlkParam { name, value });
    }
}

/// Append a parameter called `name` without touching existing parameters of the same name
/// (for repeated BLK keys such as `aircraftGift:t`).
pub fn append_param(block: &mut BlkBlock, name: impl Into<BlkText>, value: BlkValue) {
    block.params.push(BlkParam {
        name: name.into(),
        value,
    });
}

/// Visit every parameter of the tree, depth first, with the path of block names leading to it.
pub fn visit_params(block: &BlkBlock, visit: &mut dyn FnMut(&BlkParam, &[BlkText])) {
    fn walk(
        block: &BlkBlock,
        path: &mut Vec<BlkText>,
        visit: &mut dyn FnMut(&BlkParam, &[BlkText]),
    ) {
        for param in &block.params {
            visit(param, path);
        }
        for child in &block.blocks {
            path.push(child.name.clone());
            walk(child, path, visit);
            path.pop();
        }
    }
    walk(block, &mut Vec::new(), visit);
}
