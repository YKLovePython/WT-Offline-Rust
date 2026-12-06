//! Patch a copy of aces.exe with every definition under the exe patch folder. A patch that
//! cannot be applied is left out and listed with the features it covers; whether a copy with
//! patches missing may be installed is the caller's decision (`essential`).

use std::path::Path;

use wt_exepatch::{apply_writes, describe_plan, load_patches, plan_patches, PatchPlan, PeImage};

use crate::error::Result;

pub struct ExecutableResult {
    /// The executable with every available patch written.
    pub executable: Vec<u8>,
    pub plan: PatchPlan,
    pub description: String,
}

pub fn patch_executable(stock_executable: &[u8], patches_root: &Path) -> Result<ExecutableResult> {
    let image = PeImage::new(stock_executable)?;
    let definitions = load_patches(patches_root)?;
    let plan = plan_patches(&image, &definitions)?;
    let executable = apply_writes(stock_executable, &plan.writes)?;
    let description = describe_plan(&plan);
    Ok(ExecutableResult {
        executable,
        plan,
        description,
    })
}
