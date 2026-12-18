/*
 * Structure offsets of the LocalMP host bridge.
 *
 * The game's own structures are what the build captured from the code of the executable at hand
 * (local_mp_values.h); the names below keep the modules readable. Constants remain only for what
 * a game build does not decide:
 * - Dagor engine library layouts (DagorEngine, BSD-3): dag::Vector (data pointer, allocator,
 *   count, capacity) and the 0x20-byte DataBlock object;
 * - enums of the game protocol (GUI states, EXP_EVENT_* of globalScripts/expEventConsts.nut,
 *   unit types);
 * - two members of the change request with no reader in the client (respawn base, spare type);
 * - the size of the ChangeUnitReflection buffer the loadout module builds on its stack.
 */
#pragma once

#include "local_mp_values.h"

#define LMP_GUI_STATE_PILOT_CONTROL     2
#define LMP_GUI_STATE_CA_SELECT         6
#define LMP_GUI_STATE_CA_READY          8

#define LMP_EXP_EVENT_CAPTURE_ZONE      2u
#define LMP_EXP_EVENT_KILL              5u
#define LMP_EXP_EVENT_KILL_GROUND       6u
#define LMP_EXP_EVENT_ASSIST            9u
#define LMP_EXP_EVENT_CRITICAL_HIT      10u
#define LMP_EXP_EVENT_HIT               13u
#define LMP_EXP_EVENT_UNIT_DAMAGE       24u
#define LMP_EXP_EVENT_SEVERE_DAMAGE     35u
#define LMP_EXP_EVENT_KILL_HUMAN        39u
#define LMP_EXP_EVENT_COUNT             45u

/* Unit type at LMP_UNIT_OFF_TYPE (the stock scoreboard counters split kills by it). */
#define LMP_UNIT_TYPE_AIRCRAFT          0x0000u
#define LMP_UNIT_TYPE_SHIP              0x0005u
#define LMP_UNIT_TYPE_HELICOPTER        0x000du
#define LMP_UNIT_TYPE_HUMAN             0x000eu

/* dag::Vector */
#define LMP_TAB_OFF_DATA                0x0000u
#define LMP_TAB_OFF_ALLOC               0x0008u
#define LMP_TAB_OFF_COUNT               0x0010u
#define LMP_TAB_OFF_CAPACITY            0x0014u

/* DataBlock object, and the member that is -1 while the block does not own its data. */
#define LMP_BLK_SIZE                    0x0020u
#define LMP_BLK_OFF_OWNED_STATE         0x0014u

/* ChangeUnitReflection is built on the stack; the highest member the client touches is +0x1ec on
 * 2.61.0.37 (Unit::changeAircraft), and the loadout module refuses captures that do not fit. */
#define LMP_REFL_SIZE                   0x0400u

/* Change request members the client never addresses at a fixed displacement (the request is filled
 * and freed member by member through its reflection table), relative to LMP_ECON_OFF_CHANGE_REQ. */
#define LMP_REQ_OFF_RESP_BASE_ID        0x00b8u
#define LMP_REQ_OFF_SPARE_TYPE          0x00c0u

/* Multiplayer */
#define LMP_MP_MGR_OFF_IS_HOST          (g_lmp.mp_is_host)
#define LMP_MP_MGR_OFF_IS_LOCAL_MP      (g_lmp.mp_is_local_mp)
#define LMP_MP_MGR_OFF_TEAM1_COUNTRIES  (g_lmp.mp_team1_countries)
#define LMP_MP_MGR_OFF_TEAM2_COUNTRIES  (g_lmp.mp_team2_countries)
#define LMP_MP_MGR_OFF_MP_CHAT          (g_lmp.mp_chat)
#define LMP_MP_MGR_OFF_CHAT_HOST        (g_lmp.mp_chat_host)

/* App and the economic state */
#define LMP_APP_OFF_SCORE_RULES         (g_lmp.app_score_rules)
#define LMP_APP_OFF_ECON_HOLDER         (g_lmp.app_econ_holder)
#define LMP_ECON_HOLDER_OFF_STATE       (g_lmp.econ_state)
#define LMP_ECON_OFF_CHANGE_REQ         (g_lmp.econ_change_req)
#define LMP_REQ_OFF_BULLETS_BEGIN       (g_lmp.req_bullets_begin)
#define LMP_REQ_OFF_BULLETS_END         (g_lmp.req_bullets_end)
#define LMP_REQ_OFF_SLOT_ID             (g_lmp.req_slot_id)

