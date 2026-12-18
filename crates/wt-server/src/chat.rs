//! In-process RFC 1459 + Gaijin IRC chat server: hangar general rooms, custom rooms,
//! discussion threads, private messages and presence.
//!
//! Ported from WT-Offline `apps/server/src/chat` (AGPL-3.0-or-later).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, MutexGuard};

pub const IRC_SERVER_HOST: &str = "wt.local";
const MAX_BUFFER_CHARS: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrcCommand {
    pub verb: String,
    pub params: Vec<String>,
}

pub fn starts_irc_handshake(first_chunk: &[u8]) -> bool {
    if first_chunk.len() < 4 {
        return false;
    }
    let head: String = first_chunk
        .iter()
        .take(16)
        .map(|byte| char::from(*byte))
        .collect();
    let upper = head.to_ascii_uppercase();
    for prefix in ["PASS ", "NICK ", "USER ", "CAP ", "PING "] {
        if upper.starts_with(prefix) {
            return true;
        }
    }
    upper.starts_with("QUIT ")
        || upper.starts_with("QUIT\r")
        || upper.starts_with("QUIT\n")
        || upper == "QUIT"
}

pub fn parse_irc_line(raw_line: &str) -> Option<IrcCommand> {
    let line = raw_line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return None;
    }
    let mut rest = line;
    if let Some(stripped) = rest.strip_prefix(':') {
        let space = stripped.find(' ')?;
        rest = stripped[space + 1..].trim_start_matches(' ');
    }
    if rest.is_empty() {
        return None;
    }
    let Some(verb_end) = rest.find(' ') else {
        return Some(IrcCommand {
            verb: rest.to_ascii_uppercase(),
            params: Vec::new(),
        });
    };
    let verb = rest[..verb_end].to_ascii_uppercase();
    let mut cursor = &rest[verb_end + 1..];
    let mut params = Vec::new();
    while !cursor.is_empty() {
        cursor = cursor.trim_start_matches(' ');
        if cursor.is_empty() {
            break;
        }
        if let Some(trailing) = cursor.strip_prefix(':') {
            params.push(trailing.to_string());
            break;
        }
        match cursor.find(' ') {
            None => {
                params.push(cursor.to_string());
                break;
            }
            Some(next) => {
                params.push(cursor[..next].to_string());
                cursor = &cursor[next + 1..];
            }
        }
    }
    Some(IrcCommand { verb, params })
}

fn sanitize_token(text: &str) -> String {
    text.chars()
        .filter(|character| !matches!(character, '\r' | '\n' | '\0' | ' '))
        .collect()
}

fn sanitize_trailing(text: &str) -> String {
    text.chars()
        .map(|character| {
            if matches!(character, '\r' | '\n' | '\0') {
                ' '
            } else {
                character
            }
        })
        .collect()
}

