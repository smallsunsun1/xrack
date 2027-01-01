"""Preflight a complete set of source edits before touching the checkout."""

from __future__ import annotations

from pathlib import Path
import re

BUILTINS = "crates/xrack-syntax/src/builtins/mod.rs"
OPERATIONS = "crates/xrack-syntax/src/builtins/operations.rs"
FUNCTIONS = "crates/xrack-syntax/src/builtins/functions/standard.rs"
PIPELINE = "mlir/lib/Pass/XrackPipeline.cc"
PASSES = "mlir/include/xrack/Dialect/XR/Transforms/Passes.td"


class Plan:
    def __init__(self, root: Path) -> None:
        self.root = root.resolve()
        self.before: dict[str, str | None] = {}
        self.after: dict[str, str] = {}
        self.verify = ""

    def read(self, name: str) -> str | None:
        path = self.root / name
        if path.resolve() != path:
            raise ValueError(f"Unexpected symlink in {name}")
        return path.read_text(encoding="utf-8") if path.exists() else None

    def create(self, name: str, text: str) -> None:
        if name in self.after or self.read(name) is not None:
            raise ValueError(f"{name} already exists")
        self.before[name] = None
        self.after[name] = text

    def source(self, name: str) -> str:
        if name in self.after:
            return self.after[name]
        text = self.read(name)
        if text is None:
            raise ValueError(f"Missing XRack source {name}")
        self.before[name] = text
        return text

    def replace(self, name: str, old: str, new: str) -> None:
        text = self.source(name)
        if text.count(old) != 1:
            raise ValueError(f"Expected one insertion point in {name} for {old!r}")
        self.after[name] = text.replace(old, new)

    def insert(self, name: str, anchor: str, addition: str) -> None:
        self.replace(name, anchor, addition + anchor)

    def append(self, name: str, addition: str) -> None:
        self.after[name] = self.source(name).rstrip() + "\n\n" + addition

    def apply(self) -> None:
        for name, old in self.before.items():
            if self.read(name) != old:
                raise ValueError(f"{name} changed during generation")
        written: list[str] = []
        try:
            for name, new in self.after.items():
                path = self.root / name
                with path.open(
                    "x" if self.before[name] is None else "w",
                    encoding="utf-8",
                    newline="\n",
                ) as output:
                    written.append(name)
                    output.write(new)
        except OSError:
            for name in reversed(written):
                old = self.before[name]
                if old is None:
                    (self.root / name).unlink()
                else:
                    (self.root / name).write_text(old, encoding="utf-8")
            raise


def fixture(
    plan: Plan,
    key: str,
    export: str,
    source: str,
    assertions: str,
    *,
    check_ir: bool = False,
) -> None:
    module = f"contrib_{key}"
    rel = f"mlir/cases/{key}.xr" if check_ir else f"ui/parity/{module}.xr"
    source_path = f"../../{rel}" if check_ir else f"{module}.xr"
    plan.create(f"tests/{rel}", source)
    plan.create(
        f"tests/ui/parity/{module}.rs",
        f'''use {module}_ui::{export};
use parity_support::ParityHarness;
use xrack_testing::Size;

#[test]
fn {key}_matches_both_backends() {{
    let mut ui = ParityHarness::new(
        {export}::new(),
        include_str!("{source_path}"),
        "{key}.xr",
        "{export}",
        Size::new(320., 120.),
    );
{assertions}
}}
''',
    )
    plan.insert(
        "tests/ui/parity/interpreter_parity_test.rs",
        "mod parity_navigation;",
        f"mod {module};\n",
    )
    build = "tests/ui/targets.bzl"
    plan.insert(
        build,
        '    rust_test(\n        name = "interpreter_parity_test",',
        f"""    xr_ui_library(
        name = "{module}_ui",
        src = "{rel}",
    )

""",
    )
    plan.insert(
        build,
        '            "ui/parity/parity_navigation.rs",',
        f'            "ui/parity/{module}.rs",\n',
    )
    plan.insert(
        build,
        '            ":parity_support",\n            ":expressions_ui",',
        f'            ":{module}_ui",\n',
    )
    plan.insert(
        build,
        '            "language/expressions.xr",\n            "//examples/cargo-consumer:ui/counter.xr",',
        f'            "{rel}",\n',
    )
    plan.verify = f"bazel test //tests:interpreter_parity_test --test_arg={module}"


