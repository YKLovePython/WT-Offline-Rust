//! Native network-hook module definitions and their settings file (`wto_ws.cfg`).
//!
//! The hook library's LocalMP modules need addresses and structure offsets from the game's
//! executable. They are described per module in `patches/native/<module>.jsonc` with the same
//! site format as exe patches; every module is resolved against the stock executable and the
//! resolved values are written into `wto_ws.cfg` next to the DLL.
//!
//! Ported from WT-Offline `packages/patcher/src/native` and
//! `packages/patcher/src/network/network-hook.ts` (AGPL-3.0-or-later).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};
use wt_exepatch::{
    choose_variant, parse_site_spec, ErrorKind, LocateContext, PeImage, SiteSpec, Variant,
};

use crate::endpoint::LocalEndpoint;
use crate::error::{PatcherError, Result};

pub const NETWORK_HOOK_LIBRARY: &str = "wto_ws.dll";
pub const NETWORK_HOOK_SETTINGS: &str = "wto_ws.cfg";
const SUFFIX: &str = ".jsonc";

#[derive(Debug, Clone)]
pub struct NativeSiteVariant {
    pub written_for: String,
    pub locate: SiteSpec,
}

impl Variant for NativeSiteVariant {
    fn written_for(&self) -> &str {
        &self.written_for
    }
}

#[derive(Debug, Clone)]
pub struct NativeSite {
    pub name: String,
    pub variants: Vec<NativeSiteVariant>,
    /// Capture names every variant provides, sorted.
    pub captures: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct NativeModule {
    pub module: String,
    pub features: Vec<String>,
    pub requires: Vec<String>,
    pub sites: Vec<NativeSite>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFailure {
    /// `native/<module>`.
    pub patch_id: String,
    pub features: Vec<String>,
    pub reason: String,
}

impl NativeFailure {
    /// The same failure in the shape exe and GUI patch reports use, so essential-feature
    /// blocking applies across all three.
    pub fn to_patch_failure(&self) -> wt_exepatch::PatchFailure {
        wt_exepatch::PatchFailure {
            patch_id: self.patch_id.clone(),
            features: self.features.clone(),
            reason: self.reason.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NativeResolution {
    /// Values by name, from the available modules only.
    pub values: BTreeMap<String, i64>,
    /// Module name -> site name -> variant written_for used for it.
    pub available: BTreeMap<String, BTreeMap<String, String>>,
    /// Unavailable modules with their features.
    pub failures: Vec<NativeFailure>,
}

impl NativeResolution {
    pub fn module_available(&self, module: &str) -> bool {
        self.available.contains_key(module)
    }
}

fn as_object<'a>(value: &'a Value, where_: &str) -> Result<&'a Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| PatcherError::definition(format!("{where_}: expected an object")))
}

fn reject_unknown_keys(object: &Map<String, Value>, allowed: &[&str], where_: &str) -> Result<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(PatcherError::definition(format!(
                "{where_}: unknown key {key:?}"
            )));
        }
    }
    Ok(())
}

fn string_list(object: &Map<String, Value>, key: &str, where_: &str) -> Result<Vec<String>> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_string).ok_or_else(|| {
                    PatcherError::definition(format!("{where_}: {key} must be a list of strings"))
                })
            })
            .collect(),
        Some(_) => Err(PatcherError::definition(format!(
            "{where_}: {key} must be a list of strings"
        ))),
    }
}

fn required_string(object: &Map<String, Value>, key: &str, where_: &str) -> Result<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| PatcherError::definition(format!("{where_}: {key} must be a string")))
}

fn is_site_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(first) if first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Every module in `folder`, in an order where each module comes after the ones it requires.
pub fn load_native_modules(folder: &Path) -> Result<Vec<NativeModule>> {
    let entries = fs::read_dir(folder).map_err(|error| {
        PatcherError::definition(format!(
            "cannot read the native module folder {}: {error}",
            folder.display()
        ))
    })?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(SUFFIX))
        {
            paths.push(path);
        }
    }
    paths.sort();
    let mut modules = Vec::with_capacity(paths.len());
    for path in &paths {
        modules.push(read_module(path)?);
    }
    reject_duplicate_sites(&modules)?;
    dependency_order(modules)
}

