//! Cloud settings: the `online_storage` / `generalBlk` files the client keeps in its own save
//! and syncs through `cln_get_meta_blk`, `cln_get_general_blk`, `cln_set_general_blk` and
//! `cln_bulk_set_gblk`.
//!
//! Files live per player under `<data folder>/saves/<user id>/cloud-settings/`:
//! `GBT_GENERAL_SETTINGS.blk` and the other `GeneralBlk` types, plus `meta.json` with each
//! block's version and content hash. When an account has no settings yet, version 1 is seeded
//! once with the fuel and ammo HUD indicators set to "Always".
//!
//! Ported from WT-Offline `apps/server/src/cloud-settings/cloud-settings-store.ts` and
//! `apps/server/src/char/pbbd-stream.ts` (AGPL-3.0-or-later).

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use wt_blk::{decode_blk, empty_block, encode_blk, ensure_block, find_block, set_param, BlkBlock};

use crate::error::Result;
use crate::profile::{int_field, set_int, string_field};
use crate::saves::write_atomic;
use crate::util::{hex_encode, iso_time_now};

pub const GENERAL_BLK_TYPES: [&str; 3] = [
    "GBT_GENERAL_STORAGE",
    "GBT_GENERAL_SETTINGS",
    "GBT_GENERAL_MACHINE_SETTINGS",
];

/// Compression methods advertised in `cln_get_meta_blk`. `zstd` comes first so the client
/// picks plain Zstandard frames.
pub const SUPPORTED_CLOUD_COMPRESSIONS: &str = "zstd;zlib;gzip";

/// The `PBBD` magic, little-endian: the four bytes "PBBD".
const PBBD_MAGIC: u32 = 0x4442_4250;
const HUD_SHOW_ALWAYS: i32 = 2;
const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredBlockMeta {
    version: i32,
    content_hash: String,
    updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CloudSettingsMetaFile {
    #[serde(default = "default_format_version")]
    format_version: u32,
    #[serde(default)]
    blocks: BTreeMap<String, StoredBlockMeta>,
}

fn default_format_version() -> u32 {
    FORMAT_VERSION
}

impl Default for CloudSettingsMetaFile {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            blocks: BTreeMap::new(),
        }
    }
}

/// One accepted `GeneralBlk` upload.
#[derive(Debug, Clone)]
pub struct GblkUpload {
    pub blk_type: String,
    pub version: i32,
    pub content_hash: String,
    pub container: BlkBlock,
}

pub fn is_supported_general_blk_type(blk_type: &str) -> bool {
    GENERAL_BLK_TYPES.contains(&blk_type)
}

pub struct CloudSettingsStore {
    saves_root: PathBuf,
}

impl CloudSettingsStore {
    pub fn new(data_folder: &Path) -> Self {
        Self {
            saves_root: data_folder.join(crate::saves::SAVES_FOLDER),
        }
    }

    /// The metadata answer (`generalBlkMeta`): machine hash, compression negotiation, the
    /// schema of every supported block and the saved versions and hashes.
    pub fn build_meta_blk(&self, user_id: Option<&str>, block_name: Option<&str>) -> BlkBlock {
        let valid_user = user_id.filter(|id| is_valid_user_id(id));
        if let Some(user_id) = valid_user {
            self.ensure_default_general_settings(user_id);
        }
        let mut meta = empty_block(block_name.unwrap_or(""));
        set_param(
            &mut meta,
            "machineHash",
            wt_blk::BlkValue::String(format!("hhh{}", user_id.unwrap_or("0")).into()),
        );
        set_param(
            &mut meta,
            "compressionSupported",
            wt_blk::BlkValue::String(SUPPORTED_CLOUD_COMPRESSIONS.into()),
        );

        let saved = valid_user
            .map(|user_id| self.load_meta(user_id).blocks)
            .unwrap_or_default();
        let schema_index = {
            ensure_block(&mut meta, "__schema");
            meta.blocks
                .iter()
                .position(|block| block.name == "__schema")
                .expect("just ensured")
        };
        for blk_type in GENERAL_BLK_TYPES {
            let entry = ensure_block(&mut meta.blocks[schema_index], blk_type);
            set_param(entry, "perMachine", wt_blk::BlkValue::Bool(false));
        }
        for blk_type in GENERAL_BLK_TYPES {
            if let Some(saved_entry) = saved.get(blk_type) {
                if saved_entry.version > 0 {
                    let type_block = ensure_block(&mut meta, blk_type);
                    set_int(type_block, "version", saved_entry.version);
                    set_param(
                        type_block,
                        "contentHash",
                        wt_blk::BlkValue::String(saved_entry.content_hash.clone().into()),
                    );
                }
            }
        }
        meta
    }

