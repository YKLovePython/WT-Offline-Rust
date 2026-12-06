//! Rebuild gui.vromfs.bin by applying the script patch definitions in the GUI patch folder
//! (format in `gui_patch.rs`).
//!
//! A variant applies when every one of its edits finds its stock text exactly once in the
//! current script; exactly one variant of a patch must apply. A patch with no applicable
//! variant is left out whole, never half applied, and listed with the features it covers, the
//! same way an unavailable exe patch is; the other patches are applied.

use std::path::Path;

use wt_exepatch::{choose_variant, Error, ErrorKind, PatchFailure, Variant};
use wt_vromfs::{put_file, read_archive, write_archive, Archive};

use crate::endpoint::LocalEndpoint;
use crate::error::Result;
use crate::gui_patch::{load_gui_patches, GuiScriptVariant};

const ENDPOINT_PLACEHOLDER: &str = "{{LOCAL_ENDPOINT}}";

#[derive(Debug, Clone)]
pub struct AppliedGuiPatch {
    pub patch_id: String,
    pub variant: String,
}

#[derive(Debug, Clone, Default)]
pub struct GuiPackResult {
    /// The data pack with every applicable patch written.
    pub pack: Vec<u8>,
    pub applied: Vec<AppliedGuiPatch>,
    pub failures: Vec<PatchFailure>,
}

impl Variant for GuiScriptVariant {
    fn written_for(&self) -> &str {
        &self.written_for
    }
}

pub fn rebuild_gui_pack(
    stock_pack: &[u8],
    endpoint: &LocalEndpoint,
    patches_folder: &Path,
) -> Result<GuiPackResult> {
    let patches = load_gui_patches(patches_folder)?;
    let mut archive = read_archive(stock_pack)?;
    let host_port_text = endpoint.host_port();
    let mut applied = Vec::new();
    let mut failures = Vec::new();

    for patch in &patches {
        match choose_variant(&patch.variants, |variant| {
            patched_script(&archive, variant, &host_port_text)
        }) {
            Ok(chosen) => {
                put_file(
                    &mut archive,
                    &chosen.variant.file,
                    chosen.value.into_bytes(),
                )?;
                applied.push(AppliedGuiPatch {
                    patch_id: patch.id.clone(),
                    variant: chosen.variant.written_for.clone(),
                });
            }
            Err(error) if error.kind() == ErrorKind::Format => return Err(error.into()),
            Err(error) => failures.push(PatchFailure {
                patch_id: patch.id.clone(),
                features: patch.features.clone(),
                reason: error.to_string(),
            }),
        }
    }

    Ok(GuiPackResult {
        pack: write_archive(&archive)?,
        applied,
        failures,
    })
}

/// The target script with every edit of `variant` made. Every edit is applied to a candidate
/// string; the script is written only if all of them succeed.
fn patched_script(
    archive: &Archive,
    variant: &GuiScriptVariant,
    host_port_text: &str,
) -> std::result::Result<String, Error> {
    let bytes = archive
        .files
        .get(&variant.file)
        .ok_or_else(|| Error::locate(format!("the data pack has no script {}", variant.file)))?;
    let mut current = String::from_utf8_lossy(bytes).into_owned();
    let newline = if current.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    for (index, edit) in variant.edits.iter().enumerate() {
        let replacement = edit
            .replace
            .replace('\n', newline)
            .replace(ENDPOINT_PLACEHOLDER, host_port_text);
        current = replace_unique(
            &current,
            &edit.find,
            &replacement,
            &format!("edit {} in {}", index + 1, variant.file),
        )?;
    }
    Ok(current)
}

/// Replace the single occurrence of `find` (written with `\n` line endings) in `text`, treating
/// `\r\n` and `\n` in the script as the same line break; stock scripts mix both. Only the
/// matched span changes, every other byte of the script is kept.
fn replace_unique(
    text: &str,
    find: &str,
    replace: &str,
    label: &str,
) -> std::result::Result<String, Error> {
    let (normalized, original) = without_carriage_returns(text);
    let Some(first) = normalized.find(find) else {
        return Err(Error::locate(format!("{label}: stock text not found")));
    };
    if normalized[first + find.len()..].contains(find) {
        return Err(Error::locate(format!(
            "{label}: stock text appears more than once"
        )));
    }
    let start = original[first];
    let end = original[first + find.len()];
    Ok(format!("{}{}{}", &text[..start], replace, &text[end..]))
}

