#include <cstdlib>
#include <mimalloc.h>
#include <new>

extern "C" bool xrack_native_allocations_use_mimalloc() {
  auto *c = std::malloc(513);
  auto *cpp = ::operator new(341, std::nothrow);
  bool ok = c && cpp && mi_is_in_heap_region(c) && mi_is_in_heap_region(cpp);
  std::free(c);
  ::operator delete(cpp);
  return ok;
}
