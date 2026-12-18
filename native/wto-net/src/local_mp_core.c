/*
 * Engine globals, Dagor allocator helpers and module installation of the LocalMP in-process host
 * bridge. Addresses and offsets come from wto_ws.cfg (local_mp_values.c).
 */
#include "hooks.h"
#include "hook_config.h"
#include "local_mp_internal.h"
#include "local_mp_offsets.h"

#include <string.h>

typedef void *(__fastcall *DagorMemAllocFn)(void *alloc_self, size_t size);
typedef void (__fastcall *DagorMemFreeFn)(void *alloc_self, void *ptr);

uint8_t **g_local_mp_multiplayer;
uint8_t **g_local_mp_app;
uint8_t **g_local_mp_mplayer;
uint8_t **g_local_mp_hero;
uint8_t *g_local_mp_mission_settings;
void ***g_local_mp_stdmem;
uint8_t ***g_local_mp_player_table;
uint32_t *g_local_mp_player_count;

LmpGetPlayerCountryFn g_lmp_get_player_country;
LmpSetPlayerGuiStateFn g_lmp_set_player_gui_state;
LmpAircraftChangeResultFn g_lmp_aircraft_change_result;
LmpGetUnitByEidFn g_lmp_get_unit_by_eid;
LmpSetOwningMPlayerFn g_lmp_set_owning_mplayer;
LmpDataBlockGetStrFn g_lmp_datablock_get_str;

int local_mp_is_host(void)
{
    uint8_t *mp = g_local_mp_multiplayer ? *g_local_mp_multiplayer : NULL;
    return mp != NULL &&
           mp[LMP_MP_MGR_OFF_IS_HOST] == 1 &&
           mp[LMP_MP_MGR_OFF_IS_LOCAL_MP] == 1;
}

int local_mp_is_local_mplayer(const uint8_t *mp)
{
    uint8_t *local_mp = g_local_mp_mplayer ? *g_local_mp_mplayer : NULL;
    if (mp == NULL)
        return 0;
    return mp == local_mp || mp[LMP_MP_OFF_PID] == 0;
}

uint8_t *local_mp_econ_state(void)
{
    uint8_t *app = g_local_mp_app ? *g_local_mp_app : NULL;
    uint8_t *holder = app ? *(uint8_t **)(app + LMP_APP_OFF_ECON_HOLDER) : NULL;
    return holder ? *(uint8_t **)(holder + LMP_ECON_HOLDER_OFF_STATE) : NULL;
}

uint8_t *local_mp_find_mplayer(int64_t user_id, uint8_t pid)
{
    uint8_t **table = g_local_mp_player_table ? *g_local_mp_player_table : NULL;
    uint32_t count = g_local_mp_player_count ? *g_local_mp_player_count : 0;
    uint32_t i;

    if (table == NULL || count == 0)
        return NULL;
    if (user_id != -1 && user_id != 0) {
        for (i = 0; i < count; i++) {
            uint8_t *mp = table[i];
            if (mp != NULL && *(int64_t *)(mp + LMP_MP_OFF_USER_ID) == user_id)
                return mp;
        }
    }
    if (pid != 0xffu) {
        uint32_t slot = (pid == 0xfau) ? 0u : (uint32_t)pid;
        if (slot < count && table[slot] != NULL)
            return table[slot];
    }
    return NULL;
}

void *local_mp_mem_alloc(size_t size)
{
    void **mem = g_local_mp_stdmem ? *g_local_mp_stdmem : NULL;
    void **vtable;

    if (size == 0 || mem == NULL || *mem == NULL)
        return NULL;
    vtable = (void **)(*mem);
    return ((DagorMemAllocFn)vtable[3])(mem, size);
}

void local_mp_mem_free(void *ptr)
{
    void **mem = g_local_mp_stdmem ? *g_local_mp_stdmem : NULL;
    void **vtable;

    if (ptr == NULL || mem == NULL || *mem == NULL)
        return;
    vtable = (void **)(*mem);
    ((DagorMemFreeFn)vtable[8])(mem, ptr);
}

