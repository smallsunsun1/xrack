#ifndef XRACK_SHADER_IR_H
#define XRACK_SHADER_IR_H
#include <stdint.h>

// Flat post-pass SSA. Each value-producing record appends a local ID.
// Material arguments occupy IDs [0, arity). Filter IDs restart at each level.
typedef enum XrsOpcode {
  XRS_FUNCTION,
  XRS_CONSTANT,
  XRS_ADD,
  XRS_SUB,
  XRS_MUL,
  XRS_DIV,
  XRS_MAX,
  XRS_SQRT,
  XRS_RETURN,
  XRS_TAP,
  XRS_HIGHLIGHT,
  XRS_GAIN,
  XRS_FILTER,
  XRS_SCENE,
  XRS_BLOOM,
  XRS_FLARE,
  XRS_BLACK,
  XRS_DISPLAY,
  XRS_DISPLAY_BLOOM,
  XRS_LUT,
  XRS_ENCODE,
  XRS_MATERIALIZE,
  XRS_OFFSET,
  XRS_PRESENT,
  XRS_RGB,
  XRS_ALPHA,
  XRS_SCALE,
  XRS_PACK,
  XRS_KERNEL,
  XRS_CELL,
  XRS_ILLUMINATION,
  XRS_MATERIAL,
  XRS_SEED,
  XRS_ALBEDO,
  XRS_SOLUTION,
  XRS_HISTORY,
  XRS_GATHER,
  XRS_REFLECT,
  XRS_FMA,
  XRS_ROUND,
  XRS_INDIRECT,
  XRS_BLEND,
  XRS_SAVE_SEED,
  XRS_SAVE_ALBEDO,
  XRS_SAVE_BOUNCE,
  XRS_SAVE_SOLUTION,
  XRS_SAVE_HISTORY,
  XRS_MIN,
  XRS_POW,
  XRS_ABS,
  XRS_NEG,
  XRS_GRADE,
  XRS_APPLY_EFFECT,
  XRS_HALF_COLOR,
  XRS_REGION,
  XRS_PADDING
} XrsOpcode;
typedef struct XrsInstruction {
  XrsOpcode op;
  uint32_t a, b, c;
} XrsInstruction;

#endif
