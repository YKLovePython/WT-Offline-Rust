//! The local matching server: the client's binary TCP protocol (packets of LZ4 blocks,
//! messages of one kind byte plus JSON), the encrypted session after `mlogin.login`, and the
//! requests the stock UI sends right after sign-in.
//!
//! Ported from WT-Offline `apps/server/src/matching` (AGPL-3.0-or-later).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use aes_gcm::aead::{Aead, KeyInit};
use base64::Engine;
use rsa::pkcs8::DecodePrivateKey;
use rsa::RsaPrivateKey;
use serde_json::{json, Map, Value};

use crate::accounts::AccountStore;

const HEADER_SIZE: usize = 9;
const MAX_PACKET_SIZE: usize = 0x10_0000;
pub const PACKET_TYPE: u8 = 1;
const ENVELOPE_HEADER_BYTES: usize = 16;
const MAX_CIPHERTEXT_BYTES: usize = 0x10_0000;

pub const MESSAGE_KIND_REQUEST: u8 = 0x1a;
pub const MESSAGE_KIND_ANSWER: u8 = 0x1b;
pub const REQUEST_TYPE: i64 = 52;
pub const NOTIFY_TYPE: i64 = 49;
pub const PING_TYPE: i64 = 100;

const MATCHING_KEY_PEM: &[u8] = include_bytes!("assets/local-matching-server.key.pem");
const CLUSTERS: [&str; 4] = ["EU", "NA", "CIS", "SA"];
const SECRET_KEYS: [&str; 5] = [
    "auth_jwt",
    "auth_jwt_enc",
    "session_key_evp",
    "chard_token",
    "login",
];

// ---------------------------------------------------------------------------------------
// LZ4 block format
// ---------------------------------------------------------------------------------------

pub fn decode_lz4_block(block: &[u8], decoded_size: usize) -> Result<Vec<u8>, String> {
    let mut output = vec![0u8; decoded_size];
    let mut at = 0usize;
    let mut out = 0usize;
    while at < block.len() {
        let token = block[at];
        at += 1;
        let mut literal_length = usize::from(token >> 4);
        if literal_length == 15 {
            literal_length += read_length_extension(block, &mut at)?;
        }
        if out + literal_length > decoded_size || at + literal_length > block.len() {
            return Err("lz4: literals run past the end".to_string());
        }
        output[out..out + literal_length].copy_from_slice(&block[at..at + literal_length]);
        at += literal_length;
        out += literal_length;
        if at >= block.len() {
            break;
        }
        if at + 2 > block.len() {
            return Err("lz4: truncated match offset".to_string());
        }
        let offset = usize::from(block[at]) | (usize::from(block[at + 1]) << 8);
        at += 2;
        if offset == 0 || offset > out {
            return Err("lz4: bad match offset".to_string());
        }
        let mut match_length = usize::from(token & 15) + 4;
        if (token & 15) == 15 {
            match_length += read_length_extension(block, &mut at)?;
        }
        if out + match_length > decoded_size {
            return Err("lz4: match runs past the end".to_string());
        }
        for _ in 0..match_length {
            output[out] = output[out - offset];
            out += 1;
        }
    }
    if out != decoded_size {
        return Err(format!("lz4: decoded {out} bytes, expected {decoded_size}"));
    }
    Ok(output)
}

fn read_length_extension(block: &[u8], at: &mut usize) -> Result<usize, String> {
    let mut total = 0usize;
    loop {
        if *at >= block.len() {
            return Err("lz4: truncated length".to_string());
        }
        let byte = block[*at];
        *at += 1;
        total += usize::from(byte);
        if byte != 255 {
            return Ok(total);
        }
    }
}

/// A block of literals only: valid LZ4 that any decoder reads.
pub fn encode_lz4_block_literals(data: &[u8]) -> Vec<u8> {
    let mut extension = Vec::new();
    if data.len() >= 15 {
        let mut rest = data.len() - 15;
        while rest >= 255 {
            extension.push(255);
            rest -= 255;
        }
        extension.push(rest as u8);
    }
    let mut block = Vec::with_capacity(1 + extension.len() + data.len());
    block.push((data.len().min(15) as u8) << 4);
    block.extend_from_slice(&extension);
    block.extend_from_slice(data);
    block
}

// ---------------------------------------------------------------------------------------
// Packets
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchingPacket {
    pub packet_type: u8,
    pub payload: Vec<u8>,
}

#[derive(Default)]
pub struct PacketReader {
    pending: Vec<u8>,
}

impl PacketReader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn append(&mut self, chunk: &[u8]) {
        self.pending.extend_from_slice(chunk);
    }

    /// The next complete packet, or `None` when more bytes are needed.
    pub fn next_packet(&mut self) -> Result<Option<MatchingPacket>, String> {
        if self.pending.len() < HEADER_SIZE {
            return Ok(None);
        }
        let size = u32::from_le_bytes([
            self.pending[1],
            self.pending[2],
            self.pending[3],
            self.pending[4],
        ]) as usize;
        if !(HEADER_SIZE..MAX_PACKET_SIZE).contains(&size) {
            return Err(format!("matching: bad packet size {size}"));
        }
        if self.pending.len() < size {
            return Ok(None);
        }
        let decoded_size = u32::from_le_bytes([
            self.pending[5],
            self.pending[6],
            self.pending[7],
            self.pending[8],
        ]) as usize;
        let payload = decode_lz4_block(&self.pending[HEADER_SIZE..size], decoded_size)?;
        let packet = MatchingPacket {
            packet_type: self.pending[0],
            payload,
        };
        self.pending.drain(..size);
        Ok(Some(packet))
    }

    /// Remove and return the bytes not yet read as packets.
    pub fn take_rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }
}

