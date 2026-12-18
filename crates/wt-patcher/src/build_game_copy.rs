//! Build the files of the game copy in memory: the rebuilt data packs and, when a patch set is
//! given, the patched executable. Nothing is written here (`game_copy::write_game_copy` does
//! that), so a caller can show the report first and let the player decide.

use std::fs;
use std::path::{Path, PathBuf};

use wt_exepatch::{PatchFailure, PatchPlan, PeImage};

use crate::address::AddressChange;
use crate::bundles::{offline_pack_bundle_guids, WPCOST_PATH};
use crate::char_pack::{rebuild_char_pack, CharPackOptions, CharPackResult};
use crate::endpoint::LocalEndpoint;
use crate::error::Result;
use crate::executable::patch_executable;
use crate::game_copy::{GameCopyFile, CHAR_PACK, EXECUTABLE, GUI_PACK, MAIN_PACK};
use crate::gui_pack::{rebuild_gui_pack, GuiPackResult};
use crate::main_pack::rebuild_main_pack;
use crate::native::{
    load_native_modules, network_hook_settings, resolve_native_modules, NativeResolution,
    NETWORK_HOOK_LIBRARY, NETWORK_HOOK_SETTINGS,
};
use crate::network::NetworkRedirectReport;
use crate::pack_edit::read_pack_blk;

/// The stock files the build changes.
#[derive(Debug, Clone)]
pub struct StockGameFiles {
    pub char_pack: Vec<u8>,
    pub main_pack: Vec<u8>,
    pub gui_pack: Vec<u8>,
    pub executable: Vec<u8>,
}

pub fn read_stock_game_files(folder: &Path) -> Result<StockGameFiles> {
    Ok(StockGameFiles {
        char_pack: fs::read(folder.join(CHAR_PACK))?,
        main_pack: fs::read(folder.join(MAIN_PACK))?,
        gui_pack: fs::read(folder.join(GUI_PACK))?,
        executable: fs::read(folder.join(EXECUTABLE))?,
    })
}

/// The network hook library and the native module definitions resolved against the stock
/// executable (`wto_ws.dll` and `wto_ws.cfg` written next to the patched executable).
pub struct NetworkHookInput<'a> {
    /// The bytes of `wto_ws.dll` (built from `native/wto-net`).
    pub library: &'a [u8],
    /// Folder with `patches/native/*.jsonc` module definitions.
    pub native_patches: &'a Path,
}

pub struct GameCopyInputs<'a> {
    pub stock: StockGameFiles,
    pub endpoint: LocalEndpoint,
    /// Root of the exe patch set; without it the executable is left as the stock one.
    pub exe_patches: Option<&'a Path>,
    /// Root of the GUI script patch set; without it the GUI pack is left as the stock one.
    pub gui_patches: Option<&'a Path>,
    /// Write the local sign-up page address into the network config.
    pub local_registration: bool,
    /// Store the placeholder decal index; false when the player's own decal source was copied.
    pub placeholder_decals: bool,
    /// Ids of the multi-vehicle packs the local server sells.
    pub multi_vehicle_pack_ids: &'a [String],
    /// Network hook library and native module definitions; without it the hook files are left out.
    pub network_hook: Option<NetworkHookInput<'a>>,
}

pub struct GameCopyBuild {
    /// Every file to write, with unavailable patches left out.
    pub files: Vec<GameCopyFile>,
    pub char_pack: CharPackResult,
    pub gui: Option<GuiPackResult>,
    pub engine_addresses: Vec<AddressChange>,
    /// Store bundle GUIDs registered in `config/gui.blk` of the main pack.
    pub bundle_guids: usize,
    pub exe_plan: Option<PatchPlan>,
    pub exe_description: Option<String>,
    /// Native hook modules resolved for the stock executable; `None` without a hook input.
    pub native: Option<NativeResolution>,
    /// The `wto_ws.cfg` content written next to the executable.
    pub hook_settings: Option<String>,
}

