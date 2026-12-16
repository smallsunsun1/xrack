#pragma once
#include "mlir/IR/BuiltinOps.h"
#include "mlir/IR/Dialect.h"
#include "mlir/IR/OpDefinition.h"
#include "mlir/Interfaces/SideEffectInterfaces.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h.inc"
#define GET_OP_CLASSES
#include "xrack/Dialect/XRS/IR/XRSOps.h.inc"