/* MissionSettings and the matching info */
#define LMP_MIS_OFF_AXIS_COUNTRY        (g_lmp.mis_axis_country)
#define LMP_MIS_OFF_ALLIES_COUNTRY      (g_lmp.mis_allies_country)
#define LMP_MIS_OFF_ARCADE_COUNTRY      (g_lmp.mis_arcade_country)
#define LMP_MIS_OFF_CUSTOM_BOTS         (g_lmp.mis_custom_bots)
#define LMP_MIS_OFF_CUSTOM_SCORE_PARAMS (g_lmp.mis_custom_score_params)
#define LMP_MATCH_INFO_OFF_TEAM         (g_lmp.match_team)

/* MPlayer */
#define LMP_MP_OFF_PID                  (g_lmp.mp_pid)
#define LMP_MP_OFF_USER_ID              (g_lmp.mp_user_id)
#define LMP_MP_OFF_TEAM                 (g_lmp.mp_team)
#define LMP_MP_OFF_FALLBACK_SCORE       (g_lmp.mp_fallback_score)
#define LMP_MP_OFF_BROKEN_SLOTS_MASK    (g_lmp.mp_broken_slots)
#define LMP_MP_OFF_USED_SPARES_MASK     (g_lmp.mp_used_spares)
#define LMP_MP_OFF_GUI_STATE            (g_lmp.mp_gui_state)
#define LMP_MP_OFF_UNIT_EID             (g_lmp.mp_unit_eid)
#define LMP_MP_OFF_SCORE                (g_lmp.mp_score)
#define LMP_MP_OFF_KILLS                (g_lmp.mp_kills)
#define LMP_MP_OFF_TEAM_KILLS           (g_lmp.mp_team_kills)
#define LMP_MP_OFF_DEATHS               (g_lmp.mp_deaths)
#define LMP_MP_OFF_GROUND_KILLS         (g_lmp.mp_ground_kills)
#define LMP_MP_OFF_HUMAN_KILLS          (g_lmp.mp_human_kills)
#define LMP_MP_OFF_NAVAL_KILLS          (g_lmp.mp_naval_kills)
#define LMP_MP_OFF_AI_KILLS             (g_lmp.mp_ai_kills)
#define LMP_MP_OFF_AI_GROUND_KILLS      (g_lmp.mp_ai_ground_kills)
#define LMP_MP_OFF_AI_NAVAL_KILLS       (g_lmp.mp_ai_naval_kills)
#define LMP_MP_OFF_ASSISTS              (g_lmp.mp_assists)
#define LMP_MP_OFF_CAPTURE_ZONE         (g_lmp.mp_capture_zone)
#define LMP_MP_OFF_AWARD_DAMAGE         (g_lmp.mp_award_damage)
#define LMP_MP_OFF_AIR_SEVERE_DMG       (g_lmp.mp_air_severe_dmg)
#define LMP_MP_OFF_SHIP_SEVERE_DMG      (g_lmp.mp_ship_severe_dmg)
#define LMP_MP_OFF_STAT_DIRTY           (g_lmp.mp_stat_dirty)
#define LMP_MP_OFF_STAT_PAYLOAD         (g_lmp.mp_stat_payload)
#define LMP_MP_OFF_SUPPORT_UNIT_PTR     (g_lmp.mp_support_unit_ptr)
#define LMP_MP_OFF_SUPPORT_UNIT_EID     (g_lmp.mp_support_unit_eid)
#define LMP_MP_OFF_RESP_BASE_ID         (g_lmp.mp_resp_base_id)
#define LMP_MP_OFF_SPAWN_DELAY_A        (g_lmp.mp_spawn_delay_a)
#define LMP_MP_OFF_SPAWN_DELAY_B        (g_lmp.mp_spawn_delay_b)
#define LMP_MP_OFF_SPAWN_POS_X          (g_lmp.mp_spawn_pos_x)
#define LMP_MP_OFF_SPAWN_POS_Y          (g_lmp.mp_spawn_pos_y)
#define LMP_MP_OFF_SPAWN_POS_Z          (g_lmp.mp_spawn_pos_z)