char *local_mp_strdup(const char *s)
{
    size_t len;
    char *copy;

    if (s == NULL || s[0] == '\0')
        return NULL;
    len = strlen(s) + 1;
    copy = (char *)local_mp_mem_alloc(len);
    if (copy != NULL)
        memcpy(copy, s, len);
    return copy;
}

const char *local_mp_unit_name(const uint8_t *unit)
{
    const uint8_t *uinfo;
    const char *name;

    if (unit == NULL)
        return NULL;
    uinfo = *(const uint8_t *const *)(unit + LMP_UNIT_OFF_INFO);
    if (uinfo == NULL)
        return NULL;
    name = *(const char *const *)(uinfo + LMP_UNIT_INFO_OFF_NAME);
    return (name != NULL && name[0] != '\0') ? name : NULL;
}

/* Module installers in dependency order: a module only calls into the ones before it. */
typedef struct LocalMpModule {
    const char *name;
    int (*install)(void);
} LocalMpModule;

static const LocalMpModule MODULES[] = {
    { "local_mp_players", install_local_mp_player_hooks },
    { "local_mp_loadout", install_local_mp_loadout_hooks },
    { "local_mp_actions", install_local_mp_action_hooks },
    { "local_mp_awards", install_local_mp_award_hooks },
    { "local_mp_scores", install_local_mp_score_reader },
    { "local_mp_kills", install_local_mp_kill_hooks },
    { "local_mp_events", install_local_mp_event_hooks },
    { "local_mp_nuke", install_local_mp_nuke_hooks },
    { "local_mp_support", install_local_mp_support_hooks },
    { "local_mp_damage_notifications", install_local_mp_damage_notification_hooks },
};

static void use_core_values(void)
{
    g_local_mp_multiplayer = (uint8_t **)g_lmp.multiplayer;
    g_local_mp_app = (uint8_t **)g_lmp.app;
    g_local_mp_mplayer = (uint8_t **)g_lmp.local_mplayer;
    g_local_mp_hero = (uint8_t **)g_lmp.hero;
    g_local_mp_mission_settings = g_lmp.mission_settings;
    g_local_mp_stdmem = (void ***)g_lmp.stdmem;
    g_local_mp_player_count = (uint32_t *)g_lmp.player_count;
    g_local_mp_player_table = (uint8_t ***)g_lmp.player_table;

    g_lmp_get_player_country = (LmpGetPlayerCountryFn)g_lmp.get_player_country;
    g_lmp_set_player_gui_state = (LmpSetPlayerGuiStateFn)g_lmp.set_player_gui_state;
    g_lmp_aircraft_change_result = (LmpAircraftChangeResultFn)g_lmp.aircraft_change_result;
    g_lmp_get_unit_by_eid = (LmpGetUnitByEidFn)g_lmp.get_unit_by_eid;
    g_lmp_set_owning_mplayer = (LmpSetOwningMPlayerFn)g_lmp.set_owning_mplayer;
    g_lmp_datablock_get_str = (LmpDataBlockGetStrFn)g_lmp.datablock_get_str;
}

void install_local_mp_hooks(void)
{
    size_t i;
    unsigned installed = 0;

    if (!config_native_matches_executable()) {
        log_line("local_mp: wto_ws.cfg was built for another aces.exe, LocalMP bridge disabled");
        return;
    }
    if (!lmp_values_load("local_mp_core")) {
        log_line("local_mp: core values unavailable, LocalMP bridge disabled");
        return;
    }
    use_core_values();
    for (i = 0; i < sizeof(MODULES) / sizeof(MODULES[0]); i++) {
        if (!lmp_values_load(MODULES[i].name))
            continue;
        if (MODULES[i].install())
            installed++;
        else
            log_line("local_mp: %s failed to install its hooks", MODULES[i].name);
    }
    log_line("local_mp: %u of %u LocalMP modules installed", installed, (unsigned)(sizeof(MODULES) / sizeof(MODULES[0])));
}
