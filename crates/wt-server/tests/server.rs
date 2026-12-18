//! End-to-end tests: one loopback port answering plain HTTP and TLS.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use wt_server::{start_server, ServerOptions};

fn server() -> (tempfile::TempDir, wt_server::RunningServer) {
    let folder = tempfile::tempdir().unwrap();
    let server = start_server(ServerOptions {
        data_folder: folder.path().to_path_buf(),
        game_folder: std::env::var_os("WT_GAME_DIR").map(Into::into),
        port: 0,
        log_requests: false,
    })
    .unwrap();
    (folder, server)
}

#[test]
fn profile_action_uses_the_game_template_and_persists_the_save() {
    let Some(game_folder) = std::env::var_os("WT_GAME_DIR") else {
        return;
    };
    let (folder, server) = server();
    let addr = server.local_addr();

    let registration = r#"{"login":"profile-player","password":"secret","nick":"Profile"}"#;
    let (_, body) = split(&http(
        addr,
        &format!(
            "POST /_wto/register HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{registration}",
            registration.len()
        ),
    ));
    let registered: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let user_id = registered["userId"].as_str().unwrap();
    let response = http(
        addr,
        &format!(
            "POST /char-lw-01.warthunder.com/char HTTP/1.1\r\nHost: {addr}\r\nAction: cln_upd_entitlements_full\r\nUidhint: {user_id}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
    );
    let (head, body) = split(&response);
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body.first(), Some(&b'i'));
    let profile = wt_blk::decode_blk(&body[1..], None).unwrap();
    assert_eq!(
        wt_server::profile::string_field(&profile, "charDrivenNick"),
        Some("Profile")
    );
    assert_eq!(wt_server::profile::silver_lions(&profile), 150_000);
    assert!(wt_server::profile::owned_vehicles(&profile).len() > 20);
    // Research state derived from the game files: an open rank and a research target exist,
    // and owned vehicles have modification statuses.
    assert!(wt_blk::find_block(&profile, "eras").is_some());
    assert!(wt_blk::find_block(&profile, "researchUnits").is_some());
    assert!(wt_blk::find_block(&profile, "modsResearch").is_some());
    assert!(wt_blk::find_block(&profile, "modifications").is_some());

    let saved = folder
        .path()
        .join("saves")
        .join(user_id)
        .join("profile.blk");
    assert!(
        saved.is_file(),
        "save was not written using game folder {}",
        game_folder.to_string_lossy()
    );
    let persisted = wt_blk::decode_blk(&std::fs::read(saved).unwrap(), None).unwrap();
    assert_eq!(wt_server::profile::silver_lions(&persisted), 150_000);
}

fn http(addr: std::net::SocketAddr, request: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    response
}

fn split(response: &[u8]) -> (String, Vec<u8>) {
    let position = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("headers end");
    (
        String::from_utf8_lossy(&response[..position]).into_owned(),
        response[position + 4..].to_vec(),
    )
}

#[test]
fn serves_health_registration_and_sign_in() {
    let (_folder, server) = server();
    let addr = server.local_addr();

    let (head, body) = split(&http(
        addr,
        &format!("GET /_wto/health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
    ));
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    let health: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(health["app"], "wtools-server");

    let (head, body) = split(&http(
        addr,
        &format!("GET /register HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
    ));
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert!(String::from_utf8_lossy(&body).contains("Create a local account"));

    let registration = r#"{"login":"player","password":"secret","nick":"Player"}"#;
    let (head, body) = split(&http(
        addr,
        &format!(
            "POST /_wto/register HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{registration}",
            registration.len()
        ),
    ));
    assert!(
        head.starts_with("HTTP/1.1 201 Created"),
        "{head}\n{}",
        String::from_utf8_lossy(&body)
    );
    let registered: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(registered["nick"], "Player");

    let form = "login=player&password=secret&v=2";
    let (head, body) = split(&http(
        addr,
        &format!(
            "POST /login.php HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}",
            form.len()
        ),
    ));
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["status"], "OK", "{answer}");
    assert_eq!(answer["nick"], "Player");
    assert_eq!(answer["user_id"], registered["userId"]);
}

#[test]
fn char_actions_get_an_empty_blk() {
    let (_folder, server) = server();
    let addr = server.local_addr();
    let response = http(
        addr,
        &format!(
            "POST /char-lw-01.warthunder.com/char HTTP/1.1\r\nHost: {addr}\r\nAction: getInfo\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
    );
    let (head, body) = split(&response);
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body.first(), Some(&b'i'));
    let blk = wt_blk::decode_blk(&body[1..], None).unwrap();
    assert!(blk.blocks.is_empty());
}

#[test]
fn the_same_port_answers_tls() {
    let (_folder, server) = server();
    let addr = server.local_addr();

    let mut stream = tls_connect(addr);
    let request = format!("GET /_wto/health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => response.extend_from_slice(&buffer[..read]),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => panic!("TLS read failed: {error}"),
        }
    }
    let (head, body) = split(&response);
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    let health: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(health["app"], "wtools-server");
}

