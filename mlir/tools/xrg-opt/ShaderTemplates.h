#pragma once
#include "llvm/ADT/StringRef.h"
#include "llvm/Support/raw_ostream.h"

namespace xrs {
bool generate(llvm::StringRef mode, llvm::raw_ostream &out);
}
