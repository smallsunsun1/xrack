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
