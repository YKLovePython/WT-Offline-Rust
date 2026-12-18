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
use crate::cloud_settings::{
    build_container_blk, compute_content_hash, is_pbbd_stream, is_supported_general_blk_type,
    normalize_container_blk, parse_pbbd_bulk_uploads, unpack_cloud_blk, CloudSettingsStore,
    GblkUpload,
};
use crate::crew::{self, SkillRaise};
use crate::game_data::GameDataCache;
use crate::http::{Request, Response};
use crate::modifications;
use crate::profile::{
    add_unlock, assign_crew_slots, bool_field, can_assign_crew_slots, client_profile, int_field,
    set_bool, set_int, set_int64, set_string, string_field, CrewSlotAssignment,
};
use crate::profile_rules::Price;
use crate::profiles::PlayerProfiles;
use crate::research::{self, Refusal, RuleOutcome};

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
    cloud: Arc<CloudSettingsStore>,
    data: Arc<GameDataCache>,
}

impl CharActions {
    pub fn new(
        accounts: Arc<AccountStore>,
        profiles: Arc<PlayerProfiles>,
        cloud: Arc<CloudSettingsStore>,
        data: Arc<GameDataCache>,
    ) -> Self {
        Self {
            accounts,
            profiles,
            cloud,
            data,
        }
    }

    pub fn dispatch(&self, action: &str, context: &ActionContext<'_>) -> CharAnswer {
        match action {
            "cln_get_initial_meta" => self.initial_meta(context),
            "cln_upd_entitlements_full" | "cln_legacy_get_userdata" => self.profile_answer(context),
            "cln_update" => self.client_update(context),
            "cln_accept_eula" => self.accept_eula(context),
            "cln_set_starting_info" => self.set_starting_info(context),
            "cln_get_meta_blk" => self.get_meta_blk(context),
            "cln_get_general_blk" => self.get_general_blk(context),
            "cln_set_general_blk" => self.set_general_blk(context),
            "cln_bulk_set_gblk" => self.bulk_set_gblk(context),
            "cln_set_researchable" => self.set_researchable(context),
            "cln_reset_researchable" => self.reset_researchable(context),
            "cln_convert_exp" => self.convert_exp(context),
            "cln_move_exp_to_unit" => self.move_exp_to_unit(context),
            "cln_move_exp_to_module" => self.move_exp_to_module(context),
            "cln_buy_aircraft" => self.buy_aircraft(context),
            "cln_buy_slot" => self.buy_slot(context),
            "cln_bulk_train_aircraft" => self.bulk_train_aircraft(context),
            "cln_train_aircraft" => self.train_aircraft(context),
            "cln_upgrade_crew" => self.upgrade_crew(context),
            "cln_purchase_skill_points" => self.purchase_skill_points(context),
            "cln_specialize_crew" => self.specialize_crew(context),
            _ => CharAnswer::Data(empty_block("")),
        }
    }

