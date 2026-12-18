//! Patch definitions and data-pack edits for WT-Offline: rewrite server addresses in the
//! game's data packs, apply signature-based executable patches, and make a hard-link game copy
//! so a second 95 GB installation is not needed.
//!
//! No patch definitions or game files are part of this crate. The engine reads a patch set the
//! user supplies; the repository only ships the tooling.
//!
//! Ported from WT-Offline `packages/patcher` (AGPL-3.0-or-later).

pub mod address;
pub mod build_game_copy;
pub mod bundles;
pub mod char_pack;
pub mod decals;
pub mod endpoint;
pub mod error;
pub mod essential;
pub mod executable;
pub mod features;
pub mod game_copy;
pub mod gui_pack;
pub mod gui_patch;
pub mod main_pack;
pub mod native;
pub mod network;
pub mod pack_edit;
pub mod shop;

pub use address::{redirect_addresses, rewrite_address, AddressChange};
pub use build_game_copy::{
    build_failures, build_game_copy, inspect_char_pack, inspect_network, read_stock_game_files,
    GameCopyBuild, GameCopyInputs, NetworkHookInput, StockGameFiles,
};
pub use bundles::{gift_vehicles, offline_pack_bundle_guids, WPCOST_PATH};
pub use char_pack::{rebuild_char_pack, CharPackOptions, CharPackResult};
pub use decals::{
    offline_decal_index, OfflineDecalIndex, DECALS_CONFIG_PATH, DECALS_INDEX_PATH, SKINS_INDEX_PATH,
};
pub use endpoint::{local_endpoint, LocalEndpoint, Scheme, LOOPBACK};
pub use error::{PatcherError, Result};
pub use essential::{blocking_failures, essential_features};
pub use executable::{patch_executable, ExecutableResult};
pub use features::{enable_features_for_everyone, GAME_SETTINGS_PATH, OFFLINE_FEATURES};
pub use game_copy::{
    assert_writable_copy, copy_game, is_in_steam_library, write_game_copy, CopyMethod, CopyStats,
    GameCopyFile, CHAR_PACK, EXECUTABLE, GUI_PACK, MAIN_PACK, PLAYER_DATA_FOLDERS,
};
pub use gui_pack::{rebuild_gui_pack, AppliedGuiPatch, GuiPackResult};
pub use gui_patch::{
    load_gui_patches, read_fragment, GuiScriptEdit, GuiScriptPatch, GuiScriptVariant,
};
pub use main_pack::{
    rebuild_main_pack, MainPackResult, ENGINE_SETTINGS_PATH, EXTRA_STORE_BUNDLE_GUIDS,
    GUI_CONFIG_PATH,
};
pub use native::{
    load_native_modules, native_settings_lines, network_hook_settings, resolve_native_modules,
    NativeFailure, NativeModule, NativeResolution, NativeSite, NativeSiteVariant,
    NETWORK_HOOK_LIBRARY, NETWORK_HOOK_SETTINGS,
};
pub use network::{
    login_overrides, redirect_network_config, NetworkRedirectReport, NETWORK_CONFIG_PATH,
};
pub use pack_edit::{edit_pack_blks, read_pack_blk, AddedFile, BlkEdit};
pub use shop::{reveal_hidden_vehicles, SHOP_PATH};
pub use wt_exepatch::executable_version;
