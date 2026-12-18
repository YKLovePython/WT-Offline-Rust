/*
 * Bind the stock damage and control-loss HUD notices to the unit they describe on a LocalMP host.
 * The native damage and firing handlers retain their normal effects.
 */
#include "local_mp_internal.h"
#include "local_mp_values.h"
#include "hook_config.h"
#include "MinHook.h"

typedef uint8_t (__fastcall *BarrelDamageFn)(void *damage, const uint8_t *impact);
typedef void (__fastcall *FireUpdateFn)(
    const uint8_t *weapon, void *arg2, void *arg3, void *arg4, void *arg5, void *arg6,
    float arg7, uint8_t arg8, float arg9, void *arg10, uint8_t arg11, float arg12);
typedef void (__fastcall *DeliverHudFn)(
    int32_t type, int32_t id, int32_t arg3, int32_t arg4, int32_t arg5,
    float arg6, float arg7, uint8_t arg8);
typedef void (__fastcall *DeliverDamageHudFn)(int32_t type, int32_t text_id, int32_t id);
typedef const uint8_t *(__fastcall *ControlledUnitFn)(const uint8_t *mplayer);

/* HUD message types, registered in the stock hudMessages module. */
enum { HUD_MSG_DAMAGE = 4, HUD_MSG_EVENT = 9 };

/*
 * Control-loss hints of aircraft and helicopters: indices 261..283 in the stock HUD text table
 * (tail, wing and flight controls, weapon and guided-weapon control, sensors, radar, RWR, TWS,
 * optics, targeting pod, countermeasures, laser designator, night vision, indicators, snapped-off
 * surfaces). The stock code emits them from the current hero unit's module state.
 */
enum { CONTROL_HINT_FIRST = 261, CONTROL_HINT_LAST = 283 };
/* Diagnostics are bounded so a long battle cannot flood the run log. */
enum { SUPPRESSED_LOG_LIMIT = 12 };

typedef struct DamageNotice {
    const uint8_t *context;
    size_t unit_offset;
    uintptr_t unit_tag;
    int32_t id;
} DamageNotice;

/* Both producers deliver synchronously. Keep nested events and simulation threads independent. */
static __declspec(thread) const DamageNotice *active_notice;
static BarrelDamageFn original_barrel_damage;
static FireUpdateFn original_fire_update;
static DeliverHudFn original_deliver_hud;
static DeliverDamageHudFn original_damage_deliver_hud;
static int suppressed_logged;

static uint8_t __fastcall hook_barrel_damage(void *damage, const uint8_t *impact)
{
    /* The stock handler resolves the reference before it emits the notice and tags it in bit 0. */
    const DamageNotice notice = { impact, g_lmp.barrel_unit_ref, 1, (int32_t)g_lmp.barrel_notice_id };
    const DamageNotice *previous = active_notice;
    uint8_t result;

    if (local_mp_is_host())
        active_notice = &notice;
    result = original_barrel_damage(damage, impact);
    active_notice = previous;
    return result;
}

static void __fastcall hook_fire_update(
    const uint8_t *weapon, void *arg2, void *arg3, void *arg4, void *arg5, void *arg6,
    float arg7, uint8_t arg8, float arg9, void *arg10, uint8_t arg11, float arg12)
{
    const DamageNotice notice = { weapon, g_lmp.breech_unit, 0, (int32_t)g_lmp.breech_notice_id };
    const DamageNotice *previous = active_notice;

    if (local_mp_is_host())
        active_notice = &notice;
    original_fire_update(weapon, arg2, arg3, arg4, arg5, arg6, arg7, arg8, arg9, arg10, arg11, arg12);
    active_notice = previous;
}

/* The unit the local player's MPlayer controls, as the stock lookup resolves it. */
static const uint8_t *local_controlled_unit(void)
{
    const uint8_t *mplayer = g_local_mp_mplayer ? *g_local_mp_mplayer : NULL;

    return mplayer != NULL ? (const uint8_t *)((ControlledUnitFn)g_lmp.mplayer_controlled_unit)(mplayer) : NULL;
}

static int is_controlled_damage(const DamageNotice *notice)
{
    uintptr_t unit;

    if (notice->context == NULL)
        return 0;
    unit = *(const uintptr_t *)(notice->context + notice->unit_offset) & ~notice->unit_tag;
    return unit != 0 && (const uint8_t *)unit == local_controlled_unit();
}

static void __fastcall hook_deliver_hud(
    int32_t type, int32_t id, int32_t arg3, int32_t arg4, int32_t arg5,
    float arg6, float arg7, uint8_t arg8)
{
    const DamageNotice *notice = active_notice;

    if (notice != NULL && type == HUD_MSG_EVENT && id == notice->id && local_mp_is_host()
        && !is_controlled_damage(notice))
        return;
    original_deliver_hud(type, id, arg3, arg4, arg5, arg6, arg7, arg8);
}

/*
 * The control-loss hints describe the unit in the stock hero manager's current-hero cell. That cell
 * is one process-wide slot, and on a LocalMP host the local HUD can be handed another unit's hints.
 * Drop a hint whose described unit is not the one the local player controls; the local player's own
 * hints stay untouched.
 */
static void __fastcall hook_deliver_damage_hud(int32_t type, int32_t text_id, int32_t id)
{
    if (type == HUD_MSG_DAMAGE && text_id >= CONTROL_HINT_FIRST && text_id <= CONTROL_HINT_LAST
        && local_mp_is_host()) {
        const uint8_t *described = g_lmp.hero_unit != NULL ? *(const uint8_t *const *)g_lmp.hero_unit : NULL;
        const uint8_t *controlled = local_controlled_unit();

        if (described != NULL && controlled != NULL && described != controlled) {
            if (suppressed_logged < SUPPRESSED_LOG_LIMIT) {
                ++suppressed_logged;
                log_line("local_mp: dropped control hint %d of a unit the local player does not control",
                         (int)text_id);
            }
            return;
        }
    }
    original_damage_deliver_hud(type, text_id, id);
}

int install_local_mp_damage_notification_hooks(void)
{
    const struct { void *target, *detour, **original; } hooks[] = {
        { g_lmp.barrel_notice_deliver, (void *)&hook_deliver_hud, (void **)&original_deliver_hud },
        { g_lmp.barrel_damage, (void *)&hook_barrel_damage, (void **)&original_barrel_damage },
        { g_lmp.breech_fire_update, (void *)&hook_fire_update, (void **)&original_fire_update },
        { g_lmp.hud_damage_deliver, (void *)&hook_deliver_damage_hud, (void **)&original_damage_deliver_hud },
    };
    size_t created = 0;

    if (g_lmp.barrel_notice_deliver != g_lmp.breech_notice_deliver)
        return 0;
    while (created < sizeof(hooks) / sizeof(hooks[0])) {
        if (MH_CreateHook(hooks[created].target, hooks[created].detour, hooks[created].original) != MH_OK)
            goto failed;
        ++created;
        if (MH_QueueEnableHook(hooks[created - 1].target) != MH_OK)
            goto failed;
    }
    if (MH_ApplyQueued() == MH_OK)
        return 1;

failed:
    while (created != 0)
        MH_RemoveHook(hooks[--created].target);
    return 0;
}
