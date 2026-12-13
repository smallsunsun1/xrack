use super::*;

#[test]
fn surface_anchor_editor_completes_the_type_queries_and_fields() {
    for (source, expected) in [
        (
            "component App inherits Window { property <surfacean|> anchor; }",
            "surfaceanchor3d",
        ),
        (
            "component App inherits SceneView3D { out property <surfaceanchor3d> anchor <- self.surface-an|; }",
            "surface-anchor",
        ),
        (
            "component App inherits Window { in property <surfaceanchor3d> anchor; out property <point3d> tracked <- anchor.posi|; }",
            "position",
        ),
        (
            "component App inherits Window { out property <surfaceanchor3d> anchor <- Scene3D.resolve-surface-an|; }",
            "resolve-surface-anchor",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = r#"
        export component App inherits Window {
            in-out property <surfaceanchor3d> anchor;
            out property <surfaceanchor3d> tracked <- view.resolve-surface-anchor(root.anchor);
            out property <bool> available <- root.tracked.valid;
            view := SceneView3D {}
            button := Button { clicked => { root.anchor = view.surface-anchor(Point2D.new(4px, 3px)); } }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().all(Vec::is_empty), "{diagnostics:?}");
}

#[test]
fn scene_measure_editor_supports_aliased_imports_and_distance_readouts() {
    const MODULE: &str = include_str!("../../../xrack/ui/measure3d.xr");
    let uri = fixture_uri("measurement.xr");
    let module = fixture_uri("measure3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { SceneMeasure3D as Ruler } from \"measure3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Ruler { hit-a| } }",
            "hit-at",
        ),
        (
            "component App inherits Window { Ruler { anchor-a| } }",
            "anchor-at",
        ),
        (
            "component App inherits Window { Ruler { source-m| } }",
            "source-model",
        ),
        (
            "component App inherits Window { Ruler { follow-s| } }",
            "follow-surfaces",
        ),
        (
            "component App inherits Window { ruler := Ruler {} out property <bool> available <- ruler.distance-v|; }",
            "distance-valid",
        ),
        (
            "component App inherits Window { ruler := Ruler {} out property <float> length <- ruler.total-dis|; }",
            "total-distance",
        ),
        (
            "component App inherits Window { ruler := Ruler {} out property <float> angle <- ruler.last-an|; }",
            "last-angle",
        ),
        (
            "component App inherits Window { ruler := Ruler {} btn := Button { clicked => { ruler.add-p| } } }",
            "add-point",
        ),
        (
            "component App inherits Window { ruler := Ruler {} btn := Button { clicked => { ruler.add-a| } } }",
            "add-anchor",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Ru|ler {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component SceneMeasure3D", "component |SceneMeasure3D"),
            "SceneMeasure3D"
        ),
    );
    let source = format!(
        "{import}component App inherits Window {{
        private property <scenemodel3d> world;
        view := SceneView3D {{ model <- Scene3D.combine(root.world, ruler.scene-model); }}
        ruler := Ruler {{
            follow-surfaces: true;
            source-model <- root.world;
            hit-at(point) => {{ view.hit(point) }}
            anchor-at(point) => {{ view.surface-anchor(point) }}
        }}
        out property <float> distance <- ruler.total-distance;
        out property <float> angle <- ruler.last-angle;
        out property <bool> available <- ruler.last-point-valid;
        start := Button {{ clicked => {{ ruler.add-point(Point3D.new(1, 2, 3)); }} }}
    }}"
    );
    let diagnostics = analysis::analyze(&uri, &source, Some(&workspace)).diagnostics;
    assert!(diagnostics.values().all(Vec::is_empty), "{diagnostics:?}");
    let builtin = complete_at(
        "component App inherits Window { SceneView3D { model <- Scene3D.measure-p|; } }",
    );
    assert!(
        builtin.iter().any(|item| item["label"] == "measure-path"),
        "{builtin:?}"
    );
    let builtin = complete_at(
        "component App inherits Window { out property <float> angle <- Vector3D.angle-b|; }",
    );
    assert!(
        builtin.iter().any(|item| item["label"] == "angle-between"),
        "{builtin:?}"
    );
}