pub fn encode_packet(payload: &[u8]) -> Result<Vec<u8>, String> {
    let block = encode_lz4_block_literals(payload);
    let total = HEADER_SIZE + block.len();
    if total >= MAX_PACKET_SIZE {
        return Err(format!(
            "matching: packet of {total} bytes is too large for the client"
        ));
    }
    let mut packet = Vec::with_capacity(total);
    packet.push(PACKET_TYPE);
    packet.extend_from_slice(&(total as u32).to_le_bytes());
    packet.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    packet.extend_from_slice(&block);
    Ok(packet)
}

// ---------------------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct MatchingMessage {
    pub kind: u8,
    pub json: Value,
}

#[derive(Debug, Clone)]
pub struct MatchingRequest {
    pub id: i64,
    pub request_type: i64,
    pub name: String,
    pub params: Value,
}

impl MatchingRequest {
    pub fn param(&self, name: &str) -> Option<&Value> {
        self.params.get(name)
    }

    pub fn param_str(&self, name: &str) -> Option<&str> {
        self.params.get(name).and_then(Value::as_str)
    }

    pub fn param_i64(&self, name: &str) -> Option<i64> {
        match self.params.get(name)? {
            Value::Number(number) => number.as_i64().or_else(|| {
                number
                    .as_f64()
                    .filter(|value| value.fract() == 0.0 && value.is_finite())
                    .map(|value| value as i64)
            }),
            _ => None,
        }
    }
}

pub fn decode_message(payload: &[u8]) -> Result<MatchingMessage, String> {
    let Some((&kind, rest)) = payload.split_first() else {
        return Err("matching: empty message".to_string());
    };
    let text = std::str::from_utf8(rest).map_err(|error| format!("matching: {error}"))?;
    let json: Value =
        serde_json::from_str(text).map_err(|error| format!("matching: malformed JSON: {error}"))?;
    if !json.is_object() {
        return Err("matching: message is not a JSON object".to_string());
    }
    Ok(MatchingMessage { kind, json })
}

pub fn encode_message(message: &MatchingMessage) -> Vec<u8> {
    let text = serde_json::to_vec(&message.json).unwrap_or_else(|_| b"{}".to_vec());
    let mut payload = Vec::with_capacity(1 + text.len());
    payload.push(message.kind);
    payload.extend_from_slice(&text);
    payload
}

pub fn message_log_text(message: &MatchingMessage) -> String {
    fn redact(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, item) in map.iter_mut() {
                    if SECRET_KEYS.contains(&key.as_str()) && item.is_string() {
                        *item = Value::String("<hidden>".to_string());
                    } else {
                        redact(item);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(redact),
            _ => {}
        }
    }
    let mut copy = message.json.clone();
    redact(&mut copy);
    serde_json::to_string_pretty(&copy).unwrap_or_default()
}

/// The keep-alive's id, or `None` when the message is not a keep-alive.
pub fn as_ping(message: &MatchingMessage) -> Option<i64> {
    if message.kind != MESSAGE_KIND_REQUEST {
        return None;
    }
    if message.json.get("type").and_then(Value::as_i64) != Some(PING_TYPE) {
        return None;
    }
    message.json.get("id").and_then(Value::as_i64)
}

pub fn ping_answer(id: i64) -> MatchingMessage {
    MatchingMessage {
        kind: MESSAGE_KIND_ANSWER,
        json: json!({ "id": id, "type": PING_TYPE }),
    }
}

pub fn as_request(message: &MatchingMessage) -> Option<MatchingRequest> {
    if message.kind != MESSAGE_KIND_REQUEST {
        return None;
    }
    let id = message.json.get("id").and_then(Value::as_i64)?;
    let data = message.json.get("data")?.as_object()?;
    let request_type = message
        .json
        .get("type")
        .and_then(Value::as_i64)
        .unwrap_or(REQUEST_TYPE);
    let name = data
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let params = match data.get("data") {
        Some(value) if value.is_object() => value.clone(),
        _ => Value::Object(Map::new()),
    };
    Some(MatchingRequest {
        id,
        request_type,
        name,
        params,
    })
}

pub fn answer_to(request: &MatchingRequest, result: Value) -> MatchingMessage {
    MatchingMessage {
        kind: MESSAGE_KIND_ANSWER,
        json: json!({
            "id": request.id,
            "type": request.request_type,
            "data": { "data": result },
        }),
    }
}

pub fn notify_message(name: &str, data: Value) -> MatchingMessage {
    MatchingMessage {
        kind: MESSAGE_KIND_REQUEST,
        json: json!({ "type": NOTIFY_TYPE, "data": { "name": name, "data": data } }),
    }
}

// ---------------------------------------------------------------------------------------
// Encrypted envelopes and the session key
// ---------------------------------------------------------------------------------------

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

pub struct UnwrappedLogin {
    pub session_key: [u8; 16],
    pub fields: Vec<String>,
}

fn matching_private_key() -> Result<RsaPrivateKey, String> {
    let pem = std::str::from_utf8(MATCHING_KEY_PEM)
        .map_err(|error| format!("matching login: private key: {error}"))?;
    RsaPrivateKey::from_pkcs8_pem(pem)
        .map_err(|error| format!("matching login: private key: {error}"))
}

