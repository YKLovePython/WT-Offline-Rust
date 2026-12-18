//! Signature-based patches for the War Thunder client executable.
//!
//! A patch definition (JSONC, one directory per patch under `patches/exe/`) describes a change
//! to the program's behaviour as a byte pattern to locate and bytes to write, so it survives
//! game updates that move code around. Nothing here contains game files or patch data; this is
//! the engine that reads a definition set and applies it.
//!
//! Layers:
//! - `pe`: a read-only PE32+ view (sections, RVA to file offset, function ranges, `lea` index);
//! - `pattern`, `captures`, `fixups`: patterns, values read at a site, and hole filling;
//! - `locate`, `definition`: finding a site and reading the patch set;
//! - `variants`, `plan`, `apply`: choosing what fits, checking everything first, then writing.
//!
//! Ported from WT-Offline `packages/exepatch` (AGPL-3.0-or-later).

pub mod apply;
pub mod captures;
pub mod definition;
pub mod error;
pub mod fixups;
pub mod locate;
pub mod pattern;
pub mod pe;
pub mod plan;
pub mod variants;

pub use apply::apply_writes;
pub use captures::{CaptureSpec, CaptureType, Captures};
pub use definition::{load_patches, parse_site_spec, PatchDefinition, PatchEdit, PatchVariant};
pub use error::{Error, ErrorKind, Result};
pub use fixups::{resolve_payload, FixupSpec};
pub use locate::{FoundSite, LocateContext, Method, SiteSpec};
pub use pattern::{format_bytes, BytePattern};
pub use pe::{executable_version, FunctionRange, PeImage, Section};
pub use plan::{describe_plan, plan_patches, PatchFailure, PatchPlan, PlannedWrite};
pub use variants::{choose_variant, Chosen, Variant};