#[test]
fn scene_minimap_editor_supports_aliased_imports_and_orthographic_view_settings() {
    const MODULE: &str = include_str!("../../../xrack/ui/minimap3d.xr");
    let uri = fixture_uri("console.xr");
    let module = fixture_uri("minimap3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { SceneMinimap3D as SiteMap } from \"minimap3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { SiteMap { layer-ma| } }",
            "layer-mask",
        ),
        (
            "component App inherits Window { SiteMap { map-cl| } }",
            "map-clicked",
        ),
        (
            "component App inherits Window { map := SiteMap {} out property <point3d> at <- map.ground-a|; }",
            "ground-at",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Site|Map {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component SceneMinimap3D", "component |SceneMinimap3D"),
            "SceneMinimap3D"
        )
    );
    let settings = complete_at("component App inherits Window { SceneView3D { camera-ortho| } }");
    for expected in ["camera-orthographic-height", "camera-orthographic-zoom"] {
        assert!(
            settings.iter().any(|item| item["label"] == expected),
            "{settings:?}"
        );
    }
    let source = format!(
        "{import}component App inherits Window {{ map := SiteMap {{ heading: 42; map-clicked(position, hit) => {{}} }} }}"
    );
    assert!(
        analysis::analyze(&uri, &source, Some(&workspace))
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );
}