    /// Server-side metadata the client reads while loading the save. There are no server-side
    /// binary files to fetch, so `binaryDataMetainfo` is empty; `generalBlkMeta` carries the
    /// cloud-settings schema and saved versions.
    fn initial_meta(&self, context: &ActionContext<'_>) -> CharAnswer {
        let mut meta = empty_block("");
        set_string(&mut meta, "machineId", "wto_local_machine");
        set_string(&mut meta, "bestCompression", "zstd");
        meta.blocks.push(empty_block("binaryDataMetainfo"));
        let user_id = context.user_id().filter(|id| {
            self.accounts.by_user_id(id).is_some() && crate::cloud_settings::is_valid_user_id(id)
        });
        meta.blocks
            .push(self.cloud.build_meta_blk(user_id, Some("generalBlkMeta")));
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

    /// `cln_get_meta_blk`: the cloud settings schema and saved versions, as a bare BLK.
    fn get_meta_blk(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.with_account(context, |account| {
            Ok(CharAnswer::RawBlk(
                self.cloud.build_meta_blk(Some(&account.user_id), None),
            ))
        })
    }

    /// `cln_get_general_blk`: one saved `ContainerBlk` (or an empty version-1 container).
    fn get_general_blk(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.with_account(context, |account| {
            let Some(blk_type) = header_or_payload_string(context, "blkType") else {
                return Ok(CharAnswer::Error("BAD_PARAM"));
            };
            if !is_supported_general_blk_type(&blk_type) {
                return Ok(CharAnswer::Error("BAD_PARAM"));
            }
            let stored = self
                .cloud
                .load_container(&account.user_id, &blk_type)
                .unwrap_or_else(|| build_container_blk(1, &empty_block("content")));
            Ok(CharAnswer::RawBlk(stored))
        })
    }

    /// `cln_set_general_blk`: store one uploaded `ContainerBlk`.
    fn set_general_blk(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.with_account(context, |account| {
            let blk_type = header_or_payload_string(context, "type")
                .or_else(|| header_or_payload_string(context, "blkType"));
            let Some(blk_type) = blk_type else {
                return Ok(CharAnswer::Error("BAD_PARAM"));
            };
            if !is_supported_general_blk_type(&blk_type) {
                return Ok(CharAnswer::Error("BAD_PARAM"));
            }

            let header_version = header_or_payload_int(context, "version")
                .filter(|version| *version > 0)
                .unwrap_or(1) as i32;
            let raw_body = &context.request.body;
            let decoded = unpack_cloud_blk(raw_body, context.request.header("compr"))
                .or_else(|| context.payload.cloned());
            let Some(decoded) = decoded else {
                return Ok(CharAnswer::Error("BAD_PARAM"));
            };
            let normalized = normalize_container_blk(&decoded, header_version);
            let content_hash = header_or_payload_string(context, "contentHash")
                .unwrap_or_else(|| compute_content_hash(&normalized.content));
            let upload = GblkUpload {
                blk_type,
                version: normalized.version,
                content_hash,
                container: normalized.container,
            };
            if self.cloud.save_upload(&account.user_id, &upload) {
                Ok(CharAnswer::Done)
            } else {
                Ok(CharAnswer::Error("BAD_PARAM"))
            }
        })
    }

    /// `cln_bulk_set_gblk`: store every `store_gblk` item of a PBBD batch stream.
    fn bulk_set_gblk(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.with_account(context, |account| {
            let raw_body = &context.request.body;
            if raw_body.is_empty() || !is_pbbd_stream(raw_body) {
                return Ok(CharAnswer::Error("BAD_PARAM"));
            }
            let uploads = parse_pbbd_bulk_uploads(raw_body);
            if !uploads.is_empty() {
                self.cloud.save_bulk_uploads(&account.user_id, &uploads);
            }
            Ok(CharAnswer::Done)
        })
    }

    /// Run one rule on the player's profile and answer the whole updated profile, or the
    /// refusal code as `!ERROR:<code>`. A malformed request is refused before the profile is
    /// touched.
    fn run_rule_with_data<P>(
        &self,
        context: &ActionContext<'_>,
        parse: impl FnOnce(&BlkBlock, &crate::game_data::GameData) -> Option<P>,
        rule: impl FnOnce(&mut BlkBlock, &P, &crate::game_data::GameData) -> RuleOutcome,
    ) -> CharAnswer {
        self.with_account(context, |account| {
            let data = self.data.get()?;
            let Some(payload) = context.payload else {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            };
            let Some(params) = parse(payload, &data) else {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            };
            let mut outcome: RuleOutcome = Err(Refusal::BadParams);
            let profile = self.profiles.update_when(&account.user_id, |profile| {
                outcome = rule(profile, &params, &data);
                outcome.is_ok()
            })?;
            Ok(match profile {
                Some(profile) => CharAnswer::Data(client_profile(&profile, &account.nick)),
                None => CharAnswer::Error(outcome.err().unwrap_or(Refusal::BadParams).code()),
            })
        })
    }

    fn set_researchable(&self, context: &ActionContext<'_>) -> CharAnswer {
        enum Request {
            Vehicle { unit: String, type_id: i64 },
            Module { unit: String, modification: String },
        }
        self.run_rule_with_data(
            context,
            |payload, _data| {
                let unit = string_field(payload, "unit")?.to_string();
                if let Some(modification) = string_field(payload, "mod") {
                    return Some(Request::Module {
                        unit,
                        modification: modification.to_string(),
                    });
                }
                let type_id = int_field(payload, "type")?;
                Some(Request::Vehicle { unit, type_id })
            },
            |profile, request, data| match request {
                Request::Vehicle { unit, type_id } => {
                    research::choose_research_target(profile, &data.rules(), unit, *type_id)
                }
                Request::Module { unit, modification } => modifications::choose_module_research(
                    profile,
                    &data.equipment,
                    unit,
                    modification,
                ),
            },
        )
    }

    fn reset_researchable(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| {
                Some((
                    string_field(payload, "country")?.to_string(),
                    int_field(payload, "type")?,
                ))
            },
            |profile, (country, type_id), data| {
                research::dismiss_finished_research(profile, &data.rules(), country, *type_id)
            },
        )
    }

