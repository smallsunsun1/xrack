#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/DialectImplementation.h"
#include "mlir/IR/OpImplementation.h"
#include "llvm/ADT/TypeSwitch.h"

#include "xrack/Dialect/XRG/IR/XRGDialect.cpp.inc"
#define GET_OP_CLASSES
#include "xrack/Dialect/XRG/IR/XRGOps.cpp.inc"

namespace xrg {
using namespace mlir;
void XRGDialect::initialize() {
  addOperations<
#define GET_OP_LIST
#include "xrack/Dialect/XRG/IR/XRGOps.cpp.inc"
      >();
}
} // namespace xrg
