use super::*;

#[test]
fn scene_object_source_follows_the_selected_view_and_keeps_bindings() {
    let text = r#"
        component Demo inherits Window {
            property <[Actor]> road: [Actor { id: "road", x: 0 }];
            property <scenemodel3d> traffic <- Scene3D.prepare([
                Actor {
                    id: "车右", x: -3.56, y: root.height, z: 2 + 3,
                    yaw: 35, scale-x: - /* mirror */ 1.0, scale-z: 1.2,
                    ..root.defaults
                },
            ]);
            view := SceneView3D {
                model <- Scene3D.combine(Scene3D.prepare(root.road), root.traffic);
            }
            other := SceneView3D { model: [Actor { id: "车右", x: 999 }]; }
        }
    "#;
    let found = completion::scene_object_source(text, "Demo", Some("view"), "车右")
        .expect("unique source record");
    let fields = found["fields"].as_array().expect("editable fields");
    assert_eq!(
        fields
            .iter()
            .map(|field| &field["name"])
            .collect::<Vec<_>>(),
        ["x", "yaw", "scale-z"]
    );
    assert_eq!(fields[0]["literal"], "-3.56");
    assert_eq!(fields[0]["value"], -3.56);
    let source = analysis::Source::new(text);
    let offset = |position: &Value| {
        source
            .offset_at(
                position["line"].as_u64().unwrap() as usize,
                position["character"].as_u64().unwrap() as usize,
            )
            .unwrap()
    };
    let range = &found["range"];
    assert_eq!(
        &text[offset(&range["start"])..offset(&range["end"])],
        "车右"
    );
    assert!(completion::scene_object_source(text, "Other", Some("view"), "车右").is_none());
    let ambiguous = text.replace(
        "Actor { id: \"road\", x: 0 }",
        "Actor { id: \"车右\", x: 0 }",
    );
    assert!(completion::scene_object_source(&ambiguous, "Demo", Some("view"), "车右").is_none());
    let dynamic = text.replace(
        "root.traffic);",
        "root.traffic ? root.traffic : root.road);",
    );
    assert!(completion::scene_object_source(&dynamic, "Demo", Some("view"), "车右").is_none());
}

#[test]
fn scene_object_edits_the_euler_literal_used_by_quaternion_records() {
    let text = r#"
        component Demo inherits Window {
            view := SceneView3D {
                model: [
                    Actor { id: "part", x: 2, yaw: 999, pitch: 0,
                        orientation: Quaternion3D.from-euler(Vector3D.new(20, -118, root.roll)) },
                ];
            }
        }
    "#;
    let found =
        completion::scene_object_source(text, "Demo", Some("view"), "part").expect("scene record");
    assert_eq!(found["quaternionRotation"], true);
    let fields = found["fields"].as_array().expect("editable fields");
    assert_eq!(
        fields
            .iter()
            .map(|field| &field["name"])
            .collect::<Vec<_>>(),
        ["x", "pitch", "yaw"],
    );
    assert_eq!(fields[1]["value"].as_f64(), Some(20.0));
    assert_eq!(fields[2]["literal"], "-118");
}

#[test]
fn scene_object_mesh_keeps_options_and_overrides_only_the_selected_record() {
    let text = r#"
        component Demo inherits Window {
            property <Actor> defaults: Actor { x: 0 };
            property <Actor> vehicle: Actor {
                mesh: @mesh-url("assets/car.glb", auto-lod, lightmap-uv),
                ..root.defaults
            };
            view := SceneView3D {
                model: [
                    Actor { id: "left", mesh: @mesh-url("assets/left.glb", auto-lod), x: 3 },
                    Actor { id: "right", x: -3, ..root.vehicle },
                    Actor { id: "solid", mesh: "primitive:box" },
                    Actor { id: "runtime", mesh: root.dynamic-mesh },
                    Actor { id: "custom", geometry: root.geometry, ..root.vehicle },
                ];
            }
        }
    "#;
    let asset = |id| {
        completion::scene_object_source(text, "Demo", Some("view"), id)
            .expect("scene record")["asset"]
            .clone()
    };
    let direct = asset("left");
    assert_eq!(direct["path"], "assets/left.glb");
    assert_eq!(direct["fromFile"], true);
    assert_eq!(direct["literal"], "\"assets/left.glb\"");
    assert_eq!(direct["prefix"], "");
    assert_eq!(direct["suffix"], "");

    let inherited = asset("right");
    assert_eq!(inherited["path"], "assets/car.glb");
    assert_eq!(inherited["prefix"], "mesh: @mesh-url(");
    assert_eq!(inherited["suffix"], ", auto-lod, lightmap-uv), ");
    let range = &inherited["range"];
    assert_eq!(range["start"], range["end"]);
    let start = &range["start"];
    let offset = analysis::Source::new(text)
        .offset_at(
            start["line"].as_u64().unwrap() as usize,
            start["character"].as_u64().unwrap() as usize,
        )
        .unwrap();
    assert!(text[offset..].starts_with("..root.vehicle"));

    let primitive = asset("solid");
    assert_eq!(primitive["fromFile"], false);
    assert_eq!(primitive["prefix"], "@mesh-url(");
    assert_eq!(primitive["literal"], "\"primitive:box\"");
    assert!(asset("runtime").is_null());
    assert!(asset("custom").is_null());
}