def control(plan: Plan, name: str, key: str) -> None:
    catalog = plan.source(BUILTINS)
    if re.search(rf"^        {name}\b", catalog, re.MULTILINE):
        raise ValueError(f"{name} is already an item")
    ids = re.findall(r"^        \w+ = (\d+) =>", catalog, re.MULTILINE)
    next_id = max(map(int, ids)) + 1
    plan.insert(
        BUILTINS,
        "    ],\n    internal [",
        f"        {name} = {next_id} => {key.upper()},\n",
    )
    schema = "crates/xrack-syntax/src/item_schema/controls.rs"
    sample = plan.source(schema)
    begin = sample.index("builtin_item!(\n    PAGE_INDICATOR =>")
    end = sample.index("\n);", begin) + 3
    plan.append(
        schema,
        sample[begin:end].replace("PAGE_INDICATOR =>", key.upper() + " =>") + "\n",
    )
    paint = "crates/xrack-layout/src/item/page_indicator.rs"
    plan.insert(
        paint,
        "pub(super) struct PageIndicator;",
        f"""fn {key}_marker(
    marker: PageMarker,
    color: xrack_runtime::Color,
) -> xrack_runtime::CustomItemDrawing {{
    let radius = marker.diameter * 0.5;
    xrack_runtime::CustomItemDrawing::Fill {{
        bounds: xrack_runtime::CustomItemRect::new(
            marker.center.x - radius,
            marker.center.y - radius,
            marker.diameter,
            marker.diameter,
        ),
        color,
    }}
}}

""",
    )
    plan.insert(
        paint,
        "            cx.retain(plan, (geometry, hovered, tints), |paint| {",
        f"            let is_{key} = cx.node.kind == xrack_runtime::ItemKind::{name};\n",
    )
    plan.insert(
        paint,
        "                let mut groups = [Vec::new(), Vec::new(), Vec::new()];",
        f"""                if is_{key} {{
                    paint.replace_drawings(geometry.markers().map(|m| {{
                        let tint = tints[m.tint_index(hovered)];
                        {key}_marker(m, tint)
                    }}));
                    return;
                }}
""",
    )
    fixture(
        plan,
        key,
        name + "Demo",
        f"""export component {name}Demo inherits Window {{
    width <- 320px; height <- 120px;
    in-out property <int> selected: 0;
    out property <int> changes: 0;
    out property <int> observed: -1;
    picker := {name} {{
        width <- 180px; height <- 40px;
        count: 3; interactive: true;
        current-index <-> root.selected;
        changed(index) => {{
            root.changes += 1;
            root.observed = root.selected;
        }}
    }}
}}
""",
        f"""    ui.assert_local_drawing("picker", |paint| {{
        assert_eq!(paint.len(), 3);
        for command in paint.drawings() {{
            assert!(matches!(
                command,
                xrack_runtime::CustomItemDrawing::Fill {{ .. }}
            ));
        }}
    }});
    ui.click("picker");
    ui.assert_property("selected", {name}Demo::get_selected, 1);
    ui.assert_property("observed", {name}Demo::get_observed, 1);
    ui.click("picker");
    ui.assert_event_count("changes", {name}Demo::get_changes, 1);""",
    )
    plan.append(
        "docs/controls.md",
        f"""### {name}

Select a zero-based index using the pointer or keyboard. Set `count` and enable
`interactive`. The `changed(index: int)` handler observes the updated `current-index`.

```xr
picker := {name} {{ count: 3; interactive: true; }}
```
""",
    )
    plan.verify += "\nbazel run //crates/xrack-lsp/vscode:grammar_generator -- --update\nbazel build //site:pages //crates/xrack-renderer-wgpu:xrack_renderer_wgpu"


def game_system(plan: Plan, name: str, key: str) -> None:
    plan.create(
        f"crates/xrack-game/src/{key}.rs",
        f"""//! Deterministic state advanced by the host's fixed simulation tick.
#[derive(Debug, Default)]
pub struct {name} {{
    pub ticks: u64,
}}

impl {name} {{
    pub fn step(&mut self) {{
        self.ticks = self.ticks.saturating_add(1);
    }}
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn advances_one_tick() {{
        let mut system = {name}::default();
        system.step();
        assert_eq!(system.ticks, 1);
    }}
}}
""",
    )
    lib = "crates/xrack-game/src/lib.rs"
    if re.search(rf"\bmod {key};", plan.source(lib)):
        raise ValueError(f"{key} is already registered")
    plan.insert(lib, "pub mod gameplay;", f"pub mod {key};\n")
    plan.verify = f"bazel test //crates/xrack-game:game_test --test_arg={key}::"


