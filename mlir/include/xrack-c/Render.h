#ifndef XRACK_XRG_LIVE_H
#define XRACK_XRG_LIVE_H
#include "xrack-c/ShaderIR.h"
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

#include "xrack-c/xrg_ops.h"
#include "xrack-c/xrs_ops.h"

// The caller owns the MLIR context and modules. Destroy the pipeline before
// the context. Graph and shader compilers borrow their modules synchronously.
// Result strings are valid until the next call on the same thread.
void *xrackXrgCreate(void *context);
void xrackXrgDestroy(void *pipeline);

typedef struct XrgResult {
  uint64_t verify_ns, optimize_ns, export_ns;
  size_t tasks, bytes, slots;
  uint32_t receiver_taps; // one certified receiver per forward subgraph
  uint32_t single_shadow; // layout specialization, validated again at bind time
  const char *dump;
  const char *error;
} XrgResult;

// filters[i] describes a possible chain starting at order[i]. Bits 0..2
// give the maximum depth, bit 3 requests first-output writeback. Zero
// denotes no candidate. The buffer can be null for graphs without filters.
XrgResult xrackXrgCompile(void *pipeline, const void *module, uint32_t *order,
                          uint8_t *code, uint8_t *slots, uint8_t *filters,
                          size_t capacity, int dump);

// In execution order. Queue times are in ns with a full profile, otherwise
// in unit costs. For each resource predecessor[i] names a reusable allocation
// or UINT32_MAX. Neither output keeps references to the source module.
typedef struct XrgIssue {
  uint32_t task, lane;
  uint32_t previous; // Single-use input eligible for fusion or UINT32_MAX.
  uint64_t ready, critical;
} XrgIssue;
typedef struct XrgFrame {
  XrgIssue *issues;
  uint32_t *predecessor;
  size_t tasks, resources;
  uint64_t span, allocated, reads, writes;
  uint32_t waits;
  bool measured;
} XrgFrame;
XrgResult xrackXrgFrame(const void *module, XrgFrame *out, int dump);

// Indexed by original image ID. UINT32_MAX denotes a dead image or an
// external slot. last is inclusive, and equals count for exported versions.
typedef struct XrgImage {
  uint32_t producer, last, slot, rank;
  uint32_t previous; // prior inlined stage ID, or UINT32_MAX
  uint32_t value;    // canonical ID before fusion, or UINT32_MAX if dead
} XrgImage;
XrgResult xrackXrgImages(const void *module, XrgImage *images, size_t count,
                         int dump);

// One row-buffer origin per read. UINT32_MAX retains a texture transfer.
bool xrackXrgForwardRows(const void *module, uint32_t *rows, size_t count);

// One record for each starting offset in a linear image chain.
typedef struct XrgCut {
  uint64_t cost;
  uint32_t width;
} XrgCut;
bool xrackXrgProgramCuts(const void *module, XrgCut *cuts, size_t count);

typedef struct XrsResult {
  uint64_t verify_ns, optimize_ns, emit_ns;
  const char *error;
} XrsResult;

typedef enum XrsPipeline {
  XRS_FUNCTIONS,
  XRS_TILE,
  XRS_SEPARATE,
  XRS_FUSE,
  XRS_PROBES,
  XRS_WINDOW,
  XRS_UNROLL_WINDOW,
  XRS_EFFECT_WINDOWS
} XrsPipeline;
typedef struct XrsStep {
  uint32_t tag, args[3];
} XrsStep;
typedef struct XrsLowered {
  const XrsStep *steps;
  size_t step_count;
  uint32_t shared_bytes;

  const XrsInstruction *instructions;
  size_t length;
  uint32_t group[2], taps[2];
} XrsLowered;
// The instruction buffer is borrowed until the next call on this thread.
XrsResult xrackXrgLower(const void *module, XrsPipeline pipeline,
                        XrsLowered *out);
// Read up to three (x,y) pairs after lowering, without changing XrsLowered.
size_t xrackXrgCandidateGroups(const void *module, uint32_t *groups,
                               size_t capacity);
#ifdef __cplusplus
}
#endif
#endif
