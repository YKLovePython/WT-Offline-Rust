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
use wt_exepatch::{describe_plan, load_patches, plan_patches, PeImage};
use wt_patcher::{
    assert_writable_copy, blocking_failures, build_game_copy, copy_game, executable_version,
    inspect_char_pack, local_endpoint, read_stock_game_files, rebuild_gui_pack, write_game_copy,
    CopyMethod, GameCopyInputs, CHAR_PACK, EXECUTABLE, GUI_PACK, MAIN_PACK,
};
use wt_server::{start_server, AccountStore, RegistrationResult, ServerOptions};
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

    /// Create a game copy that shares unchanged files with the stock folder.
    ///
    /// Hard links need both folders on one volume and take no extra disk space. The stock
    /// folder is only read. Player data folders (logs, cache, replays) are not copied.
    GameCopy {
        /// The stock War Thunder folder.
        stock: PathBuf,
        /// New or empty output folder.
        out: PathBuf,
        /// Copy every byte instead of hard-linking (works across volumes).
        #[arg(long)]
        copy: bool,
        /// Confirm writing into a Steam library folder.
        #[arg(long)]
        steam_library_confirmed: bool,
    },

    /// Show the game version and check a patch set without writing anything.
    PatchCheck {
        /// The stock War Thunder folder.
        stock: PathBuf,
        /// Local server port used in the preview.
        #[arg(long, default_value_t = 47115)]
        port: u16,
        /// Patch set root: the folder that contains exe/ and gui/.
        #[arg(long)]
        patches: Option<PathBuf>,
    },

    /// Build an offline game copy: rewrite server addresses and, with a patch set, aces.exe and
    /// the GUI scripts.
    PatchApply {
        /// The stock War Thunder folder.
        stock: PathBuf,
        /// New or empty output folder for the offline copy.
        out: PathBuf,
        /// Local server port written into the data packs.
        #[arg(long, default_value_t = 47115)]
        port: u16,
        /// Patch set root: the folder that contains exe/ and gui/.
        #[arg(long)]
        patches: Option<PathBuf>,
        /// Copy every byte instead of hard-linking unchanged files.
        #[arg(long)]
        copy: bool,
        /// Confirm writing into a Steam library folder.
        #[arg(long)]
        steam_library_confirmed: bool,
        /// Write the local sign-up page address into the network config.
        #[arg(long)]
        local_registration: bool,
        /// Copy the player's decal source instead of storing the placeholder decal index.
        #[arg(long)]
        no_placeholder_decals: bool,
        /// A multi-vehicle pack the local server sells (repeatable).
        #[arg(long = "multi-vehicle-pack")]
        multi_vehicle_packs: Vec<String>,
    },

    /// Run the local server the offline game copy talks to.
    ///
    /// The port must match the one `patch-apply` wrote into the game copy. Accounts and the
    /// TLS certificate are kept in the data folder; the first account is made on the page
    /// `http://127.0.0.1:<port>/register` or with `wtools account-add`.
    Serve {
        /// The player's game folder (read-only; supplies new-player profile data).
        #[arg(long)]
        game: Option<PathBuf>,
        /// Accounts and TLS certificate folder.
        #[arg(long, default_value = "wto-data")]
        data: PathBuf,
        /// Port the offline game copy was built with.
        #[arg(long, default_value_t = 47115)]
        port: u16,
        /// Print every request the server answers.
        #[arg(long)]
        verbose: bool,
    },

    /// Create a local account without opening the registration page.
    AccountAdd {
        /// Accounts folder (the same --data folder the server uses).
        #[arg(long, default_value = "wto-data")]
        data: PathBuf,
        /// What the player types into the login window.
        login: String,
        /// The nickname shown in game (up to 16 characters).
        nick: String,
        /// Password; read from standard input when omitted.
        #[arg(long)]
        password: Option<String>,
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

        Command::GameCopy {
            stock,
            out,
            copy,
            steam_library_confirmed,
        } => {
            assert_writable_copy(&stock, &out, steam_library_confirmed)?;
            let method = if copy {
                CopyMethod::Copy
            } else {
                CopyMethod::HardLink
            };
            println!(
                "copying {} to {} ({})...",
                stock.display(),
                out.display(),
                if copy { "bytes" } else { "hard links" }
            );
            let mut progress = Progress::default();
            let stats = copy_game(&stock, &out, method, &mut |bytes, files| {
                progress.report(bytes, files);
            })?;
            println!(
                "copied {} file(s), {:.1} GiB: {} shared, {} copied",
                stats.files,
                gib(stats.bytes),
                stats.linked,
                stats.copied
            );
        }

        Command::PatchCheck {
            stock,
            port,
            patches,
        } => {
            let endpoint = local_endpoint(port)?;
            let executable = fs::read(stock.join(EXECUTABLE))?;
            println!(
                "game version: {}",
                executable_version(&executable).unwrap_or_else(|| "unknown".to_string())
            );

            let char_pack = fs::read(stock.join(CHAR_PACK))?;
            let report = inspect_char_pack(&char_pack, &endpoint, false)?;
            let network = &report.network;
            println!(
                "network.blk: {} environment(s): {}",
                network.environments.len(),
                network.environments.join(", ")
            );
            println!(
                "server addresses that would be redirected: {}",
                network.addresses.len()
            );
            for change in network.addresses.iter().take(10) {
                println!("  {}: {} -> {}", change.path, change.before, change.after);
            }
            if network.addresses.len() > 10 {
                println!("  ... and {} more", network.addresses.len() - 10);
            }
            println!(
                "features turned on for everyone: {}",
                report.features.join(", ")
            );
            println!("tech-tree vehicles revealed: {}", report.revealed_vehicles);

            if let Some(patches) = patches {
                let mut any = false;
                if let Some(root) = patch_root(&patches, "exe")? {
                    any = true;
                    let image = PeImage::new(&executable)?;
                    let plan = plan_patches(&image, &load_patches(&root)?)?;
                    println!("{}", describe_plan(&plan));
                }
                if let Some(root) = patch_root(&patches, "gui")? {
                    any = true;
                    let gui_pack = fs::read(stock.join(GUI_PACK))?;
                    let gui = rebuild_gui_pack(&gui_pack, &endpoint, &root)?;
                    println!(
                        "gui.vromfs.bin: {} patch(es) ready, {} unavailable",
                        gui.applied.len(),
                        gui.failures.len()
                    );
                    for applied in &gui.applied {
                        println!(
                            "  ready   {} (variant {})",
                            applied.patch_id, applied.variant
                        );
                    }
                    for failure in &gui.failures {
                        println!("  FAILED  {}: {}", failure.patch_id, failure.reason);
                    }
                }
                if !any {
                    return Err(format!(
                        "the patch set has neither exe/ nor gui/: {}",
                        patches.display()
                    )
                    .into());
                }
            }
        }

        Command::PatchApply {
            stock,
            out,
            port,
            patches,
            copy,
            steam_library_confirmed,
            local_registration,
            no_placeholder_decals,
            multi_vehicle_packs,
        } => {
            let endpoint = local_endpoint(port)?;
            assert_writable_copy(&stock, &out, steam_library_confirmed)?;

            let exe_patches = match &patches {
                Some(root) => patch_root(root, "exe")?,
                None => None,
            };
            let gui_patches = match &patches {
                Some(root) => patch_root(root, "gui")?,
                None => None,
            };
            if let Some(root) = &patches {
                if exe_patches.is_none() && gui_patches.is_none() {
                    return Err(format!(
                        "the patch set has neither exe/ nor gui/: {}",
                        root.display()
                    )
                    .into());
                }
            }
            let build = build_game_copy(GameCopyInputs {
                stock: read_stock_game_files(&stock)?,
                endpoint,
                exe_patches: exe_patches.as_deref(),
                gui_patches: gui_patches.as_deref(),
                local_registration,
                placeholder_decals: !no_placeholder_decals,
                multi_vehicle_pack_ids: &multi_vehicle_packs,
            })?;

            let mut blocking = Vec::new();
            if let Some(plan) = &build.exe_plan {
                blocking.extend(blocking_failures(&plan.failures));
            }
            if let Some(gui) = &build.gui {
                blocking.extend(blocking_failures(&gui.failures));
            }
            if !blocking.is_empty() {
                let mut message =
                    String::from("essential patches are unavailable, so nothing was written:");
                for failure in &blocking {
                    message.push_str(&format!("\n  {}: {}", failure.patch_id, failure.reason));
                }
                return Err(message.into());
            }

            let method = if copy {
                CopyMethod::Copy
            } else {
                CopyMethod::HardLink
            };
            println!(
                "copying {} to {} ({})...",
                stock.display(),
                out.display(),
                if copy { "bytes" } else { "hard links" }
            );
            let mut progress = Progress::default();
            let stats = copy_game(&stock, &out, method, &mut |bytes, files| {
                progress.report(bytes, files);
            })?;

            let written = write_game_copy(&out, &build.files)?;
            println!(
                "copied {} file(s), {:.1} GiB: {} shared, {} copied",
                stats.files,
                gib(stats.bytes),
                stats.linked,
                stats.copied
            );
            println!(
                "network environments: {}",
                build.char_pack.network.environments.join(", ")
            );
            println!(
                "server addresses rewritten: {}",
                build.char_pack.network.addresses.len()
            );
            println!(
                "engine addresses rewritten: {}",
                build.engine_addresses.len()
            );
            println!("store bundle GUIDs registered: {}", build.bundle_guids);
            if build.char_pack.features.is_empty() {
                println!("features turned on for everyone: none (already on)");
            } else {
                println!(
                    "features turned on for everyone: {}",
                    build.char_pack.features.join(", ")
                );
            }
            println!(
                "tech-tree vehicles revealed: {}",
                build.char_pack.revealed_vehicles
            );
            match build.char_pack.placeholder_decals {
                Some(decals) => println!("placeholder decals: {decals}"),
                None => println!("placeholder decals: left out (--no-placeholder-decals)"),
            }
            match &build.exe_description {
                Some(description) => println!("executable:\n{description}"),
                None => println!("executable: unchanged (no --patches)"),
            }
            match &build.gui {
                Some(gui) => {
                    println!(
                        "gui patches: {} applied, {} unavailable",
                        gui.applied.len(),
                        gui.failures.len()
                    );
                    for applied in &gui.applied {
                        println!(
                            "  applied {} (variant {})",
                            applied.patch_id, applied.variant
                        );
                    }
                    for failure in &gui.failures {
                        println!("  skipped {}: {}", failure.patch_id, failure.reason);
                    }
                }
                None => println!("gui.vromfs.bin: unchanged (no --patches)"),
            }
            for path in &written {
                println!("wrote {}", path.display());
            }
            println!(
                "offline copy ready: {} (char pack {}, main pack {}, executable {})",
                out.display(),
                CHAR_PACK,
                MAIN_PACK,
                EXECUTABLE
            );
        }

        Command::Serve {
            game,
            data,
            port,
            verbose,
        } => {
            let server = start_server(ServerOptions {
                data_folder: data.clone(),
                game_folder: game,
                port,
                log_requests: verbose,
            })?;
            let address = server.local_addr();
            println!("local server listening on {address}");
            println!("registration page: http://{address}/register");
            println!("data folder: {}", data.display());
            println!("press Ctrl+C to stop");
            loop {
                std::thread::park();
            }
        }

        Command::AccountAdd {
            data,
            login,
            nick,
            password,
        } => {
            let password = match password {
                Some(password) => password,
                None => {
                    print!("password for {login}: ");
                    io::Write::flush(&mut io::stdout())?;
                    let mut line = String::new();
                    io::stdin().read_line(&mut line)?;
                    line.trim_end_matches(['\r', '\n']).to_string()
                }
            };
            let store = AccountStore::load(&data)?;
            match store.register(&login, &password, &nick)? {
                RegistrationResult::Registered(account) => println!(
                    "account {} created: user id {}, nick {}",
                    account.login, account.user_id, account.nick
                ),
                RegistrationResult::AlreadyRegistered => {
                    return Err(format!("account {login} already exists").into());
                }
                RegistrationResult::InvalidLogin => {
                    return Err("the login must not be empty or contain spaces".into());
                }
                RegistrationResult::InvalidPassword => {
                    return Err("the password must not be empty".into());
                }
                RegistrationResult::InvalidNick => {
                    return Err("the nickname must be 1 to 16 characters".into());
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Progress {
    last_files: u64,
}

impl Progress {
    fn report(&mut self, bytes: u64, files: u64) {
        if files == 1 || files - self.last_files >= 2000 {
            self.last_files = files;
            println!("  {files} file(s), {:.1} GiB", gib(bytes));
        }
    }
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0 * 1024.0)
}

fn patch_root(patches: &Path, name: &str) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let root = patches.join(name);
    Ok(root.is_dir().then_some(root))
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
