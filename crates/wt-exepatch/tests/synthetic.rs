//! Tests against a synthetic PE32+ image: no game files are needed, so the engine's contract
//! (locate, verify, fill fixups, write only verified bytes) is checked on every machine.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use wt_exepatch::{
    apply_writes, describe_plan, executable_version, load_patches, plan_patches, BytePattern,
    CaptureSpec, CaptureType, LocateContext, Method, PeImage, SiteSpec,
};

const PE_OFFSET: usize = 0x40;
const OPTIONAL_HEADER: usize = PE_OFFSET + 24;
const OPTIONAL_HEADER_SIZE: u16 = 240;
const SECTION_TABLE: usize = OPTIONAL_HEADER + OPTIONAL_HEADER_SIZE as usize;

const TEXT_RVA: u32 = 0x1000;
const TEXT_RAW: usize = 0x400;
const TEXT_SIZE: u32 = 0x200;

const RDATA_RVA: u32 = 0x2000;
const RDATA_RAW: usize = 0x600;
const RDATA_SIZE: u32 = 0x200;

const RSRC_RVA: u32 = 0x3000;
const RSRC_RAW: usize = 0x800;
const RSRC_SIZE: u32 = 0x200;

const STRING_AT: u32 = RDATA_RVA + 0x20;
const LEA_RVA: u32 = 0x100e;

fn put_u16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn add_section(
    data: &mut [u8],
    index: usize,
    name: &str,
    rva: u32,
    virtual_size: u32,
    raw: usize,
    raw_size: u32,
) {
    let at = SECTION_TABLE + index * 40;
    data[at..at + name.len()].copy_from_slice(name.as_bytes());
    put_u32(data, at + 8, virtual_size);
    put_u32(data, at + 12, rva);
    put_u32(data, at + 16, raw_size);
    put_u32(data, at + 20, raw as u32);
}

/// A PE32+ file with `.text`, `.rdata` and `.rsrc`, one exception-table function, a wildcard
/// signature, a rel32 call, a rip-relative `lea` of "kills", and a 2.61.0.37 version resource.
fn synthetic_executable() -> Vec<u8> {
    let mut data = vec![0u8; RSRC_RAW + RSRC_SIZE as usize];

    // DOS and PE headers.
    data[0..2].copy_from_slice(b"MZ");
    put_u32(&mut data, 0x3c, PE_OFFSET as u32);
    data[PE_OFFSET..PE_OFFSET + 4].copy_from_slice(b"PE\0\0");
    put_u16(&mut data, PE_OFFSET + 4, 0x8664);
    put_u16(&mut data, PE_OFFSET + 6, 3);
    put_u16(&mut data, PE_OFFSET + 20, OPTIONAL_HEADER_SIZE);

    // Optional header: PE32+, 16 data directories, one exception directory.
    put_u16(&mut data, OPTIONAL_HEADER, 0x20b);
    put_u32(&mut data, OPTIONAL_HEADER + 56, 0x4000);
    put_u32(&mut data, OPTIONAL_HEADER + 108, 16);
    put_u32(&mut data, OPTIONAL_HEADER + 112 + 3 * 8, RDATA_RVA);
    put_u32(&mut data, OPTIONAL_HEADER + 112 + 3 * 8 + 4, 12);

    add_section(
        &mut data, 0, ".text", TEXT_RVA, TEXT_SIZE, TEXT_RAW, TEXT_SIZE,
    );
    add_section(
        &mut data, 1, ".rdata", RDATA_RVA, RDATA_SIZE, RDATA_RAW, RDATA_SIZE,
    );
    add_section(
        &mut data, 2, ".rsrc", RSRC_RVA, RSRC_SIZE, RSRC_RAW, RSRC_SIZE,
    );

    // `cmp qword [rip+0x0ff9], 0` at 0x1000: the capture target is .rdata at 0x2000.
    data[TEXT_RAW] = 0x48;
    data[TEXT_RAW + 1] = 0x83;
    data[TEXT_RAW + 2] = 0x3d;
    put_u32(&mut data, TEXT_RAW + 3, 0x0ff9);
    data[TEXT_RAW + 7] = 0x00;

    // `call +3` at 0x1008, then `nop`; the call target is 0x1010.
    data[TEXT_RAW + 8] = 0xe8;
    put_u32(&mut data, TEXT_RAW + 9, 3);
    data[TEXT_RAW + 13] = 0x90;

    // `lea rdx, [rip+disp]` at 0x100e, loading the "kills" string at 0x2020.
    data[TEXT_RAW + 0x0e] = 0x48;
    data[TEXT_RAW + 0x0f] = 0x8d;
    data[TEXT_RAW + 0x10] = 0x15;
    put_u32(&mut data, TEXT_RAW + 0x11, STRING_AT - (LEA_RVA + 7));

    // Exception table: function [0x1000, 0x1050).
    put_u32(&mut data, RDATA_RAW, TEXT_RVA);
    put_u32(&mut data, RDATA_RAW + 4, TEXT_RVA + 0x50);

    // The zero-terminated string a string_ref site looks for.
    data[RDATA_RAW + 0x20..RDATA_RAW + 0x26].copy_from_slice(b"kills\0");

    // VS_FIXEDFILEINFO: 2.61.0.37.
    put_u32(&mut data, RSRC_RAW, 0xfeef_04bd);
    put_u32(&mut data, RSRC_RAW + 4, 0x0001_0000);
    put_u32(&mut data, RSRC_RAW + 8, 0x0002_003d);
    put_u32(&mut data, RSRC_RAW + 12, 0x0000_0025);

    data
}

