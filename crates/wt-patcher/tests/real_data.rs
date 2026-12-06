//! Smoke tests against an installed copy of the game, opt-in through `WT_GAME_DIR` so the
//! repository never contains game files and CI stays green without one.

use std::fs;
use std::path::PathBuf;

use wt_blk::BlkValue;
use wt_patcher::{
    local_endpoint, read_pack_blk, rebuild_char_pack, rebuild_main_pack, redirect_addresses,
    ENGINE_SETTINGS_PATH, NETWORK_CONFIG_PATH,
};
use wt_vromfs::read_archive;

fn game_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("WT_GAME_DIR")?);
    dir.is_dir().then_some(dir)
}

#[test]
fn rewrites_a_real_char_pack() {
    let Some(game) = game_dir() else {
        eprintln!("WT_GAME_DIR is not set; skipping real-data smoke test");
        return;
    };
    let endpoint = local_endpoint(47115).unwrap();
    let stock = fs::read(game.join("char.vromfs.bin")).expect("read char.vromfs.bin");

    let result = rebuild_char_pack(&stock, &endpoint, false).expect("rebuild char pack");
    assert!(
        !result.network.addresses.is_empty(),
        "the stock network.blk has no server addresses to rewrite"
    );
    assert!(
        !result.network.environments.is_empty(),
        "the stock network.blk has no environment blocks"
    );

    let before = read_archive(&stock).unwrap();
    let after = read_archive(&result.pack).unwrap();
    assert_eq!(
        before.files.keys().collect::<Vec<_>>(),
        after.files.keys().collect::<Vec<_>>()
    );
    for (path, content) in &before.files {
        if path == NETWORK_CONFIG_PATH {
            continue;
        }
        assert_eq!(
            content,
            after.files.get(path).unwrap(),
            "{path} changed while only network.blk should"
        );
    }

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

    let result = rebuild_main_pack(&stock, &endpoint).expect("rebuild main pack");
    assert!(
        !result.addresses.is_empty(),
        "the stock settings.blk has no server addresses to rewrite"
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
}
