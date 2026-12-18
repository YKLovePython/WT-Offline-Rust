//! Assemble and run the local server.
//!
//! The data folder holds `accounts.json` and the TLS certificate; the game folder is not read
//! for the new-account template and reserve vehicles. Player profiles are persisted under
//! the data folder. Everything listens on one loopback port, the same port the offline game
//! copy was built with.

use std::fs;
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::accounts::AccountStore;
use crate::actions::CharActions;
use crate::char::CharService;
use crate::error::Result;
use crate::game::GameFiles;
use crate::login::LoginService;
use crate::profiles::PlayerProfiles;
use crate::registration::RegistrationService;
use crate::router::Router;
use crate::tls::load_or_create_credentials;
use crate::transport::{handle_connection, Connections};
use crate::web::WebUiService;

pub const LOOPBACK: &str = "127.0.0.1";

#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// Accounts and the TLS certificate.
    pub data_folder: PathBuf,
    /// The player's game folder; its char pack supplies the new-account profile and reserves.
    pub game_folder: Option<PathBuf>,
    /// Must match the port the offline game copy was built with.
    pub port: u16,
    pub log_requests: bool,
}

pub struct RunningServer {
    addr: SocketAddr,
    connections: Arc<Connections>,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl RunningServer {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stop accepting, drop the open game connections and wait for the accept loop.
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.connections.shutdown_all();
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn start_server(options: ServerOptions) -> Result<RunningServer> {
    fs::create_dir_all(&options.data_folder)?;
    let accounts = Arc::new(AccountStore::load(&options.data_folder)?);
    let tls = load_or_create_credentials(&options.data_folder)?;
    let game = Arc::new(GameFiles::new(options.game_folder.clone()));
    let data = Arc::new(crate::game_data::GameDataCache::new(game.clone()));
    if options.game_folder.is_some() {
        // Warm static data before accepting requests (as upstream loads its datasets first).
        let _ = data.get();
        let _ = data.battle_data();
        let _ = data.game_modes();
    }
    let profiles = Arc::new(PlayerProfiles::open(
        &options.data_folder,
        game,
        data.clone(),
    ));
    let cloud = Arc::new(crate::cloud_settings::CloudSettingsStore::new(
        &options.data_folder,
    ));
    let battle = Arc::new(crate::battle::BattleState::new());
    let actions = Arc::new(
        CharActions::new(accounts.clone(), profiles.clone(), cloud, data.clone())
            .with_battle(battle.clone()),
    );
    let matching = Arc::new(
        crate::matching::MatchingService::new(Some(accounts.clone()), Some(data))
            .with_battle(profiles, battle),
    );
    let irc = Arc::new(crate::chat::IrcServer::new());

    let router = Arc::new(Router::new(vec![
        Arc::new(WebUiService),
        Arc::new(RegistrationService::new(accounts.clone())),
        Arc::new(LoginService::new(accounts)?),
        Arc::new(CharService::new(actions)),
        Arc::new(crate::dldata::DownloadableContentService),
    ]));

    let listener = TcpListener::bind((LOOPBACK, options.port))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let connections = Arc::new(Connections::new());
    let stop = Arc::new(AtomicBool::new(false));

    let accept_thread = {
        let connections = connections.clone();
        let stop = stop.clone();
        let log_requests = options.log_requests;
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        // Windows accepted sockets inherit the listener's non-blocking mode.
                        let _ = stream.set_nonblocking(false);
                        let guard = connections.add(&stream);
                        let router = router.clone();
                        let tls = tls.clone();
                        let matching = matching.clone();
                        let irc = irc.clone();
                        thread::spawn(move || {
                            let _guard = guard;
                            if let Err(error) =
                                handle_connection(stream, router, tls, matching, irc, log_requests)
                            {
                                if log_requests {
                                    eprintln!("connection: {error}");
                                }
                            }
                        });
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => {
                        eprintln!("accepting connections failed: {error}");
                        break;
                    }
                }
            }
        })
    };

    Ok(RunningServer {
        addr,
        connections,
        stop,
        accept_thread: Some(accept_thread),
    })
}

/// Where the server keeps accounts and TLS files for a data folder.
pub fn data_paths(data_folder: &Path) -> (PathBuf, PathBuf) {
    (data_folder.join("accounts.json"), data_folder.join("tls"))
}