/// `text` with `\r\n` turned into `\n`, and for every normalized byte position the offset in
/// `text` where that byte's original sequence starts (a `\r\n` maps to its `\r`).
fn without_carriage_returns(text: &str) -> (String, Vec<usize>) {
    let bytes = text.as_bytes();
    let mut kept = String::with_capacity(text.len());
    let mut original = Vec::with_capacity(bytes.len() + 1);
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
            kept.push('\n');
            original.push(index);
            index += 2;
        } else {
            let ch = text[index..].chars().next().expect("a valid char boundary");
            kept.push(ch);
            for _ in 0..ch.len_utf8() {
                original.push(index);
            }
            index += ch.len_utf8();
        }
    }
    original.push(bytes.len());
    (kept, original)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::endpoint::local_endpoint;
    use crate::gui_patch::read_fragment;
    use wt_vromfs::{write_archive, ContainerInfo, ImageLayout, Magic, PackType};

    fn temp_dir(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("wt-patcher-gui-{name}-{unique}"))
    }

    fn stock_pack(script: &str) -> Vec<u8> {
        let mut files = BTreeMap::new();
        files.insert("scripts/a.nut".to_string(), script.as_bytes().to_vec());
        files.insert("scripts/other.nut".to_string(), b"untouched".to_vec());
        write_archive(&wt_vromfs::Archive {
            container: ContainerInfo {
                magic: Magic::VRFs,
                platform: *b"win6",
                pack_type: PackType::Zstd,
                extended: None,
                signature: Vec::new(),
            },
            layout: ImageLayout {
                has_digest_header: false,
                has_digests: false,
            },
            files,
        })
        .unwrap()
    }

    fn write_patch(root: &Path, fragment_find: &str, fragment_replace: &str) {
        let directory = root.join("test/change");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("find.nut"), format!("{fragment_find}\n")).unwrap();
        fs::write(
            directory.join("replace.nut"),
            format!("{fragment_replace}\n"),
        )
        .unwrap();
        fs::write(
            directory.join("patch.jsonc"),
            r#"// A test patch.
{
  "id": "test/change",
  "title": "change the script",
  "features": ["feature"],
  "variants": [
    {
      "written_for": "2.61.0.64",
      "file": "scripts/a.nut",
      "edits": [
        { "find": "find.nut", "replace": "replace.nut" }
      ]
    }
  ]
}
"#,
        )
        .unwrap();
    }

    #[test]
    fn applies_an_edit_and_keeps_crlf() {
        let root = temp_dir("apply");
        let patches = root.join("patches");
        write_patch(
            &patches,
            "old line\nsecond",
            "new line\nsecond {{LOCAL_ENDPOINT}}",
        );
        let stock = stock_pack("header\r\nold line\r\nsecond\r\nfooter\r\n");

        let result = rebuild_gui_pack(&stock, &local_endpoint(47115).unwrap(), &patches).unwrap();
        assert!(result.failures.is_empty());
        assert_eq!(result.applied.len(), 1);

        let archive = read_archive(&result.pack).unwrap();
        let script = String::from_utf8(archive.files["scripts/a.nut"].clone()).unwrap();
        assert_eq!(
            script,
            "header\r\nnew line\r\nsecond 127.0.0.1:47115\r\nfooter\r\n"
        );
        assert_eq!(archive.files["scripts/other.nut"], b"untouched");

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_missing_stock_text_leaves_the_patch_out() {
        let root = temp_dir("missing");
        let patches = root.join("patches");
        write_patch(&patches, "not in the script", "replacement");
        let stock = stock_pack("header\nscript\n");

        let result = rebuild_gui_pack(&stock, &local_endpoint(47115).unwrap(), &patches).unwrap();
        assert_eq!(result.applied.len(), 0);
        assert_eq!(result.failures.len(), 1);
        assert!(result.failures[0].reason.contains("stock text not found"));
        let archive = read_archive(&result.pack).unwrap();
        assert_eq!(archive.files["scripts/a.nut"], b"header\nscript\n");

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn ambiguous_stock_text_is_refused() {
        let root = temp_dir("ambiguous");
        let patches = root.join("patches");
        write_patch(&patches, "same", "other");
        let stock = stock_pack("same\nsame\n");

        let result = rebuild_gui_pack(&stock, &local_endpoint(47115).unwrap(), &patches).unwrap();
        assert_eq!(result.applied.len(), 0);
        assert!(result.failures[0].reason.contains("more than once"));

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn fragment_names_must_not_be_paths() {
        let root = temp_dir("fragment");
        fs::create_dir_all(&root).unwrap();
        for name in ["../x", "a/b", "C:file", "..", ".", ""] {
            assert!(read_fragment(&root, name).is_err(), "{name}");
        }
        fs::remove_dir_all(&root).ok();
    }
}
