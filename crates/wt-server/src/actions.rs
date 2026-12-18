//! The char actions the client calls after sign-in: initial metadata, the profile itself, the
//! end-user licence acceptance and the first-choice step.
//!
//! The client names the action in the request header `action` and identifies the player by
//! `uidhint` (the user id from the sign-in answer). An action with no handler yet gets an empty
//! BLK, which the client treats as a successful answer, so the login sequence can continue and
//! reveal what it asks for next.

use std::sync::Arc;

use serde_json::Value;
use wt_blk::{decode_blk, empty_block, encode_blk, find_block, BlkBlock, BlkValue};

use crate::accounts::AccountStore;
use crate::http::{Request, Response};
use crate::profile::{
    add_unlock, assign_crew_slots, bool_field, can_assign_crew_slots, client_profile, int_field,
    set_bool, set_int, set_int64, set_string, string_field, CrewSlotAssignment,
};
use crate::profiles::PlayerProfiles;

/// The body of a char request, when it carried a binary BLK.
pub fn decode_payload(body: &[u8]) -> Option<BlkBlock> {
    if body.is_empty() {
        return None;
    }
    match body[0] {
        // 'i': uncompressed data answer / request body.
        0x69 => decode_blk(&body[1..], None).ok(),
        // 'Z': zstd.
        0x5a => zstd::decode_all(&body[1..])
            .ok()
            .and_then(|raw| decode_blk(&raw, None).ok()),
        // Bare binary BLK labels 1, 2, 3 and 6. Labels 3 and 6 are self-contained enough for
        // request bodies (the client writes them without the pack's shared names).
        1 | 2 | 3 | 6 => decode_blk(body, None).ok(),
        _ => None,
    }
}

/// What a handler answers; [`CharAnswer::into_response`] writes it on the wire.
pub enum CharAnswer {
    /// HTTP 200, a compression marker ('i') and a binary BLK.
    Data(BlkBlock),
    /// HTTP 200, a bare binary BLK with no marker (`online_storage` answers).
    RawBlk(BlkBlock),
    /// HTTP 200, UTF-8 JSON.
    Json(Value),
    /// HTTP 200, a body starting `!OK`.
    Done,
    /// HTTP 200, a body starting `!ERROR:`.
    Error(&'static str),
}

impl CharAnswer {
    pub fn into_response(self) -> Response {
        match self {
            CharAnswer::Data(block) => match encode_blk(&block) {
                Ok(encoded) => {
                    let mut body = Vec::with_capacity(encoded.len() + 1);
                    body.push(b'i');
                    body.extend_from_slice(&encoded);
                    Response::bytes(200, "application/octet-stream", body)
                }
                Err(error) => {
                    eprintln!("[char] encoding an answer failed: {error}");
                    Response::text(500, "answer encoding failed")
                }
            },
            CharAnswer::RawBlk(block) => match encode_blk(&block) {
                Ok(body) => Response::bytes(200, "application/octet-stream", body),
                Err(error) => {
                    eprintln!("[char] encoding an answer failed: {error}");
                    Response::text(500, "answer encoding failed")
                }
            },
            CharAnswer::Json(value) => Response::json(200, &value),
            CharAnswer::Done => Response::text(200, "!OK"),
            CharAnswer::Error(code) => Response::text(200, format!("!ERROR:{code}")),
        }
    }
}

pub struct ActionContext<'a> {
    pub request: &'a Request,
    pub payload: Option<&'a BlkBlock>,
}

impl ActionContext<'_> {
    fn user_id(&self) -> Option<&str> {
        self.request.header("uidhint")
    }
}

pub struct CharActions {
    accounts: Arc<AccountStore>,
    profiles: Arc<PlayerProfiles>,
}

impl CharActions {
    pub fn new(accounts: Arc<AccountStore>, profiles: Arc<PlayerProfiles>) -> Self {
        Self { accounts, profiles }
    }

    pub fn dispatch(&self, action: &str, context: &ActionContext<'_>) -> CharAnswer {
        match action {
            "cln_get_initial_meta" => self.initial_meta(),
            "cln_upd_entitlements_full" | "cln_legacy_get_userdata" => self.profile_answer(context),
            "cln_update" => self.client_update(context),
            "cln_accept_eula" => self.accept_eula(context),
            "cln_set_starting_info" => self.set_starting_info(context),
            _ => CharAnswer::Data(empty_block("")),
        }
    }

