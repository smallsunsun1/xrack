#include "xrack/Dialect/XR/IR/XrackDialect.h"

#include <utility>

#include "mlir/IR/Builders.h"
#include "mlir/IR/DialectImplementation.h"
#include "mlir/IR/OpImplementation.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/TypeSwitch.h"
#include "llvm/Support/JSON.h"
#include "llvm/Support/raw_ostream.h"
#include <algorithm>
#include <cmath>
#include <optional>

#include "xrack/Dialect/XR/IR/XrackDialect.cpp.inc"

#define GET_TYPEDEF_CLASSES
#include "xrack/Dialect/XR/IR/XrackTypes.cpp.inc"

#include "xrack/Dialect/XR/IR/XrackEnums.cpp.inc"

#define GET_ATTRDEF_CLASSES
#include "xrack/Dialect/XR/IR/XrackAttrs.cpp.inc"

#define GET_OP_CLASSES
#include "xrack/Dialect/XR/IR/XrackOps.cpp.inc"

namespace xrack::dialect {
using namespace ::mlir;

void XrackDialect::initialize() {
  addAttributes<
#define GET_ATTRDEF_LIST
#include "xrack/Dialect/XR/IR/XrackAttrs.cpp.inc"
      >();
  addTypes<
#define GET_TYPEDEF_LIST
#include "xrack/Dialect/XR/IR/XrackTypes.cpp.inc"
      >();
  addOperations<
#define GET_OP_LIST
#include "xrack/Dialect/XR/IR/XrackOps.cpp.inc"
      >();
}

bool isExpression(Operation &op) {
  return op.hasTrait<mlir::OpTrait::XrackExpression>();
}

LogicalResult MeshUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

LogicalResult MeshLodUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

LogicalResult MeshLightmapUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

LogicalResult MeshLodLightmapUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

static LogicalResult verifyTextureUrl(Operation *op, llvm::StringRef value) {
  if (value.empty())
    return op->emitOpError("requires a nonempty texture path");
  if (value.contains(';')) {
    llvm::SmallVector<llvm::StringRef, 6> faces;
    value.split(faces, ';');
    if (faces.size() != 6)
      return op->emitOpError("a cubemap requires exactly six image paths");
    for (llvm::StringRef face : faces)
      if (face.empty() || face.contains("%p"))
        return op->emitOpError("cubemap face paths must be nonempty and cannot contain %p");
  }
  return success();
}

LogicalResult TextureUrlOp::verify() {
  return verifyTextureUrl(getOperation(), getValue());
}

LogicalResult TextureMipUrlOp::verify() {
  return verifyTextureUrl(getOperation(), getValue());
}

LogicalResult ShaderUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty shader path");
  return success();
}

LogicalResult ParticleShapeUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty particle shape path");
  return success();
}

LogicalResult TextFileOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty text file path");
  return success();
}

LogicalResult InstanceTableUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty instance table path");
  return success();
}

LogicalResult MaterialShaderUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty material shader path");
  return success();
}

LogicalResult SkyShaderUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty sky shader path");
  return success();
}

LogicalResult EnvironmentUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty environment path");
  return success();
}

LogicalResult TranslateOp::verify() {
  if (getValue().empty() || getArgNames().size() != getArgs().size())
    return emitOpError("requires a message ID and a name for each operand");
  llvm::StringSet<> names;
  for (auto attr : getArgNames()) {
    auto name = cast<StringAttr>(attr).getValue();
    if (name.empty() || !names.insert(name).second)
      return emitOpError("translation argument names must be nonempty and unique");
  }
  return success();
}
} // namespace xrack::dialect
