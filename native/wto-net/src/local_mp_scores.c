/*
 * Mission scores of combat events on the LocalMP scoreboard, read from the mission settings.
 *
 * Online the battle server scores every event. The local server writes the official mission
 * scores (tuning/battle-economy.jsonc, BattleEconomy.missionScores) into the mission settings
 * block `customScoreParams`, which the 2.61.0.37 client copies into MissionSettings+0x6d8
 * (0x126d762 in the mission settings loader 0x12657a0) and never reads itself. Keys:
 *   wtoScore_<event>_<group>   event: kill, assist, severeDamage, criticalHit, hit, capture
 *                              group: ground, air, naval, human (the victim's; the capturer's own
 *                              for capture)
 *   wtoScore_damagePerPoint    naval award damage
 *   wtoScore_aiMul             victims that are not players (warpoints.blk aiKillK)
 * A missing key scores 0, so nothing here carries a score of its own.
 */
#include "hooks.h"
#include "local_mp_internal.h"
#include "local_mp_offsets.h"

#include <stdio.h>

typedef float (__fastcall *DataBlockGetRealFn)(const void *blk, const char *name, float def);

static DataBlockGetRealFn fn_datablock_get_real;

static const char *unit_score_group(const uint8_t *unit)
{
    uint16_t type;

    if (unit == NULL)
        return "ground";
    type = *(const uint16_t *)(unit + LMP_UNIT_OFF_TYPE);
    if (type == LMP_UNIT_TYPE_AIRCRAFT || type == LMP_UNIT_TYPE_HELICOPTER)
        return "air";
    if (type == LMP_UNIT_TYPE_SHIP)
        return "naval";
    if (type == LMP_UNIT_TYPE_HUMAN)
        return "human";
    return "ground";
}

float local_mp_score_param(const char *key)
{
    if (fn_datablock_get_real == NULL || g_local_mp_mission_settings == NULL || key == NULL)
        return 0.0f;
    return fn_datablock_get_real(g_local_mp_mission_settings + LMP_MIS_OFF_CUSTOM_SCORE_PARAMS, key, 0.0f);
}

float local_mp_event_score(const char *event, const uint8_t *unit, int victim_is_player)
{
    char key[64];
    float score;

    snprintf(key, sizeof(key), "wtoScore_%s_%s", event, unit_score_group(unit));
    score = local_mp_score_param(key);
    return victim_is_player ? score : score * local_mp_score_param("wtoScore_aiMul");
}

int install_local_mp_score_reader(void)
{
    fn_datablock_get_real = (DataBlockGetRealFn)g_lmp.datablock_get_real;
    return 1;
}