#[test]
fn cloud_settings_actions_round_trip() {
    let (_folder, server) = server();
    let addr = server.local_addr();

    let registration = r#"{"login":"cloud-player","password":"secret","nick":"Cloud"}"#;
    let (_, body) = split(&http(
        addr,
        &format!(
            "POST /_wto/register HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{registration}",
            registration.len()
        ),
    ));
    let registered: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let user_id = registered["userId"].as_str().unwrap().to_string();

    let action = |name: &str, extra_headers: &str, body: &[u8]| {
        let mut request = format!(
            "POST /char-lw-01.warthunder.com/char HTTP/1.1\r\nHost: {addr}\r\nAction: {name}\r\nUidhint: {user_id}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        request.extend_from_slice(body);
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(&request).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        split(&response)
    };

    let (head, body) = action("cln_get_initial_meta", "", &[]);
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body.first(), Some(&b'i'));
    let meta = wt_blk::decode_blk(&body[1..], None).unwrap();
    let general = wt_blk::find_block(&meta, "generalBlkMeta").unwrap();
    assert!(wt_blk::find_block(general, "__schema").is_some());

    let (head, body) = action(
        "cln_get_general_blk",
        "blkType: GBT_GENERAL_SETTINGS\r\n",
        &[],
    );
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    let container = wt_blk::decode_blk(&body, None).unwrap();
    assert_eq!(
        wt_server::profile::int_field(&container, "version"),
        Some(1)
    );
    let content = wt_blk::find_block(&container, "content").unwrap();
    let settings =
        wt_blk::find_block(wt_blk::find_block(content, "profile").unwrap(), "settings").unwrap();
    assert_eq!(
        wt_server::profile::int_field(settings, "hudShowFuel"),
        Some(2)
    );

    let mut new_content = wt_blk::empty_block("content");
    wt_server::profile::set_string(&mut new_content, "key", "value");
    let uploaded = wt_server::build_container_blk(5, &new_content);
    let mut marked = vec![b'i'];
    marked.extend_from_slice(&wt_blk::encode_blk(&uploaded).unwrap());
    let (_, body) = action(
        "cln_set_general_blk",
        "type: GBT_GENERAL_STORAGE\r\nversion: 1\r\n",
        &marked,
    );
    assert_eq!(body, b"!OK");

    let (_, body) = action(
        "cln_get_general_blk",
        "blkType: GBT_GENERAL_STORAGE\r\n",
        &[],
    );
    let container = wt_blk::decode_blk(&body, None).unwrap();
    assert_eq!(
        wt_server::profile::int_field(&container, "version"),
        Some(5)
    );
    let content = wt_blk::find_block(&container, "content").unwrap();
    assert_eq!(
        wt_server::profile::string_field(content, "key"),
        Some("value")
    );

    let (_, body) = action("cln_get_meta_blk", "", &[]);
    let meta = wt_blk::decode_blk(&body, None).unwrap();
    let storage = wt_blk::find_block(&meta, "GBT_GENERAL_STORAGE").unwrap();
    assert_eq!(wt_server::profile::int_field(storage, "version"), Some(5));

    let (_, body) = action("cln_bulk_set_gblk", "", b"not-pbbd");
    assert_eq!(body, b"!ERROR:BAD_PARAM");
}

