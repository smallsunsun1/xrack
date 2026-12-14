#ifndef XRACK_HOST_IOS_H
#define XRACK_HOST_IOS_H

/* Objective-C callbacks for iOS hosts. Keep their explicit nullability separate
   from the portable C ABI so Swift imports the two sets of declarations independently. */
#if defined(__OBJC__) && defined(__APPLE__)
#include <TargetConditionals.h>
#include <stdint.h>
#if TARGET_OS_IOS
#ifdef __cplusplus
extern "C" {
#endif

@class NSString;
@class UIViewController;
@class UIView;
@class NSURL;
@class NSError;
typedef void (^xrack_barcode_scan_completion)(NSString *_Nullable format, NSString *_Nullable text,
                                                NSString *_Nullable error);
UIViewController *_Nonnull xrack_ios_barcode_scanner_create(xrack_barcode_scan_completion _Nonnull completion)
    __attribute__((ns_returns_retained));
typedef void (^xrack_date_time_completion)(int32_t value);
UIViewController *_Nullable xrack_ios_date_time_picker_create(
    int32_t mode, int32_t initial, int32_t minimum, int32_t maximum,
    xrack_date_time_completion _Nonnull completion) __attribute__((ns_returns_retained));
/* Background transfers are main-thread operations. Status uses 0 for a missing
   ID and 1 through 4 for queued, running, completed and failed, respectively. */
typedef void (^xrack_ios_download_status_reply)(int32_t state, int64_t received, int64_t total,
                                               int64_t error_code, NSString *_Nullable path,
                                               NSError *_Nullable error);
typedef void (^xrack_ios_download_remove_reply)(int32_t removed, NSError *_Nullable error);
NSString *_Nullable xrack_ios_download_enqueue(NSURL *_Nonnull url, NSError *_Nullable *_Nonnull error);
void xrack_ios_download_status(NSString *_Nonnull identifier, xrack_ios_download_status_reply _Nonnull reply);
void xrack_ios_download_remove(NSString *_Nonnull identifier, xrack_ios_download_remove_reply _Nonnull reply);
int32_t xrack_ios_download_background_events(NSString *_Nonnull identifier, void (^_Nonnull completion)(void));
typedef void (^xrack_ios_pdf_print_reply)(int32_t accepted, NSString *_Nullable error);
uint64_t xrack_ios_print_pdf(UIView *_Nonnull anchor, NSURL *_Nonnull file, NSString *_Nonnull title,
                           xrack_ios_pdf_print_reply _Nonnull reply);
void xrack_ios_cancel_pdf_print(uint64_t token);
typedef void (^xrack_ios_document_preview_reply)(void);
UIViewController *_Nullable xrack_ios_document_preview_create(
    NSURL *_Nonnull file, xrack_ios_document_preview_reply _Nonnull reply) __attribute__((ns_returns_retained));
typedef void (^xrack_ios_calendar_editor_reply)(int32_t saved);
UIViewController *_Nullable xrack_ios_calendar_editor_create(
    NSString *_Nonnull title, NSString *_Nonnull location, NSString *_Nonnull notes,
    int64_t start, int64_t end, int32_t all_day,
    xrack_ios_calendar_editor_reply _Nonnull reply) __attribute__((ns_returns_retained));

#ifdef __cplusplus
}
#endif
#endif
#endif
#endif