/// Decrypt the `login` field of `mlogin.login` and read the session key from it.
pub fn unwrap_session_key(login_field: &str) -> Result<UnwrappedLogin, String> {
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(login_field)
        .map_err(|error| format!("matching login: base64: {error}"))?;
    let padded = matching_private_key()?
        .decrypt(rsa::Pkcs1v15Encrypt, &sealed)
        .map_err(|error| format!("matching login: RSA decrypt failed: {error}"))?;
    let text = String::from_utf8(padded)
        .map_err(|_| "matching login: sealed content is not UTF-8".to_string())?;
    let inner: Value = serde_json::from_str(&text)
        .map_err(|error| format!("matching login: sealed content: {error}"))?;
    let object = inner
        .as_object()
        .ok_or_else(|| "matching login: sealed content is not a JSON object".to_string())?;
    let encoded = object
        .get("session_key_evp")
        .and_then(Value::as_str)
        .ok_or_else(|| "matching login: no session_key_evp in the sealed content".to_string())?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| format!("matching login: session key base64: {error}"))?;
    let session_key: [u8; 16] = key.try_into().map_err(|key: Vec<u8>| {
        format!(
            "matching login: session key is {} bytes, expected 16",
            key.len()
        )
    })?;
    Ok(UnwrappedLogin {
        session_key,
        fields: object.keys().cloned().collect(),
    })
}

/// True when `auth_jwt_enc` decrypts with the session key (AES-128-GCM: 12-byte nonce,
/// ciphertext, 16-byte tag).
pub fn jwt_decrypts_with(session_key: &[u8; 16], auth_jwt_enc: &str) -> bool {
    let Ok(sealed) = base64::engine::general_purpose::STANDARD.decode(auth_jwt_enc) else {
        return false;
    };
    if sealed.len() < 12 + 16 {
        return false;
    }
    let (nonce, body) = sealed.split_at(12);
    let Ok(cipher) = aes_gcm::Aes128Gcm::new_from_slice(session_key) else {
        return false;
    };
    cipher
        .decrypt(aes_gcm::Nonce::from_slice(nonce), body)
        .is_ok()
}

pub struct EnvelopeReader {
    key: [u8; 16],
    pending: Vec<u8>,
}

impl EnvelopeReader {
    pub fn new(key: [u8; 16]) -> Self {
        Self {
            key,
            pending: Vec::new(),
        }
    }

    /// Decrypted bytes of every complete envelope received so far.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        self.pending.extend_from_slice(chunk);
        let mut plaintexts = Vec::new();
        loop {
            if self.pending.len() < ENVELOPE_HEADER_BYTES {
                break;
            }
            let length = u32::from_le_bytes([
                self.pending[0],
                self.pending[1],
                self.pending[2],
                self.pending[3],
            ]) as usize;
            if length == 0 || length >= MAX_CIPHERTEXT_BYTES {
                return Err(format!("matching: bad encrypted envelope length {length}"));
            }
            if self.pending.len() < ENVELOPE_HEADER_BYTES + length {
                break;
            }
            let mut iv = [0u8; 16];
            iv.copy_from_slice(&self.pending[..ENVELOPE_HEADER_BYTES]);
            iv[0..4].fill(0);
            let mut buffer =
                self.pending[ENVELOPE_HEADER_BYTES..ENVELOPE_HEADER_BYTES + length].to_vec();
            let plaintext = Aes128CbcDec::new(&self.key.into(), &iv.into())
                .decrypt_padded_mut::<Pkcs7>(&mut buffer)
                .map_err(|_| "matching: envelope padding is invalid".to_string())?
                .to_vec();
            plaintexts.push(plaintext);
            self.pending.drain(..ENVELOPE_HEADER_BYTES + length);
        }
        Ok(plaintexts)
    }
}

pub fn seal_envelope(session_key: &[u8; 16], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut header = [0u8; ENVELOPE_HEADER_BYTES];
    crate::util::random_bytes(&mut header[4..])
        .map_err(|error| format!("matching: random bytes: {error}"))?;
    let iv = header;
    let ciphertext = Aes128CbcEnc::new(session_key.into(), &iv.into())
        .encrypt_padded_vec_mut::<Pkcs7>(plaintext);
    let length = u32::try_from(ciphertext.len()).map_err(|_| "matching: envelope too large")?;
    let mut envelope = Vec::with_capacity(ENVELOPE_HEADER_BYTES + ciphertext.len());
    envelope.extend_from_slice(&header);
    envelope[0..4].copy_from_slice(&length.to_le_bytes());
    envelope.extend_from_slice(&ciphertext);
    Ok(envelope)
}

// ---------------------------------------------------------------------------------------
// The matching service and its sessions
// ---------------------------------------------------------------------------------------

pub struct SessionControl {
    user_id: Option<String>,
    pub new_session_key: Option<[u8; 16]>,
    pub authenticate_user: Option<String>,
    pub notes: Vec<String>,
}

impl SessionControl {
    fn new(user_id: Option<String>) -> Self {
        Self {
            user_id,
            new_session_key: None,
            authenticate_user: None,
            notes: Vec::new(),
        }
    }

    pub fn authenticated_user_id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }
}

pub(crate) struct MatchingSessionHandle {
    stream: Mutex<TcpStream>,
    session_key: Mutex<Option<[u8; 16]>>,
    user_id: Mutex<Option<String>>,
    log: bool,
}

impl MatchingSessionHandle {
    fn new(stream: TcpStream, log: bool) -> Self {
        Self {
            stream: Mutex::new(stream),
            session_key: Mutex::new(None),
            user_id: Mutex::new(None),
            log,
        }
    }

