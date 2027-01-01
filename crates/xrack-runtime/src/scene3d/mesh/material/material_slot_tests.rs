use super::*;

#[test]
fn authored_profiles_normalize_override_and_return_to_the_underlying_surface() {
    use crate::scene3d::Mesh3D;
    let source = Mesh3D::Box.material_source().unwrap();
    let mut style = SceneMaterial {
        subsurface: Some(1.25),
        subsurface_radius: Some(0.005),
        hair_tangent: Some(Vector3D::new(0., -8., 0.)),
        ..Default::default()
    }
    .normalized();
    let words = |style: &SceneMaterial| {
        style
            .prepare(&source.materials[0])
            .pbr
            .unwrap()
            .scattering
            .unwrap()
            .shader_words()
    };
    assert_eq!(words(&style), [1., 0.25, 0., -1.]);
    style.overlay(&SceneMaterial {
        hair_strength: Some(0.75),
        ..Default::default()
    });
    assert_eq!(words(&style), [0., -1., 0., 0.75]);
    let snapshot = MeshMaterial3D::from_style(Some(style.clone()));
    assert_eq!(snapshot.hair_tangent(), Vector3D::new(0., -1., 0.));
    assert_eq!(snapshot.hair_strength(), 0.75);
    assert_eq!(snapshot.subsurface(), 1.);
    assert_eq!(snapshot.subsurface_radius(), 0.25);
    style.overlay(&SceneMaterial {
        hair_strength: Some(0.),
        ..Default::default()
    });
    assert_eq!(words(&style), [1., 0.25, 0., -1.]);
    let invalid = MeshScattering {
        hair_strength: 1.,
        hair_tangent: [f32::NAN, 0., 0.],
        ..Default::default()
    };
    assert_eq!(invalid.shader_words(), [0.; 4]);
}

#[test]
fn emissive_factors_feed_the_lightmap_and_yield_to_later_color_overrides() {
    use crate::scene3d::{Mesh3D, SceneObject};

    let source = Mesh3D::Box.material_source().unwrap();
    let mesh =
        SceneObject::cuboid("emitter", [0.0; 3], [1.0; 3], [0.0; 3], Color(0xffffffff)).unwrap();
    let mut style = SceneMaterial {
        emissive_factor: Some(Vector3D::new(2.0, 0.25, -4.0)),
        emissive_color: Some(Color(0xff0000ff)),
        emissive_strength: Some(0.5),
        ..SceneMaterial::default()
    }
    .normalized();
    let baked = |material: &SceneMaterial| {
        let prepared = material.prepare(&source.materials[0]);
        mesh.bake_sample(0, [1.0, 0.0, 0.0], Some(&prepared), false)
            .unwrap()
            .emission
    };
    assert_eq!(baked(&style), [1.0, 0.125, 0.0]);
    style.overlay(&SceneMaterial {
        emissive_color: Some(Color(0x00ff00ff)),
        ..SceneMaterial::default()
    });
    assert_eq!(baked(&style), [0.0, 0.5, 0.0]);
}

#[test]
fn texture_pivot_and_flips_compose_in_sampling_space() {
    let image = Arc::new(MeshImage::new([1, 1], vec![255; 4]).unwrap());
    let resolve = |_: &str| Some(Arc::clone(&image));
    let texture = SceneTexture {
        uv_scale_u: 2.0,
        uv_scale_v: 3.0,
        uv_pivot_u: 0.25,
        uv_pivot_v: 0.5,
        uv_offset_u: 0.125,
        uv_offset_v: -0.25,
        uv_rotation: 90.0,
        uv_flip_u: true,
        uv_flip_v: true,
        ..SceneTexture::default()
    }
    .prepare(resolve)
    .unwrap();
    for (actual, expected) in [
        (texture.transform.map([0.30, 0.40]), [0.325, 0.65]),
        (texture.transform.map([0.25, 0.50]), [0.625, 0.75]),
        (texture.transform.map_linear([0.1, 0.2]), [0.60, -0.20]),
    ] {
        assert!((actual[0] - expected[0]).abs() < 1e-6, "{actual:?}");
        assert!((actual[1] - expected[1]).abs() < 1e-6, "{actual:?}");
    }
    let unchanged = SceneTexture {
        uv_pivot_u: 0.25,
        uv_pivot_v: 0.50,
        ..SceneTexture::default()
    }
    .prepare(resolve)
    .unwrap();
    assert_eq!(unchanged.transform, TextureTransform::IDENTITY);
}

