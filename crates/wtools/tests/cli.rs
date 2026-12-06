use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use wt_vromfs::{write_archive, Archive, ContainerInfo, ImageLayout, Magic, PackType};

fn temp_path(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    std::env::temp_dir().join(format!("wtools-test-{}-{stamp}-{name}", std::process::id()))
}

fn sample_archive(files: BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let archive = Archive {
        container: ContainerInfo {
            magic: Magic::VRFs,
            platform: *b"win6",
            pack_type: PackType::Zstd,
            extended: None,
            signature: Vec::new(),
        },
        layout: ImageLayout {
            has_digest_header: true,
            has_digests: true,
        },
        files,
    };
    write_archive(&archive).expect("write archive")
}

#[test]
fn guid_matches_the_library() {
    let output = Command::new(env!("CARGO_BIN_EXE_wtools"))
        .args(["guid", "wto_pack_test"])
        .output()
        .expect("run wtools");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        wt_blk::stable_guid("wto_pack_test")
    );
}

#[test]
fn lists_files_in_an_archive() {
    let mut files = BTreeMap::new();
    files.insert("a.txt".to_string(), b"hello".to_vec());
    let path = temp_path("list.vromfs.bin");
    fs::write(&path, sample_archive(files)).expect("write temp");

    let output = Command::new(env!("CARGO_BIN_EXE_wtools"))
        .arg("vromfs-list")
        .arg(&path)
        .output()
        .expect("run wtools");
    fs::remove_file(&path).ok();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("a.txt"));
    assert!(stdout.contains('5'));
}

#[test]
fn extract_refuses_path_traversal() {
    let mut files = BTreeMap::new();
    files.insert("../escape.txt".to_string(), b"nope".to_vec());
    let path = temp_path("evil.vromfs.bin");
    let out = temp_path("evil-out");
    fs::write(&path, sample_archive(files)).expect("write temp");

    let output = Command::new(env!("CARGO_BIN_EXE_wtools"))
        .arg("vromfs-extract")
        .arg(&path)
        .arg("--out")
        .arg(&out)
        .output()
        .expect("run wtools");
    fs::remove_file(&path).ok();
    fs::remove_dir_all(&out).ok();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unsafe archive path"));
}
