use std::collections::BTreeMap;

use wt_vromfs::{
    build_container, build_image, get_file, parse_container, parse_image, put_file, read_archive,
    toggle_obfuscation, write_archive, ContainerInfo, Magic, PackType,
};

fn info(pack_type: PackType) -> ContainerInfo {
    ContainerInfo {
        magic: Magic::VRFs,
        platform: *b"win6",
        pack_type,
        extended: None,
        signature: Vec::new(),
    }
}

#[test]
fn container_roundtrip_for_every_pack_type() {
    let image: Vec<u8> = (0..4096u32).map(|value| (value % 251) as u8).collect();
    for pack_type in [PackType::ZstdNoCheck, PackType::Plain, PackType::Zstd] {
        let bytes = build_container(&info(pack_type), &image).expect("build");
        let parsed = parse_container(&bytes).expect("parse");
        assert_eq!(parsed.image, image);
        assert_eq!(parsed.info.pack_type, pack_type);
        assert_eq!(&parsed.info.platform, b"win6");
    }
}

#[test]
fn obfuscation_is_its_own_inverse() {
    let data: Vec<u8> = (0..100u32).map(|value| value as u8).collect();
    let once = toggle_obfuscation(&data);
    let twice = toggle_obfuscation(&once);
    assert_eq!(twice, data);
}

#[test]
fn image_roundtrip_with_and_without_digests() {
    let mut files = BTreeMap::new();
    files.insert("a.txt".to_string(), b"hello".to_vec());
    files.insert("dir/b.bin".to_string(), vec![0u8, 1, 2, 3, 4]);
    files.insert("nm".to_string(), vec![9u8, 8, 7]);

    for layout in [
        wt_vromfs::ImageLayout {
            has_digest_header: false,
            has_digests: false,
        },
        wt_vromfs::ImageLayout {
            has_digest_header: true,
            has_digests: false,
        },
        wt_vromfs::ImageLayout {
            has_digest_header: true,
            has_digests: true,
        },
    ] {
        let image = build_image(layout, &files).expect("build image");
        let parsed = parse_image(&image).expect("parse image");
        assert_eq!(parsed.layout, layout);
        assert_eq!(parsed.files, files);
    }
}

#[test]
fn archive_roundtrip_and_helpers() {
    let mut files = BTreeMap::new();
    files.insert("readme.txt".to_string(), b"stock".to_vec());
    let original = wt_vromfs::Archive {
        container: info(PackType::Zstd),
        layout: wt_vromfs::ImageLayout {
            has_digest_header: true,
            has_digests: true,
        },
        files,
    };

    let bytes = write_archive(&original).expect("write archive");
    let mut archive = read_archive(&bytes).expect("read archive");
    assert_eq!(get_file(&archive, "readme.txt").unwrap(), &b"stock"[..]);

    put_file(&mut archive, "added.txt", b"new".to_vec()).expect("put file");
    assert_eq!(get_file(&archive, "added.txt").unwrap(), &b"new"[..]);
    assert!(put_file(&mut archive, "Bad.txt", Vec::new()).is_err());
    assert!(put_file(&mut archive, "/abs.txt", Vec::new()).is_err());

    let bytes = write_archive(&archive).expect("write edited archive");
    let reread = read_archive(&bytes).expect("read edited archive");
    assert_eq!(reread.files, archive.files);
}
