use super::*;

#[test]
fn mounted_pose_history_reuses_local_samples_but_not_placements_or_reloaded_rigs() {
    use crate::scene3d::mesh::animation::{
        MeshAnimationClip, MeshAnimationNode, MeshAnimationProperty, MeshAnimationTrack,
        MeshInterpolation, MeshNodeTransform,
    };
    let asset = || {
        Arc::new(
            AnimatedMesh::new(
                vec![Mesh3D::Box],
                vec![MeshAnimationNode {
                    source_node: 0,
                    parent: None,
                    mesh: Some(0),
                    skin: None,
                    morph_weights: Default::default(),
                    instances: None,
                    transform: MeshNodeTransform::Trs {
                        translation: [0.; 3],
                        rotation: [0., 0., 0., 1.],
                        scale: [1.; 3],
                    },
                }],
                vec![MeshAnimationClip {
                    index: 0,
                    name: Some("walk".into()),
                    morph_tracks: vec![],
                    tracks: vec![MeshAnimationTrack {
                        node: 0,
                        property: MeshAnimationProperty::Translation,
                        interpolation: MeshInterpolation::Linear,
                        times: vec![0., 1.],
                        values: vec![[0.; 4], [1., 0., 0., 0.]],
                    }],
                }],
                vec![],
                vec![],
                vec![],
            )
            .unwrap(),
        )
    };
    let history = SpatialSamples::default();
    let project = |rig: &Arc<AnimatedMesh>, x, time| {
        let mut node = SceneNodeDefinition {
            id: "actor".into(),
            mesh: "asset:actor.glb",
            position: [x, 0., 0.],
            scale: [1.; 3],
            layers: MAIN_LAYER,
            visible: true,
            opacity: 1.,
            ..Default::default()
        }
        .prepare(|_| Some(MeshAsset::Animated(rig.clone())), true)
        .unwrap();
        node.animation.from.clip = "walk".into();
        node.animation.from.time = time;
        let reference = prepare_spatial_nodes(vec![node.clone()], None);
        let scene = project_spatial_nodes(vec![node], None, Some(&history));
        assert_eq!(scene.objects(), reference.objects());
        assert_eq!(scene.frames, reference.frames);
        let entries = history.0.borrow();
        assert_eq!(entries.len(), 1);
        let (source, sample) = entries.values().next().unwrap();
        assert!(Arc::ptr_eq(rig, source));
        assert!(!sample.placements.is_empty());
        sample.placements.as_ptr()
    };
    let rig = asset();
    let initial = project(&rig, 0., 0.);
    assert_eq!(initial, project(&rig, 2., 0.));
    assert_ne!(initial, project(&rig, 2., 0.5));
    assert_eq!(history.1.borrow().poses.len(), 1);
    assert_eq!(initial, project(&rig, 4., 0.));
    project(&asset(), 2., 0.);
    assert!(history.1.borrow().poses.is_empty());
    let _ = project_spatial_nodes(vec![], None, Some(&history));
    assert!(history.0.borrow().is_empty());
}

#[test]
fn independent_roots_keep_the_same_frames_and_light_scopes_as_a_hierarchy() {
    let prepare = |id: &str, parent: &str, visible, camera| {
        SceneNodeDefinition {
            id: id.into(),
            parent: parent.into(),
            visible,
            camera,
            mesh: "primitive:box",
            scale: [1.0; 3],
            opacity: 1.0,
            angles: [0.0, 25.0, 0.0],
            layers: MAIN_LAYER,
            ..Default::default()
        }
        .prepare(|_| None, true)
        .expect("valid scene node")
    };
    let mut nodes = vec![
        prepare("first", "", true, None),
        prepare("", "", true, None),
        prepare("hidden", "", false, None),
        prepare("duplicate", "", true, None),
        prepare("duplicate", "", true, None),
        prepare(
            "camera",
            "",
            true,
            SceneCameraSettings::perspective(0.75, None, 0.1, Some(100.0)),
        ),
    ];
    let roots = prepare_spatial_nodes(nodes.clone(), None);
    // This unresolved child selects the general hierarchy path and contributes no scene data.
    nodes.push(prepare("unresolved", "missing-parent", true, None));
    let tree = prepare_spatial_nodes(nodes, None);
    assert_eq!(roots.frames, tree.frames);
    assert_eq!(roots.cameras, tree.cameras);
    assert_eq!(roots.objects(), tree.objects());
    assert_eq!(roots.frames["camera"].subtree, [6, 6]);
    assert!(!roots.frames.contains_key("duplicate"));
}
