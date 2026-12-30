#ifndef XRACK_HOST_H
#define XRACK_HOST_H

#include <stddef.h>
#include <stdint.h>

#define XRACK_HOST_ABI_VERSION 2u

#ifdef __cplusplus
extern "C" {
#endif

/* Handles belong to the thread that created them unless documented otherwise.
   xrack_post can run from another thread. Returned handles are owned by the caller. */
typedef struct xrack_component xrack_component;
typedef struct xrack_connection xrack_connection;
typedef struct xrack_observation xrack_observation;
typedef struct xrack_state_data xrack_state_data;
typedef struct xrack_state_writer xrack_state_writer;
typedef struct xrack_value xrack_value;
typedef struct xrack_view xrack_view;
typedef struct xrack_bitmap xrack_bitmap;
typedef struct xrack_bytes {
    const char *data;
    size_t size;
} xrack_bytes;

typedef void (*xrack_drop_fn)(void *);
typedef void (*xrack_job_fn)(void *);
typedef int (*xrack_handler_fn)(void *, const xrack_value *const *, size_t, xrack_value **);

/* Error strings belong to the calling thread until its next failure. */
uint32_t xrack_host_abi_version(void);
const char *xrack_last_error(void);
void xrack_set_error(xrack_bytes message);

typedef struct xrack_browser_authorization xrack_browser_authorization;
typedef struct xrack_authorization_response {
    xrack_bytes code;
    xrack_bytes verifier;
    xrack_bytes redirect_uri;
    xrack_bytes denial;
} xrack_authorization_response;

/* A single pending authorization. Copy returned text before disposing of the handle.
   Receive returns 0 for an unrelated/invalid redirect, 1 for a code, 2 for provider
   denial and -1 for API errors. Accepted redirects consume the pending state. */
xrack_browser_authorization *xrack_browser_authorization_begin(
    xrack_bytes endpoint, xrack_bytes client_id, xrack_bytes redirect_uri, xrack_bytes scope);
int xrack_browser_authorization_url(const xrack_browser_authorization *flow, xrack_bytes *url);
int xrack_browser_authorization_receive(xrack_browser_authorization *flow, xrack_bytes callback,
                                        xrack_authorization_response *response);
void xrack_browser_authorization_drop(xrack_browser_authorization *flow);

xrack_component *xrack_open(xrack_bytes path, xrack_bytes name, xrack_bytes interface_json);
xrack_component *xrack_open_with_state(xrack_bytes path, xrack_bytes name,
                                     xrack_bytes interface_json, xrack_bytes saved);
/* Access snapshots in the private app data directory. These calls may run off the UI thread.
 * Load returns 1 with an owned result, 0 for a missing key, or -1 on error. */
int xrack_state_store_load(xrack_bytes directory, xrack_bytes key, xrack_state_data **out);
int xrack_state_store_save(xrack_bytes directory, xrack_bytes key, xrack_bytes state);
/* Compare exact snapshot bytes before replacing. NULL means absent, including
 * deletion for replacement. A non-NULL empty slice is a present empty value.
 * Returns 1 for a match, 0 for a conflict, or -1 on error. */
int xrack_state_store_compare_exchange(xrack_bytes directory, xrack_bytes key,
                                       const xrack_bytes *expected, const xrack_bytes *replacement);
/* Remove returns 1 when removed, 0 when absent, or -1 on error. */
int xrack_state_store_remove(xrack_bytes directory, xrack_bytes key);
/* Stage on the creating thread. Snapshot bytes are copied before returning.
 * A NULL snapshot requests deletion. A non-NULL empty snapshot saves zero bytes.
 * Stage returns 0 on acceptance and -1 on failure. Only accepted requests call
 * completion, exactly once, on a worker or a later producer's thread. The
 * callback receives 1 for applied, 0 for superseded, -2 for a guarded
 * writer conflict, or -1 on error. Error messages are borrowed. A conflict
 * retires the writer. A later stage can report it inline before returning.
 * Keep context alive until the callback, even after drop. */
typedef void (*xrack_state_write_fn)(void *context, int outcome, xrack_bytes error);
xrack_state_writer *xrack_state_writer_new(xrack_bytes directory, xrack_bytes key,
                                          uint64_t interval_ms);
/* Copies the initial value. NULL expects absence, distinct from an empty value. */
xrack_state_writer *xrack_state_writer_new_guarded(xrack_bytes directory, xrack_bytes key,
                                                  const xrack_bytes *expected, uint64_t interval_ms);
int xrack_state_writer_stage(const xrack_state_writer *writer, const xrack_bytes *snapshot,
                             xrack_state_write_fn completion, void *context);
/* Both operations request a flush without waiting for the disk. */
int xrack_state_writer_request_flush(const xrack_state_writer *writer);
void xrack_state_writer_drop(xrack_state_writer *writer);
/* Bytes are borrowed until the result is dropped. Read on the thread that loaded the state. */
int xrack_state_data_bytes(const xrack_state_data *state, xrack_bytes *out);
void xrack_state_data_drop(xrack_state_data *state);
/* Bounds and result use logical pixels. Negative bounds are unspecified.
 * exact uses bit 1 for width and bit 2 for height. */
int xrack_component_measure_content(const xrack_component *component, float width, float height,
                                    uint32_t exact, float text_scale, uint8_t bold_text,
                                    float *out_width, float *out_height);
/* The returned string owns the saved bytes. Read it with xrack_read_string and drop it. */
xrack_value *xrack_component_save_state(const xrack_component *component,
                                        const xrack_bytes *properties, size_t count);
void xrack_close(xrack_component *component);
int xrack_run(xrack_component *component);
int xrack_quit_window(void);
/* Properties, callbacks, signals and record models accept either a root
   member name or "Global.member" for an exported global of this tree. */
xrack_value *xrack_get(const xrack_component *component, xrack_bytes name);
/* Read once to start tracking. Each invalidation wakes the host at most once
   until its next read. The wake function must only queue work on the UI
   thread. Do not read, write, or disconnect inside the wake function.
   Registration consumes context even on failure. Reads return owned values. */
xrack_observation *xrack_observe(const xrack_component *component, xrack_bytes name,
                                 xrack_job_fn wake, void *context, xrack_drop_fn release);
xrack_value *xrack_observation_read(const xrack_observation *observation);
void xrack_observation_drop(xrack_observation *observation);
int xrack_set(const xrack_component *component, xrack_bytes name, const xrack_value *value);
int xrack_invoke(const xrack_component *component, xrack_bytes name,
                 const xrack_value *const *args, size_t count, xrack_value **result);
/* Report and consume an evaluation error raised during a UI event. */
int xrack_check_events(const xrack_component *component);

/* Host-driven UI. Sizes are physical pixels. Input coordinates are logical
   pixels relative to the view. The caller owns the event loop and presentation. */
xrack_view *xrack_view_new(const xrack_component *component, uint32_t width,
                           uint32_t height, float scale);
#if defined(__APPLE__)
#include <TargetConditionals.h>
#if TARGET_OS_IOS
/* NULL previous means no file. For a peek pass NULL data for both strings.
   For an acknowledgement only the route has NULL data. Returns -1 on error,
   0 for an empty result, or 1 and owned v1 JSON for the caller to drop. */
int xrack_ios_valid_delivery(xrack_bytes id, xrack_bytes route);
int xrack_ios_delivery(const xrack_bytes *previous, xrack_bytes id, xrack_bytes route,
                       xrack_state_data **out);
/* Each ring entry holds submitted, total ns and eight exclusive stage durations.
   Drop the CSV with xrack_state_data_drop. Summary writes six doubles. */
xrack_state_data *xrack_ios_profile_csv(const uint64_t *history, size_t words, uint64_t written);
int xrack_ios_profile_summary(const uint64_t *history, size_t words, uint64_t written,
                             double budget_ms, double *out, size_t length);
/* Zero-initialize 4 + capacity words. UINT64_MAX requests playout. The return
   value is a PCM slot, -1 for wait/drop, or -2 for a missing packet. */
int xrack_ios_voice_schedule(uint64_t *state, size_t words, size_t prefill, uint64_t incoming);
int xrack_ios_barcode_camera_available(void);
#if defined(__OBJC__)
#include "host_ios.h"
#endif
/* Microphone streams require media authorization before opening. Read waits up to 80ms
   on a worker and returns 1 for a frame, 2 on timeout, 0 on shutdown or -1 on error.
   Each frame holds 480 mono floats at 48 kHz. Read and stop can run on different
   threads as long as the caller owns the handle until both calls return. */
typedef struct xrack_voice_capture xrack_voice_capture;
xrack_voice_capture *xrack_ios_voice_open(void);
int xrack_ios_voice_read(const xrack_voice_capture *capture, float *samples,
                         size_t capacity, uint64_t *sequence);
void xrack_ios_voice_stop(const xrack_voice_capture *capture);
void xrack_ios_voice_drop(xrack_voice_capture *capture);
/* Start writing a new WAV file. Status returns 0 while pending, 1 when the
   file is published or -1 on error. Samples is a count at 48 kHz. */
typedef struct xrack_voice_recorder xrack_voice_recorder;
xrack_voice_recorder *xrack_ios_voice_recording_open(const uint8_t *path, size_t length,
                                                     uint32_t max_seconds);
int xrack_ios_voice_recording_status(const xrack_voice_recorder *recorder, uint64_t *samples);
void xrack_ios_voice_recording_stop(const xrack_voice_recorder *recorder);
void xrack_ios_voice_recording_drop(xrack_voice_recorder *recorder);
/* The audio worker owns the output. Enqueue returns 1 if queued, 2 while opening,
   0 after stop or -1 on error. Samples counts mono input consumed by the device.
   The caller must keep the handle alive for concurrent enqueue, samples or stop calls. */
typedef struct xrack_voice_playback xrack_voice_playback;
xrack_voice_playback *xrack_ios_voice_playback_open(void);
int xrack_ios_voice_playback_enqueue(const xrack_voice_playback *playback, const float *samples,
                                    size_t count, uint64_t sequence);
int xrack_ios_voice_playback_samples(const xrack_voice_playback *playback, uint64_t *count);
void xrack_ios_voice_playback_stop(const xrack_voice_playback *playback);
void xrack_ios_voice_playback_drop(xrack_voice_playback *playback);
/* WebKit mounts inside the host UIView and follows a named layout anchor.
   Sync returns 1 while visible, 0 while hidden, or -1 on error. */
typedef struct xrack_ios_web_view xrack_ios_web_view;
xrack_ios_web_view *xrack_ios_web_view_new(xrack_bytes anchor, xrack_bytes url, uint8_t enable_messages);
int xrack_ios_web_view_sync(const xrack_ios_web_view *web, const xrack_view *view, void *host);
int xrack_ios_web_view_navigate(const xrack_ios_web_view *web, xrack_bytes url);
int xrack_ios_web_view_post_message(const xrack_ios_web_view *web, xrack_bytes message);
/* Null means no message is available. Otherwise the caller owns the returned XRack string. */
xrack_value *xrack_ios_web_view_take_message(const xrack_ios_web_view *web);
int xrack_ios_web_view_suspend(const xrack_ios_web_view *web);
void xrack_ios_web_view_drop(xrack_ios_web_view *web);
/* The UIKit host keeps the CAMetalLayer alive while it is attached.
   A null layer detaches the drawable without discarding component state. */
xrack_view *xrack_view_new_metal(const xrack_component *component, void *layer,
                                 uint32_t width, uint32_t height, float scale);
int xrack_view_set_metal_layer(xrack_view *view, void *layer);
/* 0 presented, 1 retry, 2 occluded or detached, -1 failed. */
int xrack_view_present(xrack_view *view);
/* As present, with 3 for an unchanged display tick. Force requests a redraw.
   If submitted is non-null, writes the total number of submitted drawables. */
int xrack_view_display_frame(xrack_view *view, int force, uint64_t *submitted);
/* As display_frame. Writes eight exclusive UI thread intervals in nanoseconds:
   scene, layout, acquire, paint, encode, submit, present, remaining bridge work. */
int xrack_view_profile_display_frame(xrack_view *view, int force, uint64_t *submitted,
                                     uint64_t *stages, size_t count);
/* UIKit thread. A fully visible, enabled anchor yields 1 and four logical
   coordinates. A hidden, obscured or missing anchor yields 0. Error is -1. */
int xrack_ios_native_view_bounds(const xrack_view *view, xrack_bytes anchor,
                                 float *x, float *y, float *width, float *height);
/* Full x,y,width,height followed by the visible x,y,width,height. */
int xrack_ios_native_view_region(const xrack_view *view, xrack_bytes anchor,
                                 float *coordinates, size_t count);
/* Install accessibility on an empty UIView. Wake schedules a frame after a native
   action. The function consumes context, including on failure. */
int xrack_view_set_ios_accessibility(xrack_view *view, void *host,
                                     xrack_job_fn wake, void *context, xrack_drop_fn release);
/* Install UIDropInteraction on the UIView that receives input, using its logical
   coordinates. Wake runs on the UIKit main thread. This consumes context. */
int xrack_view_set_ios_file_drop(xrack_view *view, void *host,
                                xrack_job_fn wake, void *context, xrack_drop_fn release);
/* Present declarative dialogs from the UIView's controller. Wake runs on the
   UIKit main thread. This consumes context. */
int xrack_view_set_ios_dialog_host(xrack_view *view, void *host,
                                   xrack_job_fn wake, void *context, xrack_drop_fn release);
typedef struct xrack_documents xrack_documents;
/* NSURL pointers must remain alive for the copy. Call on a document worker.
   Paths belong to the returned batch until xrack_documents_drop. */
xrack_documents *xrack_ios_copy_opened_documents(const void *const *urls, size_t count, uint64_t max_total_bytes);
size_t xrack_documents_count(const xrack_documents *batch);
int xrack_documents_path(const xrack_documents *batch, size_t index, xrack_bytes *out);
void xrack_documents_drop(xrack_documents *batch);
/* UIKit main thread. The handle retains the copied files for active drag sessions. */
typedef struct xrack_ios_file_drag xrack_ios_file_drag;
xrack_ios_file_drag *xrack_ios_file_drag_new(void *host, const xrack_documents *documents);
int xrack_ios_file_drag_sync(xrack_ios_file_drag *drag, xrack_view *view, xrack_bytes anchor);
int xrack_ios_file_drag_suspend(xrack_ios_file_drag *drag);
void xrack_ios_file_drag_drop(xrack_ios_file_drag *drag);
enum xrack_haptic_feedback {
    XRACK_HAPTIC_SELECTION = 0, XRACK_HAPTIC_LIGHT_IMPACT, XRACK_HAPTIC_MEDIUM_IMPACT,
    XRACK_HAPTIC_HEAVY_IMPACT, XRACK_HAPTIC_SUCCESS, XRACK_HAPTIC_WARNING, XRACK_HAPTIC_ERROR
};
/* An empty locale restores the system preference. */
int xrack_component_set_ios_locale(const xrack_component *component, xrack_bytes locale);
void xrack_component_refresh_ios_languages(const xrack_component *component);
/* Main thread. State codes are 0 active, 1 inactive, and 2 background. */
void xrack_component_set_ios_application_state(const xrack_component *component, int32_t state, uint8_t notify);
/* Main-thread UIView. Returns 1 if sent to UIKit, 0 if inactive, or -1 on error. */
int xrack_ios_haptic_feedback(void *host, uint32_t feedback);
/* UIKit main thread. A live request covers the UIView on scene inactivity or active capture. */
typedef struct xrack_ios_privacy xrack_ios_privacy;
xrack_ios_privacy *xrack_ios_privacy_create(void *host);
void xrack_ios_privacy_refresh(xrack_ios_privacy *privacy);
void xrack_ios_privacy_drop(xrack_ios_privacy *privacy);
#endif
#endif
void xrack_view_drop(xrack_view *view);
/* Release regenerable render caches on the view's owning thread. */
int xrack_view_trim_render_caches(xrack_view *view);
int xrack_view_resize(xrack_view *view, uint32_t width, uint32_t height, float scale);
typedef struct xrack_view_geometry {
    float left, top, right, bottom;
    float keyboard_x, keyboard_y, keyboard_width, keyboard_height;
} xrack_view_geometry;
/* View-local logical pixels. A zero-sized keyboard rectangle clears the occlusion. */
int xrack_view_set_content_geometry(xrack_view *view, xrack_view_geometry geometry);
typedef struct xrack_view_appearance {
    float text_scale;
    uint8_t color_scheme;
    uint8_t right_to_left;
    uint8_t increased_contrast;
    uint8_t bold_text;
    uint8_t reduce_motion;
    uint8_t switch_labels;
    uint8_t button_shapes;
    uint8_t differentiate_without_color;
} xrack_view_appearance;
/* Color scheme is 0 for system default, 1 for light, or 2 for dark. */
int xrack_view_set_appearance(xrack_view *view, xrack_view_appearance appearance);
xrack_bitmap *xrack_view_render(xrack_view *view);
void xrack_bitmap_drop(xrack_bitmap *bitmap);
/* The tightly packed RGBA8 data is borrowed until bitmap is dropped. */
int xrack_bitmap_read(const xrack_bitmap *bitmap, uint32_t *width, uint32_t *height,
                      xrack_bytes *data);
/* Pointer phases in order are move, down, up, cancel, and leave. */
int xrack_view_pointer(xrack_view *view, uint32_t phase, float x, float y);
/* Touch phases are begin, move, end, and cancel. Keep IDs stable within each contact. */
int xrack_view_touch(xrack_view *view, uint32_t phase, uint64_t id, float x, float y);
/* age_seconds is the time since the OS sampled this touch on a monotonic clock.
 * Optional velocity outputs receive the parent scroll velocity at end, zero otherwise. */
int xrack_view_touch_sample(xrack_view *view, uint32_t phase, uint64_t id, float x, float y,
                            double age_seconds, float *velocity_x, float *velocity_y);
/* Check after begin. -1 allows interception, 0 keeps the touch in XRack, and
 * positive values are scroll axes (1 horizontal, 2 vertical). */
int xrack_view_touch_scroll_policy(xrack_view *view, uint64_t id);
/* Set the axes accepted by the parent. Zero ends the handoff for this contact. */
int xrack_view_set_touch_scroll_axes(xrack_view *view, uint64_t id, uint32_t axes);
typedef struct xrack_touch_scroll_sample {
    float consumed_x, consumed_y, unconsumed_x, unconsumed_y;
} xrack_touch_scroll_sample;
/* Consume the last move sample in view-local logical pixels. */
int xrack_view_take_touch_scroll(xrack_view *view, uint64_t id, xrack_touch_scroll_sample *out);
/* Read the remaining fling velocity in logical pixels per second before touch end. */
int xrack_view_touch_scroll_velocity(xrack_view *view, uint64_t id, float *x, float *y);
typedef struct xrack_scroll_fling_handoff {
    float unconsumed_x, unconsumed_y, velocity_x, velocity_y;
} xrack_scroll_fling_handoff;
/* Poll after drawing a frame. Flag 1 means another handoff is possible.
 * Flag 2 means out contains an unconsumed distance and velocity sample. */
int xrack_view_take_scroll_fling(xrack_view *view, uint64_t id, xrack_scroll_fling_handoff *out);
int xrack_view_cancel_scroll_fling(xrack_view *view, uint64_t id);
/* Consume the latest touch's keyboard request: 0 none, 1 dismiss, 2 show, -1 error. */
int xrack_view_take_touch_keyboard_request(xrack_view *view);
int xrack_view_cancel_touches(xrack_view *view);
typedef struct xrack_text_menu {
    uint64_t session;
    uint32_t commands;
    float x, y, width, height;
} xrack_text_menu;
/* Menu bits and command indices are undo, redo, cut, copy, paste, select all. */
int xrack_view_begin_text_menu(xrack_view *view, float x, float y, xrack_text_menu *out);
/* Take an updated menu after a selection handle drag. */
int xrack_view_take_text_menu(xrack_view *view, xrack_text_menu *out);
int xrack_view_text_menu_is_current(xrack_view *view, uint64_t session);
int xrack_view_text_menu_action(xrack_view *view, uint64_t session, uint32_t command);
int xrack_view_dismiss_text_menu(xrack_view *view, uint64_t session);
typedef struct xrack_clipboard_request {
    uint64_t id;
    xrack_value *text;
    xrack_value *html;
    uint8_t wants_html;
} xrack_clipboard_request;
/* For writes, publish text and optional HTML together and drop both owned values.
 * A null text requests a read. Only retrieve HTML if wants_html is nonzero.
 * Report the plain representation from the same item and empty bytes for absent HTML. */
int xrack_view_take_clipboard(xrack_view *view, xrack_clipboard_request *out);
int xrack_view_finish_clipboard(xrack_view *view, uint64_t id, uint8_t success, xrack_bytes text, xrack_bytes html);
int xrack_view_wheel(xrack_view *view, float x, float y, double delta_x, double delta_y);
/* Modifier bits are shift=1, control=2, alt=4, meta=8. */
int xrack_view_key(xrack_view *view, xrack_bytes key, xrack_bytes text, uint32_t modifiers,
                   uint8_t pressed, uint8_t repeat);
/* Clear held keys when the OS cancels their delivery. */
int xrack_view_cancel_keys(xrack_view *view);
/* Back returns 1 if consumed, including a vetoed page leave, 0 for host fallback,
   or -1 on error. The query uses the last prepared scene. */
int xrack_view_can_handle_back(xrack_view *view);
int xrack_view_handle_back(xrack_view *view);
/* Edge Back direction: 0 for unavailable, 1 for left, and 2 for right. */
int xrack_view_edge_back_direction(xrack_view *view);
int xrack_view_begin_edge_back(xrack_view *view);
int xrack_view_update_edge_back(xrack_view *view, float displacement);
int xrack_view_end_edge_back(xrack_view *view, uint8_t commit);
int xrack_view_focus(xrack_view *view, uint8_t focused);
/* Returns 1 with a logical-pixel caret rectangle, 0 if no IME is active. */
int xrack_view_ime_area(xrack_view *view, float *x, float *y, float *width, float *height);
/* IME phases in order are begin, update, commit, and cancel. */
int xrack_view_composition(xrack_view *view, uint32_t phase, uint64_t id, xrack_bytes text);
/* Editor positions are UTF-16 code units. The caller drops the returned text.
   Keyboard kinds are text, password, number, decimal, search, email, URL, and telephone.
   Return keys 0 through 6 are auto, next, done, go, send, search, and previous.
   Field navigation bits 0 and 1 report the
   available adjacent editors. Bit 2 indicates the field offers navigation.
   Input purposes 0 through 18 are auto, username, current password, new password,
   one-time code, email, telephone, name, given name, middle name, family name,
   street address, address line 1, address line 2, city, region, postal code,
   country name, and sublocality. The values are stable ABI codes.
   Keyboard assistance packs capitalization, autocorrection, and spelling into two bits each.
   Capitalization values are none, words, sentences, and characters.
   Correction and spelling values are system default, disabled, and enabled. */
typedef struct xrack_editor {
    uint64_t session;
    xrack_value *text;
    size_t anchor;
    size_t caret;
    uint8_t keyboard;
    uint8_t multiline;
    uint8_t return_key;
    uint8_t field_navigation;
    uint8_t purpose;
    uint8_t keyboard_assistance;
} xrack_editor;
/* 1 active editor, 0 none, -1 failed. */
int xrack_view_read_editor(xrack_view *view, xrack_editor *editor);
/* Actions in order are submit, previous field, and next field.
   Returns 1 on success, 0 for an unavailable action or an invalid submission. */
int xrack_view_editor_action(xrack_view *view, uint64_t session, uint32_t action);
/* expected is the committed value from the last accepted snapshot. A marked
   range is temporary. SIZE_MAX for both marked offsets commits the value. */
int xrack_view_edit_text(xrack_view *view, uint64_t session, xrack_bytes expected,
                         xrack_bytes text, size_t anchor, size_t caret,
                         size_t marked_start, size_t marked_end);
/* Exclude time spent hidden from the next frame animation delta. */
int xrack_view_pause_frame_animations(xrack_view *view);
/* Returns 1 with a wake delay in seconds, 0 if no frame is pending.
   A zero delay for a Metal view requests the next display refresh. */
int xrack_view_next_frame(xrack_view *view, double *seconds);
/* Mobile display cadence, with zero selecting the native refresh rate. */
int xrack_view_next_frame_at_animation_rate(xrack_view *view, uint16_t frames_per_second, double *seconds);

/* A successful connection is owned by the caller. Disconnect consumes it.
   Listeners are synchronous on the UI thread and leave the result null. */
xrack_connection *xrack_connect(const xrack_component *component, xrack_bytes name,
                                xrack_handler_fn handler, void *context, xrack_drop_fn release);
int xrack_connection_active(const xrack_connection *connection);
void xrack_disconnect(xrack_connection *connection);

/* xrack_on, xrack_connect and xrack_post consume user data, including on failure.
   Callback arguments are borrowed. A non-null result is transferred to XRack. */
int xrack_on(const xrack_component *component, xrack_bytes name, xrack_handler_fn handler,
             void *context, xrack_drop_fn release);
/* 0 means queued, 1 means queue full, and -1 means the loop rejected the job. */
int xrack_post(xrack_job_fn job, void *context, xrack_drop_fn release);

void xrack_value_drop(xrack_value *value);
/* Scalar kinds are bool=1, int=2, float=3, and string=4. Other values return 0. */
int xrack_scalar_kind(const xrack_value *value);
/* Also record=5, list=6, length=7, color=8, date=9, time=10, point2d=11, point3d=12,
   color scheme=13. */
int xrack_value_kind(const xrack_value *value);
/* 2D coordinates are logical pixels, 3D coordinates are world units. */
typedef struct { double x, y; } xrack_point2d_fields;
typedef struct { double x, y, z; } xrack_point3d_fields;
xrack_value *xrack_point2d(xrack_point2d_fields value);
xrack_value *xrack_point3d(xrack_point3d_fields value);
int xrack_read_point2d(const xrack_value *value, xrack_point2d_fields *out);
int xrack_read_point3d(const xrack_value *value, xrack_point3d_fields *out);
xrack_value *xrack_bool(uint8_t value);
xrack_value *xrack_int(int64_t value);
xrack_value *xrack_float(double value);
/* Logical pixels and packed sRGB in 0xRRGGBBAA order. */
xrack_value *xrack_length(double pixels);
xrack_value *xrack_color(uint32_t rgba);
/* Color schemes use system=0, light=1, dark=2. */
xrack_value *xrack_color_scheme(int32_t scheme);
int xrack_read_color_scheme(const xrack_value *value, int32_t *out);
xrack_value *xrack_string(xrack_bytes value);
int xrack_read_bool(const xrack_value *value, uint8_t *out);
int xrack_read_int(const xrack_value *value, int64_t *out);
int xrack_read_float(const xrack_value *value, double *out);
int xrack_read_length(const xrack_value *value, double *out);
int xrack_read_color(const xrack_value *value, uint32_t *out);
/* Gregorian civil dates and times of day. They carry no time zone. */
typedef struct xrack_date_fields {
    int64_t year;
    int64_t month;
    int64_t day;
} xrack_date_fields;
typedef struct xrack_time_fields {
    int64_t hour;
    int64_t minute;
    int64_t second;
} xrack_time_fields;
xrack_value *xrack_date(xrack_date_fields value);
xrack_value *xrack_time(xrack_time_fields value);
int xrack_read_date(const xrack_value *value, xrack_date_fields *out);
int xrack_read_time(const xrack_value *value, xrack_time_fields *out);
/* A returned string view is borrowed from value. */
int xrack_read_string(const xrack_value *value, xrack_bytes *out);

xrack_value *xrack_record(xrack_bytes type, const xrack_bytes *fields,
                          const xrack_value *const *values, size_t count);
xrack_value *xrack_field(const xrack_value *record, xrack_bytes field);
xrack_value *xrack_list(xrack_bytes element_type, const xrack_value *const *values, size_t count);
int xrack_list_length(const xrack_value *list, size_t *out);
xrack_value *xrack_list_at(const xrack_value *list, size_t index);
/* Type and field names borrow storage from value. The caller drops the field value. */
int xrack_collection_type(const xrack_value *value, xrack_bytes *out);
int xrack_record_field_count(const xrack_value *record, size_t *out);
int xrack_record_entry(const xrack_value *record, size_t index, xrack_bytes *name, xrack_value **value);

/* Live model operations resolve the named public record-list property on each call. */
int xrack_record_model_length(const xrack_component *component, xrack_bytes name, size_t *out);
xrack_value *xrack_record_model_row(const xrack_component *component, xrack_bytes name, size_t index);
/* Actions in order are insert, replace, remove, and move. Only insert/replace read row. */
/* A key is valid for the lifetime of a row in the current model. */
typedef struct xrack_model_row_key {
    uint64_t model;
    uint64_t row;
    uint64_t scope;
} xrack_model_row_key;
int xrack_record_model_key(const xrack_component *component, xrack_bytes name,
                           size_t index, xrack_model_row_key *out);
/* Find the current index. Returns 1 when present, 0 when absent, or -1 on error. */
int xrack_record_model_index_of_key(const xrack_component *component, xrack_bytes name,
                                    xrack_model_row_key key, size_t *out);
int xrack_record_model_edit(const xrack_component *component, xrack_bytes name, uint32_t action,
                             size_t index, size_t destination, const xrack_value *row);

#ifdef __cplusplus
}
#endif
#endif