fn read_module(path: &Path) -> Result<NativeModule> {
    let path_text = path.display().to_string();
    let text = fs::read_to_string(path)
        .map_err(|error| PatcherError::definition(format!("cannot read {path_text}: {error}")))?;
    let stripped = wt_jsonc::strip_comments(&text);
    let raw: Value = serde_json::from_str(&stripped)
        .map_err(|error| PatcherError::definition(format!("{path_text}: {error}")))?;
    let object = as_object(&raw, &path_text)?;
    reject_unknown_keys(
        object,
        &["module", "features", "requires", "sites"],
        &path_text,
    )?;
    let module = required_string(object, "module", &path_text)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if format!("{module}{SUFFIX}") != file_name {
        return Err(PatcherError::definition(format!(
            "{path_text}: module \"{module}\" must be in {module}{SUFFIX}"
        )));
    }
    let sites_value = object
        .get("sites")
        .ok_or_else(|| PatcherError::definition(format!("{path_text}: sites is missing")))?;
    let sites_object = as_object(sites_value, &format!("{path_text} sites"))?;
    let mut sites = Vec::with_capacity(sites_object.len());
    for (name, site_value) in sites_object {
        sites.push(read_site(
            name,
            site_value,
            &format!("{path_text} site {name}"),
        )?);
    }
    Ok(NativeModule {
        module,
        features: string_list(object, "features", &path_text)?,
        requires: string_list(object, "requires", &path_text)?,
        sites,
    })
}

