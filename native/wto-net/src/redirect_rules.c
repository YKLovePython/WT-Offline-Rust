/* Where a connection may go (redirect_rules.h). */
#include "redirect_rules.h"

#include <string.h>

unsigned short g_service_port = 0;

static int is_marker_v4(const struct in_addr *address)
{
    return address->S_un.S_un_b.s_b1 == 127 && address->S_un.S_un_b.s_b2 == 0
        && address->S_un.S_un_b.s_b3 == 0 && address->S_un.S_un_b.s_b4 == 2;
}

static int is_loopback_v4(const struct in_addr *address)
{
    return address->S_un.S_un_b.s_b1 == 127;
}

static int is_unspecified_v4(const struct in_addr *address)
{
    return address->S_un.S_addr == 0;
}

static enum redirect_result to_service(struct sockaddr_storage *out, int *out_length)
{
    struct sockaddr_in *local = (struct sockaddr_in *)out;
    if (g_service_port == 0)
        return REDIRECT_REFUSE;
    memset(out, 0, sizeof(*out));
    local->sin_family = AF_INET;
    local->sin_port = htons(g_service_port);
    local->sin_addr.S_un.S_addr = htonl(INADDR_LOOPBACK);
    *out_length = (int)sizeof(struct sockaddr_in);
    return REDIRECT_CHANGED;
}

enum redirect_result redirect_destination(const struct sockaddr *name, int length,
                                          struct sockaddr_storage *out, int *out_length)
{
    if (name == NULL)
        return REDIRECT_KEEP;
    if (name->sa_family == AF_INET && length >= (int)sizeof(struct sockaddr_in)) {
        const struct sockaddr_in *v4 = (const struct sockaddr_in *)name;
        if (is_marker_v4(&v4->sin_addr) || (!is_loopback_v4(&v4->sin_addr) && !is_unspecified_v4(&v4->sin_addr)))
            return to_service(out, out_length);
        return REDIRECT_KEEP;
    }
    if (name->sa_family == AF_INET6 && length >= (int)sizeof(struct sockaddr_in6)) {
        const struct sockaddr_in6 *v6 = (const struct sockaddr_in6 *)name;
        if (IN6_IS_ADDR_LOOPBACK(&v6->sin6_addr) || IN6_IS_ADDR_UNSPECIFIED(&v6->sin6_addr))
            return REDIRECT_KEEP;
        if (IN6_IS_ADDR_V4MAPPED(&v6->sin6_addr)) {
            struct in_addr v4;
            memcpy(&v4, &v6->sin6_addr.u.Byte[12], sizeof(v4));
            if (!is_marker_v4(&v4) && is_loopback_v4(&v4))
                return REDIRECT_KEEP;
        }
        /* The local server listens on IPv4 only, which an IPv6 socket cannot always reach. */
        return REDIRECT_REFUSE;
    }
    return REDIRECT_KEEP;
}

static int is_numeric_host(const char *host)
{
    struct in_addr v4;
    struct in6_addr v6;
    return inet_pton(AF_INET, host, &v4) == 1 || inet_pton(AF_INET6, host, &v6) == 1;
}

int is_redirected_host(const char *host)
{
    if (host == NULL || host[0] == '\0')
        return 0;
    if (_stricmp(host, "localhost") == 0)
        return 0;
    return !is_numeric_host(host);
}

int is_redirected_host_w(const wchar_t *host)
{
    char narrow[256];
    if (host == NULL || host[0] == L'\0')
        return 0;
    if (WideCharToMultiByte(CP_UTF8, 0, host, -1, narrow, (int)sizeof(narrow), NULL, NULL) == 0)
        return 1; /* too long to be an address or localhost */
    return is_redirected_host(narrow);
}