fn temp_dir() -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after the epoch")
        .as_nanos();
    std::env::temp_dir().join(format!("wt-exepatch-test-{}-{unique}", std::process::id()))
}

fn write_definition(root: &Path, id: &str, body: &str) {
    let directory = root.join(id);
    fs::create_dir_all(&directory).expect("create definition directory");
    fs::write(directory.join("patch.jsonc"), body).expect("write patch.jsonc");
}

fn write_patch_set(root: &Path) {
    write_definition(
        root,
        "test/nops",
        r#"// Replace the wildcard comparison with nops.
{
  "id": "test/nops",
  "title": "nop out the comparison",
  "features": ["feature one", "feature two"],
  "requires": [],
  "variants": [
    {
      "written_for": "2.61.0.37",
      "locate": {
        "method": "signature",
        "section": ".text",
        "pattern": "48 83 3d ?? ?? ?? ?? 00",
        "captures": { "target": { "offset": 3, "type": "rel32", "end": 7 } }
      },
      "edit": {
        "bytes": "90 90 90 90 90 90 90 90",
        "expect_original": "48 83 3d ?? ?? ?? ?? 00",
        "fixups": []
      }
    }
  ]
}
"#,
    );
    write_definition(
        root,
        "test/call",
        r#"// Turn the call into a jump to the same captured target.
{
  "id": "test/call",
  "title": "call becomes jump",
  "features": ["feature one"],
  "requires": [],
  "variants": [
    {
      "written_for": "2.61.0.37",
      "locate": {
        "method": "signature",
        "section": ".text",
        "pattern": "e8 ?? ?? ?? ?? 90",
        "captures": { "called": { "offset": 1, "type": "rel32", "end": 5 } }
      },
      "edit": {
        "bytes": "e9 ?? ?? ?? ?? 90",
        "expect_original": "e8 ?? ?? ?? ?? 90",
        "fixups": [{ "at": 1, "type": "rel32", "target": "called", "end": 5 }]
      }
    }
  ]
}
"#,
    );
    write_definition(
        root,
        "test/broken",
        r#"// A signature this build does not contain.
{
  "id": "test/broken",
  "title": "missing site",
  "features": ["feature three"],
  "requires": [],
  "variants": [
    {
      "written_for": "2.61.0.37",
      "locate": { "method": "signature", "pattern": "de ad be ef" },
      "edit": { "bytes": "90 90 90 90", "expect_original": "de ad be ef", "fixups": [] }
    }
  ]
}
"#,
    );
    write_definition(
        root,
        "test/dependent",
        r#"// Only usable when test/broken is applied.
{
  "id": "test/dependent",
  "title": "depends on the missing site",
  "features": ["feature three"],
  "requires": ["test/broken"],
  "variants": [
    {
      "written_for": "2.61.0.37",
      "locate": { "method": "signature", "pattern": "48 83 3d ?? ?? ?? ?? 00" },
      "edit": {
        "bytes": "90 90 90 90 90 90 90 90",
        "expect_original": "48 83 3d ?? ?? ?? ?? 00",
        "fixups": []
      }
    }
  ]
}
"#,
    );
}

#[test]
fn pe_view_maps_sections_rvas_and_functions() {
    let data = synthetic_executable();
    let image = PeImage::new(&data).expect("parse the synthetic PE");

    let names: Vec<&str> = image.sections().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, [".text", ".rdata", ".rsrc"]);

    assert_eq!(image.read(TEXT_RVA, 3).unwrap(), [0x48, 0x83, 0x3d]);
    assert_eq!(image.file_offset(LEA_RVA).unwrap(), TEXT_RAW + 0x0e);
    assert_eq!(
        image.function_containing(TEXT_RVA + 4).unwrap(),
        Some(wt_exepatch::FunctionRange {
            begin: TEXT_RVA,
            end: TEXT_RVA + 0x50
        })
    );
    assert_eq!(image.function_containing(RDATA_RVA).unwrap(), None);

    assert_eq!(executable_version(&data).as_deref(), Some("2.61.0.37"));
}