pub fn format_server_numeric(
    code: &str,
    nick: &str,
    params: &[&str],
    trailing: Option<&str>,
) -> String {
    let target = sanitize_token(if nick.is_empty() { "*" } else { nick });
    let middle = if params.is_empty() {
        String::new()
    } else {
        format!(
            " {}",
            params
                .iter()
                .map(|param| sanitize_token(param))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let suffix = trailing
        .map(|trailing| format!(" :{}", sanitize_trailing(trailing)))
        .unwrap_or_default();
    format!(":{IRC_SERVER_HOST} {code} {target}{middle}{suffix}\r\n")
}

pub fn format_server_command(verb: &str, params: &[&str], trailing: Option<&str>) -> String {
    let middle = if params.is_empty() {
        String::new()
    } else {
        format!(
            " {}",
            params
                .iter()
                .map(|param| sanitize_token(param))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let suffix = trailing
        .map(|trailing| format!(" :{}", sanitize_trailing(trailing)))
        .unwrap_or_default();
    format!(":{IRC_SERVER_HOST} {verb}{middle}{suffix}\r\n")
}

pub fn format_user_event(
    nick: &str,
    user: &str,
    verb: &str,
    params: &[&str],
    trailing: Option<&str>,
) -> String {
    let safe_nick = sanitize_token(if nick.is_empty() { "Player" } else { nick });
    let safe_user = sanitize_token(if user.is_empty() { "0" } else { user });
    let middle = if params.is_empty() {
        String::new()
    } else {
        format!(
            " {}",
            params
                .iter()
                .map(|param| sanitize_token(param))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let suffix = trailing
        .map(|trailing| format!(" :{}", sanitize_trailing(trailing)))
        .unwrap_or_default();
    format!(":{safe_nick}!{safe_user}@127.0.0.1 {verb}{middle}{suffix}\r\n")
}

pub fn sanitize_channel_name(raw: &str) -> String {
    let trimmed = sanitize_token(raw);
    if trimmed.is_empty() {
        "#general".to_string()
    } else if trimmed.starts_with('#') || trimmed.starts_with('&') {
        trimmed
    } else {
        format!("#{trimmed}")
    }
}

struct SessionState {
    writer: TcpStream,
    nick: String,
    user: String,
    real_name: String,
    registered: bool,
    channels: HashSet<String>,
}

struct ChannelState {
    topic: String,
    members: HashSet<u64>,
}

#[derive(Default)]
struct IrcState {
    sessions: HashMap<u64, SessionState>,
    channels: HashMap<String, ChannelState>,
    next_session_id: u64,
    next_thread_id: u64,
}

impl IrcState {
    fn send(&self, session: u64, line: &str) {
        if let Some(session) = self.sessions.get(&session) {
            let mut stream = &session.writer;
            let _ = stream.write_all(line.as_bytes());
            let _ = stream.flush();
        }
    }

    fn handle_command(&mut self, session: u64, command: IrcCommand) {
        let p0 = command.params.first().cloned().unwrap_or_default();
        let p1 = command.params.get(1).cloned().unwrap_or_default();
        match command.verb.as_str() {
            "CAP" => {
                if p0.eq_ignore_ascii_case("LS") {
                    self.send(
                        session,
                        &format_server_command("CAP", &["*", "LS"], Some("")),
                    );
                }
            }
            "PASS" | "PONG" => {}
            "NICK" => self.handle_nick(session, &p0),
            "USER" => {
                if let Some(state) = self.sessions.get_mut(&session) {
                    state.user = if p0.is_empty() { "0".to_string() } else { p0 };
                    state.real_name = command
                        .params
                        .get(3)
                        .cloned()
                        .unwrap_or_else(|| state.user.clone());
                }
                self.try_complete_registration(session);
            }
            "PING" => {
                let trailing = if p0.is_empty() { IRC_SERVER_HOST } else { &p0 };
                self.send(
                    session,
                    &format_server_command("PONG", &[IRC_SERVER_HOST], Some(trailing)),
                );
            }
            "JOIN" => self.handle_join(session, &p0),
            "PART" => self.handle_part(session, &p0, &p1),
            "PRIVMSG" | "NOTICE" => self.handle_message(session, &command.verb, &p0, &p1),
            "NAMES" => {
                let channel = sanitize_channel_name(if p0.is_empty() { "#general" } else { &p0 });
                self.send_names(session, &channel);
            }
            "LIST" => self.handle_list(session),
            "TOPIC" => self.handle_topic(session, &command.params),
            "MODE" => self.handle_mode(session, &p0),
            "WHO" => self.handle_who(session, &p0),
            "WHOIS" => self.handle_whois(session, &p0),
            "XTJOIN" => {
                let thread_id = self.next_thread_id;
                self.next_thread_id += 1;
                let topic = command
                    .params
                    .get(1)
                    .or_else(|| command.params.first())
                    .cloned()
                    .unwrap_or_else(|| "Discussion".to_string());
                self.join_channel(session, &format!("#___xthread_{thread_id}"), &topic);
            }
            "XTMETA" => self.handle_xt_meta(session, &command.params),
            "QUIT" => {
                let reason = if p0.is_empty() { "Quit" } else { &p0 }.to_string();
                if let Some(state) = self.sessions.get(&session) {
                    let _ = state.writer.shutdown(std::net::Shutdown::Both);
                }
                self.remove_session(session, &reason);
            }
            _ => {}
        }
    }

    fn handle_nick(&mut self, session: u64, raw_nick: &str) {
        let next_nick = {
            let trimmed = raw_nick.trim();
            if trimmed.is_empty() {
                format!("Player{}", self.sessions.len())
            } else {
                trimmed.to_string()
            }
        };
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        let prev_nick = std::mem::replace(&mut state.nick, next_nick.clone());
        let registered = state.registered;
        let user = state.user.clone();
        if registered && !prev_nick.is_empty() && prev_nick != next_nick {
            let line = format_user_event(&prev_nick, &user, "NICK", &[], Some(&next_nick));
            self.send(session, &line);
            return;
        }
        self.try_complete_registration(session);
    }

    fn try_complete_registration(&mut self, session: u64) {
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        if state.registered || state.nick.is_empty() || state.user.is_empty() {
            return;
        }
        state.registered = true;
        let nick = state.nick.clone();
        let user = state.user.clone();
        let welcome =
            format!("Welcome to the War Thunder Local Chat Network {nick}!{user}@127.0.0.1");
        let lines = [
            format_server_numeric("001", &nick, &[], Some(&welcome)),
            format_server_numeric(
                "002",
                &nick,
                &[],
                Some(&format!(
                    "Your host is {IRC_SERVER_HOST}, running version 1.0"
                )),
            ),
            format_server_numeric("003", &nick, &[], Some("This server was created locally")),
            format_server_numeric("004", &nick, &[IRC_SERVER_HOST, "1.0", "iow", "ntov"], None),
            format_server_numeric(
                "375",
                &nick,
                &[],
                Some(&format!("- {IRC_SERVER_HOST} Message of the Day -")),
            ),
            format_server_numeric(
                "372",
                &nick,
                &[],
                Some("- Local offline chat service active"),
            ),
            format_server_numeric("376", &nick, &[], Some("End of /MOTD command.")),
        ];
        for line in lines {
            self.send(session, &line);
        }
    }

    fn handle_join(&mut self, session: u64, raw_targets: &str) {
        if raw_targets.is_empty() {
            return;
        }
        if raw_targets == "0" {
            let channels: Vec<String> = self
                .sessions
                .get(&session)
                .map(|state| state.channels.iter().cloned().collect())
                .unwrap_or_default();
            for channel in channels {
                self.part_one(session, &channel, "");
            }
            return;
        }
        for raw in raw_targets.split(',') {
            if raw.trim().is_empty() {
                continue;
            }
            self.join_channel(session, &sanitize_channel_name(raw), "");
        }
    }

    fn join_channel(&mut self, session: u64, channel_name: &str, initial_topic: &str) {
        let Some((nick, user)) = self
            .sessions
            .get(&session)
            .map(|state| (state.nick.clone(), state.user.clone()))
        else {
            return;
        };
        let channel = self
            .channels
            .entry(channel_name.to_string())
            .or_insert_with(|| ChannelState {
                topic: String::new(),
                members: HashSet::new(),
            });
        if !initial_topic.is_empty() && channel.topic.is_empty() {
            channel.topic = initial_topic.to_string();
        }
        channel.members.insert(session);
        if let Some(state) = self.sessions.get_mut(&session) {
            state.channels.insert(channel_name.to_string());
        }
        let join_line = format_user_event(&nick, &user, "JOIN", &[], Some(channel_name));
        let members: Vec<u64> = self.channels[channel_name]
            .members
            .iter()
            .copied()
            .collect();
        for member in members {
            self.send(member, &join_line);
        }
        let topic = self.channels[channel_name].topic.clone();
        if !topic.is_empty() {
            self.send(
                session,
                &format_server_numeric("332", &nick, &[channel_name], Some(&topic)),
            );
        } else {
            self.send(
                session,
                &format_server_numeric("331", &nick, &[channel_name], Some("No topic is set")),
            );
        }
        self.send_names(session, channel_name);
    }

    fn handle_part(&mut self, session: u64, raw_targets: &str, reason: &str) {
        for raw in raw_targets.split(',') {
            if raw.trim().is_empty() {
                continue;
            }
            self.part_one(session, &sanitize_channel_name(raw), reason);
        }
    }

    fn part_one(&mut self, session: u64, channel_name: &str, reason: &str) {
        let Some(channel) = self.channels.get(channel_name) else {
            return;
        };
        if !channel.members.contains(&session) {
            return;
        }
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        let line = format_user_event(
            &state.nick,
            &state.user,
            "PART",
            &[channel_name],
            if reason.is_empty() {
                None
            } else {
                Some(reason)
            },
        );
        let members: Vec<u64> = self.channels[channel_name]
            .members
            .iter()
            .copied()
            .collect();
        for member in members {
            self.send(member, &line);
        }
        let empty = {
            let channel = self.channels.get_mut(channel_name).expect("checked");
            channel.members.remove(&session);
            channel.members.is_empty()
        };
        if let Some(state) = self.sessions.get_mut(&session) {
            state.channels.remove(channel_name);
        }
        if empty {
            self.channels.remove(channel_name);
        }
    }

    fn handle_message(&mut self, session: u64, verb: &str, target: &str, text: &str) {
        if target.is_empty() {
            return;
        }
        let Some((nick, user)) = self
            .sessions
            .get(&session)
            .map(|state| (state.nick.clone(), state.user.clone()))
        else {
            return;
        };
        if target.starts_with('#') || target.starts_with('&') {
            let channel_name = sanitize_channel_name(target);
            let Some(channel) = self.channels.get(&channel_name) else {
                if verb == "PRIVMSG" {
                    self.send(
                        session,
                        &format_server_numeric("403", &nick, &[target], Some("No such channel")),
                    );
                }
                return;
            };
            let line = format_user_event(&nick, &user, verb, &[&channel_name], Some(text));
            let members: Vec<u64> = channel.members.iter().copied().collect();
            for member in members {
                if member != session {
                    self.send(member, &line);
                }
            }
            return;
        }
        let recipient = self
            .sessions
            .iter()
            .find(|(_, state)| state.registered && state.nick == target)
            .map(|(id, state)| (*id, state.nick.clone()));
        match recipient {
            Some((id, recipient_nick)) => {
                let line = format_user_event(&nick, &user, verb, &[&recipient_nick], Some(text));
                self.send(id, &line);
            }
            None => {
                if verb == "PRIVMSG" {
                    self.send(
                        session,
                        &format_server_numeric(
                            "401",
                            &nick,
                            &[target],
                            Some("No such nick/channel"),
                        ),
                    );
                }
            }
        }
    }

    fn send_names(&self, session: u64, channel_name: &str) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        let nicks = match self.channels.get(channel_name) {
            Some(channel) => channel
                .members
                .iter()
                .filter_map(|member| self.sessions.get(member))
                .map(|session| session.nick.as_str())
                .filter(|nick| !nick.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            None => state.nick.clone(),
        };
        self.send(
            session,
            &format_server_numeric("353", &state.nick, &["=", channel_name], Some(&nicks)),
        );
        self.send(
            session,
            &format_server_numeric(
                "366",
                &state.nick,
                &[channel_name],
                Some("End of /NAMES list."),
            ),
        );
    }

    fn handle_list(&self, session: u64) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        self.send(
            session,
            &format_server_numeric("321", &state.nick, &["Channel"], Some("Users  Name")),
        );
        for (name, channel) in &self.channels {
            if name == "#___empty___" {
                continue;
            }
            let count = channel.members.len().to_string();
            self.send(
                session,
                &format_server_numeric(
                    "322",
                    &state.nick,
                    &[name.as_str(), &count],
                    Some(&channel.topic),
                ),
            );
        }
        self.send(
            session,
            &format_server_numeric("323", &state.nick, &[], Some("End of /LIST")),
        );
    }

    fn handle_topic(&mut self, session: u64, params: &[String]) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        let nick = state.nick.clone();
        let user = state.user.clone();
        let channel_name = sanitize_channel_name(params.first().map(String::as_str).unwrap_or(""));
        if !self.channels.contains_key(&channel_name) {
            self.send(
                session,
                &format_server_numeric("403", &nick, &[&channel_name], Some("No such channel")),
            );
            return;
        }
        if params.len() >= 2 {
            let topic = params[1].clone();
            if let Some(channel) = self.channels.get_mut(&channel_name) {
                channel.topic = topic.clone();
            }
            let line = format_user_event(&nick, &user, "TOPIC", &[&channel_name], Some(&topic));
            let members: Vec<u64> = self.channels[&channel_name]
                .members
                .iter()
                .copied()
                .collect();
            for member in members {
                self.send(member, &line);
            }
            return;
        }
        let topic = self.channels[&channel_name].topic.clone();
        if !topic.is_empty() {
            self.send(
                session,
                &format_server_numeric("332", &nick, &[&channel_name], Some(&topic)),
            );
        } else {
            self.send(
                session,
                &format_server_numeric("331", &nick, &[&channel_name], Some("No topic is set")),
            );
        }
    }

    fn handle_mode(&self, session: u64, target: &str) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        if target.starts_with('#') || target.starts_with('&') {
            let channel = sanitize_channel_name(target);
            self.send(
                session,
                &format_server_numeric("324", &state.nick, &[&channel, "+nt"], None),
            );
        } else {
            self.send(
                session,
                &format_server_numeric("221", &state.nick, &["+i"], None),
            );
        }
    }

    fn handle_who(&self, session: u64, target: &str) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        if target.starts_with('#') {
            let channel_name = sanitize_channel_name(target);
            if let Some(channel) = self.channels.get(&channel_name) {
                for member in &channel.members {
                    if let Some(member_state) = self.sessions.get(member) {
                        let trailing = format!("0 {}", member_state.real_name);
                        self.send(
                            session,
                            &format_server_numeric(
                                "352",
                                &state.nick,
                                &[
                                    &channel_name,
                                    &member_state.user,
                                    "127.0.0.1",
                                    IRC_SERVER_HOST,
                                    &member_state.nick,
                                    "H",
                                ],
                                Some(&trailing),
                            ),
                        );
                    }
                }
            }
        }
        let target = if target.is_empty() { "*" } else { target };
        self.send(
            session,
            &format_server_numeric("315", &state.nick, &[target], Some("End of /WHO list.")),
        );
    }

    fn handle_whois(&self, session: u64, target_nick: &str) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        if let Some(found) = self.sessions.values().find(|peer| peer.nick == target_nick) {
            self.send(
                session,
                &format_server_numeric(
                    "311",
                    &state.nick,
                    &[&found.nick, &found.user, "127.0.0.1", "*"],
                    Some(&found.real_name),
                ),
            );
        }
        let target = if target_nick.is_empty() {
            "*"
        } else {
            target_nick
        };
        self.send(
            session,
            &format_server_numeric("318", &state.nick, &[target], Some("End of /WHOIS list.")),
        );
    }

    fn handle_xt_meta(&mut self, session: u64, params: &[String]) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        let nick = state.nick.clone();
        let user = state.user.clone();
        let channel_name = sanitize_channel_name(params.first().map(String::as_str).unwrap_or(""));
        if !params
            .get(1)
            .is_some_and(|value| value.eq_ignore_ascii_case("topic"))
        {
            return;
        }
        let Some(channel) = self.channels.get_mut(&channel_name) else {
            return;
        };
        let topic = params.get(2).cloned().unwrap_or_default();
        channel.topic = topic.clone();
        let line = format_user_event(&nick, &user, "TOPIC", &[&channel_name], Some(&topic));
        let members: Vec<u64> = self.channels[&channel_name]
            .members
            .iter()
            .copied()
            .collect();
        for member in members {
            self.send(member, &line);
        }
    }

    fn remove_session(&mut self, session: u64, reason: &str) {
        let Some(removed) = self.sessions.remove(&session) else {
            return;
        };
        let quit_line = if removed.registered {
            format_user_event(&removed.nick, &removed.user, "QUIT", &[], Some(reason))
        } else {
            String::new()
        };
        let mut notified: HashSet<u64> = HashSet::new();
        for channel_name in removed.channels {
            let (peers, empty) = match self.channels.get_mut(&channel_name) {
                Some(channel) => {
                    channel.members.remove(&session);
                    let peers = if quit_line.is_empty() {
                        Vec::new()
                    } else {
                        channel.members.iter().copied().collect()
                    };
                    (peers, channel.members.is_empty())
                }
                None => (Vec::new(), false),
            };
            for peer in peers {
                if notified.insert(peer) {
                    self.send(peer, &quit_line);
                }
            }
            if empty {
                self.channels.remove(&channel_name);
            }
        }
    }
}

