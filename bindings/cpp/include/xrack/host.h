#ifndef XRACK_HOST_H
#define XRACK_HOST_H

#include <stddef.h>
#include <stdint.h>

#define XRACK_HOST_ABI_VERSION 1u

#ifdef __cplusplus
extern "C" {
#endif

/* Handles belong to the thread that created them. The only cross-thread
   operation is xrack_post. Returned handles are owned by the caller. */
typedef struct xrack_component xrack_component;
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

xrack_component *xrack_open(xrack_bytes path, xrack_bytes name, xrack_bytes interface_json);
xrack_component *xrack_open_with_state(xrack_bytes path, xrack_bytes name,
                                     xrack_bytes interface_json, xrack_bytes saved);
/* The returned string owns the saved bytes. Read it with xrack_read_string and drop it. */
xrack_value *xrack_component_save_state(const xrack_component *component,
                                        const xrack_bytes *properties, size_t count);
void xrack_close(xrack_component *component);
int xrack_run(xrack_component *component);
int xrack_quit_window(void);
xrack_value *xrack_get(const xrack_component *component, xrack_bytes name);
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
/* The UIKit host keeps the CAMetalLayer alive while it is attached.
   A null layer detaches the drawable without discarding component state. */
xrack_view *xrack_view_new_metal(const xrack_component *component, void *layer,
                                 uint32_t width, uint32_t height, float scale);
int xrack_view_set_metal_layer(xrack_view *view, void *layer);
/* 0 presented, 1 retry, 2 occluded or detached, -1 failed. */
int xrack_view_present(xrack_view *view);
/* Install accessibility on an empty UIView. Wake schedules a frame after a native
   action. The function consumes context, including on failure. */
int xrack_view_set_ios_accessibility(xrack_view *view, void *host,
                                     xrack_job_fn wake, void *context, xrack_drop_fn release);
/* Install UIDropInteraction on the UIView that receives input, using its logical
   coordinates. Wake runs on the UIKit main thread. This consumes context. */
int xrack_view_set_ios_file_drop(xrack_view *view, void *host,
                                xrack_job_fn wake, void *context, xrack_drop_fn release);
typedef struct xrack_documents xrack_documents;
/* NSURL pointers must remain alive for the copy. Call on a document worker.
   Paths belong to the returned batch until xrack_documents_drop. */
xrack_documents *xrack_ios_copy_opened_documents(const void *const *urls, size_t count, uint64_t max_total_bytes);
size_t xrack_documents_count(const xrack_documents *batch);
int xrack_documents_path(const xrack_documents *batch, size_t index, xrack_bytes *out);
void xrack_documents_drop(xrack_documents *batch);
enum xrack_haptic_feedback {
    XRACK_HAPTIC_SELECTION = 0, XRACK_HAPTIC_LIGHT_IMPACT, XRACK_HAPTIC_MEDIUM_IMPACT,
    XRACK_HAPTIC_HEAVY_IMPACT, XRACK_HAPTIC_SUCCESS, XRACK_HAPTIC_WARNING, XRACK_HAPTIC_ERROR
};
/* An empty locale restores the system preference. */
int xrack_component_set_ios_locale(const xrack_component *component, xrack_bytes locale);
void xrack_component_refresh_ios_languages(const xrack_component *component);
/* Main-thread UIView. Returns 1 if sent to UIKit, 0 if inactive, or -1 on error. */
int xrack_ios_haptic_feedback(void *host, uint32_t feedback);
#endif
#endif
void xrack_view_drop(xrack_view *view);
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
} xrack_clipboard_request;
/* A null text requests a clipboard read. A non-null text is an owned value to write. */
int xrack_view_take_clipboard(xrack_view *view, xrack_clipboard_request *out);
int xrack_view_finish_clipboard(xrack_view *view, uint64_t id, uint8_t success, xrack_bytes text);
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
int xrack_view_focus(xrack_view *view, uint8_t focused);
/* Returns 1 with a logical-pixel caret rectangle, 0 if no IME is active. */
int xrack_view_ime_area(xrack_view *view, float *x, float *y, float *width, float *height);
/* IME phases in order are begin, update, commit, and cancel. */
int xrack_view_composition(xrack_view *view, uint32_t phase, uint64_t id, xrack_bytes text);
/* Editor positions are UTF-16 code units. The caller drops the returned text.
   Keyboard kinds are text, password, number, decimal, search, email, URL, and telephone. */
typedef struct xrack_editor {
    uint64_t session;
    xrack_value *text;
    size_t anchor;
    size_t caret;
    uint8_t keyboard;
    uint8_t multiline;
} xrack_editor;
/* 1 active editor, 0 none, -1 failed. */
int xrack_view_read_editor(xrack_view *view, xrack_editor *editor);
/* expected is the committed value from the last accepted snapshot. A marked
   range is temporary. SIZE_MAX for both marked offsets commits the value. */
int xrack_view_edit_text(xrack_view *view, uint64_t session, xrack_bytes expected,
                         xrack_bytes text, size_t anchor, size_t caret,
                         size_t marked_start, size_t marked_end);
/* Returns 1 with a wake delay in seconds, 0 if no timed frame is pending. */
int xrack_view_next_frame(xrack_view *view, double *seconds);

/* xrack_on and xrack_post consume user data, including on failure.
   Callback arguments are borrowed. A non-null result is transferred to XRack. */
int xrack_on(const xrack_component *component, xrack_bytes name, xrack_handler_fn handler,
             void *context, xrack_drop_fn release);
/* 0 means queued, 1 means queue full, and -1 means the loop rejected the job. */
int xrack_post(xrack_job_fn job, void *context, xrack_drop_fn release);

void xrack_value_drop(xrack_value *value);
/* Scalar kinds are bool=1, int=2, float=3, and string=4. Other values return 0. */
int xrack_scalar_kind(const xrack_value *value);
/* Includes record=5 and list=6, in addition to the scalar kinds. */
int xrack_value_kind(const xrack_value *value);
xrack_value *xrack_bool(uint8_t value);
xrack_value *xrack_int(int64_t value);
xrack_value *xrack_float(double value);
xrack_value *xrack_length(double pixels);
xrack_value *xrack_color(uint32_t rgba);
xrack_value *xrack_string(xrack_bytes value);
int xrack_read_bool(const xrack_value *value, uint8_t *out);
int xrack_read_int(const xrack_value *value, int64_t *out);
int xrack_read_float(const xrack_value *value, double *out);
int xrack_read_length(const xrack_value *value, double *out);
int xrack_read_color(const xrack_value *value, uint32_t *out);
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
int xrack_record_model_edit(const xrack_component *component, xrack_bytes name, uint32_t action,
                             size_t index, size_t destination, const xrack_value *row);

#ifdef __cplusplus
}
#endif
#endif
