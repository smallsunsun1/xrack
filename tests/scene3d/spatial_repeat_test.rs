#![cfg(test)]

use spatial_repeat_ui::SpatialRepeatProbe;
use xrack_interpreter::{Instance, Program};
use xrack_layout::{Size, pick_spatial_item};
use xrack_runtime::{
    Component, PhysicsWorld3D, Point3D, Value, Vector3D,
    scene3d::{SceneInputView, SceneModel, viewport_lighting},
};
use xrack_testing::UiDriver;

const VIEWPORT: [f64; 2] = [360.0, 260.0];
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn model(view: &xrack_runtime::Node) -> &SceneModel {
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        panic!("the viewport should have a prepared scene model");
    };
    model
}

fn model_ids_by_x(model: &SceneModel) -> Vec<(i32, String)> {
    let rows = model.inspection_nodes();
    let mut models: Vec<_> = rows
        .iter()
        .filter(|row| row.kind == "Model3D")
        .map(|row| {
            let parent = rows
                .iter()
                .find(|parent| Some(parent.row) == row.parent)
                .unwrap();
            assert_eq!(parent.kind, "Node3D");
            assert_eq!(row.world_position[0], parent.world_position[0]);
            (row.world_position[0] as i32, row.id.clone())
        })
        .collect();
    models.sort();
    models
}

fn hit_panel(app: &mut UiDriver<impl Component>, x: f64) {
    let path = app.path("view");
    let view = app.scene().at_path(&path).unwrap();
    let layout = app.layout_at(&path).unwrap();
    let input = SceneInputView::for_view(view, VIEWPORT).unwrap();
    let projected = input.camera.project(Point3D::new(x, 1.6, 0.5));
    assert!(projected.inside);
    let (panel, _) = pick_spatial_item(view, layout, &input, projected.point)
        .expect("the repeated Item2D should be pickable in its prepared position");
    assert_eq!(panel.path.len(), 5, "{:?}", panel.path);
    let mut target = path;
    target.extend(panel.path);
    target.push(0);
    let scene = app.scene().clone();
    app.update(|component| assert!(component.dispatch_at(&scene, &target, "clicked")));
}

fn check_physics(world: &PhysicsWorld3D, model: &SceneModel) {
    let rows = model.inspection_nodes();
    let bodies: Vec<_> = rows
        .iter()
        .filter(|row| row.kind == "RigidBody3D")
        .collect();
    assert_eq!(bodies.len(), 2);
    let mut seen = vec![];
    for row in bodies {
        assert_eq!(row.details.as_ref().unwrap().colliders.len(), 2);
        let x = f64::from(row.world_position[0]);
        let hit = |z| {
            world
                .ray_cast(
                    Point3D::new(x, -1.0, z),
                    Vector3D::new(0.0, -1.0, 0.0),
                    2.0,
                    4294967295,
                    0,
                    false,
                )
                .body
        };
        let first = hit(0.0);
        assert!(first > 0);
        assert_eq!(
            hit(1.0),
            first,
            "both shapes belong to the same repeated body"
        );
        assert!(
            !seen.contains(&first),
            "the repeated body IDs must be unique"
        );
        seen.push(first);
    }
}