    /// The stored `ContainerBlk` (`version:i`, `content { ... }`), or `None` when missing.
    pub fn load_container(&self, user_id: &str, blk_type: &str) -> Option<BlkBlock> {
        if !is_valid_user_id(user_id) || !is_supported_general_blk_type(blk_type) {
            return None;
        }
        if blk_type == "GBT_GENERAL_SETTINGS" {
            self.ensure_default_general_settings(user_id);
        }
        let path = self.blk_path(user_id, blk_type);
        let bytes = fs::read(path).ok()?;
        decode_blk(&bytes, None).ok()
    }

    /// Store one upload; returns `false` for an unknown user or unsupported block type.
    pub fn save_upload(&self, user_id: &str, upload: &GblkUpload) -> bool {
        if !is_valid_user_id(user_id) || !is_supported_general_blk_type(&upload.blk_type) {
            return false;
        }
        if !self.save_upload_inner(user_id, upload) {
            return false;
        }
        true
    }

    fn save_upload_inner(&self, user_id: &str, upload: &GblkUpload) -> bool {
        if let Err(error) = fs::create_dir_all(self.folder_of(user_id)) {
            eprintln!("[cloud-settings] creating the settings folder failed: {error}");
            return false;
        }
        let mut meta = self.load_meta(user_id);
        let next_version = upload.version.max(1);
        let mut container = upload.container.clone();
        set_int(&mut container, "version", next_version);
        let encoded = match encode_blk(&container) {
            Ok(encoded) => encoded,
            Err(error) => {
                eprintln!(
                    "[cloud-settings] encoding {} failed: {error}",
                    upload.blk_type
                );
                return false;
            }
        };
        if let Err(error) = write_atomic(&self.blk_path(user_id, &upload.blk_type), &encoded) {
            eprintln!(
                "[cloud-settings] saving {} failed: {error}",
                upload.blk_type
            );
            return false;
        }
        meta.blocks.insert(
            upload.blk_type.clone(),
            StoredBlockMeta {
                version: next_version,
                content_hash: upload.content_hash.clone(),
                updated_at: iso_time_now(),
            },
        );
        match serde_json::to_string_pretty(&meta) {
            Ok(text) => {
                if let Err(error) = write_atomic(&self.meta_path(user_id), text.as_bytes()) {
                    eprintln!("[cloud-settings] saving meta.json failed: {error}");
                    return false;
                }
                true
            }
            Err(error) => {
                eprintln!("[cloud-settings] writing meta.json failed: {error}");
                false
            }
        }
    }

    pub fn save_bulk_uploads(&self, user_id: &str, uploads: &[GblkUpload]) -> usize {
        uploads
            .iter()
            .filter(|upload| self.save_upload(user_id, upload))
            .count()
    }

    fn ensure_default_general_settings(&self, user_id: &str) {
        let path = self.blk_path(user_id, "GBT_GENERAL_SETTINGS");
        if path.exists() {
            return;
        }
        let (container, content_hash) = default_general_settings();
        let upload = GblkUpload {
            blk_type: "GBT_GENERAL_SETTINGS".to_string(),
            version: 1,
            content_hash,
            container,
        };
        self.save_upload_inner(user_id, &upload);
    }

    fn load_meta(&self, user_id: &str) -> CloudSettingsMetaFile {
        let path = self.meta_path(user_id);
        let Ok(text) = fs::read_to_string(path) else {
            return CloudSettingsMetaFile::default();
        };
        match serde_json::from_str::<CloudSettingsMetaFile>(&text) {
            Ok(mut meta) => {
                meta.format_version = FORMAT_VERSION;
                meta
            }
            Err(_) => CloudSettingsMetaFile::default(),
        }
    }

    fn folder_of(&self, user_id: &str) -> PathBuf {
        self.saves_root.join(user_id).join("cloud-settings")
    }

    fn meta_path(&self, user_id: &str) -> PathBuf {
        self.folder_of(user_id).join("meta.json")
    }

    fn blk_path(&self, user_id: &str, blk_type: &str) -> PathBuf {
        self.folder_of(user_id).join(format!("{blk_type}.blk"))
    }
}

/// The seeded settings: fuel and ammo HUD indicators visible ("Always").
fn default_general_settings() -> (BlkBlock, String) {
    let mut content = empty_block("content");
    let settings = ensure_block(ensure_block(&mut content, "profile"), "settings");
    set_int(settings, "hudShowFuel", HUD_SHOW_ALWAYS);
    set_int(settings, "hudShowAmmo", HUD_SHOW_ALWAYS);
    let content_hash = compute_content_hash(&content);

    let mut container = empty_block("");
    set_int(&mut container, "version", 1);
    container.blocks.push(content);
    (container, content_hash)
}

