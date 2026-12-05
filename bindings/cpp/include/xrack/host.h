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
void xrack_close(xrack_component *component);
int xrack_run(xrack_component *component);
int xrack_quit_window(void);
xrack_value *xrack_get(const xrack_component *component, xrack_bytes name);
int xrack_set(const xrack_component *component, xrack_bytes name, const xrack_value *value);
int xrack_invoke(const xrack_component *component, xrack_bytes name,
                 const xrack_value *const *args, size_t count, xrack_value **result);

/* Host-driven UI. Sizes are physical pixels. Input coordinates are logical
   pixels relative to the view. The caller owns the event loop and presentation. */
xrack_view *xrack_view_new(const xrack_component *component, uint32_t width,
                           uint32_t height, float scale);
void xrack_view_drop(xrack_view *view);
int xrack_view_resize(xrack_view *view, uint32_t width, uint32_t height, float scale);
xrack_bitmap *xrack_view_render(xrack_view *view);
void xrack_bitmap_drop(xrack_bitmap *bitmap);
/* The tightly packed RGBA8 data is borrowed until bitmap is dropped. */
int xrack_bitmap_read(const xrack_bitmap *bitmap, uint32_t *width, uint32_t *height,
                      xrack_bytes *data);
/* Pointer phases in order are move, down, up, cancel, and leave. */
int xrack_view_pointer(xrack_view *view, uint32_t phase, float x, float y);
int xrack_view_wheel(xrack_view *view, float x, float y, double delta_x, double delta_y);
/* Modifier bits are shift=1, control=2, alt=4, meta=8. */
int xrack_view_key(xrack_view *view, xrack_bytes key, xrack_bytes text, uint32_t modifiers,
                   uint8_t pressed, uint8_t repeat);
int xrack_view_focus(xrack_view *view, uint8_t focused);
/* Returns 1 with a logical-pixel caret rectangle, 0 if no IME is active. */
int xrack_view_ime_area(xrack_view *view, float *x, float *y, float *width, float *height);
/* IME phases in order are begin, update, commit, and cancel. */
int xrack_view_composition(xrack_view *view, uint32_t phase, uint64_t id, xrack_bytes text);
/* Returns 1 with a wake delay in seconds, 0 if no timed frame is pending. */
int xrack_view_next_frame(xrack_view *view, double *seconds);

/* xrack_on and xrack_post consume user data, including on failure.
   Callback arguments are borrowed. A non-null result is transferred to XRack. */
int xrack_on(const xrack_component *component, xrack_bytes name, xrack_handler_fn handler,
             void *context, xrack_drop_fn release);
/* 0 means queued, 1 means queue full, and -1 means the loop rejected the job. */
int xrack_post(xrack_job_fn job, void *context, xrack_drop_fn release);

void xrack_value_drop(xrack_value *value);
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

#ifdef __cplusplus
}
#endif
#endif