    fn set_session_key(&self, key: [u8; 16]) {
        *self
            .session_key
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(key);
    }

    fn set_user_id(&self, user_id: String) {
        *self
            .user_id
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(user_id);
    }

    fn user_id(&self) -> Option<String> {
        self.user_id
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn send(&self, message: &MatchingMessage) -> Result<(), String> {
        let packet = encode_packet(&encode_message(message))?;
        let key = *self
            .session_key
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let bytes = match key {
            Some(key) => seal_envelope(&key, &packet)?,
            None => packet,
        };
        let mut stream = self
            .stream
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        stream
            .write_all(&bytes)
            .map_err(|error| format!("matching: write failed: {error}"))?;
        stream
            .flush()
            .map_err(|error| format!("matching: write failed: {error}"))
    }

    fn push_notify(&self, message: &MatchingMessage, summary_name: &str) -> bool {
        let has_key = self
            .session_key
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some();
        if !has_key {
            return false;
        }
        if self.log {
            println!(
                "matching: out notify {summary_name} (encrypted)\n{}",
                message_log_text(message)
            );
        }
        self.send(message).is_ok()
    }
}

pub(crate) fn notify_user_sessions(
    sessions: &Mutex<Vec<Arc<MatchingSessionHandle>>>,
    user_id: &str,
    name: &str,
    data: Value,
) -> bool {
    let message = notify_message(name, data);
    let list: Vec<Arc<MatchingSessionHandle>> = sessions
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let mut sent = false;
    for session in list {
        if session.user_id().as_deref() == Some(user_id) && session.push_notify(&message, name) {
            sent = true;
        }
    }
    sent
}

pub struct MatchingService {
    accounts: Option<Arc<AccountStore>>,
    data: Option<Arc<crate::game_data::GameDataCache>>,
    profiles: Option<Arc<crate::profiles::PlayerProfiles>>,
    battle: Option<Arc<crate::battle::BattleState>>,
    sessions: Arc<Mutex<Vec<Arc<MatchingSessionHandle>>>>,
}

impl MatchingService {
    pub fn new(
        accounts: Option<Arc<AccountStore>>,
        data: Option<Arc<crate::game_data::GameDataCache>>,
    ) -> Self {
        Self {
            accounts,
            data,
            profiles: None,
            battle: None,
            sessions: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn with_battle(
        mut self,
        profiles: Arc<crate::profiles::PlayerProfiles>,
        battle: Arc<crate::battle::BattleState>,
    ) -> Self {
        self.profiles = Some(profiles);
        self.battle = Some(battle);
        self
    }

    fn register_session(&self, handle: Arc<MatchingSessionHandle>) {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(handle);
    }

    fn unregister_session(&self, handle: &Arc<MatchingSessionHandle>) {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(index) = sessions
            .iter()
            .position(|session| Arc::ptr_eq(session, handle))
        {
            sessions.remove(index);
        }
    }

    fn game_modes_for(
        &self,
        control: &mut SessionControl,
    ) -> Option<Arc<crate::game_modes::GameModes>> {
        let data = self.data.as_ref()?;
        match data.game_modes() {
            Ok(modes) => Some(modes),
            Err(error) => {
                control.note(error.to_string());
                None
            }
        }
    }

    /// Answer one request. Unknown names answer success with empty data, so the client
    /// continues and shows what it asks for next.
    pub fn dispatch(
        &self,
        request: &MatchingRequest,
        control: &mut SessionControl,
    ) -> Result<Value, String> {
        match request.name.as_str() {
            "mlogin.login" => self.sign_in(request, control),
            "wtmm_static.fetch_clusters_list" => Ok(json!({ "clusters": CLUSTERS })),
            "wtmm_static.fetch_game_settings" => Ok(json!({
                "features": {
                    "hasChat": true,
                    "hasMenuChat": true,
                    "hasBattleChatModeAll": true,
                    "hasBattleChatModeTeam": true,
                    "hasBattleChatModeSquad": true,
                    "hasMenuChatMPlobby": true,
                }
            })),
            "wtmm_static.fetch_game_modes_digest" => {
                let ids = self
                    .game_modes_for(control)
                    .map(|modes| modes.ids())
                    .unwrap_or_default();
                Ok(json!({ "modes": ids }))
            }
            "match.fetch_game_modes_info" => {
                let ids: Vec<u32> = request
                    .params
                    .get("byId")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_u64().map(|id| id as u32))
                            .collect()
                    })
                    .unwrap_or_default();
                let as_string =
                    request.params.get("asString").and_then(Value::as_bool) != Some(false);
                let definitions = self
                    .game_modes_for(control)
                    .map(|modes| modes.definitions(&ids))
                    .unwrap_or_default();
                control.note(format!(
                    "{} of {} requested modes",
                    definitions.len(),
                    ids.len()
                ));
                if as_string {
                    Ok(json!({
                        "modes_str": serde_json::to_string(&definitions).unwrap_or_else(|_| "[]".to_string())
                    }))
                } else {
                    Ok(json!({ "modes": definitions }))
                }
            }
            "wtmm_static.calc_ranks" => {
                let modes = self.game_modes_for(control);
                Ok(crate::battle::requests::calc_ranks_answer(
                    &request.params,
                    modes.as_deref(),
                ))
            }
            "match.enqueue" => self.enqueue(request, control),
            "match.leave_queue" => {
                if let (Some(battle), Some(user_id)) =
                    (self.battle.as_ref(), control.authenticated_user_id())
                {
                    battle.sessions.cancel_pending_for_user(user_id);
                }
                Ok(json!({}))
            }
            "match.check_reconnect" => Ok(json!({})),
            "wto_battle.fact" => self.live_fact(request, control),
            "mrooms.leave_room" => Ok(json!({})),
            _ => Ok(json!({})),
        }
    }

