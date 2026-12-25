use super::{Interaction, Renderer, assert_same_pixels, interpret_example};
use xrack_runtime::Component as _;
use xrack_runtime::{
    Color, CustomItem, CustomItemData, CustomItemRect, ImageAsset, LoadedImage, PaintGeometry,
    PaintMaterial, PaintNode, PaintNodeContext, PaintVertex, register_custom_item_factory,
};

const WHITE: Color = Color(0xffffffff);
const RED: Color = Color(0xff0000ff);
const BLUE: Color = Color(0x0000ffff);

fn quad(right: f32, colored: bool) -> PaintGeometry {
    let (left_tint, right_tint) = if colored { (RED, BLUE) } else { (WHITE, WHITE) };
    PaintGeometry::new(
        vec![
            PaintVertex::new(-4., 0.).with_color(left_tint),
            PaintVertex::new(right, 0.)
                .with_uv(1., 0.)
                .with_color(right_tint),
            PaintVertex::new(-4., 40.)
                .with_uv(0., 1.)
                .with_color(left_tint),
            PaintVertex::new(right, 40.)
                .with_uv(1., 1.)
                .with_color(right_tint),
        ],
        vec![0, 1, 2, 1, 2, 3],
    )
    .unwrap() // Opposite winding, shared diagonal.
}

struct Meter {
    full: PaintGeometry,
    small: PaintGeometry,
    colored: PaintGeometry,
    texture: ImageAsset,
}

impl CustomItem for Meter {
    fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
        [80., 40.]
    }

    fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
        if node.is_empty() {
            node.fill(ctx.bounds, Color(0x101010ff));
            node.mesh(self.full.clone(), RED);
            node.fill(CustomItemRect::new(20., 5., 5., 5.), WHITE);
        }
        let material = match ctx.data {
            "blue" => BLUE.into(),
            "gradient" => PaintMaterial::Gradient {
                start: RED,
                end: BLUE,
            },
            "image" => PaintMaterial::Image {
                image: self.texture.clone(),
                tint: WHITE,
            },
            "colored" => {
                assert!(node.set_geometry(1, self.colored.clone()));
                WHITE.into()
            }
            "small" => {
                assert!(node.set_geometry(1, self.small.clone()));
                RED.into()
            }
            _ => RED.into(),
        };
        assert!(node.set_material(1, material));
    }
}

#[test]
fn indexed_mesh_is_shared_across_instances_and_material_changes() {
    let full = quad(80., false);
    let small = quad(36., false);
    let colored = quad(80., true);
    let texture = ImageAsset::Loaded(
        LoadedImage::from_rgba8([2, 1], vec![0, 255, 0, 255, 255, 255, 0, 255]).unwrap(),
    );
    let _registration = register_custom_item_factory("level-meter", move || Meter {
        full: full.clone(),
        small: small.clone(),
        colored: colored.clone(),
        texture: texture.clone(),
    })
    .unwrap();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut aot = layout_ui::NativeControlDemo::new();
    let live = interpret_example("examples/layout/layout.xr")
        .create("NativeControlDemo")
        .unwrap();
    let input = Interaction::default();
    let mut gradient = None;
    for (draw, (data, uploads)) in [
        ("red", 1),
        ("red", 1),
        ("blue", 1),
        ("image", 1),
        ("gradient", 1),
        ("colored", 2),
        ("small", 3),
    ]
    .into_iter()
    .enumerate()
    {
        aot.set_meter_data(data.into());
        live.set("meter-data", data.to_owned().into()).unwrap();
        let scene = aot.render();
        let expected = renderer.snapshot(&scene, 280, 170, 1., &input).unwrap();
        let actual = renderer
            .snapshot(&live.render(), 280, 170, 1., &input)
            .unwrap();
        assert_same_pixels(&expected, &actual);
        let bounds = expected.layout.at_path(&[0, 1]).unwrap().bounds;
        let pixel = |x: f32, y: f32| {
            expected
                .pixel((bounds.x + x) as u32, (bounds.y + y) as u32)
                .unwrap()
        };
        assert_eq!(pixel(22., 7.), [255; 4], "later drawing covers the mesh");
        assert_ne!(
            pixel(-2., 20.),
            pixel(6., 20.),
            "local clip must trim the overhang"
        );
        let pair = [pixel(6., 20.), pixel(68., 20.)];
        match data {
            "red" => assert_eq!(pair, [[255, 0, 0, 255]; 2]),
            "blue" => assert_eq!(pair, [[0, 0, 255, 255]; 2]),
            "image" => assert_eq!(pair, [[0, 255, 0, 255], [255, 255, 0, 255]]),
            "gradient" => {
                assert!(
                    pair[0][0] > pair[0][2] && pair[1][0] < pair[1][2],
                    "{pair:?}"
                );
                gradient = Some(pair);
            }
            "colored" => assert_eq!(Some(pair), gradient),
            "small" => assert_eq!(pair, [[255, 0, 0, 255], [16, 16, 16, 255]]),
            _ => unreachable!(),
        }
        let stats = renderer.subtree_geometry_stats();
        assert_eq!(stats.mesh_draws, 2 * (draw + 1) as u64, "{data}: {stats:?}");
        assert_eq!(stats.mesh_uploads, uploads, "{data}: {stats:?}");
        assert_eq!(stats.mesh_bytes, uploads * (4 * 40 + 6 * 4));
        assert_eq!(renderer.paint_node_stats().mesh_builds, uploads);
    }
}