fn read_site(name: &str, raw: &Value, where_: &str) -> Result<NativeSite> {
    if !is_site_name(name) {
        return Err(PatcherError::definition(format!(
            "{where_}: site names are lower case letters, digits and \"_\""
        )));
    }
    let site = as_object(raw, where_)?;
    reject_unknown_keys(site, &["variants"], where_)?;
    let variants_value = site
        .get("variants")
        .ok_or_else(|| PatcherError::definition(format!("{where_}: variants is missing")))?;
    let variants_array = variants_value
        .as_array()
        .ok_or_else(|| PatcherError::definition(format!("{where_}: variants must be a list")))?;
    if variants_array.is_empty() {
        return Err(PatcherError::definition(format!(
            "{where_}: variants must not be empty"
        )));
    }
    let mut variants = Vec::with_capacity(variants_array.len());
    for variant_value in variants_array {
        let variant = as_object(variant_value, where_)?;
        let written_for = required_string(variant, "written_for", where_)?;
        let locate_value = variant
            .get("locate")
            .ok_or_else(|| PatcherError::definition(format!("{where_}: locate is missing")))?;
        let label = format!("{where_} variant {written_for}");
        let label_object = as_object(variant_value, &label)?;
        reject_unknown_keys(label_object, &["written_for", "locate"], &label)?;
        let locate = parse_site_spec(locate_value, &format!("{label} locate"))?;
        variants.push(NativeSiteVariant {
            written_for,
            locate,
        });
    }
    let captures: Vec<String> = variants[0]
        .locate
        .captures
        .iter()
        .map(|capture| capture.name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    for variant in &variants {
        let names: Vec<String> = variant
            .locate
            .captures
            .iter()
            .map(|capture| capture.name.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if names != captures {
            return Err(PatcherError::definition(format!(
                "{where_}: every variant must capture the same values ({})",
                captures.join(", ")
            )));
        }
    }
    Ok(NativeSite {
        name: name.to_string(),
        variants,
        captures,
    })
}

fn reject_duplicate_sites(modules: &[NativeModule]) -> Result<()> {
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for module in modules {
        for site in &module.sites {
            if let Some(previous) = seen.get(site.name.as_str()) {
                return Err(PatcherError::definition(format!(
                    "site \"{}\" is defined in both {} and {}",
                    site.name, previous, module.module
                )));
            }
            seen.insert(&site.name, &module.module);
        }
    }
    Ok(())
}

fn dependency_order(modules: Vec<NativeModule>) -> Result<Vec<NativeModule>> {
    let by_name: BTreeMap<String, NativeModule> = modules
        .iter()
        .map(|module| (module.module.clone(), module.clone()))
        .collect();
    let mut ordered: Vec<NativeModule> = Vec::new();
    let mut ordered_names: BTreeSet<String> = BTreeSet::new();
    let mut visiting: BTreeSet<String> = BTreeSet::new();
    fn visit(
        module: &NativeModule,
        by_name: &BTreeMap<String, NativeModule>,
        ordered: &mut Vec<NativeModule>,
        ordered_names: &mut BTreeSet<String>,
        visiting: &mut BTreeSet<String>,
    ) -> Result<()> {
        if ordered_names.contains(&module.module) {
            return Ok(());
        }
        if !visiting.insert(module.module.clone()) {
            return Err(PatcherError::definition(format!(
                "native modules require each other in a cycle through {}",
                module.module
            )));
        }
        for name in &module.requires {
            let required = by_name.get(name).ok_or_else(|| {
                PatcherError::definition(format!(
                    "{} requires unknown native module {name}",
                    module.module
                ))
            })?;
            visit(required, by_name, ordered, ordered_names, visiting)?;
        }
        visiting.remove(&module.module);
        ordered_names.insert(module.module.clone());
        ordered.push(module.clone());
        Ok(())
    }
    for module in modules {
        let module = by_name.get(&module.module).cloned().unwrap_or(module);
        visit(
            &module,
            &by_name,
            &mut ordered,
            &mut ordered_names,
            &mut visiting,
        )?;
    }
    Ok(ordered)
}

struct ResolvedModule {
    values: BTreeMap<String, i64>,
    sites: BTreeMap<String, i64>,
    variants: BTreeMap<String, String>,
}

/// Resolve every module against the stock executable, in dependency order and in definition
/// order of the sites.
pub fn resolve_native_modules(
    image: &PeImage<'_>,
    modules: &[NativeModule],
) -> Result<NativeResolution> {
    let mut values: BTreeMap<String, i64> = BTreeMap::new();
    let mut located: BTreeMap<String, i64> = BTreeMap::new();
    let mut available: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut failures = Vec::new();
    for module in modules {
        let missing: Vec<&str> = module
            .requires
            .iter()
            .filter(|name| !available.contains_key(name.as_str()))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            failures.push(NativeFailure {
                patch_id: format!("native/{}", module.module),
                features: module.features.clone(),
                reason: format!(
                    "depends on unavailable native module(s): {}",
                    missing.join(", ")
                ),
            });
            continue;
        }
        match resolve_module(image, module, &located) {
            Ok(resolved) => {
                for (name, value) in resolved.values {
                    values.insert(name, value);
                }
                for (name, value) in resolved.sites {
                    located.insert(name, value);
                }
                available.insert(module.module.clone(), resolved.variants);
            }
            Err(error) => match error.kind() {
                ErrorKind::Format | ErrorKind::Definition => return Err(error.into()),
                ErrorKind::Locate | ErrorKind::Verify => failures.push(NativeFailure {
                    patch_id: format!("native/{}", module.module),
                    features: module.features.clone(),
                    reason: error.to_string(),
                }),
            },
        }
    }
    Ok(NativeResolution {
        values,
        available,
        failures,
    })
}

fn resolve_module(
    image: &PeImage<'_>,
    module: &NativeModule,
    located: &BTreeMap<String, i64>,
) -> std::result::Result<ResolvedModule, wt_exepatch::Error> {
    let mut result = ResolvedModule {
        values: BTreeMap::new(),
        sites: BTreeMap::new(),
        variants: BTreeMap::new(),
    };
    for site in &module.sites {
        let mut sites = located.clone();
        sites.extend(result.sites.clone());
        let context = LocateContext {
            sites: sites
                .iter()
                .map(|(name, rva)| (name.clone(), *rva as u32))
                .collect(),
        };
        let chosen = choose_variant(&site.variants, |variant| {
            variant.locate.find(image, &context)
        })
        .map_err(|error| {
            wt_exepatch::Error::new(error.kind(), format!("site {}: {error}", site.name))
        })?;
        let rva = i64::from(chosen.value.rva);
        result.sites.insert(site.name.clone(), rva);
        result
            .variants
            .insert(site.name.clone(), chosen.variant.written_for.clone());
        result.values.insert(site.name.clone(), rva);
        for (capture, value) in chosen.value.captures {
            result
                .values
                .insert(format!("{}.{capture}", site.name), value);
        }
    }
    Ok(result)
}

fn hex(value: i64) -> String {
    if value < 0 {
        format!("-0x{:x}", value.unsigned_abs())
    } else {
        format!("0x{value:x}")
    }
}

/// The settings lines carrying the executable identity and the resolved native values.
pub fn native_settings_lines(
    image: &PeImage<'_>,
    values: &BTreeMap<String, i64>,
) -> Result<Vec<String>> {
    let data = image.data();
    let read_u32 = |offset: usize| -> Result<u32> {
        data.get(offset..offset + 4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .ok_or_else(|| PatcherError::format("executable header is truncated"))
    };
    if data.len() < 0x40 {
        return Err(PatcherError::format("executable header is truncated"));
    }
    let pe_header = read_u32(0x3c)? as usize;
    let time_date_stamp = read_u32(pe_header + 8)?;
    let size_of_image = read_u32(pe_header + 24 + 56)?;
    let mut lines = vec![
        format!("exe.time_date_stamp={}", hex(i64::from(time_date_stamp))),
        format!("exe.size_of_image={}", hex(i64::from(size_of_image))),
    ];
    for (name, value) in values {
        lines.push(format!("native.{name}={}", hex(*value)));
    }
    Ok(lines)
}

/// The content of `wto_ws.cfg`: the local server port and the resolved native values.
pub fn network_hook_settings(
    endpoint: &LocalEndpoint,
    stock_executable: &[u8],
    values: &BTreeMap<String, i64>,
) -> Result<String> {
    let image = PeImage::new(stock_executable)?;
    let mut lines = vec![format!("port={}", endpoint.port)];
    lines.extend(native_settings_lines(&image, values)?);
    Ok(format!("{}\n", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_folder(name: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!("wt-native-test-{name}-{stamp}"));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn modules_must_match_their_file_names_and_capture_the_same_values() {
        let folder = temp_folder("validate");
        fs::write(
            folder.join("first.jsonc"),
            r#"// comment
            {
              "module": "first",
              "features": ["feature-a"],
              "requires": [],
              "sites": {
                "site_a": {
                  "variants": [
                    { "written_for": "1.0", "locate": { "method": "signature", "pattern": "48 8B ??", "captures": { "x": { "offset": 0, "type": "u8" } } } }
                  ]
                }
              }
            }"#,
        )
        .unwrap();
        let modules = load_native_modules(&folder).unwrap();
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].sites[0].captures, ["x"]);
        assert_eq!(modules[0].features, ["feature-a"]);

        fs::write(
            folder.join("wrong.jsonc"),
            r#"{ "module": "other", "sites": {} }"#,
        )
        .unwrap();
        assert!(load_native_modules(&folder).is_err());
        fs::remove_file(folder.join("wrong.jsonc")).unwrap();

        fs::write(
            folder.join("second.jsonc"),
            r#"{
              "module": "second",
              "requires": ["missing-module"],
              "sites": {}
            }"#,
        )
        .unwrap();
        let error = load_native_modules(&folder).unwrap_err().to_string();
        assert!(error.contains("missing-module"), "{error}");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn settings_lines_use_hex_and_sort_native_values() {
        // Minimal PE header: "MZ", PE header at 0x40 with timestamp and SizeOfImage.
        let mut data = vec![0u8; 0x40 + 24 + 64];
        data[0..2].copy_from_slice(b"MZ");
        data[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        data[0x40..0x44].copy_from_slice(b"PE\0\0");
        data[0x40 + 8..0x40 + 12].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        data[0x40 + 24 + 56..0x40 + 24 + 60].copy_from_slice(&0x2000u32.to_le_bytes());
        let image = PeImage::new(&data).unwrap();
        let mut values = BTreeMap::new();
        values.insert("b".to_string(), 5);
        values.insert("a".to_string(), -0x10);
        let lines = native_settings_lines(&image, &values).unwrap();
        assert_eq!(
            lines,
            [
                "exe.time_date_stamp=0x12345678",
                "exe.size_of_image=0x2000",
                "native.a=-0x10",
                "native.b=0x5",
            ]
        );
    }

    #[test]
    fn real_native_modules_resolve_when_the_reference_set_is_present() {
        let (Some(game_dir), Some(patch_dir)) = (
            std::env::var_os("WT_GAME_DIR"),
            std::env::var_os("WT_PATCH_DIR"),
        ) else {
            return;
        };
        let native_folder = std::path::PathBuf::from(patch_dir).join("native");
        if !native_folder.is_dir() {
            return;
        }
        let modules = load_native_modules(&native_folder).unwrap();
        assert!(modules.len() >= 5);
        let exe = fs::read(std::path::PathBuf::from(&game_dir).join("win64/aces.exe")).unwrap();
        let image = PeImage::new(&exe).unwrap();
        let resolution = resolve_native_modules(&image, &modules).unwrap();
        let endpoint = LocalEndpoint {
            host: "127.0.0.1".to_string(),
            port: 47115,
        };
        let settings = network_hook_settings(&endpoint, &exe, &resolution.values).unwrap();
        assert!(settings.starts_with("port=47115\nexe.time_date_stamp=0x"));
        // A patch set written for another game build resolves no module; the settings file
        // still carries only the executable identity and the port.
        if resolution.available.is_empty() {
            assert!(!resolution.failures.is_empty());
            assert!(!resolution.values.is_empty() || settings.lines().count() == 3);
            return;
        }
        assert!(!resolution.values.is_empty());
        assert!(settings.contains("native.local_mp_core"), "{}", settings);
    }
}
