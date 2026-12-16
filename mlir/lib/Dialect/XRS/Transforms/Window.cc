#include "mlir/Dialect/Arith/IR/Arith.h"
#include "mlir/Dialect/Func/IR/FuncOps.h"
#include "mlir/Dialect/Math/IR/Math.h"
#include "mlir/Dialect/SCF/IR/SCF.h"
#include "mlir/Dialect/SCF/Utils/Utils.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/Matchers.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/Transforms/Passes.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Target/Naga/Schedule.h"

namespace xrs {
using namespace mlir;
namespace {
// Retain original row-major visitation order, including every mutable load
// and store. Captured handles refer only to values dominating the loop.
struct StructureWindow : PassWrapper<StructureWindow, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(StructureWindow)
  StringRef getArgument() const override { return "xrs-structure-window"; }
  void getDependentDialects(DialectRegistry &registry) const override {
    registry.insert<arith::ArithDialect, math::MathDialect, func::FuncDialect,
                    scf::SCFDialect>();
  }
  void runOnOperation() override {
    ModuleOp root=getOperation();
    auto &block=*root.getBody();
    if (block.empty()) return signalPassFailure();
    auto window=dyn_cast<WindowOp>(block.front());
    if (!window || window.getRadius()==0 || window.getRadius()>3 ||
        block.getOperations().size()>512)
      return signalPassFailure();
    int r=window.getRadius();
    auto loc=window.getLoc();
    OpBuilder b(root.getContext());
    b.setInsertionPointToEnd(&block);
    auto fn=func::FuncOp::create(b,loc,"xrs_window",b.getFunctionType({},{}));
    b.setInsertionPointToStart(fn.addEntryBlock());
    auto integer=[&](int n)->Value {
      return arith::ConstantIntOp::create(b,loc,n,32);
    };
    auto lo=integer(-r), hi=integer(r+1), step=integer(1);
    auto y=scf::ForOp::create(b,loc,lo,hi,step);
    b.setInsertionPointToStart(y.getBody());
    auto x=scf::ForOp::create(b,loc,lo,hi,step);
    b.setInsertionPointToStart(x.getBody());
    SmallVector<std::pair<scf::IfOp,bool>> guards;
    window.erase();
    while (&block.front()!=fn.getOperation()) {
      auto *op=&block.front();
      if (auto axis=dyn_cast<AxisOp>(op)) {
        if(axis.getAxis()>1)return signalPassFailure();
        axis.getValue().replaceAllUsesWith((axis.getAxis()?y:x).getInductionVar());
      } else if(auto abs=dyn_cast<AbsIndexOp>(op)){
        auto folded=math::AbsIOp::create(b,loc,abs.getArg());
        abs.getValue().replaceAllUsesWith(folded.getResult());
      } else if(auto branch=dyn_cast<BeginIfOp>(op)) {
        if(guards.size()>=12)return signalPassFailure();
        // The token is a bool in the Naga module. Keep an explicit i1
        // conversion for the standard SCF predicate.
        Value flag=arith::TruncIOp::create(b,loc,b.getI1Type(),branch.getCondition());
        auto test=scf::IfOp::create(b,loc,flag,true);
        guards.emplace_back(test,false);
        b.setInsertionPointToStart(&test.getThenRegion().front());
      } else if(isa<OtherwiseOp>(op)) {
        if(guards.empty()||guards.back().second)return signalPassFailure();
        guards.back().second=true;
        b.setInsertionPointToStart(&guards.back().first.getElseRegion().front());
      } else if(isa<EndIfOp>(op)) {
        if(guards.empty())return signalPassFailure();
        b.setInsertionPointAfter(guards.pop_back_val().first);
      } else if(isa<CaptureOp>(op)) {
        op->moveBefore(y);
        continue;
      } else if(isa<EvalOp,ReadValueOp,AssignOp,OutsideOp>(op)){
        op->moveBefore(b.getInsertionBlock(),b.getInsertionPoint());
        continue;
      } else return signalPassFailure();
      op->erase();
    }
    if(!guards.empty())return signalPassFailure();
    b.setInsertionPointAfter(y);
    func::ReturnOp::create(b,loc);
  }
};

// Prove that all taps are inside the image under a single runtime guard.
// Without this proof each iteration keeps its own lower/upper bounds tests.
struct InteriorWindow : PassWrapper<InteriorWindow, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(InteriorWindow)
  StringRef getArgument() const override {return "xrs-interior-window";}
  static int radius(scf::ForOp loop) {
    APInt lo,hi,step;
    if(!loop||!matchPattern(loop.getLowerBound(),m_ConstantInt(&lo))||
       !matchPattern(loop.getUpperBound(),m_ConstantInt(&hi))||
       !matchPattern(loop.getStep(),m_ConstantInt(&step))||!step.isOne())
      return 0;
    auto r=-lo.getSExtValue();
    return r>=1&&r<=3&&hi.getSExtValue()==r+1 ? int(r) : 0;
  }
  void runOnOperation() override {
    auto root=getOperation();
    SmallVector<OutsideOp> checks;
    root.walk([&](OutsideOp check){checks.push_back(check);});
    if(checks.empty())return;
    if(checks.size()!=1)return signalPassFailure();
    auto check=checks.front();
    auto x=dyn_cast<scf::ForOp>(check->getParentOp());
    if(!x)return signalPassFailure();
    auto y=dyn_cast<scf::ForOp>(x->getParentOp());
    int r=radius(x);
    if(!r||r!=radius(y)||check.getX()!=x.getInductionVar()||
       check.getY()!=y.getInductionVar())return signalPassFailure();
    OpBuilder b(check);
    root->setAttr("xrs.interior",b.getDenseI32ArrayAttr(
        {int32_t(check.getBase()),int32_t(check.getExtent()),r}));
    auto zero=arith::ConstantIntOp::create(b,check.getLoc(),0,32);
    check.getValue().replaceAllUsesWith(zero.getResult());
    check.erase();
  }
};

struct UnrollWindow : PassWrapper<UnrollWindow, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(UnrollWindow)
  StringRef getArgument() const override {return "xrs-unroll-window";}
  void runOnOperation() override {
    SmallVector<scf::ForOp> loops;
    getOperation().walk<WalkOrder::PostOrder>([&](scf::ForOp loop){loops.push_back(loop);});
    if(loops.size()!=2)return signalPassFailure();
    for (auto loop:loops)
      if(failed(loopUnrollFull(loop)))return signalPassFailure();
  }
};
} // namespace
bool lowerWindow(ModuleOp root,bool unroll){
  PassManager pm(root.getContext());
  pm.enableVerifier(true);
  pm.addPass(std::make_unique<StructureWindow>());
  if(unroll){
    pm.addPass(std::make_unique<InteriorWindow>());
    pm.addPass(createCanonicalizerPass());
    pm.addPass(std::make_unique<UnrollWindow>());
  }
  pm.addPass(createCanonicalizerPass());
  pm.addPass(createCSEPass());
  return succeeded(pm.run(root));
}
} // namespace xrs
