//! Smoke test against an installed copy of the game.
//!
//! The repository never contains game files, so this test is opt-in: set `WT_GAME_DIR` to the
//! War Thunder install directory and run `cargo test --workspace`. Without the variable it is
//! skipped, which keeps CI green while still letting contributors validate the parsers on real
//! data.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn game_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("WT_GAME_DIR")?);
    dir.is_dir().then_some(dir)
}

fn temp_dir(name: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    std::env::temp_dir().join(format!("wtools-real-{}-{stamp}-{name}", std::process::id()))
}

fn run(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wtools"))
        .args(args)
        .output()
        .expect("run wtools")
}

fn expect_success(output: &Output) {
    assert!(
        output.status.success(),
        "wtools failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn parses_a_real_char_pack() {
    let Some(game) = game_dir() else {
        eprintln!("WT_GAME_DIR is not set; skipping real-data smoke test");
        return;
    };
    let pack = game.join("char.vromfs.bin");
    assert!(
        pack.is_file(),
        "WT_GAME_DIR does not contain char.vromfs.bin: {}",
        pack.display()
    );

    let out = temp_dir("char");
    let pack_arg = pack.as_os_str();
    let out_arg = out.as_os_str();

    let list = run(&["vromfs-list".as_ref(), pack_arg]);
    expect_success(&list);
    assert!(String::from_utf8_lossy(&list.stdout).contains("config/network.blk"));

    let extract = run(&["vromfs-extract".as_ref(), pack_arg, "-o".as_ref(), out_arg]);
    expect_success(&extract);

    let network = out.join("config").join("network.blk");
    let names = out.join("nm");
    assert!(network.is_file());
    assert!(names.is_file());

    let text = run(&[
        "blk-text".as_ref(),
        network.as_os_str(),
        "--shared".as_ref(),
        names.as_os_str(),
    ]);
    expect_success(&text);
    let text = String::from_utf8(text.stdout).expect("text output is UTF-8");
    assert!(text.contains("curCircuit:t=\"production\""));

    // Decode from the shared-name form, write a self-contained BLK, read it back.
    let normalized = out.join("network.self-contained.blk");
    let reencode = run(&[
        "blk-reencode".as_ref(),
        network.as_os_str(),
        "--shared".as_ref(),
        names.as_os_str(),
        "-o".as_ref(),
        normalized.as_os_str(),
    ]);
    expect_success(&reencode);

    let again = run(&["blk-text".as_ref(), normalized.as_os_str()]);
    expect_success(&again);
    assert_eq!(String::from_utf8_lossy(&again.stdout), text);

    fs::remove_dir_all(&out).ok();
}

#[test]
fn round_trips_a_real_pack() {
    let Some(game) = game_dir() else {
        eprintln!("WT_GAME_DIR is not set; skipping real-data smoke test");
        return;
    };
    let pack = game.join("char.vromfs.bin");
    if !pack.is_file() {
        eprintln!("{} is missing; skipping", pack.display());
        return;
    }

    let out = temp_dir("repack");
    let pack_arg = pack.as_os_str();
    let out_arg = out.as_os_str();
    let extract = run(&["vromfs-extract".as_ref(), pack_arg, "-o".as_ref(), out_arg]);
    expect_success(&extract);

    // Replacing a file with its own bytes must preserve every entry byte for byte.
    let network = out.join("config").join("network.blk");
    let repacked = out.join("char.repacked.vromfs.bin");
    let put = run(&[
        "vromfs-put".as_ref(),
        pack_arg,
        "config/network.blk".as_ref(),
        network.as_os_str(),
        "-o".as_ref(),
        repacked.as_os_str(),
    ]);
    expect_success(&put);

    let second = out.join("second");
    let second_arg = second.as_os_str();
    let extract = run(&[
        "vromfs-extract".as_ref(),
        repacked.as_os_str(),
        "-o".as_ref(),
        second_arg,
    ]);
    expect_success(&extract);

    let extra = [repacked.clone(), second.clone()];
    let mut original: Vec<_> = walk(&out)
        .into_iter()
        .filter(|path| !extra.iter().any(|skip| path.starts_with(skip)))
        .collect();
    original.sort();
    assert!(original.len() > 20, "expected a full pack");

    for path in original {
        let relative = path.strip_prefix(&out).expect("under out");
        let other = second.join(relative);
        assert_eq!(
            fs::read(&path).expect("read original"),
            fs::read(&other).expect("read repacked"),
            "{} changed after repacking",
            path.display()
        );
    }

    fs::remove_dir_all(&out).ok();
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else if path.is_file() {
            files.push(path);
        }
    }
    files
}
