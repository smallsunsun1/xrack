// Ahead-of-time lowering for scalar render decisions. The same MLIR module
// drives device seeds and scheduling on targets without the compiler runtime.
#include "mlir/Dialect/Arith/IR/Arith.h"
#include "mlir/Dialect/Func/IR/FuncOps.h"
#include "mlir/IR/BuiltinOps.h"
#include "mlir/IR/Matchers.h"
#include "mlir/IR/Verifier.h"
#include "mlir/Parser/Parser.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/Transforms/Passes.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/Support/raw_ostream.h"
#include <string>

namespace {
using namespace mlir;

// Only total, unsigned operations are permitted. The renderer calls these
// functions on a hot path without a context, a JIT or a bytecode interpreter.
StringRef scalar(Type type) {
  if (type.isSignlessInteger(1))
    return "bool";
  if (type.isSignlessInteger(32))
    return "u32";
  if (type.isSignlessInteger(64))
    return "u64";
  if (type.isSignlessInteger(128))
    return "u128";
  return {};
}

bool positive(Value value) {
  APInt c;
  if (matchPattern(value, m_ConstantInt(&c)))
    return !c.isZero();
  auto max = value.getDefiningOp<arith::MaxUIOp>();
  return max &&
         ((matchPattern(max.getLhs(), m_ConstantInt(&c)) && !c.isZero()) ||
          (matchPattern(max.getRhs(), m_ConstantInt(&c)) && !c.isZero()));
}

StringRef comparison(arith::CmpIPredicate p) {
  using P = arith::CmpIPredicate;
  switch (p) {
  case P::eq:
    return "==";
  case P::ne:
    return "!=";
  case P::ult:
    return "<";
  case P::ule:
    return "<=";
  case P::ugt:
    return ">";
  case P::uge:
    return ">=";
  default:
    return {};
  }
}

struct Lowering {
  llvm::raw_ostream &out;
  llvm::DenseMap<Value, unsigned> slots;
  explicit Lowering(llvm::raw_ostream &out) : out(out) {}

  bool expression(Operation &op) {
    auto name = [&](unsigned n) {
      return "v" + std::to_string(slots.lookup(op.getOperand(n)));
    };
    Type type = op.getResult(0).getType();
    if (auto c = dyn_cast<arith::ConstantOp>(op)) {
      auto attr = dyn_cast<IntegerAttr>(c.getValue());
      if (!attr)
        return false;
      if (type.isSignlessInteger(1))
        out << (attr.getValue().isZero() ? "false" : "true");
      else
        out << llvm::toString(attr.getValue(), 10, false);
    } else if (isa<arith::AndIOp, arith::OrIOp, arith::XOrIOp>(op)) {
      out << name(0)
          << (isa<arith::AndIOp>(op)  ? " & "
              : isa<arith::OrIOp>(op) ? " | "
                                      : " ^ ")
          << name(1);
    } else if (auto cmp = dyn_cast<arith::CmpIOp>(op)) {
      auto token = comparison(cmp.getPredicate());
      if (token.empty())
        return false;
      out << name(0) << ' ' << token << ' ' << name(1);
    } else if (isa<arith::SelectOp>(op)) {
      out << "if " << name(0) << " { " << name(1) << " } else { " << name(2)
          << " }";
    } else if (isa<arith::ExtUIOp>(op)) {
      out << scalar(type) << "::from(" << name(0) << ")";
    } else if (type.isSignlessInteger(1)) {
      return false;
    } else if (isa<arith::DivUIOp>(op) && positive(op.getOperand(1))) {
      out << name(0) << " / " << name(1);
    } else {
      StringRef method;
      if (isa<arith::AddIOp>(op))
        method = "wrapping_add";
      if (isa<arith::SubIOp>(op))
        method = "wrapping_sub";
      if (isa<arith::MulIOp>(op))
        method = "wrapping_mul";
      if (isa<arith::MinUIOp>(op))
        method = "min";
      if (isa<arith::MaxUIOp>(op))
        method = "max";
      if (method.empty())
        return false;
      out << name(0) << '.' << method << '(' << name(1) << ')';
    }
    return true;
  }

  LogicalResult function(func::FuncOp fn) {
    auto name = fn.getSymName();
    if (fn.isExternal() || !fn.getBody().hasOneBlock() || name.empty() ||
        !llvm::isLower(name.front()) || !llvm::all_of(name, [](char c) {
          return llvm::isLower(c) || c == '_' || llvm::isDigit(c);
        }))
      return fn.emitError(
          "expected a single-block function with a portable symbol");
    auto results = fn.getResultTypes();
    if (results.empty() ||
        llvm::any_of(results, [](Type t) { return scalar(t).empty(); }))
      return fn.emitError("expected unsigned scalar results");
    slots.clear();
    out << "\n#[rustfmt::skip]\n#[inline]\n";
    if (fn.getNumArguments() > 7)
      out << "#[allow(clippy::too_many_arguments)]\n";
    out << "pub fn " << name << '(';
    for (auto arg : fn.getArguments()) {
      auto type = scalar(arg.getType());
      if (type.empty())
        return fn.emitError("invalid argument type");
      if (arg.getArgNumber())
        out << ", ";
      slots[arg] = arg.getArgNumber();
      out << 'v' << arg.getArgNumber() << ": " << type;
    }
    out << ") -> ";
    if (results.size() > 1)
      out << '(';
    llvm::interleaveComma(results, out,
                          [&](Type type) { out << scalar(type); });
    if (results.size() > 1)
      out << ')';
    out << " {\n";
    for (auto &op : fn.getBody().front()) {
      if (llvm::any_of(op.getOperands(),
                       [&](Value v) { return !slots.contains(v); }))
        return op.emitError("unresolved scalar argument");
      if (auto ret = dyn_cast<func::ReturnOp>(op)) {
        out << "    ";
        if (results.size() > 1)
          out << '(';
        llvm::interleaveComma(ret.getOperands(), out, [&](Value value) {
          out << 'v' << slots.lookup(value);
        });
        if (results.size() > 1)
          out << ')';
        out << "\n}\n";
        return success();
      }
      if (op.getNumResults() != 1 ||
          scalar(op.getResult(0).getType()).empty() || op.getNumRegions() != 0)
        return op.emitError("expected a scalar policy expression");
      unsigned id = slots.size();
      slots[op.getResult(0)] = id;
      out << "    let v" << id << ": " << scalar(op.getResult(0).getType())
          << " = ";
      if (!expression(op))
        return op.emitError(
            "unsupported or possibly partial policy expression");
      out << ";\n";
    }
    return fn.emitError("missing return");
  }
};
} // namespace

int main(int argc, char **argv) {
  using namespace mlir;
  if (argc != 2) {
    llvm::errs() << "usage: xrg-policy path.mlir\n";
    return 2;
  }
  MLIRContext context;
  context.loadDialect<arith::ArithDialect, func::FuncDialect>();
  auto module = parseSourceFile<ModuleOp>(argv[1], &context);
  if (!module || failed(verify(*module)))
    return 1;
  PassManager passes(&context);
  passes.addPass(createCSEPass());
  if (failed(passes.run(*module)) || failed(verify(*module)))
    return 1;
  std::string result;
  llvm::raw_string_ostream out(result);
  out << "// Generated from XRG Policy.mlir by //mlir/xrg:xrg-policy. Do not "
         "edit.\n";
  Lowering lower(out);
  for (auto &op : *module->getBody()) {
    auto fn = dyn_cast<func::FuncOp>(op);
    if (!fn || failed(lower.function(fn)))
      return 1;
  }
  llvm::outs() << result;
  return 0;
}
