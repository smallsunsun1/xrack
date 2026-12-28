"""Media targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_test")

def media_targets():
    rust_test(
        name = "media_player_test",
        size = "small",
        srcs = ["media/media_player_test.rs"],
        compile_data = [
            "//crates/xrack-media:hls_test_fixtures",
            "//crates/xrack-media:tests/sync.mp4",
            "//examples/sound_effect:sound_effect.xr",
            "//examples/video:video.xr",
        ],
        crate_features = select({
            "//crates/xrack-media:enabled_config": ["media_backend"],
            "//conditions:default": [],
        }),
        data = [
            "//examples/sound_effect:click.wav",
            "//examples/sound_effect:sound_effect.xr",
            "//examples/video:live.xr",
            "//examples/video:video.xr",
        ],
        edition = "2024",
        env = {"XRACK_MEDIA_TEST_AUDIO": "1"},
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//examples/video:video_ui",
        ] + select({
            "//crates/xrack-media:enabled_config": [
                "//crates/xrack-media:xrack_media",
                "//examples/sound_effect:sound_ui",
                "//examples/video:live_ui",
                "@crates//:tempfile",
            ],
            "//conditions:default": [],
        }),
    )

    rust_test(
        name = "sound_effect_test",
        size = "small",
        srcs = ["media/sound_effect_test.rs"],
        data = [
            "//examples/sound_effect:click.wav",
            "//examples/sound_effect:sound_effect.xr",
        ],
        edition = "2024",
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//examples/sound_effect:sound_ui",
        ],
    )