pub fn is_valid_user_id(user_id: &str) -> bool {
    !user_id.is_empty() && user_id.bytes().all(|byte| byte.is_ascii_digit())
}

/// The `PBBD` batch stream magic and version used by `cln_bulk_set_gblk`.
pub fn is_pbbd_stream(bytes: &[u8]) -> bool {
    bytes.len() >= 8
        && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == PBBD_MAGIC
        && u16::from_le_bytes([bytes[4], bytes[5]]) == 1
}

/// Unpack the cloud settings container of a `cln_set_general_blk` request.
pub fn unpack_cloud_blk(bytes: &[u8], compr_header: Option<&str>) -> Option<BlkBlock> {
    if bytes.is_empty() {
        return None;
    }
    let raw = decompress_cloud_bytes(bytes, compr_header)?;
    if raw.is_empty() {
        return None;
    }
    decode_blk(&raw, None).ok()
}

fn decompress_cloud_bytes(bytes: &[u8], compr_header: Option<&str>) -> Option<Vec<u8>> {
    let method = compr_header.map(|value| value.trim().to_ascii_lowercase());
    let result = match method.as_deref() {
        Some("zstd") => zstd::decode_all(bytes).ok(),
        Some("zlib") => {
            if bytes.len() > 4 {
                inflate_zlib(&bytes[4..])
            } else {
                None
            }
        }
        Some("gzip") => inflate_gzip(bytes),
        Some("none") | None => unpack_marked(bytes).or_else(|| Some(bytes.to_vec())),
        Some(_) => unpack_marked(bytes),
    };
    result.or_else(|| unpack_marked(bytes))
}

/// `i` (none), `Z` (zstd), `z` (zlib) and gzip (the stream's own first byte is the marker).
fn unpack_marked(bytes: &[u8]) -> Option<Vec<u8>> {
    match *bytes.first()? {
        0x69 => Some(bytes[1..].to_vec()),
        0x5a => zstd::decode_all(&bytes[1..]).ok(),
        0x7a => inflate_zlib(&bytes[1..]),
        0x1f => inflate_gzip(bytes),
        _ => None,
    }
}

fn inflate_zlib(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = flate2::read::ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).ok()?;
    Some(out)
}

fn inflate_gzip(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = flate2::read::GzDecoder::new(bytes);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).ok()?;
    Some(out)
}

/// Parse the `store_gblk` items out of a `cln_bulk_set_gblk` PBBD stream.
pub fn parse_pbbd_bulk_uploads(bytes: &[u8]) -> Vec<GblkUpload> {
    if !is_pbbd_stream(bytes) {
        return Vec::new();
    }
    let chunks = read_pbbd_chunks(bytes);
    let mut uploads = Vec::new();
    let mut index = 0;
    while index < chunks.len() {
        let Some(meta) = chunks[index].as_ref() else {
            index += 1;
            continue;
        };
        let desc = string_field(meta, "desc");
        if desc == Some("store_gblk") {
            let candidate = chunks.get(index + 1).and_then(Option::as_ref);
            index += 2;
            let Some(blk_type) = string_field(meta, "blkType").filter(|value| !value.is_empty())
            else {
                continue;
            };
            let Some(candidate) = candidate else {
                continue;
            };
            let fallback_version = int_field(meta, "version").unwrap_or(1);
            let fallback_version = if fallback_version == 0 {
                1
            } else {
                fallback_version
            };
            let normalized = normalize_container_blk(candidate, fallback_version as i32);
            let content_hash = string_field(meta, "contentHash")
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| compute_content_hash(&normalized.content));
            uploads.push(GblkUpload {
                blk_type: blk_type.to_string(),
                version: normalized.version,
                content_hash,
                container: normalized.container,
            });
        } else if desc == Some("bigquery") || desc == Some("logout") {
            index += 2;
        } else {
            index += 1;
        }
    }
    uploads
}

fn read_pbbd_chunks(bytes: &[u8]) -> Vec<Option<BlkBlock>> {
    let chunk_count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    let mut chunks = Vec::with_capacity(chunk_count);
    let mut offset = 8usize;
    for _ in 0..chunk_count {
        if offset + 5 > bytes.len() {
            break;
        }
        let payload_len = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let marker = bytes[offset + 4];
        offset += 5;
        if offset + payload_len > bytes.len() {
            break;
        }
        let payload = &bytes[offset..offset + payload_len];
        offset += payload_len;
        chunks.push(decode_marked_chunk(marker, payload));
    }
    chunks
}

