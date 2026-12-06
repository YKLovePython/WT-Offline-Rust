//! Smoke tests against an installed copy of the game, opt-in through `WT_GAME_DIR` so the
//! repository never contains game files and CI stays green without one.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use wt_blk::{find_block, find_param, BlkValue};
use wt_patcher::{
    blocking_failures, load_gui_patches, local_endpoint, read_pack_blk, rebuild_char_pack,
    rebuild_gui_pack, rebuild_main_pack, redirect_addresses, CharPackOptions, DECALS_INDEX_PATH,
    ENGINE_SETTINGS_PATH, GAME_SETTINGS_PATH, GUI_CONFIG_PATH, GUI_PACK, NETWORK_CONFIG_PATH,
    OFFLINE_FEATURES, SKINS_INDEX_PATH,
};
use wt_vromfs::read_archive;

fn game_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("WT_GAME_DIR")?);
    dir.is_dir().then_some(dir)
}

/// Patch definitions are not part of the repository; point this at a patch set that has gui/.
fn patch_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("WT_PATCH_DIR")?);
    dir.join("gui").is_dir().then_some(dir)
}

#[test]
fn rewrites_a_real_char_pack() {
    let Some(game) = game_dir() else {
        eprintln!("WT_GAME_DIR is not set; skipping real-data smoke test");
        return;
    };
    let endpoint = local_endpoint(47115).unwrap();
    let stock = fs::read(game.join("char.vromfs.bin")).expect("read char.vromfs.bin");

    let result = rebuild_char_pack(
        &stock,
        &endpoint,
        CharPackOptions {
            placeholder_decals: true,
            local_registration: false,
        },
    )
    .expect("rebuild char pack");
    assert!(
        !result.network.addresses.is_empty(),
        "the stock network.blk has no server addresses to rewrite"
    );
    assert!(
        !result.network.environments.is_empty(),
        "the stock network.blk has no environment blocks"
    );
    assert!(
        !result.features.is_empty(),
        "the stock game_settings.blk already gives everyone every offline feature"
    );
    assert!(
        result.revealed_vehicles > 0,
        "the stock shop.blk hides no vehicle, so there is nothing to reveal"
    );
    assert!(
        result.placeholder_decals.unwrap_or(0) > 0,
        "the stock decals.blk lists no decal"
    );

    let before = read_archive(&stock).unwrap();
    let after = read_archive(&result.pack).unwrap();
    let edited = [NETWORK_CONFIG_PATH, GAME_SETTINGS_PATH, "config/shop.blk"];
    for (path, content) in &before.files {
        if edited.contains(&path.as_str()) {
            continue;
        }
        assert_eq!(
            content,
            after.files.get(path).unwrap(),
            "{path} changed although only network.blk, game_settings.blk and shop.blk should"
        );
    }
    assert!(after.files.contains_key(DECALS_INDEX_PATH));
    assert!(after.files.contains_key(SKINS_INDEX_PATH));
    assert_eq!(
        after.files.len(),
        before.files.len() + 2,
        "the rebuild should add exactly the two decal index files"
    );

    let settings = read_pack_blk(&result.pack, GAME_SETTINGS_PATH).unwrap();
    let features = find_block(&settings, "features").expect("game_settings.blk has features");
    for name in OFFLINE_FEATURES {
        let feature = find_block(features, name).expect("offline feature exists");
        let condition = find_param(feature, "condition").expect("feature has a condition");
        assert_eq!(condition.value, BlkValue::String("".into()), "{name}");
    }

    let shop = read_pack_blk(&result.pack, "config/shop.blk").unwrap();
    let mut hidden = 0;
    for country in &shop.blocks {
        count_hidden(country, &mut hidden);
    }
    assert_eq!(
        hidden, 0,
        "shop.blk still hides vehicles behind research or a sale"
    );

    let mut network = read_pack_blk(&result.pack, NETWORK_CONFIG_PATH).unwrap();
    assert!(
        redirect_addresses(&mut network, &endpoint, &[]).is_empty(),
        "a second rewrite still changes addresses, so the first was incomplete"
    );
    for block in &network.blocks {
        let has_char_server = block.params.iter().any(|param| param.name == "charServer");
        if !has_char_server {
            continue;
        }
        let ssl = block
            .params
            .iter()
            .find(|param| param.name == "enableSslCertCheck")
            .expect("enableSslCertCheck is set");
        assert_eq!(ssl.value, BlkValue::Bool(false));
        let store = block
            .params
            .iter()
            .find(|param| param.name == "webstoreURL")
            .expect("webstoreURL is set");
        assert_eq!(
            store.value,
            BlkValue::String("auto_local http://127.0.0.1:47115/store".into())
        );
    }
}

