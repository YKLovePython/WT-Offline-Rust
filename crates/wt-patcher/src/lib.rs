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
pub mod char_pack;
pub mod endpoint;
pub mod error;
pub mod essential;
pub mod executable;
pub mod game_copy;
pub mod gui_pack;
pub mod gui_patch;
pub mod main_pack;
pub mod network;
pub mod pack_edit;

pub use address::{redirect_addresses, rewrite_address, AddressChange};
pub use build_game_copy::{
    build_game_copy, inspect_network, read_stock_game_files, GameCopyBuild, GameCopyInputs,
    StockGameFiles,
};
pub use char_pack::{rebuild_char_pack, CharPackResult};
pub use endpoint::{local_endpoint, LocalEndpoint, Scheme, LOOPBACK};
pub use error::{PatcherError, Result};
pub use essential::{blocking_failures, essential_features};
pub use executable::{patch_executable, ExecutableResult};
pub use game_copy::{
    assert_writable_copy, copy_game, is_in_steam_library, write_game_copy, CopyMethod, CopyStats,
    GameCopyFile, CHAR_PACK, EXECUTABLE, GUI_PACK, MAIN_PACK, PLAYER_DATA_FOLDERS,
};
pub use gui_pack::{rebuild_gui_pack, AppliedGuiPatch, GuiPackResult};
pub use gui_patch::{
    load_gui_patches, read_fragment, GuiScriptEdit, GuiScriptPatch, GuiScriptVariant,
};
pub use main_pack::{rebuild_main_pack, MainPackResult, ENGINE_SETTINGS_PATH};
pub use network::{
    login_overrides, redirect_network_config, NetworkRedirectReport, NETWORK_CONFIG_PATH,
};
pub use pack_edit::{edit_pack_blks, read_pack_blk, AddedFile, BlkEdit};
pub use wt_exepatch::executable_version;