    fn enqueue(
        &self,
        request: &MatchingRequest,
        control: &mut SessionControl,
    ) -> Result<Value, String> {
        let Some(user_id) = control.authenticated_user_id().map(str::to_string) else {
            control.note("rejected: matching session is not authenticated");
            return Ok(json!({ "error": "AUTH_REQ_ERROR" }));
        };
        let Some(modes) = self.game_modes_for(control) else {
            control.note("rejected: unknown game mode");
            return Ok(json!({ "error": "UNKNOWN_GAME_MODE" }));
        };
        let queued = crate::battle::requests::resolve_queued_modes(&request.params, &modes);
        if queued.is_empty() {
            control.note("rejected: unknown game mode");
            return Ok(json!({ "error": "UNKNOWN_GAME_MODE" }));
        }
        let Some(entry) = crate::battle::requests::extract_player_entry(&request.params, &user_id)
        else {
            control.note("rejected: missing player country in match.enqueue");
            return Ok(json!({ "error": "BAD_PARAMS" }));
        };
        let (Some(profiles), Some(battle), Some(data_cache)) =
            (&self.profiles, &self.battle, &self.data)
        else {
            control.note("rejected: battle services are not configured");
            return Ok(json!({ "error": "BAD_PARAMS" }));
        };
        let profile = profiles
            .profile_of(&user_id)
            .map_err(|error| error.to_string())?;
        let slot_vehicles =
            crate::profile_rules::crew_vehicles_of_country(&profile, &entry.country);
        let selected_slot_vehicle = entry.selected_slot.and_then(|slot| {
            crate::profile_rules::crew_slot_vehicle_of_country(
                &profile,
                &entry.country,
                slot.max(0) as usize,
            )
        });
        let selected_slot = match (entry.selected_slot, selected_slot_vehicle) {
            (Some(id_in_country), Some(unit_name)) => {
                Some(crate::battle::matchmaker::BattleCrewSlot {
                    id_in_country,
                    unit_name,
                })
            }
            _ => None,
        };
        let battle_data = data_cache
            .battle_data()
            .map_err(|error| error.to_string())?;
        let input = crate::battle::matchmaker::EnqueueBattleInput {
            user_id: &user_id,
            mode: queued[0],
            modes: queued.clone(),
            country: entry.country.clone(),
            slot_vehicles,
            selected_slot,
            banned_missions: entry.banned_missions,
            disliked_missions: entry.disliked_missions,
        };
        let matchmaker = crate::battle::matchmaker::BattleMatchmaker::new(
            &modes,
            &battle_data,
            &battle.sessions,
        );
        let load_loadouts = |names: &[String]| {
            data_cache
                .aircraft_loadouts_for(names)
                .map_err(|error| error.to_string())
        };
        let launch = match matchmaker.enqueue_with_loader(&input, &load_loadouts) {
            Ok(launch) => launch,
            Err(error) => {
                control.note(format!("rejected: {error}"));
                return Ok(json!({ "error": error }));
            }
        };
        control.note(format!(
            "mode={}, mission={}, mrank={}..{}",
            launch.mode_name, launch.mission_name, launch.min_mrank, launch.max_mrank
        ));
        let mut player_vehicles: Vec<String> = Vec::new();
        if let Some(selected) = &launch.selected_slot {
            player_vehicles.push(selected.unit_name.clone());
        } else {
            player_vehicles.extend(input.slot_vehicles.iter().cloned());
        }
        for slot in &launch.extra_battle_slots {
            player_vehicles.push(slot.unit_name.clone());
        }
        let mut seen = std::collections::HashSet::new();
        player_vehicles.retain(|vehicle| seen.insert(vehicle.clone()));
        let awards = battle_data.economy.banner_params_json(
            &player_vehicles,
            crate::battle::economy::economy_difficulty(queued[0].declaration.difficulty),
        );
        let payload = crate::battle::launch_notify::battle_launch_notify(
            &launch,
            awards,
            &battle_data.economy.mission_scores(),
        )
        .map_err(|error| error.to_string())?;
        let session_id = launch.session_id.clone();
        let sessions = self.sessions.clone();
        let state = battle.clone();
        let user_for_thread = user_id.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            if !state.sessions.is_pending(&user_for_thread, &session_id) {
                return;
            }
            state.sessions.clear_pending(&user_for_thread, &session_id);
            notify_user_sessions(&sessions, &user_for_thread, "mrpc.generic_notify", payload);
        });
        Ok(json!({}))
    }

    fn live_fact(
        &self,
        request: &MatchingRequest,
        control: &mut SessionControl,
    ) -> Result<Value, String> {
        let user_id = control.authenticated_user_id().unwrap_or("");
        let (Some(battle), Some(data_cache)) = (&self.battle, &self.data) else {
            return Ok(json!({ "streaks": [] }));
        };
        match data_cache.battle_data() {
            Ok(data) => Ok(crate::battle::requests::live_fact(
                &request.params,
                user_id,
                battle,
                &data,
            )),
            Err(error) => {
                control.note(error.to_string());
                Ok(json!({ "streaks": [] }))
            }
        }
    }

    fn sign_in(
        &self,
        request: &MatchingRequest,
        control: &mut SessionControl,
    ) -> Result<Value, String> {
        if let Some(login) = request.param_str("login") {
            let unwrapped = unwrap_session_key(login)?;
            let verified = request
                .param_str("auth_jwt_enc")
                .is_some_and(|jwt| jwt_decrypts_with(&unwrapped.session_key, jwt));
            control.note(format!(
                "session key unwrapped (sealed fields: {}); auth_jwt_enc {}",
                unwrapped.fields.join(", "),
                if verified {
                    "decrypts with it"
                } else {
                    "does NOT decrypt with it"
                }
            ));
            control.new_session_key = Some(unwrapped.session_key);
        } else {
            control.note("no sealed login field: the connection stays unencrypted");
        }

        let user_id_text = match request.param("user_id") {
            Some(Value::Number(number)) => number
                .as_i64()
                .filter(|value| value.abs() <= 9_007_199_254_740_991)
                .map(|value| value.to_string())
                .unwrap_or_default(),
            Some(Value::String(text)) => text.trim().to_string(),
            _ => String::new(),
        };
        if !user_id_text.is_empty() {
            if let Some(account) = self
                .accounts
                .as_ref()
                .and_then(|accounts| accounts.by_user_id(&user_id_text))
            {
                control.note(format!(
                    "authenticated user {} ({})",
                    account.user_id, account.nick
                ));
                control.authenticate_user = Some(account.user_id.clone());
            }
        }
        Ok(json!({}))
    }
}

