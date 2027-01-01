use crate::*;

#[test]
fn scroll_controls_require_a_local_viewport_reference() {
    let source = r#"
        component App inherits Window {
            canvas := ScrollView { content-height <- 400px; }
            panel := Rectangle {}
            ScrollBar { target <- canvas; orientation <- vertical; policy <- always-on; }
            ScrollIndicator { target <- canvas; }
        }
    "#;
    let compiled = compile(source, "scroll-controls.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.scroll_target\"").count(), 2);
    assert!(compiled.rust.to_string().contains("scroll_target"));
    for (replacement, expected) in [
        ("target: panel;", "target requires the id of a viewport"),
        ("target <-> canvas;", "target requires the id of a viewport"),
        (
            "target: canvas; position: 0.5;",
            "attached scroll controls derive their range from the viewport",
        ),
    ] {
        let invalid = source.replacen("target <- canvas;", replacement, 1);
        let error = compile(&invalid, "scroll-controls.xr")
            .err()
            .expect("invalid scroll control compiled");
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn flickable_bounds_modes_lower_as_typed_options_and_effects() {
    let source = r#"component App inherits Window {
        out property <length> overshoot <- canvas.horizontal-overshoot;
        out property <bool> returning <- canvas.rebounding;
        callback reset();
        reset() => { canvas.return-to-bounds(); }
        canvas := Flickable {
            bounds-behavior <- FlickBoundsBehavior.drag-and-overshoot-bounds;
            bounds-movement <- FlickBoundsMovement.stop-at-bounds;
            rebound-duration <- 210;
        }
    }"#;
    let compiled = compile(source, "elastic-bounds.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.flickboundsbehavior"));
    assert!(compiled.mlir.contains("!xr.flickboundsmovement"));
    assert!(compiled.mlir.contains("\"xr.return_to_bounds\""));
    for (from, to, expected) in [
        (
            "rebound-duration <- 210",
            "rebound-duration: 210px",
            "type mismatch",
        ),
        (
            "rebound-duration <- 210",
            "horizontal-overshoot: 5px",
            "read-only",
        ),
        (
            "canvas.return-to-bounds()",
            "canvas.return-to-bounds(2)",
            "takes no arguments",
        ),
    ] {
        let error = compile(&source.replace(from, to), "elastic-bounds.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn flickable_lowers_motion_metrics_and_scoped_inertia_cancellation() {
    let source = r#"component App inherits Window {
        out property <bool> active <- canvas.moving;
        out property <length> position <- canvas.content-x;
        callback stop();
        stop() => { canvas.cancel-flick(); }
        canvas := Flickable {
            clip <- false;
            interactive <- true;
            flick-direction <- FlickDirection.horizontal;
            content-width <- 200%;
            flicked() => { }
            Rectangle { width <- 100%; height <- 40px; }
        }
        ScrollBar { target <- canvas; orientation <- horizontal; }
    }"#;
    let compiled = compile(source, "flickable.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.flick_motion_read\""));
    assert!(compiled.mlir.contains("\"xr.cancel_flick\""));
    assert!(compiled.rust.to_string().contains("for_flickable"));
    for (from, to, expected) in [
        (
            "flick-direction <- FlickDirection.horizontal",
            "flick-direction: true",
            "type mismatch",
        ),
        ("interactive <- true", "moving: true", "read-only"),
        (
            "canvas.cancel-flick()",
            "canvas.cancel-flick(1)",
            "takes no arguments",
        ),
        (
            "canvas.cancel-flick()",
            "canvas.position-view-at-index(1, beginning)",
            "requires a list",
        ),
    ] {
        let error = compile(&source.replace(from, to), "flickable.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "flickable.xr");
    let invalid = raw.replace(
        "owner = \"canvas\", value = \"moving\"",
        "owner = \"canvas\", value = \"enabled\"",
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("motion property on Flickable")
    );
}

#[test]
fn scroll_snap_modes_are_typed_on_both_scroll_bar_modes() {
    let source = r#"
        component App inherits Window {
            in property <ScrollSnapMode> mode: ScrollSnapMode.on-release;
            view := ScrollView { content-height <- 400px; }
            ScrollBar { target <- view; snap-mode <- root.mode; step-size <- 0.3; }
            ScrollBar { size <- 0.25; snap-mode <- always; step-size <- 0.25; }
        }
    "#;
    let output = compile(source, "scroll-snap.xr").unwrap();
    assert!(output.mlir.contains("!xr.scrollsnapmode"));
    assert!(
        output
            .rust
            .to_string()
            .contains("ScrollSnapMode :: OnRelease")
    );
    for (from, to, expected) in [
        ("snap-mode <- always", "snap-mode: 1", "type mismatch"),
        (
            "ScrollBar { size <- 0.25",
            "ScrollIndicator { size: 0.25",
            "snap-mode",
        ),
    ] {
        let error = compile(&source.replace(from, to), "scroll-snap.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "scroll-snap.xr");
    let invalid = raw.replace("value = \"on-release\"", "value = \"unrecognized\"");
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("literal spelling")
    );
}

#[test]
fn attached_scroll_metrics_are_read_only_and_follow_layout_phases() {
    let source = r#"
        component App inherits Window {
            out property <float> extent <- bar.size;
            canvas := ScrollView { content-height <- 400px; }
            bar := ScrollBar { target <- canvas; }
            ScrollIndicator { position <- bar.position; size <- bar.size; }
            open := Button {
                details := PopupWindow { width <- bar.size * 100px; height <- 40px; }
            }
        }
    "#;
    let compiled = compile(source, "attached-ranges.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.scroll_control_read\""));
    assert!(compiled.rust.to_string().contains("scroll_size"));
    for (from, to, expected) in [
        (
            "content-height <- 400px",
            "content-height: root.extent * 400px",
            "layout feedback",
        ),
        (
            "bar := ScrollBar { target <- canvas; }",
            "bar := ScrollBar { target: canvas; orientation: bar.position > 0.5 ? Orientation.horizontal : Orientation.vertical; }",
            "cyclic property binding",
        ),
        (
            "details := PopupWindow",
            "details := Rectangle",
            "layout feedback",
        ),
        (
            "open := Button {",
            "open := Button { clicked() => { bar.position = 0.5; }",
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(from, to), "attached-ranges.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "attached-ranges.xr");
    let feedback = raw.replace(
        "kind = #xr.item_kind<PopupWindow>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert_ne!(raw, feedback);
    assert!(
        mlir::process(&feedback)
            .unwrap_err()
            .contains("layout feedback")
    );
}

#[test]
fn standalone_scroll_controls_support_observable_normalized_ranges() {
    let source = r#"
        component App inherits Window {
            in-out property <float> offset: 0;
            out property <float> position <- bar.position;
            bar := ScrollBar { position <-> root.offset; size <- 0.25; }
            indicator := ScrollIndicator { position <- bar.position; size <- bar.size; }
        }
    "#;
    let compiled = compile(source, "standalone-scroll.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.scroll_control_read\""));
    assert!(compiled.mlir.contains("\"xr.control_link\""));
    assert!(compiled.rust.to_string().contains("ScrollBarRange"));
    compile(
        "component CustomBar inherits ScrollBar { out property <float> effective <- self.position; size <- 0.25; }",
        "custom-scroll-bar.xr",
    )
    .unwrap();
    for (from, to, expected) in [
        (
            "size <- 0.25",
            "size: root.position",
            "cyclic property binding",
        ),
        (
            "position <- bar.position; size <- bar.size;",
            "position <-> root.offset;",
            "two-way binding requires an editable control property",
        ),
    ] {
        let error = compile(&source.replace(from, to), "standalone-scroll.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn scrolled_is_a_zero_argument_viewport_event_in_source_and_mlir() {
    let source = r#"export component Demo inherits ScrollView {
        out property <length> last: 0px;
        scrolled() => { root.last = self.content-y; }
    }"#;
    let compiled = compile(source, "scrolled.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"scrolled\""));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("ViewportHandle :: with_scroll_notifications")
    );
    let wrong_arity = source.replace("scrolled()", "scrolled(offset)");
    assert!(
        compile(&wrong_arity, "scrolled.xr")
            .err()
            .unwrap()
            .contains("takes no parameters")
    );
    let source = "component Demo inherits Window { view := ScrollView { scrolled() => {} } }";
    let invalid = source.replace("ScrollView", "Rectangle");
    assert!(
        compile(&invalid, "scrolled.xr")
            .err()
            .unwrap()
            .contains("unknown event")
    );
    let invalid = lower(source, "scrolled.xr").replace(
        "kind = #xr.item_kind<ScrollView>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires scrolled() on a scrollable element")
    );
}

#[test]
fn scroll_bar_policy_is_typed_and_requires_a_supported_axis() {
    let source = r#"
        export component App inherits Window {
            in-out property <ScrollBarPolicy> policy: ScrollBarPolicy.always-on;
            ScrollView {
                vertical-scroll-bar-policy <- root.policy;
                horizontal-scroll-bar-policy <- as-needed;
                content-width <- 150%;
                content-height <- 500px;
                Rectangle { height <- 500px; }
            }
        }
    "#;
    let raw = lower(source, "scroll-bar.xr");
    assert!(
        mlir::process(&raw)
            .unwrap()
            .to_mlir()
            .contains("!xr.scrollbarpolicy")
    );
    assert!(compile(source, "scroll-bar.xr").is_ok());
    let invalid_axis = raw.replace(
        "kind = #xr.item_kind<ScrollView>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid_axis)
            .unwrap_err()
            .contains("on a scrollable axis")
    );
    let invalid_policy = raw.replace("value = \"always-on\"", "value = \"temporary\"");
    assert_ne!(invalid_policy, raw);
    assert!(mlir::process(&invalid_policy).is_err());
    let invalid_extent = source.replace("content-height <- 500px", "content-height: true");
    assert!(
        compile(&invalid_extent, "scroll-bar.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn scroll_visual_metrics_are_read_only_layout_outputs() {
    let source = r#"
        export component App inherits Window {
            out property <float> start <- bar.visual-position;
            out property <float> extent <- bar.visual-size;
            bar := ScrollBar { width <- 120px; minimum-size <- 0.2; }
        }
    "#;
    let compiled = compile(source, "thumb-geometry.xr").unwrap();
    assert_eq!(
        compiled.mlir.matches("\"xr.scroll_control_read\"").count(),
        2
    );
    for (field, expected) in [
        ("visual-size: 0.2", "read-only"),
        ("height: root.extent * 50px", "layout feedback"),
        ("minimum-size: root.extent", "cyclic property binding"),
    ] {
        let invalid = source.replace("minimum-size <- 0.2", field);
        let error = compile(&invalid, "thumb-geometry.xr").err().unwrap();
        assert!(error.contains(expected), "{field}: {error}");
    }
}

#[test]
fn scroll_artwork_requires_static_unique_parts_owned_by_scroll_controls() {
    let source = r#"
        export component App inherits Window {
            ScrollBar {
                minimum-size <- 0.2;
                ScrollTrack { background <- #203040; }
                ScrollThumb { Rectangle { width <- 50%; background <- #506070; } }
            }
            ScrollIndicator { ScrollThumb { background <- #708090; } }
        }
    "#;
    let valid = compile(source, "scroll-artwork.xr").unwrap();
    assert!(valid.mlir.contains("kind = #xr.item_kind<ScrollTrack>"));
    assert!(valid.mlir.contains("kind = #xr.item_kind<ScrollThumb>"));
    for (from, to, expected) in [
        ("ScrollBar {", "Rectangle {", "static child of ScrollBar"),
        ("ScrollTrack {", "if true : ScrollTrack {", "static child"),
        (
            "ScrollTrack {",
            "ScrollTrack {} ScrollTrack {",
            "at most one ScrollTrack",
        ),
        (
            "ScrollTrack {",
            "ScrollTrack { width: 10px;",
            "unknown property",
        ),
        (
            "ScrollTrack {",
            "Label {",
            "only accepts ScrollTrack and ScrollThumb",
        ),
    ] {
        let invalid = source.replacen(from, to, 1);
        let error = compile(&invalid, "scroll-artwork.xr").err().unwrap();
        assert!(error.contains(expected), "{from} -> {to}: {error}");
    }
}

#[test]
fn scroll_activity_is_typed_read_only_and_cannot_feed_layout() {
    let source = r#"
        export component App inherits Window {
            out property <bool> moving <- bar.active;
            out property <bool> down <- bar.pressed;
            out property <bool> over <- bar.hovered;
            out property <bool> indicator-live <- indicator.active;
            bar := ScrollBar { width <- 120px; height <- 12px; }
            indicator := ScrollIndicator {}
        }
    "#;
    let compiled = compile(source, "scroll-activity.xr").unwrap();
    assert_eq!(
        compiled.mlir.matches("\"xr.scroll_control_read\"").count(),
        4
    );
    for (from, to, expected) in [
        ("height <- 12px;", "active: true;", "read-only"),
        (
            "height <- 12px;",
            "visible: root.moving;",
            "layout feedback",
        ),
        (
            "height <- 12px;",
            "policy: root.moving ? always-on : always-off;",
            "cyclic property binding",
        ),
        ("indicator.active", "indicator.pressed", "pressed"),
    ] {
        let bad = source.replace(from, to);
        let error = compile(&bad, "scroll-activity.xr").err().unwrap();
        assert!(error.contains(expected), "{to}: {error}");
    }
}

#[test]
fn scroll_view_gutters_have_typed_read_only_geometry_and_reject_feedback() {
    let source = r#"
        export component App inherits Window {
            out property <length> bar-width <- view.effective-scroll-bar-width;
            out property <length> bar-height <- view.effective-scroll-bar-height;
            view := ScrollView { reserve-scroll-bar-space <- true; width <- 180px; }
        }
    "#;
    let valid = compile(source, "scroll-gutters.xr").unwrap();
    assert_eq!(valid.mlir.matches("\"xr.viewport_read\"").count(), 2);
    for (from, to, diagnostic) in [
        (
            "reserve-scroll-bar-space <- true",
            "reserve-scroll-bar-space: 10px",
            "expected bool",
        ),
        (
            "width <- 180px",
            "effective-scroll-bar-width: 8px",
            "read-only",
        ),
        (
            "width <- 180px",
            "height: root.bar-width",
            "layout feedback",
        ),
        (
            "reserve-scroll-bar-space <- true",
            "reserve-scroll-bar-space: root.bar-height > 0px",
            "layout feedback",
        ),
    ] {
        let bad = source.replace(from, to);
        let error = compile(&bad, "scroll-gutters.xr").err().unwrap();
        assert!(error.contains(diagnostic), "{to}: {error}");
    }
}

#[test]
fn viewport_flags_are_typed_and_only_affect_paint() {
    let source = r#"
        export component App inherits Window {
            in-out property <bool> inspect: true;
            SceneView3D {
                depth-test <- root.inspect;
                depth-prepass <- root.inspect;
                debug-wireframe <- root.inspect;
                shadow-debug-cascades <- root.inspect;
                shadow-freeze-camera <- root.inspect;
            }
        }
    "#;
    let raw = lower(source, "shadow-debug.xr");
    let optimized = mlir::process(&raw)
        .expect("verify shadow debug flags")
        .to_mlir();
    for name in [
        "depth-test",
        "depth-prepass",
        "debug-wireframe",
        "shadow-debug-cascades",
        "shadow-freeze-camera",
    ] {
        assert!(
            optimized
                .lines()
                .any(|line| line.contains(name) && line.contains("xr.update_effect = \"paint\""))
        );
        let invalid =
            format!("export component App inherits Window {{ SceneView3D {{ {name} <- 1; }} }}");
        assert!(compile(&invalid, "shadow-debug.xr").is_err());
        let bad = lower(&invalid.replace(name, "shadow-map-size"), "shadow-debug.xr")
            .replace("shadow-map-size", name);
        assert!(mlir::process(&bad).is_err());
    }
}

#[test]
fn viewport_oit_method_is_typed_and_only_affects_paint() {
    let input = r#"
        export component App inherits Window {
            in-out property <string> method: "linked-list";
            SceneView3D { oit-method <- root.method; }
        }
    "#;
    let mlir = mlir::process(&lower(input, "oit-method.xr"))
        .expect("verify OIT method")
        .to_mlir();
    assert!(
        mlir.lines().any(
            |line| line.contains("oit-method") && line.contains("xr.update_effect = \"paint\"")
        )
    );
    let invalid = input.replace("<string> method: \"linked-list\"", "<float> method: 1.0");
    assert!(compile(&invalid, "oit-method.xr").is_err());
    let raw = lower(
        &invalid.replace("oit-method", "camera-yaw"),
        "oit-method.xr",
    )
    .replace("camera-yaw", "oit-method");
    assert!(mlir::process(&raw).is_err());
}

#[test]
fn viewport_bake_quality_is_typed_in_source_and_mlir() {
    let raw = lower(
        "export component App inherits Window { SceneView3D { shadows <- true; } }",
        "bake-quality.xr",
    );
    for property in ["bake-denoise-passes", "bake-indirect-factor"] {
        let invalid = format!(
            "export component App inherits Window {{ SceneView3D {{ {property} <- true; }} }}"
        );
        assert!(
            compile(&invalid, "bake-quality.xr").is_err(),
            "{property} accepts only its numeric type"
        );
        let diagnostic =
            mlir::process(&raw.replace("shadows", property)).expect_err("bake quality MLIR type");
        assert!(
            diagnostic.contains("SceneView3D property type"),
            "{diagnostic}"
        );
    }
}
