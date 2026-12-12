use super::*;

#[test]
fn declarative_mesh_loader_completes_fields_and_paths_and_validates_read_only_outputs() {
    let source = "component App inherits Window { asset := MeshLoader3D { ";
    let items = completion::complete(source, 0, source.len(), None);
    for name in [
        "source",
        "active",
        "revision",
        "auto-lod",
        "lightmap-uv",
        "instance-table",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
    }

    let source = "component App inherits Window { importer := MeshLoader3D {} out property <meshasset3d> model: importer.";
    let items = completion::complete(source, 0, source.len(), None);
    for name in ["asset", "scene-model", "bounds", "status", "error"] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
    }
    assert!(items.iter().any(|item| {
        item["label"] == "scene-model"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("scenemodel3d"))
    }));
    let mount = r#"component App inherits Window {
        loader := MeshLoader3D { instance-table <- root.rows; }
        property <instancetable3d> rows;
        SceneView3D { Node3D { scene-model <- loader.scene-model; } }
    }"#;
    assert!(analysis::analyze(URI, mount, None).diagnostics.is_empty());

    let invalid = r#"component App inherits Window {
        importer := MeshLoader3D {}
        button := Button { clicked => { importer.scene-model = importer.scene-model; } }
    }"#;
    let diagnostic = &analysis::analyze(URI, invalid, None).diagnostics[URI][0]["message"];
    assert!(
        diagnostic.as_str().unwrap().contains("read-only"),
        "{diagnostic:?}"
    );
    let invalid = r#"component App inherits Window { Rectangle { nested := MeshLoader3D {} } }"#;
    let diagnostic = &analysis::analyze(URI, invalid, None).diagnostics[URI][0]["message"];
    assert!(
        diagnostic.as_str().unwrap().contains("component root"),
        "{diagnostic:?}"
    );

    let root = workspace_fixture("mesh-loader-source");
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let obj = root.join("mesh.obj");
    std::fs::write(&obj, b"").unwrap();
    let incomplete = r#"component App inherits Window { loader := MeshLoader3D { source: "mes"#;
    let items = completion::complete(incomplete, 0, incomplete.len(), Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "mesh.obj"));
    let complete =
        r#"component App inherits Window { loader := MeshLoader3D { source <- "mesh.obj"; } }"#;
    assert!(
        analysis::analyze(&uri, complete, Some(&workspace))
            .diagnostics
            .is_empty()
    );
    assert_eq!(
        completion::document_links(complete, &workspace)[0]["target"],
        workspace.uri(&obj).unwrap()
    );
}

#[test]
fn mesh_loader_output_hover_reports_the_shared_type() {
    for (ty, output) in [
        ("meshasset3d", "as|set"),
        ("bounds3d", "bou|nds"),
        ("string", "sta|tus"),
        ("string", "er|ror"),
    ] {
        let source = format!(
            "component App inherits Window {{
                loader := MeshLoader3D {{}}
                out property <{ty}> result <- loader.{output};
            }}"
        );
        let hover = request_at("textDocument/hover", URI, &source, None);
        let spelling = output.replace('|', "");
        assert!(
            hover["contents"]["value"]
                .as_str()
                .is_some_and(|text| text.contains(&spelling) && text.contains(ty)),
            "{hover}"
        );
    }
}

#[test]
fn loader3d_accepts_and_completes_a_scene_view_component() {
    let source = r#"
        component Mechanism inherits SceneView3D {
            RigidBody3D { CollisionShape3D {} }
        }
        export component App inherits Window {
            mechanism := Loader3D { Mechanism {} }
            SceneView3D { model <- mechanism.scene-model; }
        }
    "#;
    let report = analysis::analyze(URI, source, None);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);

    let partial = source.replace("Mechanism {}", "Mec|");
    let items = complete_at(&partial);
    assert!(items.iter().any(|item| item["label"] == "Mechanism"));
}

#[test]
fn loader_scene_model_completes_as_a_read_only_scene() {
    let items = complete_at(concat!(
        "component Room inherits Rectangle {} ",
        "component Demo inherits Window { loader := Loader { Room {} } ",
        "SceneView3D { model <- loader.scene-| } }",
    ));
    assert!(
        items.iter().any(|item| item["label"] == "scene-model"),
        "{items:?}"
    );
    let bindings = complete_at("component Demo inherits Window { loader := Loader { scene-| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "scene-model"));
}

#[test]
fn visual_and_spatial_loaders_complete_the_unloaded_handler() {
    for kind in ["Loader", "Loader3D"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ stage := {kind} {{ unlo| }} }}"
        ));
        assert!(
            items.iter().any(|item| item["label"] == "unloaded"),
            "{kind}: {items:?}"
        );
        let items = complete_at(&format!(
            "component App inherits Window {{ stage := {kind} {{ unloaded => {{ }} unlo| }} }}"
        ));
        assert!(
            !items.iter().any(|item| item["label"] == "unloaded"),
            "duplicate {kind} unload"
        );
    }
}