#[test]
fn rewrites_a_real_main_pack() {
    let Some(game) = game_dir() else {
        eprintln!("WT_GAME_DIR is not set; skipping real-data smoke test");
        return;
    };
    let endpoint = local_endpoint(47115).unwrap();
    let stock = fs::read(game.join("aces.vromfs.bin")).expect("read aces.vromfs.bin");

    let result = rebuild_main_pack(&stock, &endpoint, &[]).expect("rebuild main pack");
    assert!(
        !result.addresses.is_empty(),
        "the stock settings.blk has no server addresses to rewrite"
    );
    assert_eq!(
        result.bundle_guids,
        wt_patcher::EXTRA_STORE_BUNDLE_GUIDS.len(),
        "the premium store bundles should always be registered"
    );

    let mut settings = read_pack_blk(&result.pack, ENGINE_SETTINGS_PATH).unwrap();
    let network = settings
        .blocks
        .iter_mut()
        .find(|block| block.name == "network")
        .expect("settings.blk has a network block");
    assert!(
        redirect_addresses(network, &endpoint, &["network"]).is_empty(),
        "a second rewrite still changes addresses, so the first was incomplete"
    );

    let gui = read_pack_blk(&result.pack, GUI_CONFIG_PATH).unwrap();
    let guid = find_block(find_block(&gui, "bundles").unwrap(), "guid").unwrap();
    let premium = find_param(guid, "wto_prem_20d").expect("premium bundle GUID is registered");
    assert_eq!(
        premium.value,
        BlkValue::String("A1E00020-5754-4F46-8F00-000000000020".into())
    );
}

fn count_hidden(block: &wt_blk::BlkBlock, hidden: &mut usize) {
    for entry in &block.blocks {
        if entry.params.iter().any(|param| {
            param.name == "showOnlyWhenResearch" || param.name == "showOnlyWhenAvailableForPurchase"
        }) {
            *hidden += 1;
        }
        count_hidden(entry, hidden);
    }
}

#[test]
fn applies_a_real_gui_patch_set() {
    let (Some(game), Some(patches_root)) = (game_dir(), patch_dir()) else {
        eprintln!("WT_GAME_DIR or WT_PATCH_DIR is not set; skipping the GUI patch smoke test");
        return;
    };
    let endpoint = local_endpoint(47115).unwrap();
    let stock = fs::read(game.join(GUI_PACK)).expect("read gui.vromfs.bin");

    let patches = load_gui_patches(&patches_root.join("gui")).expect("load GUI patches");
    let result =
        rebuild_gui_pack(&stock, &endpoint, &patches_root.join("gui")).expect("rebuild gui pack");
    assert!(
        !result.applied.is_empty(),
        "no GUI patch applies to this game build"
    );
    assert!(
        blocking_failures(&result.failures).is_empty(),
        "an essential GUI patch is unavailable: {:?}",
        blocking_failures(&result.failures)
    );
    assert_eq!(
        result.applied.len() + result.failures.len(),
        patches.len(),
        "every patch is either applied or listed as a failure, never both"
    );

    // Only the scripts of applied variants change; every other file is kept byte for byte.
    let changed: BTreeSet<&str> = result
        .applied
        .iter()
        .flat_map(|applied| {
            patches
                .iter()
                .find(|patch| patch.id == applied.patch_id)
                .expect("applied patch is in the loaded set")
                .variants
                .iter()
                .filter(|variant| variant.written_for == applied.variant)
                .map(|variant| variant.file.as_str())
        })
        .collect();
    let before = read_archive(&stock).unwrap();
    let after = read_archive(&result.pack).unwrap();
    assert_eq!(
        before.files.keys().collect::<Vec<_>>(),
        after.files.keys().collect::<Vec<_>>()
    );
    for (path, content) in &before.files {
        if changed.contains(path.as_str()) {
            assert_ne!(
                content,
                after.files.get(path).unwrap(),
                "{path} is the target of an applied patch but is unchanged"
            );
        } else {
            assert_eq!(
                content,
                after.files.get(path).unwrap(),
                "{path} changed although no applied patch targets it"
            );
        }
    }
}
