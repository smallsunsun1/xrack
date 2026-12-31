// ODS backend for the fixed-result subset used by the render dialects.
// Read TableGen records after inheritance and template instantiation.
#include "llvm/TableGen/Main.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/Support/InitLLVM.h"
#include "llvm/TableGen/Error.h"
#include "llvm/TableGen/Record.h"
#include <set>
#include <string>

using namespace llvm;

static std::string rustType(const Record *type) {
  if (type->getName() == "I32")
    return "i32";
  if (type->getName() == "I64")
    return "i64";
  if (type->getName() == "F32")
    return "f32";
  if (type->getValue("rustLanes") && type->getValue("rustElement"))
    return "[" + rustType(type->getValueAsDef("rustElement")) + "; " +
           std::to_string(type->getValueAsInt("rustLanes")) + "]";
  PrintFatalError(type, "unsupported Rust SSA constraint: " + type->getName());
}

static const Record *arg(const DagInit *dag, unsigned index, const Record *op) {
  if (auto *ref = dyn_cast<DefInit>(dag->getArg(index)))
    return ref->getDef();
  PrintFatalError(op, "expected an ODS constraint");
}

static cl::opt<std::string> emit("emit", cl::init("rust"));

// The same small target schema drives the C++ encoder and typed Rust
// reader. References are resolved by the visitor in the current SSA scope.
static bool schedule(raw_ostream &out, const RecordKeeper &records) {
  bool rust = emit == "schedule-rust";
  auto steps = records.getAllDerivedDefinitions("Step");
  out << "// Generated from Schedule.td. Do not edit.\n";
  out << (rust ? "pub(crate) enum Step<V> {\n"
               : "enum class Step : uint32_t {\n");
  std::set<int64_t> ids;
  for (auto *op : steps) {
    auto code = op->getValueAsInt("id");
    auto fields = op->getValueAsListOfStrings("fields");
    auto refs = op->getValueAsInt("operands");
    if (code < 1 || !ids.insert(code).second || fields.size() > 3 || refs < 0 ||
        unsigned(refs) > fields.size())
      PrintFatalError(op, "invalid schedule schema");
    out << "  " << op->getName();
    if (!rust)
      out << " = " << code;
    else if (!fields.empty()) {
      out << " { ";
      for (auto [i, f] : enumerate(fields))
        out << f << ": " << (i < unsigned(refs) ? "V" : "u32") << ", ";
      out << "}";
    }
    out << ",\n";
  }
  if (!rust) {
    out << "};\n";
    return false;
  }
  out << "}\nimpl<V> Step<V> {\n"
         "pub(crate) fn read(w:&crate::xrs_ir::XrsStep, mut value:impl "
         "FnMut(u32)->Result<V,String>)->Result<Self,String>{\n"
         "Ok(match w.tag {\n";
  for (auto *op : steps) {
    out << op->getValueAsInt("id") << " => Self::" << op->getName();
    auto fields = op->getValueAsListOfStrings("fields");
    auto refs = unsigned(op->getValueAsInt("operands"));
    if (!fields.empty()) {
      out << " { ";
      for (auto [i, f] : enumerate(fields))
        out << f << ":" << (i < refs ? "value(" : "") << "w.args[" << i << "]"
            << (i < refs ? ")?" : "") << ", ";
      out << "}";
    }
    out << ",\n";
  }
  out << "_ => return Err(format!(\"unknown schedule opcode "
         "{}\",w.tag)),\n})\n}\n}\n";
  return false;
}