#[test]
fn inverted_opacity_changes_sampled_depth_and_respects_the_cutoff() {
    let image =
        Arc::new(MeshImage::new([2, 1], vec![255, 255, 255, 0, 255, 255, 255, 255]).unwrap());
    let mut plain = crate::scene3d::Mesh3D::Box
        .material_source()
        .unwrap()
        .materials[0]
        .clone();
    plain.opacity_texture = SceneTexture {
        mag_filter: "nearest",
        ..SceneTexture::default()
    }
    .prepare(|_| Some(Arc::clone(&image)));
    plain.alpha_mode = MeshAlphaMode::Mask(0.5);
    plain.depth_draw_mode = MeshDepthDraw::OpaquePrepass;
    let mut inverted = plain.clone();
    inverted.invert_opacity_map_value = true;

    let left = [[0.25, 0.5], [0.0; 2]];
    let right = [[0.75, 0.5], [0.0; 2]];
    assert!(!plain.depth_covers(left, 1.0, 1.0));
    assert!(plain.depth_covers(right, 1.0, 1.0));
    assert!(inverted.depth_covers(left, 1.0, 1.0));
    assert!(!inverted.depth_covers(right, 1.0, 1.0));
    assert!(!plain.same_shadow_surface(&inverted));

    inverted.base_color[3] = 0.25;
    assert!(!inverted.covers(left, 1.0, 1.0));
    assert!(!inverted.depth_covers(left, 1.0, 1.0));
    plain.depth_draw_mode = MeshDepthDraw::OpaqueOnly;
    inverted.depth_draw_mode = MeshDepthDraw::OpaqueOnly;
    assert!(plain.same_shadow_surface(&inverted));
}

#[test]
fn anisotropy_invalidates_alpha_sampled_shadow_surfaces() {
    let image = Arc::new(MeshImage::new([1, 1], vec![255; 4]).unwrap());
    let map = |max_anisotropy| {
        SceneTexture {
            max_anisotropy,
            ..SceneTexture::default()
        }
        .prepare(|_| Some(Arc::clone(&image)))
    };
    let mut base = MeshMaterial {
        point_size: 1.0,
        line_width: 1.0,
        opacity: 1.0,
        opacity_texture: None,
        invert_opacity_map_value: false,
        shader: None,
        channels: Default::default(),
        vertex_colors: false,
        vertex_masks: Default::default(),
        cull_mode: MeshCullMode::Back,
        depth_draw_mode: Default::default(),
        blend_mode: Default::default(),
        base_color: [1.0; 4],
        base_texture: map(1),
        base_item: None,
        alpha_mode: MeshAlphaMode::Opaque,
        pbr: None,
    };
    let mut filtered = base.clone();
    filtered.base_texture = map(16);
    assert!(base.same_shadow_surface(&filtered));

    base.alpha_mode = MeshAlphaMode::Mask(0.5);
    filtered.alpha_mode = base.alpha_mode;
    assert!(!base.same_shadow_surface(&filtered));
    assert!(filtered.same_shadow_surface(&filtered.clone()));
}

#[test]
fn matching_slot_bindings_compose_factors_before_preparing_the_source() {
    let first = SceneMaterial {
        emissive_strength: Some(5.0),
        roughness: Some(0.25),
        ..SceneMaterial::default()
    };
    let last = SceneMaterial {
        roughness: Some(0.6),
        emissive_color: Some(Color(0xff0000ff)),
        ..SceneMaterial::default()
    };
    let base = MeshMaterial {
        point_size: 1.0,
        line_width: 1.0,
        opacity: 1.0,
        opacity_texture: None,
        invert_opacity_map_value: false,
        shader: None,
        channels: Default::default(),
        vertex_colors: true,
        vertex_masks: Default::default(),
        cull_mode: MeshCullMode::Back,
        depth_draw_mode: Default::default(),
        blend_mode: Default::default(),
        base_color: [1.0; 4],
        base_texture: None,
        base_item: None,
        alpha_mode: MeshAlphaMode::Opaque,
        pbr: Some(MeshPbr::principled()),
    };
    let bindings = vec![
        SceneMaterialBinding::for_field("body", Some("Body finish"), last.clone()).unwrap(),
        SceneMaterialBinding::for_field(
            "slot-0",
            None,
            SceneMaterial {
                roughness: Some(0.97),
                ..SceneMaterial::default()
            },
        )
        .unwrap(),
    ];
    let appearance = SceneAppearance::new(Some(first), bindings).unwrap();
    let slot = MeshMaterialSlot {
        source_index: Some(2),
        name: Some("Body finish".into()),
    };
    let combined = appearance
        .styles(Some(&slot), 0)
        .cloned()
        .reduce(|mut before, later| {
            before.overlay(&later);
            before
        })
        .unwrap();
    let pbr = combined.prepare(&base).pbr.unwrap();
    assert_eq!(pbr.roughness, 0.6);
    assert_eq!(pbr.emissive, [5.0, 0.0, 0.0]);
}
