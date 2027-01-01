use charts3d_ui::Charts3DGallery;
use runfiles::Runfiles;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{
    ItemKind, Node, Point3D, Value, Vector3D,
    scene3d::{SceneModel, SceneObject, grid_indices, ray_hit_model},
};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted() -> TestResult<Instance> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CHARTS3D_SOURCE")?)
        .ok_or("missing charts3d.xr runfile")?;
    let source = std::fs::read_to_string(&path)?;
    let filename = path.to_str().ok_or("charts3d.xr path must be UTF-8")?;
    let mut prepared = xrack_compiler::prepare_preview(&source, filename, Default::default())?;
    let translations = prepared.take_translation_catalog();
    let (program, _) =
        Program::from_module_with_file_resources(&prepared.module, &path, translations)?;
    Ok(program.create("Charts3DGallery")?)
}

fn viewport_models(scene: &Node) -> Vec<&SceneModel> {
    fn collect<'a>(node: &'a Node, models: &mut Vec<&'a SceneModel>) {
        if node.kind == ItemKind::SceneView3D
            && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                node.properties.get("model")
        {
            models.push(model);
        }
        for child in &node.children {
            collect(child, models);
        }
    }
    let mut models = Vec::new();
    collect(scene, &mut models);
    models
}

fn find_object<'a>(model: &'a SceneModel, id: &str) -> &'a SceneObject {
    model
        .objects()
        .iter()
        .find(|object| object.id == id)
        .unwrap_or_else(|| panic!("missing plot geometry for {id}"))
}

fn surface_height(model: &SceneModel) -> f64 {
    let hit = ray_hit_model(
        model,
        Point3D::new(0.65, 6.0, -0.65),
        Vector3D::new(0.0, -1.0, 0.0),
        8.0,
        None,
    );
    assert!(hit.valid);
    assert_eq!(hit.object_id, "surface:terrain");
    hit.position.y
}

#[test]
fn bars_scatter_and_indexed_surface_update_in_both_backends() -> TestResult {
    let size = Size::new(1080.0, 454.0);
    let mut aot = UiDriver::headless(Charts3DGallery::new(), size);
    let mut interpreter = UiDriver::headless(interpreted()?, size);

    let check = |first: &Node, second: &Node| {
        let snapshots = [first, second].map(viewport_models);
        for views in &snapshots {
            assert_eq!(views.len(), 3);
            for (model, prefix, count) in [
                (views[0], "point:", 12),
                (views[1], "point:", 10),
                (views[2], "surface:", 1),
            ] {
                assert_eq!(
                    model
                        .objects()
                        .iter()
                        .filter(|o| o.id.starts_with(prefix))
                        .count(),
                    count
                );
                find_object(model, "chart-grid");
            }
            let negative = find_object(views[0], "point:6:actual:n3");
            let positive = find_object(views[0], "point:4:plan:n3");
            assert!(negative.transform_rows()[1][3] < positive.transform_rows()[1][3]);
            let actual = find_object(views[0], "point:6:actual:n2");
            let plan = find_object(views[0], "point:4:plan:n2");
            assert!(actual.transform_rows()[0][3] < plan.transform_rows()[0][3]);
            let surface = find_object(views[2], "surface:terrain");
            assert_eq!(surface.mesh.vertices().len(), 54);
        }
        for (first, second) in snapshots[0].iter().zip(&snapshots[1]) {
            for (first, second) in first.objects().iter().zip(second.objects().iter()) {
                assert_eq!(first.id, second.id);
                assert_eq!(first.color, second.color);
                for (a, b) in first
                    .transform_rows()
                    .into_iter()
                    .flatten()
                    .zip(second.transform_rows().into_iter().flatten())
                {
                    assert!((a - b).abs() < 0.00001, "{}: {a} != {b}", first.id);
                }
            }
        }
        surface_height(snapshots[0][2])
    };

    let initial_height = check(aot.scene(), interpreter.scene());
    let initial_bar =
        find_object(viewport_models(aot.scene())[0], "point:6:actual:n2").transform_rows()[1][1];
    let initial_scatter =
        find_object(viewport_models(aot.scene())[1], "point:4:gold:3").transform_rows()[1][3];

    aot.click("update-button");
    interpreter.click("update-button");
    let updated_height = check(aot.scene(), interpreter.scene());

    assert!(updated_height > initial_height + 0.8);
    assert!(
        find_object(viewport_models(aot.scene())[0], "point:6:actual:n2").transform_rows()[1][1]
            < initial_bar
    );
    assert!(
        find_object(viewport_models(aot.scene())[1], "point:4:gold:3").transform_rows()[1][3]
            > initial_scatter
    );

    aot.click("pick-surface");
    interpreter.click("pick-surface");
    let selected = aot.component().get_selection();
    assert!(selected.starts_with("Height samples"), "{selected}");
    assert_eq!(
        interpreter.component().get("selection").unwrap(),
        Value::String(selected)
    );
    Ok(())
}

#[test]
fn grid_indices_are_wound_up_and_reject_incomplete_or_oversized_grids() {
    assert_eq!(grid_indices(2, 4).snapshot(), [0, 2, 1, 1, 2, 3]);
    assert_eq!(grid_indices(4, 16).snapshot().len(), 54);
    for (columns, count) in [(0, 4), (2, 5), (4, 4), (i64::MAX, 16), (200, 40_000)] {
        assert!(grid_indices(columns, count).snapshot().is_empty());
    }
}

#[cfg(feature = "gpu")]
#[test]
fn charts_render_and_change_pixels_in_both_backends() -> TestResult {
    use xrack_layout::Interaction;
    use xrack_renderer_wgpu::{RenderDevice, Renderer};

    let size = Size::new(1080.0, 454.0);
    let mut aot = UiDriver::headless(Charts3DGallery::new(), size);
    let mut interpreter = UiDriver::headless(interpreted()?, size);
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut renderer = Renderer::with_device(gpu).unwrap();
    let input = Interaction::default();
    let mut compare = |first: &Node, second: &Node| {
        let first = renderer.snapshot(first, 1080, 454, 1.0, &input).unwrap();
        let second = renderer.snapshot(second, 1080, 454, 1.0, &input).unwrap();
        assert_eq!(first.rgba, second.rgba);
        first
    };
    let initial = compare(aot.scene(), interpreter.scene());
    aot.click("update-button");
    interpreter.click("update-button");
    let updated = compare(aot.scene(), interpreter.scene());
    for (left, right) in [(40, 330), (380, 690), (735, 1040)] {
        assert!(
            (90..405).any(|y| (left..right).any(|x| initial.pixel(x, y) != updated.pixel(x, y)))
        );
    }
    Ok(())
}
