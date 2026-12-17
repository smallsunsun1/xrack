// Arguments are SSA references followed by unsigned immediate fields.
// Result IDs equal record offsets, including structural control records.
class Step<int tag, list<string> args=[], int refs=0> {
  int id = tag;
  list<string> fields = args;
  int operands = refs;
}
def Int       : Step<1,["bits"]>;
def Float     : Step<2,["bits"]>;
def Thread    : Step<3,["axis"]>;
def Group     : Step<4,["axis"]>;
def Global    : Step<5,["axis"]>;
def Extent    : Step<6,["axis"]>;
def Add       : Step<7,["lhs","rhs"],2>;
def Sub       : Step<8,["lhs","rhs"],2>;
def Mul       : Step<9,["lhs","rhs"],2>;
def Div       : Step<10,["lhs","rhs"],2>;
def Rem       : Step<11,["lhs","rhs"],2>;
def Min       : Step<12,["lhs","rhs"],2>;
def Max       : Step<13,["lhs","rhs"],2>;
def Less      : Step<14,["lhs","rhs"],2>;
def Ge        : Step<15,["lhs","rhs"],2>;
def And       : Step<16,["lhs","rhs"],2>;
def Splat     : Step<17,["value"],1>;
def For       : Step<18,["start","limit","step"],3>;
def If        : Step<19,["condition"],1>;
def End       : Step<20>;
def Allocate  : Step<21,["count"]>;
def Read      : Step<22,["array","index"],2>;
def Write     : Step<23,["array","index","value"],3>;
def Barrier   : Step<24>;
def Producer  : Step<25,["x","y"],2>;
def StoreHalf : Step<26,["value"],1>;
def ReadHalf  : Step<27,["value"],1>;
def Highlight : Step<28,["value"],1>;
def Mix       : Step<29,["a","b","factor"],3>;
def SaveMid   : Step<30,["x","y","value"],3>;
def SaveEnd   : Step<31,["x","y","value"],3>;

// Scalar and vector expressions in a WGSL loop. Argument records immediately
// precede the recipe they belong to, allowing more than three operands.
def Capture   : Step<32,["slot"]>;
def Argument  : Step<33,["value"],1>;
def Eval      : Step<34,["recipe","count"]>;
def Load      : Step<35,["pointer"],1>;
def Store     : Step<36,["pointer","value"],2>;
def Else      : Step<37>;
def AbsIndex  : Step<38,["value"],1>;
def Interior : Step<39,["base","extent","radius"]>;
def Choose : Step<40,["condition","yes","no"],3>;