pub struct MatchingSession {
    stream: TcpStream,
    service: Arc<MatchingService>,
    handle: Arc<MatchingSessionHandle>,
    log: bool,
    packets: PacketReader,
    envelopes: Option<EnvelopeReader>,
}

impl MatchingSession {
    pub(crate) fn new(
        stream: TcpStream,
        service: Arc<MatchingService>,
        handle: Arc<MatchingSessionHandle>,
        log: bool,
    ) -> Self {
        Self {
            stream,
            service,
            handle,
            log,
            packets: PacketReader::new(),
            envelopes: None,
        }
    }

    pub fn run(mut self) -> std::io::Result<()> {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let read = match self.stream.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => read,
                Err(error) => {
                    if self.log {
                        eprintln!("matching: read failed: {error}");
                    }
                    return Ok(());
                }
            };
            let chunk = buffer[..read].to_vec();
            if let Err(error) = self.receive(chunk) {
                if self.log {
                    eprintln!("matching: {error}");
                }
                return Ok(());
            }
        }
    }

    fn receive(&mut self, chunk: Vec<u8>) -> Result<(), String> {
        if let Some(envelopes) = &mut self.envelopes {
            let plaintexts = envelopes.push(&chunk)?;
            for plaintext in plaintexts {
                self.read_packets(&plaintext)?;
            }
            return Ok(());
        }
        self.read_packets(&chunk)?;
        if self.envelopes.is_some() {
            let rest = self.packets.take_rest();
            if !rest.is_empty() {
                self.receive(rest)?;
            }
        }
        Ok(())
    }

    fn read_packets(&mut self, plaintext: &[u8]) -> Result<(), String> {
        self.packets.append(plaintext);
        let was_encrypted = self.envelopes.is_some();
        while let Some(packet) = self.packets.next_packet()? {
            let message = decode_message(&packet.payload)?;
            self.handle_message(message)?;
            if !was_encrypted && self.envelopes.is_some() {
                return Ok(());
            }
        }
        Ok(())
    }

    fn handle_message(&mut self, message: MatchingMessage) -> Result<(), String> {
        if let Some(ping_id) = as_ping(&message) {
            self.record_in(&message, &format!("ping #{ping_id}"));
            return self.send(ping_answer(ping_id));
        }
        let Some(request) = as_request(&message) else {
            self.record_in(&message, "not a request");
            return Ok(());
        };
        let mut control = SessionControl::new(self.handle.user_id());
        let result = self.service.dispatch(&request, &mut control)?;
        if let Some(key) = control.new_session_key {
            self.handle.set_session_key(key);
            self.envelopes = Some(EnvelopeReader::new(key));
        }
        if let Some(user_id) = control.authenticate_user {
            self.handle.set_user_id(user_id);
        }
        if self.log {
            let notes = if control.notes.is_empty() {
                String::new()
            } else {
                format!(" ({})", control.notes.join("; "))
            };
            println!(
                "matching: in {} #{} -> answer{}",
                request.name, request.id, notes
            );
        }
        let answer = answer_to(&request, result);
        self.send(answer)
    }

    fn record_in(&self, message: &MatchingMessage, summary: &str) {
        if self.log {
            println!(
                "matching: in kind {} {summary}\n{}",
                message.kind,
                message_log_text(message)
            );
        }
    }

    fn send(&mut self, message: MatchingMessage) -> Result<(), String> {
        self.handle.send(&message)
    }
}