#[test]
fn indexed_mesh_keeps_screen_and_layer_placement_and_opacity() {
    use xrack_runtime::{GeometryHandle, ItemKind, Length, Node};
    let full = quad(80., false);
    let small = quad(36., false);
    let colored = quad(80., true);
    let texture = ImageAsset::Loaded(
        LoadedImage::from_rgba8([1, 2], vec![0, 255, 0, 255, 255, 255, 0, 255]).unwrap(),
    );
    let _guard = register_custom_item_factory("test.mesh-placement", move || Meter {
        full: full.clone(),
        small: small.clone(),
        colored: colored.clone(),
        texture: texture.clone(),
    })
    .unwrap();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    // A worker must publish geometry statistics even when the frame contains
    // only custom meshes and no ordinary retained subtree draws.
    #[cfg(not(target_family = "wasm"))]
    renderer.set_render_thread(true).unwrap();
    let handles = [GeometryHandle::default(), GeometryHandle::default()];
    let mut scene = Node::new(ItemKind::Window, None);
    scene.set_property("background", Color(0x000000ff).into());
    for (index, handle) in handles.iter().enumerate() {
        let mut node = Node::new(ItemKind::CustomItem, None);
        node.set_geometry_handle(handle);
        node.set_property("implementation", "test.mesh-placement".to_owned().into());
        node.set_property(
            "data",
            (if index == 0 { "image" } else { "blue" })
                .to_owned()
                .into(),
        );
        for (k, v) in [
            ("x", 12. + 90. * index as f64),
            ("y", 12.),
            ("width", 80.),
            ("height", 40.),
        ] {
            node.set_property(k, Length(v).into());
        }
        scene.children.push(node);
    }
    for (scale, opacity) in [(1., 1.), (2., 0.5), (2., 1.)] {
        scene.children[0].set_property("opacity", xrack_runtime::Value::Float(opacity));
        let shot = renderer
            .snapshot(
                &scene,
                (200. * scale) as u32,
                (80. * scale) as u32,
                scale,
                &Interaction::default(),
            )
            .unwrap();
        let pixel = |x: f32, y: f32| shot.pixel((x * scale) as u32, (y * scale) as u32).unwrap();
        let top = pixel(18., 17.);
        let bottom = pixel(18., 47.);
        assert!(
            top[0] < 3 && top[1] > 100 && top[2] < 3,
            "{scale} {opacity} {top:?}"
        );
        assert!(
            bottom[0] > 100 && bottom[1] > 100 && bottom[2] < 3,
            "{scale} {opacity} {bottom:?}"
        );
        assert_eq!(top[1] < 240, opacity < 1.);
        assert_eq!(pixel(10., 30.), [0, 0, 0, 255]);
        assert_eq!(pixel(110., 31.), [0, 0, 255, 255]);
        assert_eq!(renderer.subtree_geometry_stats().mesh_uploads, 1);
    }
    scene.children[0].set_property("x", Length(17.).into());
    let moved = renderer
        .snapshot(&scene, 200, 80, 1., &Interaction::default())
        .unwrap();
    assert_eq!(moved.pixel(14, 20), Some([0, 0, 0, 255]));
    assert_eq!(moved.pixel(24, 17), Some([0, 255, 0, 255]));
    scene.children[0].set_property("transform-rotation", 180_f64.into());
    let rotated = renderer
        .snapshot(&scene, 200, 80, 1., &Interaction::default())
        .unwrap();
    #[cfg(not(target_family = "wasm"))]
    assert!(renderer.threaded_passes() > 0);
    assert_eq!(rotated.pixel(24, 17), Some([255, 255, 0, 255]));
    assert_eq!(rotated.pixel(24, 47), Some([0, 255, 0, 255]));
    assert_eq!(renderer.subtree_geometry_stats().mesh_uploads, 1);
}

