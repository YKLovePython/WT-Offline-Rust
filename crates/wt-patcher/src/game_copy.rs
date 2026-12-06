//! Files the build reads from a stock game folder and writes into the game copy, and the checks
//! that keep it from writing where it must not: never the folder it reads from, and a Steam
//! library only when the player has confirmed it.
//!
//! The copy itself is made with hard links where the filesystem allows it, so a second 95 GB
//! copy is not needed. A rebuilt file is always removed before it is written, which breaks the
//! link and leaves the stock file untouched.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::error::{PatcherError, Result};

pub const CHAR_PACK: &str = "char.vromfs.bin";
pub const MAIN_PACK: &str = "aces.vromfs.bin";
pub const GUI_PACK: &str = "gui.vromfs.bin";
/// Relative path with `/`; `Path::join` accepts it on every platform.
pub const EXECUTABLE: &str = "win64/aces.exe";

/// Top-level folders of an installation that hold what the game produced while the player
/// played online, not the game itself: logs, the web content cache, replays, screenshots and the
/// player's own missions. The offline copy does not take the online game's data; the game
/// creates these folders again when it needs them.
pub const PLAYER_DATA_FOLDERS: &[&str] = &[
    ".game_logs",
    "cache",
    "replays",
    "screenshots",
    "usermissions",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyMethod {
    /// Share each file with the stock folder; needs both folders on one volume.
    HardLink,
    /// Read and write every byte; works across volumes and keeps the folders independent.
    Copy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopyStats {
    pub files: u64,
    pub bytes: u64,
    pub linked: u64,
    pub copied: u64,
}

/// One file of the game copy, by its path relative to the copy folder.
#[derive(Debug, Clone)]
pub struct GameCopyFile {
    pub path: PathBuf,
    pub content: Vec<u8>,
}

/// Copy a War Thunder installation into a new or empty folder. The stock folder is only read.
/// Nothing in the target is overwritten.
pub fn copy_game(
    stock_folder: &Path,
    copy_folder: &Path,
    method: CopyMethod,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<CopyStats> {
    if !stock_folder.is_dir() {
        return Err(PatcherError::layout(format!(
            "the stock game folder does not exist: {}",
            stock_folder.display()
        )));
    }
    prepare_target(copy_folder)?;

    let mut stats = CopyStats::default();
    copy_directory(
        stock_folder,
        copy_folder,
        true,
        method,
        &mut stats,
        progress,
    )?;
    Ok(stats)
}

fn prepare_target(copy_folder: &Path) -> Result<()> {
    if copy_folder.exists() {
        if !copy_folder.is_dir() {
            return Err(PatcherError::layout(format!(
                "the output path is not a folder: {}",
                copy_folder.display()
            )));
        }
        if fs::read_dir(copy_folder)?.next().is_some() {
            return Err(PatcherError::layout(format!(
                "the output folder is not empty: {}",
                copy_folder.display()
            )));
        }
    }
    fs::create_dir_all(copy_folder)?;
    Ok(())
}

fn copy_directory(
    from: &Path,
    to: &Path,
    at_root: bool,
    method: CopyMethod,
    stats: &mut CopyStats,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let mut entries = fs::read_dir(from)?.collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let name = entry.file_name();
        if at_root
            && PLAYER_DATA_FOLDERS
                .iter()
                .any(|folder| name.to_string_lossy().eq_ignore_ascii_case(folder))
        {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            // Junctions and links may point outside the game folder; the copy does not follow
            // them, and the game recreates the ones it needs.
            continue;
        }
        let source = entry.path();
        let target = to.join(&name);
        if file_type.is_dir() {
            fs::create_dir_all(&target)?;
            copy_directory(&source, &target, false, method, stats, progress)?;
        } else if file_type.is_file() {
            let length = entry.metadata()?.len();
            match method {
                CopyMethod::HardLink => {
                    fs::hard_link(&source, &target).map_err(|error| {
                        PatcherError::edit(format!(
                            "cannot hard-link {} to {}: {error}\n\
                             a hard link needs both folders on one volume; use copy mode instead",
                            source.display(),
                            target.display()
                        ))
                    })?;
                    stats.linked += 1;
                }
                CopyMethod::Copy => {
                    fs::copy(&source, &target)?;
                    stats.copied += 1;
                }
            }
            stats.files += 1;
            stats.bytes += length;
            progress(stats.bytes, stats.files);
        }
    }
    Ok(())
}

/// Write the built files into the game copy folder, returning the full paths written.
pub fn write_game_copy(copy_folder: &Path, files: &[GameCopyFile]) -> Result<Vec<PathBuf>> {
    let mut written = Vec::with_capacity(files.len());
    for file in files {
        let path = copy_folder.join(&file.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Remove before writing: a read-only file is replaced instead of failing, and a file
        // hard-linked to the stock folder gets a new file of its own instead of changing the
        // stock one through the link.
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        fs::write(&path, &file.content)?;
        written.push(path);
    }
    Ok(written)
}

/// Refuse to write where the copy must not go: the folder the stock files are read from, a
/// folder inside it, or a Steam library the player has not confirmed.
pub fn assert_writable_copy(
    stock_folder: &Path,
    copy_folder: &Path,
    steam_library_confirmed: bool,
) -> Result<()> {
    let stock = canonical(stock_folder);
    let copy = canonical(copy_folder);
    if copy == stock {
        return Err(PatcherError::layout(
            "the output folder is the folder the stock files are read from",
        ));
    }
    if copy.starts_with(&stock) || stock.starts_with(&copy) {
        return Err(PatcherError::layout(format!(
            "the output folder must not contain or be inside the stock game folder: {}",
            copy.display()
        )));
    }
    if is_in_steam_library(copy_folder) && !steam_library_confirmed {
        return Err(PatcherError::layout(format!(
            "refusing to write into a Steam library without confirmation: {}\n\
             installing there changes the online client and may be undone by Steam's file check",
            copy.display()
        )));
    }
    Ok(())
}

/// A Steam-managed path can use a junction to store its files outside the library.
pub fn is_in_steam_library(folder: &Path) -> bool {
    canonical(folder).components().any(|component| {
        component
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("steamapps")
    })
}

fn canonical(folder: &Path) -> PathBuf {
    if let Ok(path) = fs::canonicalize(folder) {
        return path;
    }
    let absolute = if folder.is_absolute() {
        folder.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(folder))
            .unwrap_or_else(|_| folder.to_path_buf())
    };
    let absolute = normalize_lexically(&absolute);

    // Resolve the nearest existing ancestor, then append the part that does not exist yet, so
    // a folder inside another one compares against the same canonical prefix.
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut current = absolute.clone();
    while let Some(name) = current.file_name().map(|name| name.to_os_string()) {
        suffix.push(name);
        if !current.pop() {
            break;
        }
        if let Ok(mut base) = fs::canonicalize(&current) {
            for part in suffix.iter().rev() {
                base.push(part);
            }
            return normalize_lexically(&base);
        }
    }
    absolute
}

fn normalize_lexically(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            other => normalized.push(other),
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("wt-patcher-{name}-{}-{unique}", std::process::id()))
    }

    #[test]
    fn hard_link_copy_shares_bytes_and_write_breaks_the_link() {
        let root = temp_dir("copy");
        let stock = root.join("stock");
        let copy = root.join("copy");
        fs::create_dir_all(stock.join("win64")).unwrap();
        fs::write(stock.join("data.bin"), b"stock").unwrap();
        fs::write(stock.join("win64/aces.exe"), b"exe").unwrap();
        fs::create_dir_all(stock.join("cache")).unwrap();
        fs::write(stock.join("cache/skip.bin"), b"skip").unwrap();

        let stats = copy_game(&stock, &copy, CopyMethod::HardLink, &mut |_, _| {}).unwrap();
        assert_eq!(stats.files, 2);
        assert_eq!(stats.linked, 2);
        assert!(
            !copy.join("cache").exists(),
            "player data folders are skipped"
        );

        assert_writable_copy(&stock, &copy, false).unwrap();
        write_game_copy(
            &copy,
            &[GameCopyFile {
                path: PathBuf::from("data.bin"),
                content: b"patched".to_vec(),
            }],
        )
        .unwrap();
        assert_eq!(fs::read(stock.join("data.bin")).unwrap(), b"stock");
        assert_eq!(fs::read(copy.join("data.bin")).unwrap(), b"patched");

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn copy_mode_copies_bytes() {
        let root = temp_dir("copy-mode");
        let stock = root.join("stock");
        let copy = root.join("copy");
        fs::create_dir_all(&stock).unwrap();
        fs::write(stock.join("data.bin"), b"stock").unwrap();

        let stats = copy_game(&stock, &copy, CopyMethod::Copy, &mut |_, _| {}).unwrap();
        assert_eq!(stats.copied, 1);
        assert_eq!(stats.linked, 0);
        assert_eq!(fs::read(copy.join("data.bin")).unwrap(), b"stock");

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn refuses_the_stock_folder_and_non_empty_targets() {
        let root = temp_dir("guards");
        let stock = root.join("stock");
        fs::create_dir_all(&stock).unwrap();
        fs::write(stock.join("data.bin"), b"stock").unwrap();

        assert!(assert_writable_copy(&stock, &stock, false).is_err());
        assert!(assert_writable_copy(&stock, &stock.join("inside"), false).is_err());
        assert!(copy_game(&stock, &stock, CopyMethod::Copy, &mut |_, _| {}).is_err());

        fs::remove_dir_all(&root).ok();
    }
}
