#pragma once
#include <cstdint>

namespace xrs {
// For an output texel q and integer scale s, the source texel coordinate
// is s*q + (s-1)/2 + offset/4. Floor division matters for negative taps.
struct Axis {
  int low;
  int fraction;
  int high() const { return low + (fraction != 0); }
};
inline Axis footprint(int stride, int32_t offset) {
  int quarters = 2 * (stride - 1) + offset;
  int fraction = (quarters % 4 + 4) % 4;
  return {(quarters - fraction) / 4, fraction};
}
} // namespace xrs