#[test]
fn patch_indexed_mesh_and_update_wgsl_without_mutating_other_frames() {
    use xrack_renderer_wgpu::register_mesh_material;
    use xrack_runtime::{GeometryHandle, ItemKind, Length, Node, Value};
    const NAME: &str = "test.mesh-patch";
    let shader = "fn mesh_vertex(p: vec2f, uv: vec2f) -> vec2f {return p;}\nfn mesh_fragment(uv: vec2f, base: vec4f, data: vec4f) -> vec4f {return base * data;}";
    assert!(register_mesh_material(NAME, "fn wrong() {}").is_err());
    let _fragment = register_mesh_material(
        "test.fragment-only",
        "// mesh_vertex is optional\nfn mesh_fragment(uv:vec2f,c:vec4f,p:vec4f)->vec4f{return c;}",
    )
    .unwrap();
    let _program = register_mesh_material(NAME, shader).unwrap();
    assert!(register_mesh_material(NAME, shader).is_err());
    struct Panel(std::cell::RefCell<PaintGeometry>);
    impl CustomItem for Panel {
        fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
            let mut g = self.0.borrow_mut();
            let color = match ctx.revision {
                0 => [1., 0., 0., 1.],
                1 => [0., 0., 1., 1.],
                2 => {
                    g.update_vertices(3, &[PaintVertex::new(36., 40.).with_uv(1., 1.)])
                        .unwrap();
                    [0., 0., 1., 1.]
                }
                3 => {
                    g.update_indices(0, &[1, 0, 2]).unwrap();
                    [0., 0., 1., 1.]
                }
                _ => {
                    g.set_index_count(3).unwrap();
                    [0., 0., 1., 1.]
                }
            };
            node.clear();
            node.mesh(
                g.clone(),
                PaintMaterial::Shader {
                    name: NAME.into(),
                    uniforms: color,
                    image: None,
                },
            );
        }
    }
    let _guard =
        register_custom_item_factory(NAME, || Panel(std::cell::RefCell::new(quad(80., false))))
            .unwrap();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut scene = Node::new(ItemKind::Window, None);
    scene.set_property("background", Color(0x000000ff).into());
    let handle = GeometryHandle::default();
    let mut node = Node::new(ItemKind::CustomItem, None);
    node.set_geometry_handle(&handle);
    node.set_property("implementation", NAME.to_owned().into());
    node.set_property("width", Length(80.).into());
    node.set_property("height", Length(40.).into());
    scene.children.push(node);
    for revision in 0..5 {
        scene.children[0].set_property("revision", Value::Int(revision));
        let shot = renderer
            .snapshot(&scene, 100, 60, 1., &Interaction::default())
            .unwrap();
        let color = if revision == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        };
        assert_eq!(shot.pixel(8, 8), Some(color));
        assert_eq!(
            shot.pixel(74, 35),
            Some(if revision < 2 { color } else { [0, 0, 0, 255] })
        );
        assert_eq!(
            shot.pixel(30, 36),
            Some(if revision < 4 { color } else { [0, 0, 0, 255] })
        );
        let stats = renderer.subtree_geometry_stats();
        assert_eq!(stats.mesh_uploads, 1, "{stats:?}");
        assert_eq!(
            stats.mesh_patch_bytes,
            [0, 0, 4, 12, 12][revision as usize],
            "{stats:?}"
        );
    }
}