#[test]
fn price_table_decals_and_showcase_actions_work() {
    if std::env::var_os("WT_GAME_DIR").is_none() {
        return;
    }
    let (_folder, server) = server();
    let addr = server.local_addr();
    let registration = r#"{"login":"card-player","password":"secret","nick":"Card"}"#;
    let (_, body) = split(&http(
        addr,
        &format!(
            "POST /_wto/register HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{registration}",
            registration.len()
        ),
    ));
    let registered: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let user_id = registered["userId"].as_str().unwrap().to_string();

    let call = |name: &str, body: &[u8]| {
        let mut request = format!(
            "POST /char-lw-01.warthunder.com/char HTTP/1.1\r\nHost: {addr}\r\nAction: {name}\r\nUidhint: {user_id}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        request.extend_from_slice(body);
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(&request).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        split(&response)
    };
    let marked = |block: &wt_blk::BlkBlock| {
        let mut body = vec![b'i'];
        body.extend_from_slice(&wt_blk::encode_blk(block).unwrap());
        body
    };

    let (head, body) = call("cln_get_price_ex", &[]);
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body.first(), Some(&b'i'));
    let table = wt_blk::decode_blk(&body[1..], None).unwrap();
    let common = wt_blk::find_block(&table, "Common").unwrap();
    assert!(
        wt_blk::find_block(common, "aircrafts")
            .unwrap()
            .blocks
            .len()
            > 100
    );

    let mut layout = wt_blk::empty_block("");
    let mut vehicle = wt_blk::BlkBlock::new("p-26a_34_m2");
    let mut skin = wt_blk::BlkBlock::new("us_camo_olive");
    wt_server::profile::set_string(&mut skin, "skin_condition", "0.5");
    vehicle.blocks.push(skin);
    layout.blocks.push(vehicle);
    let (_, body) = call("cln_save_decals", &marked(&layout));
    assert_eq!(body.first(), Some(&b'i'));
    let answer = wt_blk::decode_blk(&body[1..], None).unwrap();
    let saved = wt_blk::find_block(&answer, "p-26a_34_m2").unwrap();
    assert_eq!(
        wt_server::profile::string_field(
            wt_blk::find_block(saved, "us_camo_olive").unwrap(),
            "skin_condition"
        ),
        Some("0.5")
    );

    let mut request = wt_blk::empty_block("");
    wt_server::profile::set_string(&mut request, "showcaseType", "favorite_unit");
    wt_server::profile::set_string(&mut request, "favoriteUnit", "p-26a_34_m2");
    wt_server::profile::set_string(&mut request, "favoriteUnitDifficulty", "historical");
    let (_, body) = call("cln_save_profile_showcase", &marked(&request));
    assert_eq!(body.first(), Some(&b'i'));
    let (_, body) = call("cln_get_showcases", &[]);
    let showcases = wt_blk::decode_blk(&body[1..], None).unwrap();
    assert_eq!(
        wt_server::profile::string_field(&showcases, "current"),
        Some("favorite_unit")
    );
    let favorite = wt_blk::find_block(&showcases, "favorite_unit").unwrap();
    assert_eq!(
        wt_server::profile::string_field(favorite, "unit"),
        Some("p-26a_34_m2")
    );
}

#[test]
fn the_same_port_answers_matching_packets() {
    let (_folder, server) = server();
    let addr = server.local_addr();
    let message = wt_server::matching::MatchingMessage {
        kind: wt_server::matching::MESSAGE_KIND_REQUEST,
        json: serde_json::json!({
            "id": 7,
            "type": 52,
            "data": { "name": "wtmm_static.fetch_clusters_list", "data": {} },
        }),
    };
    let packet =
        wt_server::matching::encode_packet(&wt_server::matching::encode_message(&message)).unwrap();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(&packet).unwrap();
    let mut reader = wt_server::matching::PacketReader::new();
    let mut buffer = [0u8; 4096];
    let mut answer = None;
    while answer.is_none() {
        let read = stream.read(&mut buffer).unwrap();
        assert!(read > 0, "connection closed before the answer");
        reader.append(&buffer[..read]);
        answer = reader.next_packet().unwrap();
    }
    let message = wt_server::matching::decode_message(&answer.unwrap().payload).unwrap();
    assert_eq!(message.kind, wt_server::matching::MESSAGE_KIND_ANSWER);
    assert_eq!(message.json["id"], 7);
    assert_eq!(
        message.json["data"]["data"]["clusters"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

fn tls_connect(
    addr: std::net::SocketAddr,
) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, Error, SignatureScheme};

    #[derive(Debug)]
    struct AcceptAnyCertificate;

    impl ServerCertVerifier for AcceptAnyCertificate {
        fn verify_server_cert(
            &self,
            _end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            #[allow(deprecated)]
            rustls::crypto::ring::default_provider()
                .signature_verification_algorithms
                .supported_schemes()
        }
    }

    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyCertificate))
        .with_no_client_auth();
    let connection =
        rustls::ClientConnection::new(Arc::new(config), ServerName::try_from("localhost").unwrap())
            .unwrap();
    let tcp = TcpStream::connect(addr).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    rustls::StreamOwned::new(connection, tcp)
}