    fn convert_exp(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| {
                Some((
                    string_field(payload, "unit")?.to_string(),
                    int_field(payload, "amount")?,
                ))
            },
            |profile, (unit, amount), data| {
                research::convert_free_research_points(profile, &data.rules(), unit, *amount)
            },
        )
    }

    fn move_exp_to_unit(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| Some(string_field(payload, "unit")?.to_string()),
            |profile, unit, data| research::move_excess_exp_to_unit(profile, &data.rules(), unit),
        )
    }

    fn move_exp_to_module(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| {
                Some((
                    string_field(payload, "unit")?.to_string(),
                    string_field(payload, "mod")?.to_string(),
                ))
            },
            |profile, (unit, modification), data| {
                modifications::move_excess_exp_to_module(
                    profile,
                    &data.equipment,
                    unit,
                    modification,
                )
            },
        )
    }

    fn buy_aircraft(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| {
                Some((
                    string_field(payload, "name")?.to_string(),
                    Price {
                        silver_lions: int_field(payload, "cost").unwrap_or(0),
                        golden_eagles: int_field(payload, "costGold").unwrap_or(0),
                    },
                ))
            },
            |profile, (name, price), data| {
                research::buy_vehicle(profile, &data.rules(), name, *price)
            },
        )
    }

    fn buy_slot(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| Some(string_field(payload, "country")?.to_string()),
            |profile, country, data| research::buy_crew_slot(profile, &data.rules(), country),
        )
    }

    fn bulk_train_aircraft(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.with_account(context, |account| {
            let data = self.data.get()?;
            let Some(payload) = context.payload else {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            };
            let Some(assignments) = read_crew_slots(payload) else {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            };
            let current = self.profiles.profile_of(&account.user_id)?;
            if !can_assign_crew_slots(&current, &assignments) {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            }
            let fee = crew::training_fee(&current, &data.crew_skills, &assignments);
            if !crate::profile_rules::can_afford(&current, fee) {
                return Ok(CharAnswer::Error("NOT_ENOUGH_MONEY"));
            }
            let profile = self.profiles.update(&account.user_id, |saved| {
                crate::profile_rules::pay(saved, fee);
                assign_crew_slots(saved, &assignments);
            })?;
            Ok(CharAnswer::Data(client_profile(&profile, &account.nick)))
        })
    }

    fn train_aircraft(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.with_account(context, |account| {
            let data = self.data.get()?;
            let Some(payload) = context.payload else {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            };
            let (Some(vehicle), Some(crew_id)) =
                (string_field(payload, "aircraft"), int_field(payload, "idx"))
            else {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            };
            let keep_current = bool_field(payload, "keep_curr").unwrap_or(false);
            if keep_current && vehicle.is_empty() {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            }
            let assignment = CrewSlotAssignment {
                crew_id: crew_id as i32,
                vehicle: vehicle.to_string(),
            };
            let current = self.profiles.profile_of(&account.user_id)?;
            if !can_assign_crew_slots(&current, std::slice::from_ref(&assignment)) {
                return Ok(CharAnswer::Error("BAD_PARAMS"));
            }
            let fee = crew::training_fee(
                &current,
                &data.crew_skills,
                std::slice::from_ref(&assignment),
            );
            if !crate::profile_rules::can_afford(&current, fee) {
                return Ok(CharAnswer::Error("NOT_ENOUGH_MONEY"));
            }
            let profile = self.profiles.update(&account.user_id, |saved| {
                crate::profile_rules::pay(saved, fee);
                if keep_current {
                    crate::profile::train_crew_keeping_slot(saved, &assignment);
                } else {
                    assign_crew_slots(saved, std::slice::from_ref(&assignment));
                }
            })?;
            Ok(CharAnswer::Data(client_profile(&profile, &account.nick)))
        })
    }

    fn upgrade_crew(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| {
                let crew_id = int_field(payload, "id")? as i32;
                let raises: Vec<SkillRaise> = payload
                    .blocks
                    .iter()
                    .flat_map(|page| {
                        let page_name = page.name.to_string_lossy().into_owned();
                        page.params
                            .iter()
                            .filter_map(move |param| match &param.value {
                                BlkValue::Int(levels) if *levels > 0 => Some(SkillRaise {
                                    page: page_name.clone(),
                                    skill: param.name.to_string_lossy().into_owned(),
                                    levels: i64::from(*levels),
                                }),
                                _ => None,
                            })
                    })
                    .collect();
                Some((crew_id, raises))
            },
            |profile, (crew_id, raises), data| {
                crew::upgrade_crew_skills(profile, &data.crew_skills, *crew_id, raises)
            },
        )
    }

    fn purchase_skill_points(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| {
                Some((
                    int_field(payload, "id")? as i32,
                    string_field(payload, "pack")?.to_string(),
                ))
            },
            |profile, (crew_id, pack), data| {
                crew::buy_skill_points(profile, &data.crew_skills, *crew_id, pack)
            },
        )
    }

    fn specialize_crew(&self, context: &ActionContext<'_>) -> CharAnswer {
        self.run_rule_with_data(
            context,
            |payload, _data| {
                Some((
                    int_field(payload, "id")? as i32,
                    string_field(payload, "aircraft")?.to_string(),
                ))
            },
            |profile, (crew_id, vehicle), data| {
                crew::specialize_crew(profile, &data.crew_skills, *crew_id, vehicle)
            },
        )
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

fn header_or_payload_string(context: &ActionContext<'_>, name: &str) -> Option<String> {
    let from_payload = context
        .payload
        .and_then(|payload| string_field(payload, name))
        .filter(|value| !value.is_empty());
    match from_payload {
        Some(value) => Some(value.to_string()),
        None => context
            .request
            .header(name)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
    }
}

fn header_or_payload_int(context: &ActionContext<'_>, name: &str) -> Option<i64> {
    if let Some(value) = context.payload.and_then(|payload| int_field(payload, name)) {
        return Some(value);
    }
    let text = context.request.header(name)?.trim();
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>().ok()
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