/* Unit, its unit info, and the ground model */
#define LMP_UNIT_OFF_TYPE               (g_lmp.unit_type)
#define LMP_UNIT_OFF_SEVERE_IDX         (g_lmp.unit_severe_idx)
#define LMP_UNIT_OFF_SEVERE_PID         (g_lmp.unit_severe_pid)
#define LMP_UNIT_OFF_SEVERE_UID         (g_lmp.unit_severe_uid)
#define LMP_UNIT_OFF_MPLAYER            (g_lmp.unit_mplayer)
#define LMP_UNIT_OFF_ARMY               (g_lmp.unit_army)
#define LMP_UNIT_OFF_INFO               (g_lmp.unit_info)
#define LMP_UNIT_INFO_OFF_NAME          (g_lmp.unit_info_name)
#define LMP_UNIT_INFO_OFF_EXP_CLASS     (g_lmp.unit_info_exp_class)
#define LMP_UNIT_OFF_CREW_SKILLS        (g_lmp.unit_crew_skills)
#define LMP_UNIT_VTF_CHOOSE_OFFENDER    (g_lmp.unit_vtf_choose_offender)
#define LMP_UNIT_OFF_SKIP_KILL          (g_lmp.unit_skip_kill)
#define LMP_IGM_OFF_OFFENDERS_PTR       (g_lmp.igm_offenders)
#define LMP_IGM_OFF_OFFENDERS_CNT       (g_lmp.igm_offenders_count)
#define LMP_IGM_OFF_KILLER_PID          (g_lmp.igm_killer_pid)
#define LMP_IGM_OFF_KILLER_ARMY         (g_lmp.igm_killer_army)
#define LMP_IGM_OFF_KILLER_UID          (g_lmp.igm_killer_uid)
#define LMP_IGM_OFF_DEAD_SILENT         (g_lmp.igm_dead_silent)
#define LMP_IGM_OFF_ALREADY_DEAD        (g_lmp.igm_already_dead)
#define LMP_IGM_OFF_BAILOUT_DEAD        (g_lmp.igm_bailout_dead)
#define LMP_OFFENDER_STRIDE             (g_lmp.offender_size)
#define LMP_OFFENDER_OFF_ARMY           (g_lmp.offender_army)
#define LMP_OFFENDER_OFF_PID            (g_lmp.offender_pid)
#define LMP_OFFENDER_OFF_UID            (g_lmp.offender_uid)
#define LMP_OFFENDER_OFF_ASSIST_SENT    (g_lmp.offender_assist_sent)

/* ChangeUnitReflection */
#define LMP_REFL_OFF_UNIT_NAME          (g_lmp.refl_unit)
#define LMP_REFL_OFF_WEAPON_NAME        (g_lmp.refl_weapon)
#define LMP_REFL_OFF_SKIN_NAME          (g_lmp.refl_skin)
#define LMP_REFL_OFF_CUSTOM_SKIN        (g_lmp.refl_custom_skin)
#define LMP_REFL_OFF_DECALS_BLK         (g_lmp.refl_decals)
#define LMP_REFL_OFF_ATTACHABLES_BLK    (g_lmp.refl_attachables)
#define LMP_REFL_OFF_CUSTOM_PRESET_BLK  (g_lmp.refl_custom_preset)
#define LMP_REFL_OFF_FLAGS              (g_lmp.refl_flags)
#define LMP_REFL_OFF_FUEL               (g_lmp.refl_fuel)
#define LMP_REFL_OFF_GUN_CONVERGENCE    (g_lmp.refl_gun_convergence)
#define LMP_REFL_OFF_VERT_TARGETING     (g_lmp.refl_vertical_targeting)
#define LMP_REFL_OFF_BOMB_FUSE          (g_lmp.refl_bomb_fuse)
#define LMP_REFL_OFF_ENABLED_MODS       (g_lmp.refl_enabled_mods)
#define LMP_REFL_OFF_DISABLED_MODS      (g_lmp.refl_disabled_mods)
#define LMP_REFL_OFF_BULLETS_VEC        (g_lmp.refl_bullets)

/* Nuclear instant win: the launch record, and the logic context's mission variables. */
#define LMP_SHELL_LAUNCH_OFF_RECORD     (g_lmp.shell_launch_record)
#define LMP_SHELL_REC_OFF_INSTANT_WIN   (g_lmp.shell_rec_instant_win)
#define LMP_MISSION_VARS_OFF_DATA       (g_lmp.mission_vars_data)
#define LMP_MISSION_VARS_OFF_COUNT      (g_lmp.mission_vars_count)
#define LMP_MISSION_VAR_STRIDE          (g_lmp.mission_var_stride)
#define LMP_MISSION_VAR_OFF_NAME        (g_lmp.mission_var_name)
#define LMP_MISSION_VAR_OFF_VALUE       (g_lmp.mission_var_value)

/* GameSaveData HUD script event queue */
#define LMP_GSD_OFF_HUD_QUEUE           (g_lmp.gsd_hud_queue)