def builtin(plan: Plan, name: str, key: str) -> None:
    spelling = key.replace("_", "-")
    functions = (
        plan.source(OPERATIONS)
        .split("operations!(MathFunction {", 1)[1]
        .split("});", 1)[0]
    )
    if f'"{spelling}"' in functions:
        raise ValueError(f"Math.{spelling} already exists")
    plan.insert(
        OPERATIONS, '    IsFinite => "is-finite",', f'    {name} => "{spelling}",\n'
    )
    plan.insert(
        FUNCTIONS,
        "    math(\n        MathFunction::Sin,",
        f"""    math(
        MathFunction::{name},
        &[Parameter::with_type("value: float", &Type::Float)],
        "float",
        "Returns the square of the input.",
    ),
""",
    )
    plan.insert(
        "mlir/lib/Dialect/XR/IR/Verify/Literals.cc",
        '                    .Cases({"sign",',
        f'                    .Case("{spelling}", true)\n',
    )
    plan.append(
        "crates/xrack-runtime/src/lib.rs",
        f"""/// Scalar implementation shared by AOT and the interpreter.
#[doc(hidden)]
pub fn math_{key}(value: f64) -> f64 {{
    value * value
}}
""",
    )
    plan.insert(
        "crates/xrack-codegen/src/expressions/functions.rs",
        "            MathFunction::Sin =>",
        f"            MathFunction::{name} => quote!(::xrack_runtime::math_{key}(#a)),\n",
    )
    plan.insert(
        "crates/xrack-interpreter/src/evaluate/operators.rs",
        "        (Sin, []) =>",
        f"        ({name}, []) => xrack_runtime::math_{key}(a),\n",
    )
    fixture(
        plan,
        key,
        name + "Demo",
        f"""export component {name}Demo inherits Window {{
    in-out property <float> sample: -3.0;
    out property <float> answer <- Math.{spelling}(root.sample);
}}
""",
        f"""    ui.assert_property("answer", {name}Demo::get_answer, 9.0);
    ui.set("sample", 2.0, |c| c.set_sample(2.0));
    ui.assert_property("answer", {name}Demo::get_answer, 4.0);""",
    )
    plan.append(
        "docs/language.md",
        f"### Math.{spelling}(value: float) -> float\n\nReturns the square of the input.\n",
    )
    plan.verify += (
        "\nbazel test //crates/xrack-lsp:xrack_lsp_test //tests:compiler_test"
    )


def optimization(plan: Plan, name: str, key: str) -> None:
    if f"def Xr{name} " in plan.source(PASSES):
        raise ValueError(f"Xr{name} already exists")
    plan.append(
        PASSES,
        f"""def Xr{name} : Pass<"xr-{key.replace("_", "-")}", "::mlir::ModuleOp"> {{
  let summary = "Remove the outer abs of nested floating point abs operations";
}}
""",
    )
    path = f"lib/Dialect/XR/Transforms/{name}.cc"
    plan.create(
        f"mlir/{path}",
        f"""#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"

namespace xrack::dialect {{
#define GEN_PASS_DEF_XR{name.upper()}
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

namespace {{
struct {name} : impl::Xr{name}Base<{name}> {{
  void runOnOperation() override {{
    mlir::IRRewriter rewriter(&getContext());
    bool changed = false;
    getOperation().walk([&](MathFunctionOp outer) {{
      if (outer.getValue() != "abs" ||
          !mlir::isa<FloatType>(outer.getResult().getType()))
        return;
      auto inner = outer.getInputs().front().getDefiningOp<MathFunctionOp>();
      if (!inner || inner.getValue() != "abs")
        return;
      rewriter.replaceOp(outer, inner.getResult());
      changed = true;
    }});
    if (!changed)
      markAllAnalysesPreserved();
  }}
}};
}} // namespace
}} // namespace xrack::dialect
""",
    )
    plan.insert(
        "mlir/build/xr.bzl",
        '            "lib/Dialect/XR/Transforms/GameDispatch.cc",',
        f'            "{path}",\n',
    )
    plan.insert(
        PIPELINE,
        "  passes.addPass(createXrSimplifyExpressions());",
        f"  passes.addPass(createXr{name}());\n",
    )
    fixture(
        plan,
        key,
        name + "Demo",
        f"""// RAW: "xr.math_function"{{{{.*}}}}value = "abs"
// RAW: "xr.math_function"{{{{.*}}}}value = "abs"
// CHECK: "xr.math_function"{{{{.*}}}}value = "abs"
// CHECK-NOT: "xr.math_function"{{{{.*}}}}value = "abs"
// CHECK: "xr.math_function"{{{{.*}}}}value = "sin"
export component {name}Demo inherits Window {{
    in-out property <float> sample: -3.0;
    out property <float> answer <- Math.abs(Math.abs(root.sample));
    out property <float> untouched <- Math.sin(root.sample);
}}
""",
        f"""    ui.assert_property("answer", {name}Demo::get_answer, 3.0);
    ui.set("sample", 2.0, |c| c.set_sample(2.0));
    ui.assert_property("answer", {name}Demo::get_answer, 2.0);""",
        check_ir=True,
    )
    plan.verify += (
        f"\nbazel test //tests:mlir_filecheck_test --test_env=XRACK_PASS_CASE={key}.xr"
    )


GENERATORS = {
    "control": control,
    "game-system": game_system,
    "pass": optimization,
    "builtin": builtin,
}


def generate(root: Path, kind: str, name: str) -> Plan:
    if not re.fullmatch("[A-Za-z][A-Za-z0-9]{0,59}", name):
        raise ValueError("Use an ASCII identifier such as RatingBar")
    name = name[0].upper() + name[1:]
    key = re.sub(r"(?<=[a-z0-9])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z])", "_", name).lower()
    if (
        key
        in "as break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self static struct super trait true type unsafe use where while async await dyn abstract become box do final gen macro override priv try typeof unsized virtual yield".split()
    ):
        raise ValueError(f"{name} is a reserved identifier")
    plan = Plan(root)
    GENERATORS[kind](plan, name, key)
    return plan
