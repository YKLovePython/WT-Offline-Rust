//! Build the files of the game copy in memory: the rebuilt data packs and, when a patch set is
//! given, the patched executable. Nothing is written here (`game_copy::write_game_copy` does
//! that), so a caller can show the report first and let the player decide.

use std::fs;
use std::path::{Path, PathBuf};

use wt_exepatch::PatchPlan;

use crate::address::AddressChange;
use crate::char_pack::{rebuild_char_pack, CharPackResult};
use crate::endpoint::LocalEndpoint;
use crate::error::Result;
use crate::executable::patch_executable;
use crate::game_copy::{GameCopyFile, CHAR_PACK, EXECUTABLE, MAIN_PACK};
use crate::main_pack::rebuild_main_pack;
use crate::network::NetworkRedirectReport;

/// The stock files the build changes.
#[derive(Debug, Clone)]
pub struct StockGameFiles {
    pub char_pack: Vec<u8>,
    pub main_pack: Vec<u8>,
    pub executable: Vec<u8>,
}

pub fn read_stock_game_files(folder: &Path) -> Result<StockGameFiles> {
    Ok(StockGameFiles {
        char_pack: fs::read(folder.join(CHAR_PACK))?,
        main_pack: fs::read(folder.join(MAIN_PACK))?,
        executable: fs::read(folder.join(EXECUTABLE))?,
    })
}

pub struct GameCopyInputs<'a> {
    pub stock: StockGameFiles,
    pub endpoint: LocalEndpoint,
    /// Root of the exe patch set; without it the executable is left as the stock one.
    pub exe_patches: Option<&'a Path>,
    /// Write the local sign-up page address into the network config.
    pub local_registration: bool,
}

pub struct GameCopyBuild {
    /// Every file to write, with unavailable patches left out.
    pub files: Vec<GameCopyFile>,
    pub char_pack: CharPackResult,
    pub engine_addresses: Vec<AddressChange>,
    pub exe_plan: Option<PatchPlan>,
    pub exe_description: Option<String>,
}

pub fn build_game_copy(inputs: GameCopyInputs<'_>) -> Result<GameCopyBuild> {
    let char_pack = rebuild_char_pack(
        &inputs.stock.char_pack,
        &inputs.endpoint,
        inputs.local_registration,
    )?;
    let main_pack = rebuild_main_pack(&inputs.stock.main_pack, &inputs.endpoint)?;

    let mut files = vec![
        GameCopyFile {
            path: PathBuf::from(CHAR_PACK),
            content: char_pack.pack.clone(),
        },
        GameCopyFile {
            path: PathBuf::from(MAIN_PACK),
            content: main_pack.pack,
        },
    ];

    let (exe_plan, exe_description) = match inputs.exe_patches {
        Some(root) => {
            let result = patch_executable(&inputs.stock.executable, root)?;
            files.push(GameCopyFile {
                path: PathBuf::from(EXECUTABLE),
                content: result.executable,
            });
            (Some(result.plan), Some(result.description))
        }
        None => (None, None),
    };

    Ok(GameCopyBuild {
        files,
        char_pack,
        engine_addresses: main_pack.addresses,
        exe_plan,
        exe_description,
    })
}

/// The network redirect report, for callers that only want to inspect the stock pack.
pub fn inspect_network(
    stock_char_pack: &[u8],
    endpoint: &LocalEndpoint,
    local_registration: bool,
) -> Result<NetworkRedirectReport> {
    let result = rebuild_char_pack(stock_char_pack, endpoint, local_registration)?;
    Ok(result.network)
}
