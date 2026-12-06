//! `wtools` — inspect and patch War Thunder data files without copying the whole game.
//!
//! Everything runs on files the user already owns. No game files are bundled or downloaded.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use clap::{Parser, Subcommand};
use wt_blk::{
    decode_blk, encode_blk, format_blk_text, parse_shared_name_map, stable_guid, SharedNameContext,
};
use wt_vromfs::{put_file, read_archive, write_archive};

#[derive(Parser)]
#[command(
    name = "wtools",
    version,
    about = "Inspect and patch War Thunder BLK and .vromfs.bin files",
    long_about = "A small, dependency-light toolkit for the offline War Thunder data formats.\n\
                  It never bundles game files: point it at a copy you already own."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print a binary BLK document in the engine's text syntax.
    BlkText {
        /// The .blk file to read.
        file: PathBuf,
        /// The "nm" shared name map extracted from the same data pack.
        #[arg(long)]
        shared: Option<PathBuf>,
        /// The data pack's zstd dictionary, if it has one.
        #[arg(long)]
        dictionary: Option<PathBuf>,
    },

    /// Decode a binary BLK and write it back as a self-contained binary BLK.
    ///
    /// Useful to normalise a document from a data pack (shared names, zstd, a dictionary)
    /// into the plain label-1 form, and to verify a round-trip on real data.
    BlkReencode {
        /// The .blk file to read.
        file: PathBuf,
        /// The "nm" shared name map extracted from the same data pack.
        #[arg(long)]
        shared: Option<PathBuf>,
        /// The data pack's zstd dictionary, if it has one.
        #[arg(long)]
        dictionary: Option<PathBuf>,
        /// Where to write the self-contained BLK.
        #[arg(long, short)]
        out: PathBuf,
    },

    /// List the files inside a .vromfs.bin data pack.
    VromfsList {
        /// The .vromfs.bin file to read.
        file: PathBuf,
    },

    /// Extract every file from a .vromfs.bin data pack.
    VromfsExtract {
        /// The .vromfs.bin file to read.
        file: PathBuf,
        /// Output directory (created if needed).
        #[arg(long, short)]
        out: PathBuf,
    },

    /// Replace or add one file in a .vromfs.bin data pack, writing a patched copy.
    VromfsPut {
        /// The source .vromfs.bin file.
        file: PathBuf,
        /// Path inside the archive: lower case, relative, with '/'.
        archive_path: String,
        /// File whose bytes replace the archive entry.
        input: PathBuf,
        /// Where to write the patched archive (may be the source file).
        #[arg(long, short)]
        out: PathBuf,
    },

    /// Print a JSONC file as plain, pretty JSON.
    Jsonc {
        /// The .jsonc / .json file to read.
        file: PathBuf,
    },

    /// Print the deterministic offline bundle GUID for an entitlement.
    Guid {
        /// Entitlement text, e.g. wto_pack_vehicle_name.
        text: String,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::BlkText {
            file,
            shared,
            dictionary,
        } => {
            let bytes = fs::read(&file)?;
            let dictionary = match dictionary {
                Some(path) => Some(fs::read(path)?),
                None => None,
            };
            let shared_map = match shared {
                Some(path) => Some(parse_shared_name_map(
                    &fs::read(path)?,
                    dictionary.as_deref(),
                )?),
                None => None,
            };
            let context = shared_map.as_ref().map(|map| SharedNameContext {
                names: &map.names,
                dictionary: dictionary.as_deref(),
            });
            let root = decode_blk(&bytes, context.as_ref())?;
            print!("{}", format_blk_text(&root));
        }

        Command::BlkReencode {
            file,
            shared,
            dictionary,
            out,
        } => {
            let bytes = fs::read(&file)?;
            let dictionary = match dictionary {
                Some(path) => Some(fs::read(path)?),
                None => None,
            };
            let shared_map = match shared {
                Some(path) => Some(parse_shared_name_map(
                    &fs::read(path)?,
                    dictionary.as_deref(),
                )?),
                None => None,
            };
            let context = shared_map.as_ref().map(|map| SharedNameContext {
                names: &map.names,
                dictionary: dictionary.as_deref(),
            });
            let root = decode_blk(&bytes, context.as_ref())?;
            fs::write(out, encode_blk(&root)?)?;
        }

        Command::VromfsList { file } => {
            let archive = read_archive(&fs::read(file)?)?;
            for (path, content) in &archive.files {
                println!("{:>12}  {}", content.len(), path);
            }
        }

        Command::VromfsExtract { file, out } => {
            let archive = read_archive(&fs::read(file)?)?;
            for (path, content) in &archive.files {
                let target = safe_join(&out, path)?;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&target, content)?;
                println!("{path}");
            }
        }

        Command::VromfsPut {
            file,
            archive_path,
            input,
            out,
        } => {
            let mut archive = read_archive(&fs::read(file)?)?;
            put_file(&mut archive, &archive_path, fs::read(input)?)?;
            fs::write(out, write_archive(&archive)?)?;
        }

        Command::Jsonc { file } => {
            let text = fs::read_to_string(file)?;
            let value = wt_jsonc::parse_jsonc(&text)?;
            println!("{}", serde_json::to_string_pretty(&value)?);
        }

        Command::Guid { text } => {
            println!("{}", stable_guid(&text));
        }
    }
    Ok(())
}

/// Join an archive path under `base`, rejecting absolute paths, `..`, and backslashes so a
/// malicious data pack cannot write outside the output directory.
fn safe_join(base: &Path, archive_path: &str) -> io::Result<PathBuf> {
    if archive_path.is_empty() || archive_path.contains('\\') {
        return Err(unsafe_path(archive_path));
    }
    let mut relative = PathBuf::new();
    for component in Path::new(archive_path).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            _ => return Err(unsafe_path(archive_path)),
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(unsafe_path(archive_path));
    }
    Ok(base.join(relative))
}

fn unsafe_path(archive_path: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("refusing to extract unsafe archive path: {archive_path}"),
    )
}
