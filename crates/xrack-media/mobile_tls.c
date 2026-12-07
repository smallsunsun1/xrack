#include "mobile_tls.h"

#if XRACK_MOBILE_HTTPS
#include <openssl/x509v3.h>
#ifdef __APPLE__
#include <stdbool.h>
#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
#endif

void xrack_ffmpeg_set_platform_tls_verifier(int (*verify)(X509_STORE_CTX *, const char *));

enum { MAX_CERTIFICATES = 32, MAX_CERTIFICATE_BYTES = 256 * 1024 };

static int encode_certificate(X509 *certificate, XrackTlsCertificate *encoded) {
    int size = i2d_X509(certificate, NULL);
    if (size <= 0 || size > MAX_CERTIFICATE_BYTES)
        return 0;
    if (i2d_X509(certificate, &encoded->der) != size) {
        OPENSSL_free(encoded->der);
        encoded->der = NULL;
        return 0;
    }
    encoded->length = (size_t)size;
    return 1;
}

#ifdef __APPLE__
static int platform_verify(const char *host, const XrackTlsCertificate *chain, size_t count) {
    CFStringRef name = CFStringCreateWithCString(NULL, host, kCFStringEncodingUTF8);
    CFMutableArrayRef certificates = CFArrayCreateMutable(NULL, (CFIndex)count, &kCFTypeArrayCallBacks);
    SecPolicyRef policy = name ? SecPolicyCreateSSL(true, name) : NULL;
    SecTrustRef trust = NULL;
    int verified = 0;
    if (!policy || !certificates)
        goto done;
    for (size_t index = 0; index < count; ++index) {
        CFDataRef der = CFDataCreate(NULL, chain[index].der, (CFIndex)chain[index].length);
        if (!der)
            goto done;
        SecCertificateRef certificate = SecCertificateCreateWithData(NULL, der);
        CFRelease(der);
        if (!certificate)
            goto done;
        CFArrayAppendValue(certificates, certificate);
        CFRelease(certificate);
    }
    if (SecTrustCreateWithCertificates(certificates, policy, &trust) == errSecSuccess && trust)
        verified = SecTrustEvaluateWithError(trust, NULL);

done:
    if (trust) CFRelease(trust);
    if (policy) CFRelease(policy);
    if (certificates) CFRelease(certificates);
    if (name) CFRelease(name);
    return verified;
}
#else
static int platform_verify(const char *host, const XrackTlsCertificate *chain, size_t count) {
    return xrack_android_verify_media_tls(host, chain, count);
}
#endif

static int verify(X509_STORE_CTX *store, const char *host) {
    X509 *leaf = X509_STORE_CTX_get0_cert(store);
    X509_VERIFY_PARAM *parameters = X509_STORE_CTX_get0_param(store);
    if (!leaf || !parameters || !host || !host[0]) {
        X509_STORE_CTX_set_error(store, X509_V_ERR_APPLICATION_VERIFICATION);
        return 0;
    }

    // The platform verifies application trust and chain policy. Keep the
    // transport's exact DNS/IP check even when the platform checks it too.
    char *ip = X509_VERIFY_PARAM_get1_ip_asc(parameters);
    const char *name = X509_VERIFY_PARAM_get0_host(parameters, 0);
    int valid_name = ip ? X509_check_ip_asc(leaf, ip, 0)
                        : (name && X509_check_host(leaf, name, 0, X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS, NULL) == 1);
    OPENSSL_free(ip);
    if (valid_name != 1) {
        X509_STORE_CTX_set_error(store, X509_V_ERR_HOSTNAME_MISMATCH);
        return 0;
    }

    const STACK_OF(X509) *untrusted = X509_STORE_CTX_get0_untrusted(store);
    const int count = sk_X509_num(untrusted);
    XrackTlsCertificate chain[MAX_CERTIFICATES] = {0};
    size_t length = 0;
    int verified = 0;
    if (count > MAX_CERTIFICATES || !encode_certificate(leaf, &chain[length++]))
        goto done;
    for (int index = 0; index < count; ++index) {
        X509 *certificate = sk_X509_value(untrusted, index);
        if (X509_cmp(leaf, certificate) == 0)
            continue;
        if (length == MAX_CERTIFICATES || !encode_certificate(certificate, &chain[length++]))
            goto done;
    }
    verified = platform_verify(host, chain, length);

done:
    for (size_t index = 0; index < length; ++index)
        OPENSSL_free(chain[index].der);
    X509_STORE_CTX_set_error(store, verified ? X509_V_OK : X509_V_ERR_APPLICATION_VERIFICATION);
    return verified;
}
#endif

void xrack_media_install_mobile_tls(void) {
#if XRACK_MOBILE_HTTPS
    xrack_ffmpeg_set_platform_tls_verifier(verify);
#endif
}
