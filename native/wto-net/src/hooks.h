/* Hooks on the system's ws2_32.dll exports. */
#pragma once

#include <winsock2.h>
#include <ws2tcpip.h>

/* Hook one export of the system's ws2_32.dll; *original receives the trampoline. Returns 1 on success. */
int hook_export(const char *name, void *replacement, void **original);

int install_resolver_hooks(void);
int install_connection_hooks(void);
void install_local_mp_hooks(void);
