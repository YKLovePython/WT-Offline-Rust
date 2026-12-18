/*
 * Where a connection may go.
 *
 * Every host name resolves to MARKER_ADDRESS (127.0.0.2). A destination that is the marker,
 * or any address outside the loopback network, is replaced by 127.0.0.1:<local server port>;
 * other loopback addresses (127.0.0.1 and the rest of 127/8, ::1) are left alone, because the
 * game reaches the local server and its own helpers there.
 */
#pragma once

#include <winsock2.h>
#include <ws2tcpip.h>

#define MARKER_ADDRESS "127.0.0.2"
#define MARKER_ADDRESS_W L"127.0.0.2"

/* The local server port read from wto_ws.cfg; 0 when there is none, and then nothing is let out. */
extern unsigned short g_service_port;

enum redirect_result {
    REDIRECT_KEEP,     /* leave the destination as it is */
    REDIRECT_CHANGED,  /* *out holds the local server address */
    REDIRECT_REFUSE    /* no way to keep it local: fail the call */
};

/* Decide for one destination; out must hold at least sizeof(struct sockaddr_in6). */
enum redirect_result redirect_destination(const struct sockaddr *name, int length,
                                          struct sockaddr_storage *out, int *out_length);

/* Whether a host name must be answered with the marker address (not a numeric address, not localhost). */
int is_redirected_host(const char *host);
int is_redirected_host_w(const wchar_t *host);