pub fn build_game_copy(inputs: GameCopyInputs<'_>) -> Result<GameCopyBuild> {
    let gui = match inputs.gui_patches {
        Some(root) => Some(rebuild_gui_pack(
            &inputs.stock.gui_pack,
            &inputs.endpoint,
            root,
        )?),
        None => None,
    };

    // The stock sign-up flow is replaced only when both registration patches apply; otherwise
    // keep the stock URL unless the caller asked for the local page explicitly.
    let local_registration = inputs.local_registration
        || gui.as_ref().is_some_and(|gui| {
            let ids: Vec<&str> = gui
                .applied
                .iter()
                .map(|applied| applied.patch_id.as_str())
                .collect();
            ids.contains(&"registration/open-local-page")
                && ids.contains(&"registration/keep-local-page-embedded")
        });

    let wpcost = read_pack_blk(&inputs.stock.char_pack, WPCOST_PATH)?;
    let pack_ids: Vec<&str> = inputs
        .multi_vehicle_pack_ids
        .iter()
        .map(String::as_str)
        .collect();
    let bundles = offline_pack_bundle_guids(&wpcost, &pack_ids);

    let char_pack = rebuild_char_pack(
        &inputs.stock.char_pack,
        &inputs.endpoint,
        CharPackOptions {
            placeholder_decals: inputs.placeholder_decals,
            local_registration,
        },
    )?;
    let main_pack = rebuild_main_pack(&inputs.stock.main_pack, &inputs.endpoint, &bundles)?;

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
    if let Some(gui) = &gui {
        files.push(GameCopyFile {
            path: PathBuf::from(GUI_PACK),
            content: gui.pack.clone(),
        });
    }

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

    let (native, hook_settings) = match inputs.network_hook {
        Some(hook) => {
            let modules = load_native_modules(hook.native_patches)?;
            let image = PeImage::new(&inputs.stock.executable)?;
            let resolution = resolve_native_modules(&image, &modules)?;
            let settings = network_hook_settings(
                &inputs.endpoint,
                &inputs.stock.executable,
                &resolution.values,
            )?;
            let exe_folder = Path::new(EXECUTABLE)
                .parent()
                .unwrap_or_else(|| Path::new(""));
            files.push(GameCopyFile {
                path: exe_folder.join(NETWORK_HOOK_LIBRARY),
                content: hook.library.to_vec(),
            });
            files.push(GameCopyFile {
                path: exe_folder.join(NETWORK_HOOK_SETTINGS),
                content: settings.as_bytes().to_vec(),
            });
            (Some(resolution), Some(settings))
        }
        None => (None, None),
    };

    Ok(GameCopyBuild {
        files,
        char_pack,
        gui,
        engine_addresses: main_pack.addresses,
        bundle_guids: main_pack.bundle_guids,
        exe_plan,
        exe_description,
        native,
        hook_settings,
    })
}

/// All unavailable patches of a build (exe, GUI and native hook modules) in one list, for
/// `essential::blocking_failures`.
pub fn build_failures(build: &GameCopyBuild) -> Vec<PatchFailure> {
    let mut failures = Vec::new();
    if let Some(plan) = &build.exe_plan {
        failures.extend(plan.failures.iter().cloned());
    }
    if let Some(gui) = &build.gui {
        failures.extend(gui.failures.iter().cloned());
    }
    if let Some(native) = &build.native {
        failures.extend(
            native
                .failures
                .iter()
                .map(|failure| failure.to_patch_failure()),
        );
    }
    failures
}

/// The network redirect report, for callers that only want to inspect the stock pack.
pub fn inspect_network(
    stock_char_pack: &[u8],
    endpoint: &LocalEndpoint,
    local_registration: bool,
) -> Result<NetworkRedirectReport> {
    Ok(inspect_char_pack(stock_char_pack, endpoint, local_registration)?.network)
}

/// The char-pack report without the placeholder decal index, for a read-only preview.
pub fn inspect_char_pack(
    stock_char_pack: &[u8],
    endpoint: &LocalEndpoint,
    local_registration: bool,
) -> Result<CharPackResult> {
    rebuild_char_pack(
        stock_char_pack,
        endpoint,
        CharPackOptions {
            placeholder_decals: false,
            local_registration,
        },
    )
}