fn decode_marked_chunk(marker: u8, payload: &[u8]) -> Option<BlkBlock> {
    if payload.is_empty() {
        return Some(empty_block(""));
    }
    let raw = match marker {
        0x69 => payload.to_vec(),
        0x5a => zstd::decode_all(payload).ok()?,
        0x7a => {
            if payload.len() > 4 {
                inflate_zlib(&payload[4..])?
            } else {
                return None;
            }
        }
        0x1f => inflate_gzip(payload)?,
        _ => return None,
    };
    decode_blk(&raw, None).ok()
}

/// `version` and the `content` block of a container, rebuilt from the client's upload.
pub struct NormalizedContainer {
    pub version: i32,
    pub content: BlkBlock,
    pub container: BlkBlock,
}

pub fn normalize_container_blk(incoming: &BlkBlock, fallback_version: i32) -> NormalizedContainer {
    let existing_content = find_block(incoming, "content");
    let raw_version = int_field(incoming, "version").unwrap_or(i64::from(fallback_version)) as i32;
    let version = if raw_version > 0 {
        raw_version
    } else {
        fallback_version.max(1)
    };
    let content = clone_as_content(existing_content.unwrap_or(incoming));
    let container = build_container_blk(version, &content);
    NormalizedContainer {
        version,
        content,
        container,
    }
}

pub fn build_container_blk(version: i32, content: &BlkBlock) -> BlkBlock {
    let mut container = empty_block("");
    set_param(
        &mut container,
        "version",
        wt_blk::BlkValue::Int(version.max(1)),
    );
    container.blocks.push(clone_as_content(content));
    container
}

fn clone_as_content(source: &BlkBlock) -> BlkBlock {
    BlkBlock {
        name: "content".into(),
        params: source.params.clone(),
        blocks: source.blocks.clone(),
    }
}

pub fn compute_content_hash(content: &BlkBlock) -> String {
    let mut root_copy = empty_block("");
    root_copy.params = content.params.clone();
    root_copy.blocks = content.blocks.clone();
    let bytes = encode_blk(&root_copy).unwrap_or_default();
    let mut hasher = Md5::new();
    hasher.update(&bytes);
    hex_encode(&hasher.finalize())
}

