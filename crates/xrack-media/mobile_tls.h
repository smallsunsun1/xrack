#ifndef XRACK_MEDIA_MOBILE_TLS_H
#define XRACK_MEDIA_MOBILE_TLS_H

#include <stddef.h>

typedef struct {
    unsigned char *der;
    size_t length;
} XrackTlsCertificate;

void xrack_media_install_mobile_tls(void);
int xrack_android_verify_media_tls(const char *host, const XrackTlsCertificate *chain, size_t count);

#endif