/// Handle one accepted matching connection on its own thread.
pub fn handle_matching(
    stream: TcpStream,
    service: Arc<MatchingService>,
    log: bool,
) -> std::io::Result<()> {
    let read_stream = stream.try_clone()?;
    let handle = Arc::new(MatchingSessionHandle::new(stream, log));
    service.register_session(handle.clone());
    let result = MatchingSession::new(read_stream, service.clone(), handle.clone(), log).run();
    service.unregister_session(&handle);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_message(id: i64, name: &str, params: Value) -> MatchingMessage {
        MatchingMessage {
            kind: MESSAGE_KIND_REQUEST,
            json: json!({
                "id": id,
                "type": REQUEST_TYPE,
                "data": { "name": name, "data": params },
            }),
        }
    }

    #[test]
    fn lz4_round_trips_literals_and_longer_blocks() {
        for data in [
            Vec::new(),
            b"hello".to_vec(),
            vec![7u8; 14],
            vec![9u8; 15],
            vec![1u8; 300],
            b"matching payload with 400 bytes".repeat(20),
        ] {
            let block = encode_lz4_block_literals(&data);
            assert_eq!(decode_lz4_block(&block, data.len()).unwrap(), data);
        }
        // A compressed sequence: 4 literals, then an overlapping match of 8 bytes.
        let block = [0x44, b'a', b'b', b'c', b'd', 0x04, 0x00];
        let decoded = decode_lz4_block(&block, 12).unwrap();
        assert_eq!(decoded, b"abcdabcdabcd");
        assert!(decode_lz4_block(&block, 5).is_err());
    }

    #[test]
    fn packets_round_trip_and_collect_from_chunks() {
        let first = encode_packet(b"one").unwrap();
        let second = encode_packet(b"two").unwrap();
        let mut reader = PacketReader::new();
        let all = [first.clone(), second.clone()].concat();
        for chunk in all.chunks(3) {
            reader.append(chunk);
        }
        let mut payloads = Vec::new();
        while let Some(packet) = reader.next_packet().unwrap() {
            assert_eq!(packet.packet_type, PACKET_TYPE);
            payloads.push(packet.payload);
        }
        assert_eq!(payloads, [b"one".to_vec(), b"two".to_vec()]);
        assert!(encode_packet(&vec![0u8; 0x10_0000]).is_err());
    }

    #[test]
    fn request_answer_and_ping_messages_follow_the_envelope() {
        let message = request_message(7, "wtmm_static.fetch_clusters_list", json!({}));
        let encoded = encode_message(&message);
        let decoded = decode_message(&encoded).unwrap();
        let request = as_request(&decoded).unwrap();
        assert_eq!(request.name, "wtmm_static.fetch_clusters_list");
        assert_eq!(request.id, 7);
        assert_eq!(request.request_type, 52);

        let answer = answer_to(&request, json!({ "clusters": ["EU"] }));
        assert_eq!(answer.kind, MESSAGE_KIND_ANSWER);
        assert_eq!(answer.json["data"]["data"]["clusters"][0], "EU");
        assert_eq!(answer.json["type"], 52);
        assert_eq!(answer.json["id"], 7);

        let ping = MatchingMessage {
            kind: MESSAGE_KIND_REQUEST,
            json: json!({ "id": 11, "type": PING_TYPE }),
        };
        assert_eq!(as_ping(&ping), Some(11));
        assert!(as_request(&ping).is_none());

        let notify = notify_message("mrpc.generic_notify", json!({ "from": "inventory" }));
        assert_eq!(notify.json["type"], NOTIFY_TYPE);
        assert_eq!(notify.json["data"]["name"], "mrpc.generic_notify");
        assert!(message_log_text(&MatchingMessage {
            kind: MESSAGE_KIND_REQUEST,
            json: json!({ "login": "secret", "id": 1 })
        })
        .contains("<hidden>"));
    }

    #[test]
    fn envelopes_round_trip_and_reject_bad_padding() {
        let key = [3u8; 16];
        let first = seal_envelope(&key, b"first plaintext").unwrap();
        let second = seal_envelope(&key, b"second").unwrap();
        let mut reader = EnvelopeReader::new(key);
        let mut plaintexts = Vec::new();
        for chunk in [first, second].concat().chunks(5) {
            plaintexts.extend(reader.push(chunk).unwrap());
        }
        assert_eq!(
            plaintexts,
            [b"first plaintext".to_vec(), b"second".to_vec()]
        );
        let mut broken = EnvelopeReader::new([9u8; 16]);
        assert!(broken.push(&seal_envelope(&key, b"x").unwrap()).is_err());
    }

    #[test]
    fn a_sealed_login_unwraps_to_the_session_key() {
        let private = matching_private_key().unwrap();
        let public_key = rsa::RsaPublicKey::from(&private);
        let session_key = [5u8; 16];
        let inner = json!({
            "session_key_evp": base64::engine::general_purpose::STANDARD.encode(session_key),
            "chard_token": "abc",
        });
        let sealed = public_key
            .encrypt(
                &mut rand::thread_rng(),
                rsa::Pkcs1v15Encrypt,
                serde_json::to_string(&inner).unwrap().as_bytes(),
            )
            .unwrap();
        let login = base64::engine::general_purpose::STANDARD.encode(sealed);
        let unwrapped = unwrap_session_key(&login).unwrap();
        assert_eq!(unwrapped.session_key, session_key);
        assert!(unwrapped.fields.contains(&"session_key_evp".to_string()));
        assert!(unwrapped.fields.contains(&"chard_token".to_string()));

        // AES-128-GCM auth check with the session key.
        use aes_gcm::aead::Aead;
        let cipher = aes_gcm::Aes128Gcm::new_from_slice(&session_key).unwrap();
        let nonce = [1u8; 12];
        let encrypted = cipher.encrypt((&nonce).into(), b"jwt".as_slice()).unwrap();
        let mut sealed_jwt = nonce.to_vec();
        sealed_jwt.extend_from_slice(&encrypted);
        let encoded = base64::engine::general_purpose::STANDARD.encode(sealed_jwt);
        assert!(jwt_decrypts_with(&session_key, &encoded));
        assert!(!jwt_decrypts_with(&[6u8; 16], &encoded));
    }

    #[test]
    fn real_pack_enqueue_answers_success_and_rejects_unknown_mode() {
        let Some(folder) = std::env::var_os("WT_GAME_DIR") else {
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let game = Arc::new(crate::game::GameFiles::new(Some(folder.into())));
        let data = Arc::new(crate::game_data::GameDataCache::new(game.clone()));
        let accounts = Arc::new(AccountStore::load(temp.path()).unwrap());
        crate::accounts::AccountStore::register(&accounts, "queue-player", "pw", "Player").unwrap();
        let user_id = accounts.by_login("queue-player").unwrap().user_id;
        let profiles = Arc::new(crate::profiles::PlayerProfiles::open(
            temp.path(),
            game,
            data.clone(),
        ));
        let battle = Arc::new(crate::battle::BattleState::new());
        let service =
            MatchingService::new(Some(accounts), Some(data)).with_battle(profiles, battle);
        let params = |mode: &str| {
            let mut players = Map::new();
            players.insert(user_id.clone(), json!({ "country": "usa" }));
            json!({ "mode": mode, "players": Value::Object(players) })
        };
        let mut control = SessionControl::new(Some(user_id.clone()));
        let unknown =
            as_request(&request_message(1, "match.enqueue", params("no_such_mode"))).unwrap();
        assert_eq!(
            service.dispatch(&unknown, &mut control).unwrap(),
            json!({ "error": "UNKNOWN_GAME_MODE" })
        );
        let mut control = SessionControl::new(None);
        let unauthenticated =
            as_request(&request_message(2, "match.enqueue", params("air_arcade"))).unwrap();
        assert_eq!(
            service.dispatch(&unauthenticated, &mut control).unwrap(),
            json!({ "error": "AUTH_REQ_ERROR" })
        );
        let mut control = SessionControl::new(Some(user_id.clone()));
        let request =
            as_request(&request_message(3, "match.enqueue", params("air_arcade"))).unwrap();
        let result = service.dispatch(&request, &mut control);
        if let Err(error) = &result {
            eprintln!("enqueue error: {error}");
        }
        assert_eq!(result.unwrap(), json!({}));
    }

    #[test]
    fn notifications_are_pushed_encrypted_to_the_authenticated_session() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        let key = [9u8; 16];
        let handle = Arc::new(MatchingSessionHandle::new(server, false));
        handle.set_session_key(key);
        handle.set_user_id("user-1".to_string());
        let sessions = Mutex::new(vec![handle]);
        assert!(!notify_user_sessions(
            &sessions,
            "other",
            "mrpc.generic_notify",
            json!({ "from": "wto_battle" })
        ));
        assert!(notify_user_sessions(
            &sessions,
            "user-1",
            "mrpc.generic_notify",
            json!({ "from": "wto_battle", "func": "launch" })
        ));
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut header = [0u8; 16];
        client.read_exact(&mut header).unwrap();
        let length = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let mut cipher = vec![0u8; length];
        client.read_exact(&mut cipher).unwrap();
        let mut envelope = EnvelopeReader::new(key);
        let plaintexts = envelope
            .push(&[header.as_slice(), cipher.as_slice()].concat())
            .unwrap();
        assert_eq!(plaintexts.len(), 1);
        let mut packets = PacketReader::new();
        packets.append(&plaintexts[0]);
        let packet = packets.next_packet().unwrap().unwrap();
        let message = decode_message(&packet.payload).unwrap();
        assert_eq!(message.kind, MESSAGE_KIND_REQUEST);
        assert_eq!(message.json["type"], NOTIFY_TYPE);
        assert_eq!(message.json["data"]["name"], "mrpc.generic_notify");
        assert_eq!(message.json["data"]["data"]["from"], "wto_battle");
        assert_eq!(message.json["data"]["data"]["func"], "launch");
    }

    #[test]
    fn the_service_answers_known_requests_and_unknown_ones_with_empty_data() {
        let folder = tempfile::tempdir().unwrap();
        let accounts = Arc::new(AccountStore::load(folder.path()).unwrap());
        crate::accounts::AccountStore::register(&accounts, "player", "pw", "Player").unwrap();
        let user_id = accounts.by_login("player").unwrap().user_id;
        let service = MatchingService::new(Some(accounts), None);
        let mut control = SessionControl::new(None);
        let request = as_request(&request_message(
            1,
            "wtmm_static.fetch_clusters_list",
            json!({}),
        ))
        .unwrap();
        let result = service.dispatch(&request, &mut control).unwrap();
        assert_eq!(result["clusters"].as_array().unwrap().len(), 4);
        let settings = service
            .dispatch(
                &as_request(&request_message(
                    2,
                    "wtmm_static.fetch_game_settings",
                    json!({}),
                ))
                .unwrap(),
                &mut control,
            )
            .unwrap();
        assert_eq!(settings["features"]["hasChat"], true);
        let unknown = service
            .dispatch(
                &as_request(&request_message(3, "unknown.request", json!({}))).unwrap(),
                &mut control,
            )
            .unwrap();
        assert_eq!(unknown, json!({}));
        let sign_in = as_request(&request_message(
            4,
            "mlogin.login",
            json!({ "user_id": user_id.parse::<i64>().unwrap() }),
        ))
        .unwrap();
        let mut control = SessionControl::new(None);
        assert_eq!(service.dispatch(&sign_in, &mut control).unwrap(), json!({}));
        assert_eq!(control.authenticate_user.as_deref(), Some(user_id.as_str()));
    }
}