static bool generate(raw_ostream &out, const RecordKeeper &records) {
  if (emit == "schedule-rust" || emit == "schedule-cpp")
    return schedule(out, records);
  if (emit != "rust" && emit != "header" && emit != "native")
    PrintFatalError("unknown ODS builder output");
  out << "// Generated from ODS. Do not edit.\n";
  if (emit == "rust")
    out << "use xrack_mlir::builder::{Block, Value};\n"
           "pub struct Builder<'b, 'ir>(pub(crate) &'b Block<'ir>);\n"
           "#[allow(dead_code)]\nimpl<'ir> Builder<'_, 'ir> {\n";
  for (auto *op : records.getAllDerivedDefinitions("Op")) {
    auto *dialect = op->getValueAsDef("opDialect");
    const auto name = dialect->getValueAsString("name").str();
    const auto mnemonic = op->getValueAsString("opName").str();
    const auto symbol = "xrackXrg_" + name + "_" + mnemonic;
    auto args = op->getValueAsDag("arguments");
    auto results = op->getValueAsDag("results");
    if (results->getNumArgs() > 1 ||
        op->getValueAsDag("regions")->getNumArgs() ||
        op->getValueAsDag("successors")->getNumArgs())
      PrintFatalError(op, "unsupported region, successor or multiple results");
    auto result = results->getNumArgs() ? rustType(arg(results, 0, op)) : "";
    std::string rust, call, params = "void *block", prep, forward;
    if (!result.empty()) {
      params += ", const void *resultType";
      forward += ", unwrap(MlirType{resultType})";
    }
    for (unsigned i = 0; i < args->getNumArgs(); ++i) {
      auto *type = arg(args, i, op);
      auto field = convertToSnakeFromCamelCase(args->getArgNameStr(i));
      if (field.empty())
        PrintFatalError(op, "expected a named ODS argument");
      auto c = "a" + std::to_string(i);
      rust += ", " + field + ": ";
      call += ", ";
      forward += ", ";
      if (type->isSubClassOf("Attr")) {
        if (type->getName() == "BoolAttr") {
          rust += "bool";
          params += ", bool " + c;
          call += field;
          forward += c;
        } else if (type->getName() == "I32Attr") {
          rust += "u32";
          params += ", uint32_t " + c;
          call += field;
          forward += c;
        } else if (type->getName() == "I64Attr") {
          rust += "u64";
          params += ", uint64_t " + c;
          call += field;
          forward += c;
        } else if (type->getName() == "StrAttr") {
          rust += "&str";
          params += ", const uint8_t *" + c + ", size_t " + c + "Len";
          call += field + ".as_ptr(), " + field + ".len()";
          forward += "llvm::StringRef(reinterpret_cast<const char *>(" + c +
                     "), " + c + "Len)";
        } else
          PrintFatalError(op, "unsupported attribute " + type->getName());
      } else if (type->isSubClassOf("Variadic")) {
        rust +=
            "&[Value<'ir, " + rustType(type->getValueAsDef("baseType")) + ">]";
        params += ", const void *const *" + c + ", size_t " + c + "Len";
        call += "Value::as_raw_slice(" + field + "), " + field + ".len()";
        prep += "  llvm::SmallVector<mlir::Value, 8> " + c +
                "Values;\n"
                "  for (size_t i=0; i<" +
                c + "Len; ++i) " + c + "Values.push_back(unwrap(MlirValue{" +
                c + "[i]}));\n";
        forward += c + "Values";
      } else {
        rust += "Value<'ir, " + rustType(type) + ">";
        params += ", const void *" + c;
        call += field + ".as_raw()";
        forward += "unwrap(MlirValue{" + c + "})";
      }
    }
    if (emit == "rust") {
      out << "    pub fn " << mnemonic << "(&self" << rust << ") -> Result<"
          << (result.empty() ? "()" : "Value<'ir, " + result + ">")
          << ", String> {\n"
          << "        // SAFETY: both sides use the same ODS signature and "
             "block scope.\n"
          << "        unsafe { self.0."
          << (result.empty() ? "effect" : "result") << "(\"" << name << "."
          << mnemonic << "\", |block" << (result.empty() ? "" : ", ty")
          << "| crate::xrg_ffi::" << symbol << "(block"
          << (result.empty() ? "" : ", ty") << call << ")) }\n    }\n";
    } else if (emit == "header") {
      out << "const void *" << symbol << "(" << params << ");\n";
    } else {
      out << "extern \"C\" const void *" << symbol << "(" << params << ") {\n"
          << "  auto b = "
             "mlir::OpBuilder::atBlockEnd(unwrap(MlirBlock{block}));\n"
          << prep << "  auto op = " << dialect->getValueAsString("cppNamespace")
          << "::" << op->getName().split('_').second
          << "::create(b, b.getUnknownLoc()" << forward << ");\n"
          << (result.empty() ? "  return op.getOperation();\n"
                             : "  return wrap(op->getResult(0)).ptr;\n")
          << "}\n";
    }
  }
  if (emit == "rust")
    out << "}\n";
  return false;
}

int main(int argc, char **argv) {
  InitLLVM init(argc, argv);
  cl::ParseCommandLineOptions(argc, argv);
  return TableGenMain(argv[0], generate);
}