/// Read a container file written by `save_upload` back; used by tests and diagnostics.
pub fn read_container(path: &Path) -> Result<BlkBlock> {
    decode_blk(&fs::read(path)?, None)
        .map_err(|error| crate::error::ServerError::Message(format!("{}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{bool_field, set_string};

    #[test]
    fn meta_lists_the_schema_and_seeds_the_default_settings() {
        let folder = tempfile::tempdir().unwrap();
        let store = CloudSettingsStore::new(folder.path());
        let meta = store.build_meta_blk(Some("100000001"), Some("generalBlkMeta"));
        assert_eq!(meta.name, "generalBlkMeta");
        assert_eq!(string_field(&meta, "machineHash"), Some("hhh100000001"));
        assert_eq!(
            string_field(&meta, "compressionSupported"),
            Some(SUPPORTED_CLOUD_COMPRESSIONS)
        );
        let schema = find_block(&meta, "__schema").unwrap();
        assert_eq!(schema.blocks.len(), 3);
        let settings = find_block(&meta, "GBT_GENERAL_SETTINGS").unwrap();
        assert_eq!(int_field(settings, "version"), Some(1));
        assert!(folder
            .path()
            .join("saves")
            .join("100000001")
            .join("cloud-settings")
            .join("GBT_GENERAL_SETTINGS.blk")
            .is_file());
        let container = store
            .load_container("100000001", "GBT_GENERAL_SETTINGS")
            .unwrap();
        assert_eq!(int_field(&container, "version"), Some(1));
        let content = find_block(&container, "content").unwrap();
        let hud = find_block(find_block(content, "profile").unwrap(), "settings").unwrap();
        assert_eq!(int_field(hud, "hudShowFuel"), Some(2));
        assert_eq!(int_field(hud, "hudShowAmmo"), Some(2));
    }

    #[test]
    fn an_upload_round_trips_and_updates_the_meta_hash() {
        let folder = tempfile::tempdir().unwrap();
        let store = CloudSettingsStore::new(folder.path());
        let _ = store.build_meta_blk(Some("100000001"), None);

        let mut content = empty_block("content");
        set_string(&mut content, "skin", "winter");
        let container = build_container_blk(1, &content);
        let hash = compute_content_hash(&content);
        assert!(store.save_upload(
            "100000001",
            &GblkUpload {
                blk_type: "GBT_GENERAL_STORAGE".to_string(),
                version: 4,
                content_hash: hash.clone(),
                container,
            }
        ));
        let loaded = store
            .load_container("100000001", "GBT_GENERAL_STORAGE")
            .unwrap();
        assert_eq!(int_field(&loaded, "version"), Some(4));
        assert_eq!(
            string_field(find_block(&loaded, "content").unwrap(), "skin"),
            Some("winter")
        );
        let meta = store.load_meta("100000001");
        let saved = meta.blocks.get("GBT_GENERAL_STORAGE").unwrap();
        assert_eq!(saved.version, 4);
        assert_eq!(saved.content_hash, hash);
        assert!(!saved.updated_at.is_empty());
        assert!(!store.save_upload(
            "not-a-user",
            &GblkUpload {
                blk_type: "GBT_GENERAL_STORAGE".to_string(),
                version: 1,
                content_hash: String::new(),
                container: empty_block(""),
            }
        ));
        assert!(!store.save_upload(
            "100000001",
            &GblkUpload {
                blk_type: "OTHER".to_string(),
                version: 1,
                content_hash: String::new(),
                container: empty_block(""),
            }
        ));
    }

    #[test]
    fn containers_are_normalized_and_hashed_like_the_client() {
        let mut content = empty_block("content");
        set_string(&mut content, "k", "v");
        let container = build_container_blk(3, &content);
        let normalized = normalize_container_blk(&container, 1);
        assert_eq!(normalized.version, 3);
        assert_eq!(normalized.content.name.as_str(), Some("content"));
        assert_eq!(compute_content_hash(&normalized.content).len(), 32);

        let upload = normalize_container_blk(&content, 2);
        assert_eq!(upload.version, 2);
        assert_eq!(upload.container.blocks.len(), 1);
    }

    #[test]
    fn pbbd_streams_unpack_store_items() {
        let mut content = empty_block("content");
        set_string(&mut content, "id", "x");
        let block_bytes = encode_blk(&content).unwrap();

        let mut meta = empty_block("");
        set_string(&mut meta, "desc", "store_gblk");
        set_string(&mut meta, "blkType", "GBT_GENERAL_MACHINE_SETTINGS");
        set_param(&mut meta, "version", wt_blk::BlkValue::Int(7));
        let meta_bytes = encode_blk(&meta).unwrap();

        let mut stream = Vec::new();
        stream.extend_from_slice(&PBBD_MAGIC.to_le_bytes());
        stream.extend_from_slice(&1u16.to_le_bytes());
        stream.extend_from_slice(&2u16.to_le_bytes());
        for payload in [&meta_bytes, &block_bytes] {
            stream.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            stream.push(0x69);
            stream.extend_from_slice(payload);
        }
        assert!(is_pbbd_stream(&stream));
        let uploads = parse_pbbd_bulk_uploads(&stream);
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].blk_type, "GBT_GENERAL_MACHINE_SETTINGS");
        assert_eq!(uploads[0].version, 7);
        assert_eq!(
            string_field(find_block(&uploads[0].container, "content").unwrap(), "id"),
            Some("x")
        );
        assert!(!is_pbbd_stream(b"PBBD"));
    }

    #[test]
    fn compressed_cloud_bodies_are_accepted() {
        let mut content = empty_block("content");
        set_string(&mut content, "mode", "zstd");
        let bytes = encode_blk(&content).unwrap();
        let compressed = zstd::encode_all(&bytes[..], 3).unwrap();
        let decoded = unpack_cloud_blk(&compressed, Some("zstd")).unwrap();
        assert_eq!(string_field(&decoded, "mode"), Some("zstd"));
        let marked = unpack_cloud_blk(&bytes, None).unwrap();
        assert_eq!(string_field(&marked, "mode"), Some("zstd"));
        assert!(unpack_cloud_blk(&[0xff, 0x00], None).is_none());
    }

    #[test]
    fn timestamps_look_like_iso_8601() {
        let text = iso_time_now();
        assert_eq!(text.len(), 24);
        assert!(text.ends_with('Z'));
        assert_eq!(&text[4..5], "-");
    }

    #[test]
    fn bool_params_survive_a_meta_round_trip() {
        let folder = tempfile::tempdir().unwrap();
        let store = CloudSettingsStore::new(folder.path());
        let meta = store.build_meta_blk(None, None);
        let schema = find_block(&meta, "__schema").unwrap();
        let entry = find_block(schema, "GBT_GENERAL_STORAGE").unwrap();
        assert_eq!(bool_field(entry, "perMachine"), Some(false));
    }
}