    /// Server-side metadata the client reads while loading the save. There are no server-side
    /// binary files to fetch, so `binaryDataMetainfo` is empty.
    fn initial_meta(&self) -> CharAnswer {
        let mut meta = empty_block("");
        set_string(&mut meta, "machineId", "wto_local_machine");
        set_string(&mut meta, "bestCompression", "zstd");
        meta.blocks.push(empty_block("binaryDataMetainfo"));
        meta.blocks.push(empty_block("generalBlkMeta"));
        CharAnswer::Data(meta)
    }

    /// The whole profile, as the client's profile serializer loads it.
    fn profile_answer(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.with_account(context, |account| {
            let profile = self.profiles.profile_of(&account.user_id)?;
            Ok(CharAnswer::Data(client_profile(&profile, &account.nick)))
        })
    }

    /// `cln_update`: client-writable preferences (hangar toggles, privacy flags, map choices).
    fn client_update(&self, context: &ActionContext<'_>) -> CharAnswer {
        let Some(payload) = context.payload else {
            return CharAnswer::Error("BAD_PARAMS");
        };
        self.with_account(context, |account| {
            let profile = self.profiles.update(&account.user_id, |profile| {
                for name in [
                    "autoRefillWeapons",
                    "autoRepairAircrafts",
                    "autoBuyModifications",
                    "allowToBeAddedToContacts",
                    "allowToBeAddedToLB",
                ] {
                    if let Some(value) = bool_field(payload, name) {
                        set_bool(profile, name, value);
                    }
                }
                if let Some(value) = int_field(payload, "onlineSaveVersion") {
                    set_int(profile, "onlineSaveVersion", value as i32);
                }
                if let Some(value) = int_field(payload, "classinessMarkPriorities") {
                    set_int64(profile, "classinessMarkPriorities", value);
                }
                if let Some(preferences) = find_block(payload, "mapPreferences") {
                    let target = wt_blk::ensure_block(profile, "mapPreferences");
                    target.params = preferences.params.clone();
                    target.blocks = preferences.blocks.clone();
                }
                if let Some(logs) = find_block(payload, "userlogs") {
                    let disabled: Vec<&str> = logs
                        .blocks
                        .iter()
                        .filter(|entry| bool_field(entry, "haveToDisable") == Some(true))
                        .filter_map(|entry| entry.name.as_str())
                        .collect();
                    if let Some(saved) = wt_blk::find_block_mut(profile, "userlogs") {
                        for entry in &mut saved.blocks {
                            if entry
                                .name
                                .as_str()
                                .is_some_and(|name| disabled.contains(&name))
                            {
                                set_bool(entry, "disabled", true);
                            }
                        }
                    }
                }
            })?;
            Ok(CharAnswer::Data(client_profile(&profile, &account.nick)))
        })
    }

    /// `cln_accept_eula`: store the accepted version and answer with both accepted versions,
    /// because the client overwrites both from the answer.
    fn accept_eula(&self, context: &ActionContext<'_>) -> CharAnswer {
        let Some(payload) = context.payload else {
            return CharAnswer::Error("BAD_PARAMS");
        };
        let (Some(version), Some(kind)) =
            (int_field(payload, "version"), int_field(payload, "type"))
        else {
            return CharAnswer::Error("BAD_PARAMS");
        };
        if kind != 0 {
            return CharAnswer::Error("BAD_PARAMS");
        }
        self.with_account(context, |account| {
            let profile = self.profiles.update(&account.user_id, |profile| {
                set_int(profile, "eulaVersionAccepted", version as i32);
            })?;
            let mut answer = empty_block("");
            set_int(
                &mut answer,
                "eulaVersionAccepted",
                int_field(&profile, "eulaVersionAccepted").unwrap_or(0) as i32,
            );
            set_int(
                &mut answer,
                "ndaVersionAccepted",
                int_field(&profile, "ndaVersionAccepted").unwrap_or(0) as i32,
            );
            Ok(CharAnswer::Data(answer))
        })
    }