pub struct IrcServer {
    inner: Mutex<IrcState>,
}

impl IrcServer {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(IrcState::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, IrcState> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn add_session(&self, writer: TcpStream) -> u64 {
        let mut state = self.lock();
        state.next_session_id += 1;
        let id = state.next_session_id;
        state.sessions.insert(
            id,
            SessionState {
                writer,
                nick: String::new(),
                user: String::new(),
                real_name: String::new(),
                registered: false,
                channels: HashSet::new(),
            },
        );
        id
    }

    fn remove_session(&self, session: u64, reason: &str) {
        self.lock().remove_session(session, reason);
    }
}

impl Default for IrcServer {
    fn default() -> Self {
        Self::new()
    }
}

/// Serve one IRC connection until the client closes it.
pub fn handle_irc_connection(
    mut stream: TcpStream,
    server: Arc<IrcServer>,
    log: bool,
) -> std::io::Result<()> {
    let _ = stream.set_nodelay(true);
    let writer = stream.try_clone()?;
    let session = server.add_session(writer);
    let mut buffer = String::new();
    let mut chunk = [0u8; 4096];
    let result = (|| -> std::io::Result<()> {
        loop {
            let read = stream.read(&mut chunk)?;
            if read == 0 {
                return Ok(());
            }
            buffer.push_str(&String::from_utf8_lossy(&chunk[..read]));
            if buffer.len() > MAX_BUFFER_CHARS {
                return Ok(());
            }
            while let Some(position) = buffer.find('\n') {
                let raw_line: String = buffer.drain(..=position).collect();
                let raw_line = raw_line.trim_end_matches('\n');
                if log {
                    println!("chat: < {raw_line}");
                }
                if let Some(command) = parse_irc_line(raw_line) {
                    server.lock().handle_command(session, command);
                }
            }
        }
    })();
    server.remove_session(session, "Client disconnected");
    let _ = stream.shutdown(std::net::Shutdown::Both);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_detection_matches_the_first_commands() {
        assert!(starts_irc_handshake(b"CAP LS 302\r\n"));
        assert!(starts_irc_handshake(b"pass secret\r\n"));
        assert!(starts_irc_handshake(b"NICK player\r\n"));
        assert!(starts_irc_handshake(b"QUIT\r\n"));
        assert!(!starts_irc_handshake(b"PA"));
        assert!(!starts_irc_handshake(b"GET / HTTP/1.1"));
    }

    #[test]
    fn lines_parse_with_prefix_and_trailing() {
        let command = parse_irc_line("PRIVMSG #general :hello world\r\n").unwrap();
        assert_eq!(command.verb, "PRIVMSG");
        assert_eq!(command.params, ["#general", "hello world"]);
        let command = parse_irc_line(":nick!user@host JOIN #general").unwrap();
        assert_eq!(command.verb, "JOIN");
        assert_eq!(command.params, ["#general"]);
        let command = parse_irc_line("PING").unwrap();
        assert_eq!(command.verb, "PING");
        assert!(command.params.is_empty());
        assert!(parse_irc_line("\r\n").is_none());
    }

    #[test]
    fn formatters_sanitize_tokens_and_trailing() {
        assert_eq!(
            format_server_numeric("001", "nick", &[], Some("Welcome")),
            ":wt.local 001 nick :Welcome\r\n"
        );
        assert_eq!(
            format_server_command("CAP", &["*", "LS"], Some("")),
            ":wt.local CAP * LS :\r\n"
        );
        assert_eq!(
            format_user_event("bad nick", "u", "PRIVMSG", &["#c"], Some("a\r\nb")),
            ":badnick!u@127.0.0.1 PRIVMSG #c :a  b\r\n"
        );
        assert_eq!(sanitize_channel_name(""), "#general");
        assert_eq!(sanitize_channel_name("room"), "#room");
        assert_eq!(sanitize_channel_name("&local"), "&local");
    }

    #[test]
    fn a_session_registers_and_chats_through_the_protocol() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = Arc::new(IrcServer::new());
        let server_thread = {
            let server = server.clone();
            std::thread::spawn(move || {
                for _ in 0..2 {
                    let (stream, _) = listener.accept().unwrap();
                    let server = server.clone();
                    std::thread::spawn(move || {
                        let _ = handle_irc_connection(stream, server, false);
                    });
                }
            })
        };
        let connect = |nick: &str| {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let lines = format!(
                "CAP LS 302\r\nNICK {nick}\r\nUSER {nick} 0 * :{nick}\r\nJOIN #general\r\n"
            );
            stream.write_all(lines.as_bytes()).unwrap();
            stream
        };
        let mut alice = connect("alice");
        std::thread::sleep(std::time::Duration::from_millis(50));
        let mut bob = connect("bob");
        let read_available = |stream: &mut TcpStream| -> String {
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            stream
                .set_read_timeout(Some(std::time::Duration::from_millis(300)))
                .unwrap();
            while let Ok(read) = stream.read(&mut buf) {
                if read == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..read]);
                if !data.is_empty() {
                    // one read is enough for the test
                    break;
                }
            }
            String::from_utf8_lossy(&data).into_owned()
        };
        let first = read_available(&mut alice);
        assert!(first.contains(" 001 alice :Welcome"), "{first}");
        assert!(first.contains(" JOIN :#general"), "{first}");
        assert!(first.contains(" 353 alice = #general"), "{first}");

        bob.write_all(b"JOIN #general\r\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let join_on_alice = read_available(&mut alice);
        assert!(
            join_on_alice.contains(":bob!bob@127.0.0.1 JOIN :#general")
                || join_on_alice.contains(":bob!"),
            "{join_on_alice}"
        );
        let _ = read_available(&mut bob);
        bob.write_all(b"PRIVMSG #general :hello alice\r\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let received = read_available(&mut alice);
        assert!(
            received.contains(":bob!bob@127.0.0.1 PRIVMSG #general :hello alice"),
            "{received}"
        );
        let _ = server_thread.join();
    }
}