fn exercise<C: Component>(
    component: C,
    edit: impl FnOnce(&mut C),
    change: impl FnOnce(&mut C),
    clicked: impl Fn(&C) -> i64,
    world: impl Fn(&C) -> PhysicsWorld3D,
) {
    let mut app = UiDriver::headless(component, Size::new(360.0, 260.0));
    let view_path = app.path("view");
    let view = app.scene().at_path(&view_path).unwrap();
    let initial = model_ids_by_x(model(view));
    assert_eq!(
        initial.iter().map(|(x, _)| *x).collect::<Vec<_>>(),
        [-2, 0, 2]
    );
    assert_eq!(
        viewport_lighting(view, Some(model(view)), !0)
            .0
            .unwrap()
            .len(),
        2
    );
    check_physics(&world(app.component()), model(view));
    hit_panel(&mut app, 0.0);
    assert_eq!(clicked(app.component()), 1);

    app.update(edit);
    let view = app.scene().at_path(&view_path).unwrap();
    let edited = model_ids_by_x(model(view));
    assert_eq!(
        edited.iter().map(|(x, _)| *x).collect::<Vec<_>>(),
        [-1, 2, 3]
    );
    assert_eq!(edited[0].1, initial[1].1);
    assert_eq!(edited[1].1, initial[2].1);
    assert!(initial.iter().all(|(_, id)| id != &edited[2].1));
    hit_panel(&mut app, -1.0);
    assert_eq!(clicked(app.component()), -9);

    app.update(change);
    let view = app.scene().at_path(&view_path).unwrap();
    assert_eq!(
        viewport_lighting(view, Some(model(view)), !0)
            .0
            .unwrap()
            .len(),
        3
    );
    assert_eq!(model_ids_by_x(model(view))[0], (0, edited[0].1.clone()));
    hit_panel(&mut app, 0.0);
    assert_eq!(clicked(app.component()), -9);
}

#[test]
fn ordinary_repeats_project_and_route_in_aot_and_the_interpreter() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("spatial_repeat.xr"),
        "tests/scene3d/spatial_repeat.xr",
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("SpatialRepeatProbe")?;
    exercise(
        SpatialRepeatProbe::new(),
        |component| component.invoke_edit_model(),
        |component| {
            component.set_origin_x(1.0);
            component.set_light_count(3);
        },
        SpatialRepeatProbe::get_clicked_row,
        SpatialRepeatProbe::get_world,
    );
    exercise(
        interpreted.clone(),
        |component| {
            component.invoke("edit-model", &[]).unwrap();
        },
        |component| {
            component.set("origin-x", 1.0.into()).unwrap();
            component.set("light-count", 3_i64.into()).unwrap();
        },
        |component: &Instance| {
            let Value::Int(value) = component.get("clicked-row").unwrap() else {
                panic!("clicked-row should be an integer");
            };
            value
        },
        |component| {
            let Value::PhysicsWorld3D(world) = component.get("world").unwrap() else {
                panic!("missing physics world");
            };
            world
        },
    );
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn prepared_rows_keep_their_identity_and_current_index_across_edits() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("spatial_repeat.xr"),
        "tests/scene3d/spatial_repeat.xr",
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("ProjectionProbe")?;
    let mut native = spatial_repeat_ui::ProjectionProbe::new();
    for (step, expected) in [
        [("left", -2.), ("middle", 0.), ("right", 2.)],
        [("left", -2.), ("middle", 1.), ("right", 2.)],
        [("middle", 1.), ("right", 2.), ("last", 3.)],
    ]
    .into_iter()
    .enumerate()
    {
        match step {
            1 => {
                native.invoke_move_one();
                interpreted.invoke("move-one", &[])?;
            }
            2 => {
                native.invoke_shift_rows();
                interpreted.invoke("shift-rows", &[])?;
            }
            _ => {}
        }
        for scene in [native.render(), interpreted.try_render()?.as_ref().clone()] {
            let objects = model(&scene.children[0]).objects();
            assert_eq!(objects.len(), expected.len());
            for (index, (object, (id, x))) in objects.iter().zip(expected).enumerate() {
                assert_eq!(object.id, id);
                assert_eq!(object.scene_row(), Some(index as u32));
                assert_eq!(object.transform_rows()[0][3], x);
            }
        }
    }
    Ok(())
}

