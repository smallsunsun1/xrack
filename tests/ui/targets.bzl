"""Ui targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_binary", "rust_library", "rust_test")
load("//bazel:xrack.bzl", "xr_ui_library")

def ui_targets():
    xr_ui_library(
        name = "host_behavior_ui",
        src = "ui/hosts/behavior.xr",
    )

    rust_test(
        name = "host_behavior_test",
        crate_root = "ui/hosts/behavior_test.rs",
        srcs = [
            "ui/hosts/behavior_test.rs",
            "ui/hosts/property_scenes.rs",
        ],
        compile_data = ["ui/hosts/behavior.xr"],
        edition = "2024",
        deps = [
            ":host_behavior_ui",
            "//crates/xrack",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
        ],
    )

    rust_test(
        name = "host_property_gpu_test",
        size = "small",
        crate_root = "ui/hosts/property_gpu_test.rs",
        srcs = [
            "ui/hosts/property_gpu_test.rs",
            "ui/hosts/property_scenes.rs",
        ],
        compile_data = ["ui/hosts/behavior.xr"],
        edition = "2024",
        tags = ["manual"],
        deps = [
            ":host_behavior_ui",
            "//crates/xrack",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )

    rust_test(
        name = "slots_test",
        size = "small",
        srcs = ["ui/components/slots_test.rs"],
        compile_data = ["//examples/slots:slots.xr"],
        edition = "2024",
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//examples/slots:slots_ui",
        ],
    )

    xr_ui_library(
        name = "loader_ui",
        src = "ui/components/loader.xr",
    )

    rust_test(
        name = "loader_test",
        size = "small",
        srcs = [
            "ui/components/loader_test.rs",
        ],
        compile_data = ["ui/components/loader.xr"],
        edition = "2024",
        deps = [
            ":loader_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    xr_ui_library(
        name = "dynamic_children_ui",
        src = "ui/components/dynamic_children.xr",
    )

    rust_test(
        name = "dynamic_children_test",
        size = "small",
        srcs = ["ui/components/dynamic_children_test.rs"],
        compile_data = ["ui/components/dynamic_children.xr"],
        edition = "2024",
        deps = [
            ":dynamic_children_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    rust_test(
        name = "ui_interaction_test",
        size = "small",
        srcs = [
            "ui/interaction/ui_interaction_test.rs",
        ] + native.glob(["ui/interaction/cases/*.rs"]),
        crate_root = "ui/interaction/ui_interaction_test.rs",
        edition = "2024",
        deps = [
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
            "//examples/async_demo:async_ui",
            "//examples/controls:controls_ui",
            "//examples/counter:counter_ui",
            "//examples/delegates:delegates_ui",
            "//examples/dialog:dialog_ui",
            "//examples/form:form_ui",
            "//examples/layout:layout_ui",
            "//examples/list:list_ui",
            "//examples/menu:menu_ui",
            "//examples/navigation:navigation_ui",
            "//examples/selection:selection_ui",
            "//examples/split:split_ui",
            "//examples/table:records_ui",
            "//examples/table:table_ui",
            "//examples/tooltip:tooltip_ui",
            "//examples/tree:tree_ui",
            "//examples/tray:tray_ui",
        ],
    )

    xr_ui_library(
        name = "cargo_counter_ui",
        src = "//examples/cargo-consumer:ui/counter.xr",
        sources = ["//examples/cargo-consumer:ui/label.xr"],
    )

    xr_ui_library(
        name = "cargo_label_ui",
        src = "//examples/cargo-consumer:ui/label.xr",
    )

    xr_ui_library(
        name = "font_sample_ui",
        src = "//examples/layout:fonts/sample.xr",
        assets = ["//examples/layout:fonts/demo.ttc"],
    )

    xr_ui_library(
        name = "widgets_ui",
        src = "//examples/form:widgets.xr",
    )

    xr_ui_library(
        name = "control_states_ui",
        src = "ui/controls/control_states.xr",
    )

    rust_test(
        name = "control_states_test",
        srcs = [
            "ui/controls/batch_cells.rs",
            "ui/controls/control_states_test.rs",
            "ui/controls/editor_links.rs",
            "ui/controls/formatted_edits.rs",
            "ui/controls/text_surface.rs",
        ],
        crate_root = "ui/controls/control_states_test.rs",
        compile_data = [
            "ui/controls/control_states.xr",
            "//examples/async_demo:async.xr",
            "//examples/controls:controls.xr",
        ],
        edition = "2024",
        deps = [
            ":control_matrix",
            ":control_states_ui",
            ":parity_support",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
            "//examples/async_demo:async_ui",
            "//examples/controls:controls_ui",
        ],
    )

    rust_test(
        name = "interpreter_parity_test",
        size = "medium",
        srcs = [
            "ui/parity/interpreter_examples.rs",
            "ui/parity/interpreter_parity_test.rs",
            "ui/parity/parity_navigation.rs",
        ] + native.glob(["ui/parity/cases/*.rs"]),
        crate_root = "ui/parity/interpreter_parity_test.rs",
        compile_data = [
            "language/expressions.xr",
            "//examples/cargo-consumer:ui/counter.xr",
            "//examples/cargo-consumer:ui/label.xr",
            "//examples/async_demo:async.xr",
            "//examples/controls:controls.xr",
            "//examples/counter:counter.xr",
            "//examples/delegates:delegates.xr",
            "//examples/dialog:dialog.xr",
            "//examples/form:form.xr",
            "//examples/form:widgets.xr",
            "//examples/layout:bundled_sources",
            "//examples/layout:layout.xr",
            "//examples/list:list.xr",
            "//examples/media:media_sources",
            "//examples/menu:menu.xr",
            "//examples/navigation:navigation.xr",
            "//examples/notes:notes.xr",
            "//examples/painting:gallery.xr",
            "//examples/selection:selection.xr",
            "//examples/slots:slots.xr",
            "//examples/split:split.xr",
            "//examples/stepper:stepper.xr",
            "//examples/table:records.xr",
            "//examples/table:table.xr",
            "//examples/tooltip:tooltip.xr",
            "//examples/tray:tray_sources",
            "//examples/tree:tree.xr",
            "//examples/video:live.xr",
            "//examples/video:video.xr",
        ],
        data = [
            "//examples/cargo-consumer:ui/label.xr",
            "//examples/form:widgets.xr",
            "//examples/layout:bundled_sources",
            "//examples/media:media_sources",
            "//examples/menu:assets/grid.svg",
            "//examples/tray:tray_sources",
            "//examples/video:video.xr",
        ],
        edition = "2024",
        deps = [
            ":cargo_counter_ui",
            ":cargo_label_ui",
            ":parity_support",
            ":expressions_ui",
            ":font_sample_ui",
            ":widgets_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
            "//examples/async_demo:async_ui",
            "//examples/controls:controls_ui",
            "//examples/counter:counter_ui",
            "//examples/delegates:delegates_ui",
            "//examples/dialog:dialog_ui",
            "//examples/form:form_ui",
            "//examples/layout:bundled_ui",
            "//examples/layout:layout_ui",
            "//examples/list:list_ui",
            "//examples/media:media_ui",
            "//examples/menu:menu_ui",
            "//examples/navigation:navigation_ui",
            "//examples/notes:notes_ui",
            "//examples/painting:painting_ui",
            "//examples/selection:selection_ui",
            "//examples/slots:slots_ui",
            "//examples/split:split_ui",
            "//examples/stepper:stepper_ui",
            "//examples/table:records_ui",
            "//examples/table:table_ui",
            "//examples/tooltip:tooltip_ui",
            "//examples/tray:tray_ui",
            "//examples/tree:tree_ui",
            "//examples/video:live_ui",
            "//examples/video:video_ui",
        ],
    )

    rust_binary(
        name = "unplanned_probe_codegen",
        testonly = True,
        srcs = ["ui/interaction/unplanned_probe.rs"],
        edition = "2024",
        deps = ["//crates/xrack-compiler:xrack_compiler"],
    )

    native.genrule(
        name = "unplanned_probe_source",
        testonly = True,
        srcs = ["support/table_workload.xr"],
        outs = ["unplanned_probe_ui.rs"],
        cmd = '"$(execpath :unplanned_probe_codegen)" "$<" > "$@"',
        tools = [":unplanned_probe_codegen"],
    )

    rust_library(
        name = "unplanned_probe_ui",
        testonly = True,
        srcs = ["unplanned_probe_ui.rs"],
        edition = "2024",
        tags = ["no-clippy"],
        deps = ["//crates/xrack-runtime:xrack_runtime"],
    )

    rust_test(
        name = "ui_scenario_test",
        size = "small",
        srcs = [
            "ui/interaction/ui_scenario_test.rs",
        ],
        compile_data = ["support/table_workload.xr"],
        crate_root = "ui/interaction/ui_scenario_test.rs",
        edition = "2024",
        deps = [
            ":table_workload",
            ":table_workload_probes",
            ":table_workload_ui",
            ":unplanned_probe_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )
