#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/DialectImplementation.h"
#include "mlir/IR/OpImplementation.h"
#include "llvm/ADT/TypeSwitch.h"

#include "xrack/Dialect/XRS/IR/XRSDialect.cpp.inc"
#define GET_OP_CLASSES
#include "xrack/Dialect/XRS/IR/XRSOps.cpp.inc"

namespace xrs {
using namespace mlir;
void XRSDialect::initialize() {
  addOperations<
#define GET_OP_LIST
#include "xrack/Dialect/XRS/IR/XRSOps.cpp.inc"
      >();
}
} // namespace xrs