#[test]
fn retained_hierarchy_visits_only_dirty_subtrees_and_preserves_pinned_scenes() {
    use xrack_runtime::{
        VecModel,
        scene3d::{SceneNodeDefinition, SceneProjectionCache},
        update_profile,
    };
    // Deliberately author children before parents. Subtree ranges are DFS
    // ranks, not positions in the source model or the draw stream.
    let rows = VecModel::from(
        (0..10_000)
            .map(|i| (i, if i < 2 { Some(i + 1) } else { None }, 0_i32))
            .collect::<Vec<_>>(),
    );
    let cache = SceneProjectionCache::new();
    let read = |cache: &SceneProjectionCache| {
        cache.model_nodes(rows.clone(), "Node", |(id, parent, x), _| {
            SceneNodeDefinition {
                id: format!("n{id}"),
                parent: parent.map(|p| format!("n{p}")).unwrap_or_default(),
                position: [x as f64, 0., 0.],
                scale: [1.; 3],
                opacity: 1.,
                visible: true,
                mesh: if id == 1 { "" } else { "primitive:box" },
                pickable: true,
                layers: 1,
                ..Default::default()
            }
            .prepare(|_| None, true)
        })
    };
    let check = |count| {
        let mut snapshot = None;
        let profile = update_profile::measure(|| snapshot = Some(read(&cache))).unwrap();
        assert_eq!(profile.model_rows_scanned, count);
        let scene = snapshot.unwrap();
        assert_eq!(scene.as_ref(), read(&SceneProjectionCache::new()).as_ref());
        scene
    };
    use xrack_runtime::scene3d::{SceneCamera, ray_hit_model};
    let camera = SceneCamera::new(0., 0., 10., [960., 540.]).unwrap();
    let cold = read(&cache);
    let geometry = cold.geometry(&camera);
    let original = geometry.stream_revision().unwrap();
    let (initial, work) = geometry.retained_visibility(&camera);
    assert_eq!(work, None);
    assert_eq!(initial.visible_count(), 9999);
    drop(geometry);
    drop(cold);
    rows.set_row(9000, (9000, None, 700));
    let moved = check(1);
    let geometry = moved.geometry(&camera);
    assert_eq!(geometry.changed_objects_since(original), Some(&[8999][..]));
    assert!(
        geometry
            .changed_objects_since(original.wrapping_add(1))
            .is_none()
    );
    assert!((1..32).contains(&geometry.refitted_bvh_nodes()));
    let (visible, work) = geometry.retained_visibility(&camera);
    assert_eq!(work, Some(1));
    assert_eq!(visible.visible_count(), 9998);
    assert!(!visible.contains(8999));
    assert!(initial.contains(8999));
    assert_eq!(geometry.retained_visibility(&camera).1, Some(0));
    let rotated = SceneCamera::new(90., 0., 10., [960., 540.]).unwrap();
    let (mask, work) = geometry.retained_visibility(&rotated);
    assert_eq!(work, None);
    let reference = read(&SceneProjectionCache::new());
    assert_eq!(*mask, reference.geometry(&rotated).visibility(&rotated));
    let hit = ray_hit_model(
        &moved,
        Point3D::new(700., 0., 10.),
        Vector3D::new(0., 0., -1.),
        100.,
        Some(1),
    );
    assert_eq!(hit.object_id, "n9000");
    drop(geometry);
    drop(moved);
    rows.set_row(2, (2, None, 3));
    rows.set_row(1, (1, Some(2), 5));
    let pinned = check(3);
    assert_eq!(pinned.objects()[0].transform_rows()[0][3], 8.);
    rows.set_row(0, (0, Some(1), 2));
    let second = read(&cache);
    assert_eq!(second.objects()[0].transform_rows()[0][3], 10.);
    assert_eq!(pinned.objects()[0].transform_rows()[0][3], 8.);
    drop(pinned);
    rows.set_row(9999, (9999, None, 11));
    // The released generation must replay both edits while 'second' is live.
    drop(check(2));
    assert_eq!(second.objects().last().unwrap().transform_rows()[0][3], 0.);
    drop(second);
    rows.set_row(0, (0, Some(2), 9));
    assert_eq!(read(&cache).objects()[0].transform_rows()[0][3], 12.);
    rows.remove(1);
    assert_eq!(
        read(&cache).as_ref(),
        read(&SceneProjectionCache::new()).as_ref()
    );
}