#[test]
fn scene_loader_completes_controls_and_read_only_output() {
    let props = complete_at("component Demo inherits Window { room := Loader3D { sour| } }");
    for name in ["source", "source-url"] {
        assert!(
            props
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "string"),
            "{props:?}"
        );
    }
    let properties = complete_at("component Demo inherits Window { room := Loader3D { | } }");
    for (name, ty) in [
        ("position", "point3d"),
        ("orientation", "quaternion3d"),
        ("scale", "vector3d"),
        ("pivot", "point3d"),
    ] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "missing {name}: {ty} in Loader3D completion"
        );
    }
    assert!(!properties.iter().any(|item| item["label"] == "progress"));
    let progress = complete_at(
        "component Demo inherits Window { room := Loader3D {} out property <float> transferred <- room.prog|; }",
    );
    assert!(
        progress
            .iter()
            .any(|item| item["label"] == "progress" && item["detail"] == "read-only float")
    );
    let loaded = complete_at("component Demo inherits Window { room := Loader3D { loa| } }");
    assert!(
        loaded.iter().any(|item| item["label"] == "loaded"),
        "{loaded:?}"
    );
    let model = complete_at(
        "component Demo inherits Window { room := Loader3D {} SceneView3D { model <- room.scene-|; } }",
    );
    assert!(
        model.iter().any(|item| item["label"] == "scene-model"),
        "{model:?}"
    );
}

#[test]
fn scene_loader_completes_item_and_candidate_types() {
    let methods = complete_at(
        "component Demo inherits Window { room := Loader3D {} out property <bool> loaded <- room.i|; }",
    );
    assert!(
        methods.iter().any(|item| item["label"] == "item"),
        "{methods:?}"
    );
    let items = complete_at(concat!(
        "component Room inherits Rectangle { out property <scenemodel3d> scene; } ",
        "export component Demo inherits Window { stage := Loader3D { room := Room {} } ",
        "out property <RoomHandle> active-room <- stage.item(\"Ro|\"); }",
    ));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "Room" && item["detail"] == "RoomHandle"),
        "{items:?}"
    );
}

#[test]
fn scene_repeater_completes_as_a_read_only_model() {
    let items = complete_at(concat!(
        "component Room inherits Rectangle { out property <scenemodel3d> scene; } ",
        "component Demo inherits Window { rooms := Repeater3D { for i in 3: Room {} } ",
        "SceneView3D { model <- rooms.scene-| } }",
    ));
    assert!(
        items.iter().any(|item| item["label"] == "scene-model"),
        "{items:?}"
    );
    let kinds = complete_at("component Demo inherits Window { rooms := Rep| }");
    assert!(
        kinds.iter().any(|item| item["label"] == "Repeater3D"),
        "{kinds:?}"
    );
    let bindings =
        complete_at("component Demo inherits Window { rooms := Repeater3D { scene-| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "scene-model"));
}

#[test]
fn instance_table_repeat_completes_typed_delegate_fields() {
    let items = complete_at(concat!(
        "component Station inherits Rectangle { out property <scenemodel3d> scene; in property <float> channel; } ",
        "component Demo inherits Window { property <instancetable3d> table; ",
        "copies := Repeater3D { for entry[index] in root.table: Station { channel <- entry.|; } } }",
    ));
    for name in ["origin", "axis-x", "color", "data-x"] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "missing {name}"
        );
    }
}

#[test]
fn scene_repeater_completes_count_and_typed_handle_methods() {
    let prefix = concat!(
        "component Exhibit inherits Rectangle { out property <scenemodel3d> scene; } ",
        "component App inherits Window { instances := Repeater3D { for row in 3: Exhibit {} } ",
    );
    let read = complete_at(&format!(
        "{prefix}out property <int> total <- instances.co|; }}"
    ));
    assert!(read.iter().any(|item| item["label"] == "count"), "{read:?}");
    let handle = complete_at(&format!(
        "{prefix}private property <ExhibitH|> selected; }}"
    ));
    assert!(
        handle.iter().any(|item| item["label"] == "ExhibitHandle"),
        "{handle:?}"
    );
    let methods = complete_at(&format!(
        "{prefix}callback edit(); edit => {{ instances.| }} }}"
    ));
    for method in ["object-at", "is-mounted", "get", "set", "call"] {
        assert!(
            methods.iter().any(|item| item["label"] == method),
            "{methods:?}"
        );
    }
    assert!(!methods.iter().any(|item| item["label"] == "mount"));
    let nested = complete_at(&format!(
        "{prefix}out property <int> result <- instances.get(instances.obj|(0), \"unused\", 0); }}"
    ));
    assert!(
        nested.iter().any(|item| item["label"] == "object-at"),
        "{nested:?}"
    );
}

#[test]
fn scene_repeater_offers_typed_lifecycle_handlers() {
    let source = concat!(
        "component Exhibit inherits Rectangle { out property <scenemodel3d> scene; } ",
        "component App inherits Window { instances := Repeater3D { ",
        "for row in 3: Exhibit {} ",
    );
    let items = complete_at(&format!("{source}object-| }} }}"));
    for event in ["object-added", "object-removed"] {
        let item = items
            .iter()
            .find(|item| item["label"] == event)
            .expect("scene delegate lifecycle event");
        assert!(
            item["detail"].as_str().unwrap().contains("ExhibitHandle"),
            "{item:?}"
        );
    }
}

#[test]
fn scene_repeater_completes_model_access_and_its_modes() {
    let property =
        complete_at("component Demo inherits Window { exhibits := Repeater3D { delegate-mode| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "delegate-model-access" && item["detail"] == "string"),
        "{property:?}"
    );
    let values = complete_at(
        r#"component Demo inherits Window { exhibits := Repeater3D { delegate-model-access <- "read-|"; } }"#,
    );
    for mode in ["read-only", "read-write"] {
        assert!(
            values.iter().any(|item| item["label"] == mode),
            "{values:?}"
        );
    }
}