    /// `cln_set_starting_info`: the new player's first choice: unlocks plus crew slots.
    fn set_starting_info(&self, context: &ActionContext<'_>) -> CharAnswer {
        let Some(payload) = context.payload else {
            return CharAnswer::Error("BAD_PARAMS");
        };
        let unlocks: Vec<&str> = payload
            .params
            .iter()
            .filter(|param| param.name == "unlock")
            .filter_map(|param| match &param.value {
                BlkValue::String(value) => value.as_str(),
                _ => None,
            })
            .collect();
        let Some(country) = string_field(payload, "country") else {
            return CharAnswer::Error("BAD_PARAMS");
        };
        if unlocks.is_empty() || !country.starts_with("country_") {
            return CharAnswer::Error("BAD_PARAMS");
        }
        let Some(assignments) = read_crew_slots(payload) else {
            return CharAnswer::Error("BAD_PARAMS");
        };
        self.with_account(context, |account| {
            let chosen = format!("chosen_{country}");
            let known =
                can_assign_crew_slots(&self.profiles.profile_of(&account.user_id)?, &assignments);
            if !known {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            }
            let profile = self.profiles.update(&account.user_id, |profile| {
                for unlock in &unlocks {
                    add_unlock(profile, unlock);
                }
                add_unlock(profile, &chosen);
                assign_crew_slots(profile, &assignments);
            })?;
            Ok(CharAnswer::Data(client_profile(&profile, &account.nick)))
        })
    }

    fn with_account(
        &self,
        context: &ActionContext<'_>,
        run: impl FnOnce(&crate::accounts::Account) -> crate::error::Result<CharAnswer>,
    ) -> CharAnswer {
        let Some(account) = context
            .user_id()
            .and_then(|id| self.accounts.by_user_id(id))
        else {
            return CharAnswer::Error("AUTH_REQ_ERROR");
        };
        match run(&account) {
            Ok(answer) => answer,
            Err(error) => {
                eprintln!("[char] {} failed: {error}", context.request.path);
                CharAnswer::Error("INTERNAL_ERROR")
            }
        }
    }
}

/// The crew slot list of a request body:
///
///   batchTrainCrew{
///     trainCrew{ crewId:i=10  unitName:t="cr_32" }
///   }
fn read_crew_slots(payload: &BlkBlock) -> Option<Vec<CrewSlotAssignment>> {
    let Some(batch) = find_block(payload, "batchTrainCrew") else {
        return Some(Vec::new());
    };
    let mut assignments = Vec::new();
    for entry in &batch.blocks {
        if entry.name != "trainCrew" {
            continue;
        }
        let crew_id = match entry
            .params
            .iter()
            .find(|param| param.name == "crewId")
            .map(|param| &param.value)
        {
            Some(BlkValue::Int(value)) => *value,
            _ => return None,
        };
        let vehicle = match entry
            .params
            .iter()
            .find(|param| param.name == "unitName")
            .map(|param| &param.value)
        {
            Some(BlkValue::String(value)) => value.to_string_lossy().into_owned(),
            _ => return None,
        };
        assignments.push(CrewSlotAssignment { crew_id, vehicle });
    }
    Some(assignments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wt_blk::set_param;

    fn body(block: &BlkBlock) -> Vec<u8> {
        let mut body = vec![b'i'];
        body.extend_from_slice(&encode_blk(block).unwrap());
        body
    }

    #[test]
    fn requests_are_read_with_and_without_the_marker() {
        let mut block = empty_block("");
        set_param(&mut block, "version", BlkValue::Int(3));
        let marked = decode_payload(&body(&block)).unwrap();
        assert_eq!(int_field(&marked, "version"), Some(3));
        let bare = decode_payload(&encode_blk(&block).unwrap()).unwrap();
        assert_eq!(int_field(&bare, "version"), Some(3));
        assert!(decode_payload(&[]).is_none());
        assert!(decode_payload(b"not a blk").is_none());
    }

    #[test]
    fn crew_slots_are_read_in_order() {
        let mut payload = empty_block("");
        let mut batch = BlkBlock::new("batchTrainCrew");
        for (crew, vehicle) in [(10, "cr_32"), (11, "")] {
            let mut entry = BlkBlock::new("trainCrew");
            set_param(&mut entry, "crewId", BlkValue::Int(crew));
            set_param(&mut entry, "unitName", BlkValue::String(vehicle.into()));
            batch.blocks.push(entry);
        }
        payload.blocks.push(batch);
        let assignments = read_crew_slots(&payload).unwrap();
        assert_eq!(
            assignments,
            [
                CrewSlotAssignment {
                    crew_id: 10,
                    vehicle: "cr_32".to_string()
                },
                CrewSlotAssignment {
                    crew_id: 11,
                    vehicle: String::new()
                }
            ]
        );

        let mut broken = empty_block("");
        let mut batch = BlkBlock::new("batchTrainCrew");
        batch.blocks.push(BlkBlock::new("trainCrew"));
        broken.blocks.push(batch);
        assert!(read_crew_slots(&broken).is_none());
    }
}
