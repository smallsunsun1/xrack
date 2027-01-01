"""Rendering targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_library", "rust_test")
load("//bazel:xrack.bzl", "xr_ui_library")

def rendering_targets():
    xr_ui_library(
        name = "oracle_ui",
        src = "rendering/oracle/hud.xr",
    )

    rust_library(
        name = "frame_cases",
        testonly = True,
        srcs = ["rendering/oracle/frames.rs"],
        crate_root = "rendering/oracle/frames.rs",
        compile_data = ["rendering/oracle/hud.xr"],
        edition = "2024",
        deps = [
            ":oracle_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    xr_ui_library(
        name = "responsive_layout_ui",
        src = "rendering/oracle/responsive.xr",
    )

    rust_test(
        name = "frame_consistency_test",
        srcs = [
            "rendering/oracle/frame_consistency_test.rs",
            "rendering/oracle/responsive.rs",
        ],
        crate_root = "rendering/oracle/frame_consistency_test.rs",
        compile_data = ["rendering/oracle/responsive.xr"],
        edition = "2024",
        deps = [
            ":frame_cases",
            ":responsive_layout_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-testing:xrack_testing",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
        ],
    )

    oracle_fonts = [
        "//examples/layout:fonts/demo.ttc",
        "//examples/puzzle3d:fonts/xrack-outline-example.ttf",
    ]

    xr_ui_library(
        name = "golden_scenes_ui",
        src = "rendering/oracle/scenes.xr",
        assets = oracle_fonts,
        sources = ["//crates/xrack:ui/canvas.xr"],
    )

    rust_test(
        name = "frame_golden_test",
        srcs = [
            "rendering/oracle/frame_golden_test.rs",
            "rendering/oracle/constraints.rs",
            "rendering/oracle/pixels.rs",
            "rendering/oracle/rich.rs",
        ],
        crate_root = "rendering/oracle/frame_golden_test.rs",
        data = oracle_fonts + [
            "rendering/oracle/scenes.xr",
            "//crates/xrack:ui/canvas.xr",
        ],
        compile_data = ["rendering/oracle/scenes.xr", "rendering/oracle/responsive.xr"] + native.glob(["rendering/oracle/golden/*.png"]),
        edition = "2024",
        tags = ["manual", "requires-gpu"],
        deps = [
            ":frame_cases",
            ":golden_scenes_ui",
            ":responsive_layout_ui",
            ":gpu_readback",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "@crates//:png",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )

    xr_ui_library(
        name = "canvas_clear_ui",
        src = "rendering/canvas/canvas_clear.xr",
        sources = ["//crates/xrack:ui/canvas.xr"],
    )

    rust_test(
        name = "canvas_clear_test",
        size = "medium",
        srcs = ["rendering/canvas/canvas_clear_test.rs"],
        compile_data = [
            "rendering/canvas/canvas_clear.xr",
            "//examples/puzzle3d:fonts/xrack-outline-example.ttf",
        ],
        data = [
            "rendering/canvas/canvas_clear.xr",
            "//crates/xrack:ui/canvas.xr",
        ],
        edition = "2024",
        tags = ["local", "manual", "no-sandbox", "requires-gpu"],
        deps = [
            ":canvas_clear_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "//crates/xrack-runtime:xrack_runtime",
            "@crates//:base64",
            "@crates//:png",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )

    xr_ui_library(
        name = "transform2d_ui",
        visibility = ["//benchmarks:__pkg__"],
        src = "rendering/transforms/transform2d.xr",
    )

    rust_test(
        name = "transform2d_test",
        srcs = ["rendering/transforms/transform2d_test.rs"],
        compile_data = ["rendering/transforms/transform2d.xr"],
        edition = "2024",
        tags = ["local", "manual", "no-sandbox", "requires-gpu"],
        deps = [
            ":transform2d_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "//crates/xrack-runtime:xrack_runtime",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )

    xr_ui_library(
        name = "rectangle_animation_ui",
        src = "rendering/gpu/rectangle_animation.xr",
    )

    xr_ui_library(
        name = "custom_render_ui",
        visibility = ["//benchmarks:__pkg__"],
        src = "rendering/custom/custom_render.xr",
    )

    rust_test(
        name = "custom_render_test",
        srcs = [
            "rendering/custom/custom_render_test.rs",
        ],
        env = {"XRACK_SKIN": "$(rootpath //examples/puzzle3d:models/skinned-panel.glb)"},
        data = [
            "//examples/puzzle3d:models/skinned-panel.glb",
            "//examples/puzzle3d:effects/native_capture_replay.wgsl",
            "scene3d/capture_effect_combine.wgsl",
            "scene3d/capture_effect_swizzle.wgsl",
            "scene3d/capture_feedback.wgsl",
            "scene3d/published_capture_depth.wgsl",
            "scene3d/shared_capture_depth_data.wgsl",
        ],
        compile_data = [
            "rendering/custom/custom_render.xr",
            "scene3d/published_capture.xr",
            "//examples/puzzle3d:capture_model_outline.xr",
            "//examples/puzzle3d:native_capture_replay.xr",
            "//examples/layout:bundled_sources",
            "//examples/media:assets/sprite-atlas.png",
        ],
        edition = "2024",
        tags = ["local", "manual", "no-sandbox", "requires-gpu"],
        deps = [
            ":gpu_readback",
            ":custom_render_ui",
            ":published_capture_ui",
            "//examples/puzzle3d:capture_model_outline_ui",
            "//examples/puzzle3d:native_capture_replay_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-scene-import:xrack_scene_import",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )

    xr_ui_library(
        name = "window_damage_ui",
        visibility = ["//benchmarks:__pkg__"],
        src = "rendering/damage/window_damage.xr",
        sources = ["//crates/xrack:ui/canvas.xr"],
    )

    rust_test(
        name = "window_damage_test",
        size = "small",
        srcs = [
            "rendering/damage/paint_nodes.rs",
            "rendering/damage/parts.rs",
            "rendering/damage/parts_backends.rs",
            "rendering/damage/window_damage_test.rs",
        ],
        crate_root = "rendering/damage/window_damage_test.rs",
        compile_data = ["rendering/damage/window_damage.xr"],
        data = [
            "rendering/damage/window_damage.xr",
            "//crates/xrack:ui/canvas.xr",
        ],
        edition = "2024",
        tags = ["local", "manual", "no-sandbox", "requires-gpu"],
        deps = [
            ":gpu_readback",
            ":paint_fixtures",
            ":window_damage_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )

    rust_test(
        name = "gpu_test",
        size = "small",
        srcs = [
            "rendering/gpu/gpu_control_states.rs",
            "rendering/gpu/gpu_navigation.rs",
            "rendering/gpu/gpu_paint_mesh.rs",
            "rendering/gpu/gpu_test.rs",
            "rendering/gpu/gpu_text_scale.rs",
        ] + native.glob(["rendering/gpu/cases/*.rs"]),
        crate_root = "rendering/gpu/gpu_test.rs",
        crate_features = select({
            "//crates/xrack-media:enabled_config": ["media_backend"],
            "//conditions:default": [],
        }),
        data = [
            "ui/controls/control_states.xr",
            "rendering/gpu/rectangle_animation.xr",
            "//examples/controls:controls.xr",
            "//examples/form:form.xr",
            "//examples/form:widgets.xr",
            "//examples/layout:bundled_sources",
            "//examples/layout:deal_sources",
            "//examples/layout:gesture_sources",
            "//examples/layout:layout.xr",
            "//examples/list:list.xr",
            "//examples/media:media_sources",
            "//examples/menu:menu.xr",
            "//examples/menu:assets/grid.svg",
            "//examples/selection:selection.xr",
            "//examples/slots:slots.xr",
            "//examples/split:split.xr",
            "//examples/table:table.xr",
            "//examples/tree:tree.xr",
        ] + select({
            "//crates/xrack-media:enabled_config": [
                "//examples/sound_effect:click.wav",
                "//examples/sound_effect:sound_effect.xr",
            ],
            "//conditions:default": [],
        }),
        edition = "2024",
        env = {"XRACK_MEDIA_TEST_AUDIO": "1"},
        tags = [
            "local",
            "manual",
            "no-sandbox",
            "requires-gpu",
        ],
        deps = [
            ":control_matrix",
            ":gpu_readback",
            ":paint_fixtures",
            ":control_states_ui",
            ":rectangle_animation_ui",
            "//crates/xrack-assets:xrack_assets",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
            "//examples/async_demo:async_ui",
            "//examples/controls:controls_ui",
            "//examples/counter:counter_ui",
            "//examples/delegates:delegates_ui",
            "//examples/dialog:dialog_ui",
            "//examples/form:form_ui",
            "//examples/layout:bundled_ui",
            "//examples/layout:deal_ui",
            "//examples/layout:gestures_ui",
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
            "//examples/table:records_ui",
            "//examples/table:table_ui",
            "//examples/tooltip:tooltip_ui",
            "//examples/tree:tree_ui",
            "@crates//:pollster",
            "@crates//:wgpu",
        ] + select({
            "//crates/xrack-media:enabled_config": ["//crates/xrack-media:xrack_media"],
            "//conditions:default": [],
        }),
    )

    native.exports_files(["rendering/damage/window_damage.xr", "rendering/transforms/transform2d.xr"], visibility = ["//benchmarks:__pkg__"])