#[test]
fn plane_drag_editor_completes_aliased_components_and_vector_operations() {
    const MODULE: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("drag_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { PlaneDrag3D as GroundDrag } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { GroundDrag { grid-st| } }",
            "grid-step",
        ),
        (
            "component App inherits Window { GroundDrag { ray-a| } }",
            "ray-at",
        ),
        (
            "component App inherits Window { GroundDrag { drag-ca| } }",
            "drag-canceled",
        ),
        (
            "component App inherits Window { drag := GroundDrag {} out property <point3d> at <- drag.pos|; }",
            "position",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Ground|Drag {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component PlaneDrag3D", "component |PlaneDrag3D"),
            "PlaneDrag3D"
        )
    );
    for name in ["dot", "cross", "normalized"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ property <vector3d> axis: Vector3D.{}|",
            &name[..2]
        ));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn axis_drag_completes_inherited_properties_and_callbacks_after_an_aliased_import() {
    const MODULE: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("axis_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { AxisDrag3D as RailDrag } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { RailDrag { max-of| } }",
            "max-offset",
        ),
        (
            "component App inherits Window { RailDrag { drag-end| } }",
            "drag-ended",
        ),
        (
            "component App inherits Window { drag := RailDrag {} out property <bool> moving <- drag.drag|; }",
            "dragging",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Rai|lDrag {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component AxisDrag3D", "component |AxisDrag3D"),
            "AxisDrag3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            view := SceneView3D {{}}
            RailDrag {{
                axis: Vector3D.new(1, 1, 0);
                min-offset: -0.5;
                max-offset: 2;
                ray-at(point) => {{ view.input-ray(point) }}
                drag-ended(position) => {{}}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn rotation_drag_editor_resolves_the_orientation_and_degree_interface() {
    const MODULE: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("rotation_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { RotationDrag3D as Rotor } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Rotor { angular-st| } }",
            "angular-step",
        ),
        (
            "component App inherits Window { Rotor { drag-end| } }",
            "drag-ended",
        ),
        (
            "component App inherits Window { spin := Rotor {} out property <quaternion3d> rot <- spin.orie|; }",
            "orientation",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }

    let source = format!("{import}component App inherits Window {{ Ro|tor {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component RotationDrag3D", "component |RotationDrag3D"),
            "RotationDrag3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            view := SceneView3D {{}}
            in-out property <quaternion3d> saved: Quaternion3D.identity();
            Rotor {{
                target-orientation <- root.saved;
                angular-step: 15;
                ray-at(point) => {{ view.input-ray(point) }}
                drag-ended(orientation, degrees) => {{ root.saved = orientation; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn scale_drag_editor_completes_the_scale_and_imported_mode_enum() {
    const MODULE: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("scale_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { ScaleDrag3D as Stretch, ScaleDragMode3D } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Stretch { factor-st| } }",
            "factor-step",
        ),
        (
            "component App inherits Window { Stretch { mode: ScaleDragMode3D::|; } }",
            "Uniform",
        ),
        (
            "component App inherits Window { Stretch { mode: ScaleDragMode3D::|; } }",
            "X",
        ),
        (
            "component App inherits Window { grip := Stretch {} out property <vector3d> size <- grip.scale-v|; }",
            "scale-value",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Stre|tch {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component ScaleDrag3D", "component |ScaleDrag3D"),
            "ScaleDrag3D"
        )
    );

    let complete = format!(
        "{import}component App inherits Window {{
            view := SceneView3D {{}}
            in-out property <vector3d> saved: Vector3D.new(1, 1, 1);
            Stretch {{
                mode: ScaleDragMode3D::Y;
                target-scale <- root.saved;
                factor-step: 0.25;
                ray-at(point) => {{ view.input-ray(point) }}
                drag-ended(scale, factor) => {{ root.saved = scale; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn touch_area_hit_test_completes_with_its_point2d_and_bool_result() {
    let items = complete_at("component App inherits Window { area := TouchArea { hit-te| } }");
    assert!(items.iter().any(|item| item["label"] == "hit-test"));
    let items = complete_at(
        "component App inherits Window { area := TouchArea { hit-test(point) => { point.| < 20px } } }",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "x" && item["detail"] == "length")
    );
    let uri = fixture_uri("hit_test.xr");
    let source = "component App inherits Window { area := TouchArea { hit-test(point) => { point.x < 20px } } }";
    assert!(analysis::analyze(&uri, source, None).diagnostics.is_empty());
    let bad = source.replace("point.x < 20px", "point.x");
    assert!(!analysis::analyze(&uri, &bad, None).diagnostics.is_empty());
}

#[test]
fn transform_gizmo_editor_resolves_nested_sdk_imports_and_pose_fields() {
    const GIZMO: &str = include_str!("../../../xrack/ui/transform_gizmo3d.xr");
    const DRAG: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("gizmo_app.xr");
    let module = fixture_uri("transform_gizmo3d.xr");
    let drag = fixture_uri("drag3d.xr");
    let workspace = completion::Workspace::new(
        &uri,
        [(module.as_str(), GIZMO), (drag.as_str(), DRAG)].into_iter(),
    )
    .unwrap();
    let import = "import { TransformGizmo3D as Handles, TransformGizmoMode3D, GizmoPose3D } from \"transform_gizmo3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Handles { angular-st| } }",
            "angular-step",
        ),
        (
            "component App inherits Window { Handles { screen-si| } }",
            "screen-size",
        ),
        (
            "component App inherits Window { Handles { plane-ha| } }",
            "plane-handles",
        ),
        (
            "component App inherits Window { Handles { units-per| } }",
            "units-per-pixel",
        ),
        (
            "component App inherits Window { Handles { mode: TransformGizmoMode3D::|; } }",
            "Rotate",
        ),
        (
            "component App inherits Window { Handles { hit-a| } }",
            "hit-at",
        ),
        (
            "component App inherits Window { tool := Handles {} out property <point3d> p <- tool.pose.pos|; }",
            "position",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{}{before}{after}", import.replace(", GizmoPose3D", "")),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Han|dles {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &GIZMO.replace("component TransformGizmo3D", "component |TransformGizmo3D"),
            "TransformGizmo3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            in-out property <GizmoPose3D> saved;
            view := SceneView3D {{ model <- tool.scene; }}
            tool := Handles {{
                mode: TransformGizmoMode3D::Translate;
                plane-handles: true;
                target <- root.saved;
                screen-size: 64px;
                units-per-pixel <- view.input-world-units-per-pixel(tool.pose.position);
                ray-at(point) => {{ view.input-ray(point) }}
                hit-at(point) => {{ view.hit(point) }}
                drag-ended(pose) => {{ root.saved = pose; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn scene_selection_editor_completes_operations_stable_references_and_handlers() {
    const MODULE: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("selection_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import =
        "import { SceneSelection3D as Selector, SelectionOperation3D } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Selector { operation: SelectionOperation3D::|; } }",
            "Toggle",
        ),
        (
            "component App inherits Window { Selector { selection-com| } }",
            "selection-committed",
        ),
        (
            "component App inherits Window { select := Selector {} out property <[string]> current <- select.preview-se|; }",
            "preview-selection",
        ),
        (
            "component App inherits Window { SceneView3D { selected-n| } }",
            "selected-nodes",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Sel|ector {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component SceneSelection3D", "component |SceneSelection3D"),
            "SceneSelection3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            in-out property <[string]> chosen: [];
            view := SceneView3D {{ selected-nodes <- select.preview-selection; }}
            select := Selector {{
                selection <- root.chosen;
                operation: SelectionOperation3D::Add;
                pick-at(point) => {{ view.pick-node(point) }}
                pick-in(start, end) => {{ view.pick-nodes-in-rect(start, end) }}
                selection-committed(nodes) => {{ root.chosen = nodes; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn group_transform_gizmo_completes_pose_lists_and_commit_handler() {
    const GIZMO: &str = include_str!("../../../xrack/ui/transform_gizmo3d.xr");
    const DRAG: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("group_app.xr");
    let module = fixture_uri("transform_gizmo3d.xr");
    let drag = fixture_uri("drag3d.xr");
    let workspace = completion::Workspace::new(
        &uri,
        [(module.as_str(), GIZMO), (drag.as_str(), DRAG)].into_iter(),
    )
    .unwrap();
    let import = "import { GroupTransformGizmo3D as Group, GizmoGroupMember3D } from \"transform_gizmo3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Group { memb| } }",
            "members",
        ),
        (
            "component App inherits Window { Group { plane-ha| } }",
            "plane-handles",
        ),
        (
            "component App inherits Window { Group { drag-end| } }",
            "drag-ended",
        ),
        (
            "component App inherits Window { tool := Group {} out property <point3d> p <- tool.preview-piv|; }",
            "preview-pivot",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Gro|up {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &GIZMO.replace(
                "component GroupTransformGizmo3D",
                "component |GroupTransformGizmo3D"
            ),
            "GroupTransformGizmo3D",
        ),
    );
    let complete = format!(
        "{import}component App inherits Window {{
            in-out property <[GizmoGroupMember3D]> saved: [];
            view := SceneView3D {{ model <- tool.scene; }}
            tool := Group {{
                members <- root.saved;
                ray-at(point) => {{ view.input-ray(point) }}
                hit-at(point) => {{ view.hit(point) }}
                drag-ended(members, pivot, orientation) => {{ root.saved = members; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn transform_history_editor_completes_commands_and_replay_state() {
    const GIZMO: &str = include_str!("../../../xrack/ui/transform_gizmo3d.xr");
    const DRAG: &str = include_str!("../../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("history_app.xr");
    let module = fixture_uri("transform_gizmo3d.xr");
    let drag = fixture_uri("drag3d.xr");
    let workspace = completion::Workspace::new(
        &uri,
        [(module.as_str(), GIZMO), (drag.as_str(), DRAG)].into_iter(),
    )
    .unwrap();
    let import = "import { TransformHistory3D as History } from \"transform_gizmo3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { history := History {} mounted => { history.record-ed| } }",
            "record-edit",
        ),
        (
            "component App inherits Window { history := History {} out property <bool> ready <- history.can-re|; }",
            "can-redo",
        ),
        (
            "component App inherits Window { History { apply(state) => { state.piv| } } }",
            "pivot",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let candidates = complete_in(
        &format!("{import}component App inherits Window {{ History {{ record-ed| }} }}"),
        Some(&workspace),
    );
    assert!(!candidates.iter().any(|item| item["label"] == "record-edit"));
    let method = format!(
        "{import}component App inherits Window {{ history := History {{}} mounted => {{ history.reco|rd-edit(); }} }}"
    );
    assert_eq!(
        request_at("textDocument/definition", &uri, &method, Some(&workspace)),
        location_at(
            &module,
            &GIZMO.replace("function record-edit", "function |record-edit"),
            "record-edit"
        ),
    );
    let hover = request_at("textDocument/hover", &uri, &method, Some(&workspace));
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("function record-edit("),
        "{hover}"
    );
    let source = format!("{import}component App inherits Window {{ Hist|ory {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &GIZMO.replace(
                "component TransformHistory3D",
                "component |TransformHistory3D"
            ),
            "TransformHistory3D",
        ),
    );
    let complete = format!(
        "{import}component App inherits Window {{
            history := History {{
                limit: 8;
                apply(state) => {{ Model.count(state.members) > 0 }}
            }}
            undo-button := Button {{ enabled <- history.can-undo; clicked => {{ history.undo(); }} }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn view_cube_editor_completes_orientation_requests_and_orbit_alignment() {
    const CAMERA: &str = include_str!("../../../xrack/ui/camera3d.xr");
    let uri = fixture_uri("view_cube_app.xr");
    let module = fixture_uri("camera3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), CAMERA)].into_iter()).unwrap();
    let import = "import { ViewCube3D as Cube, OrbitCameraController } from \"camera3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Cube { view-req| } }",
            "view-requested",
        ),
        (
            "component App inherits Window { Cube { orie| } }",
            "orientation",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Cube { view-requested(orientation, direction) => { camera.align-| } } }",
            "align-view",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Cube { view-requested(orientation, direction) => { camera.animate-| } } }",
            "animate-view",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Button { clicked => { camera.frame-b| } } }",
            "frame-bounds",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} out property <bool> moving <- camera.transiti|; }",
            "transitioning",
        ),
        (
            "component App inherits Window { OrbitCameraController { ortho| } }",
            "orthographic",
        ),
        (
            "component App inherits Window { OrbitCameraController { zoom-to-c| } }",
            "zoom-to-cursor",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Button { clicked => { camera.zoom-a| } } }",
            "zoom-at",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Cu|be {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &CAMERA.replace("component ViewCube3D", "component |ViewCube3D"),
            "ViewCube3D",
        ),
    );
    let complete = format!(
        "{import}component App inherits Window {{
            camera := OrbitCameraController {{ orthographic: true; zoom-to-cursor: true; }}
            Cube {{
                orientation <- camera.camera-orientation;
                view-requested(orientation, direction) => {{ camera.animate-view(orientation, 0.28); }}
            }}
            zoom-button := Button {{ clicked => {{ camera.zoom-at(Point2D.new(20px, 30px), 0.8); }} }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}