#[test]
fn byte_patterns_match_with_wildcards() {
    let pattern = BytePattern::parse("48 83 3d ?? ?? ?? ?? 00").unwrap();
    let bytes = [0x48, 0x83, 0x3d, 1, 2, 3, 4, 0];
    assert!(pattern.matches_at(&bytes, 0));
    assert!(!pattern.matches_at(&bytes, 1));
    assert_eq!(pattern.format(), "48 83 3d ?? ?? ?? ?? 00");
    assert!(BytePattern::parse("0g").is_err());
    assert!(BytePattern::parse("  ").is_err());
}

#[test]
fn string_ref_finds_the_lea_of_the_string() {
    let data = synthetic_executable();
    let image = PeImage::new(&data).unwrap();
    let spec = SiteSpec {
        method: Method::StringRef,
        section: ".rdata".to_string(),
        pattern: None,
        string: Some("kills".to_string()),
        target_function: false,
        lea_at: 0,
        within: None,
        captures: Vec::new(),
        checked_length: 7,
    };
    let found = spec.find(&image, &LocateContext::default()).unwrap();
    assert_eq!(found.rva, LEA_RVA);
}

#[test]
fn signature_captures_are_read_at_the_site() {
    let data = synthetic_executable();
    let image = PeImage::new(&data).unwrap();
    let spec = SiteSpec {
        method: Method::Signature,
        section: ".text".to_string(),
        pattern: Some(BytePattern::parse("48 83 3d ?? ?? ?? ?? 00").unwrap()),
        string: None,
        target_function: false,
        lea_at: 0,
        within: None,
        captures: vec![CaptureSpec {
            name: "target".to_string(),
            offset: 3,
            kind: CaptureType::Rel32,
            end: 7,
        }],
        checked_length: 8,
    };
    let found = spec.find(&image, &LocateContext::default()).unwrap();
    assert_eq!(found.rva, TEXT_RVA);
    assert_eq!(found.captures.get("target"), Some(&(RDATA_RVA as i64)));
}

#[test]
fn plan_verifies_everything_before_writing() {
    let root = temp_dir();
    write_patch_set(&root);
    let data = synthetic_executable();
    let image = PeImage::new(&data).unwrap();
    let definitions = load_patches(&root).expect("load the patch set");
    let plan = plan_patches(&image, &definitions).expect("plan");

    assert_eq!(plan.writes.len(), 2, "{}", describe_plan(&plan));
    assert_eq!(plan.failures.len(), 2, "{}", describe_plan(&plan));

    let nops = plan
        .writes
        .iter()
        .find(|write| write.patch_id == "test/nops")
        .expect("nop patch planned");
    assert_eq!(nops.payload, vec![0x90; 8]);
    assert_eq!(nops.original.len(), 8);
    assert_eq!(nops.file_offset, TEXT_RAW);

    let call = plan
        .writes
        .iter()
        .find(|write| write.patch_id == "test/call")
        .expect("call patch planned");
    assert_eq!(call.payload, vec![0xe9, 3, 0, 0, 0, 0x90]);

    let broken = plan
        .failures
        .iter()
        .find(|failure| failure.patch_id == "test/broken")
        .expect("missing signature reported");
    assert!(broken.reason.contains("site not found"));
    let dependent = plan
        .failures
        .iter()
        .find(|failure| failure.patch_id == "test/dependent")
        .expect("dependent patch reported");
    assert_eq!(
        dependent.reason,
        "depends on unavailable patch(es): test/broken"
    );

    let patched = apply_writes(&data, &plan.writes).expect("apply");
    assert_eq!(&patched[TEXT_RAW..TEXT_RAW + 8], &[0x90; 8]);
    assert_eq!(
        &patched[TEXT_RAW + 8..TEXT_RAW + 14],
        &[0xe9, 3, 0, 0, 0, 0x90]
    );
    assert_eq!(
        &data[TEXT_RAW..TEXT_RAW + 3],
        &[0x48, 0x83, 0x3d],
        "the input stays untouched"
    );

    fs::remove_dir_all(&root).ok();
}

#[test]
fn apply_refuses_bytes_that_changed_after_planning() {
    let root = temp_dir();
    write_patch_set(&root);
    let data = synthetic_executable();
    let image = PeImage::new(&data).unwrap();
    let definitions = load_patches(&root).unwrap();
    let plan = plan_patches(&image, &definitions).unwrap();

    let mut changed = data.clone();
    changed[TEXT_RAW] = 0xcc;
    let error = apply_writes(&changed, &plan.writes).expect_err("tampered bytes are refused");
    assert!(error.to_string().contains("nothing was written"));

    fs::remove_dir_all(&root).ok();
}
