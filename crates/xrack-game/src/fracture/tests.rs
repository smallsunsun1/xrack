use super::*;

fn box_mesh() -> SceneObject {
    SceneObject::cuboid(
        "glass",
        [0., 3., 0.],
        [2., 1., 1.],
        [0.; 3],
        Color(0xffdb8aff),
    )
    .unwrap()
}

#[test]
fn split_keeps_volume_and_builds_two_distinct_cut_materials() -> Result<(), String> {
    let source = Solid::capture(&box_mesh())?;
    assert!((source.volume - 2.).abs() < 0.0001);
    let mut edge = crate::terrain::surface_material(None, false);
    edge.base_color = [0.19, 0.02, 0.01, 1.];
    let halves = source.fracture(&[[-0.5, 3., 0.], [0.5, 3., 0.]], edge, 2.)?;
    assert_eq!(halves.len(), 2);
    for (i, p) in halves.iter().enumerate() {
        assert!((p.volume - 1.).abs() < 1e-6);
        assert!((p.center[0] - (i as f32 - 0.5)).abs() < 0.00001);
        assert!(p.interior_vertices >= 6);
        assert_eq!(p.mesh.parts().len(), 2);
        assert!(
            p.mesh
                .vertices()
                .iter()
                .all(|v| v.normal.iter().all(|n| n.is_finite()))
        );
        let cap = &p.mesh.vertices()[p.mesh.parts()[1].vertices.clone()];
        assert!(
            cap.iter()
                .all(|v| v.normal[0] * (1. - 2. * i as f32) > 0.99)
        );
        assert!(cap.iter().any(|v| v.uv[0].abs() > 0.2));
        p.collider()?;
        let mut fragment = box_mesh();
        fragment.mesh = p.mesh.clone();
        let placed = SceneObject::from_mesh(
            "re-cut".into(),
            fragment.mesh,
            p.center.map(f64::from),
            [1.; 3],
            [0.; 3],
            p.color,
        )
        .unwrap();
        let second = Solid::capture(&placed)?;
        assert!((second.volume - p.volume).abs() < 1e-5);
        let smaller = second.break_at(3, 2, second.center, 0.2, [1.; 4])?;
        assert!((smaller.iter().map(|p| p.volume).sum::<f64>() - p.volume).abs() < 1e-5);
    }
    assert!(
        source
            .break_at(20, 1, [100., 0., 0.], 0.55, [1.; 4])
            .is_err()
    );
    assert!(
        source
            .fracture(
                &[source.center; 2],
                crate::terrain::surface_material(None, false),
                1.
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn rigid_shards_share_the_world_receive_impulses_and_retire() -> Result<(), String> {
    let source = Solid::capture(&box_mesh())?;
    let shards = source.break_at(10, 72, source.center, 0.25, [0.4, 0.1, 0.05, 1.])?;
    assert_eq!(shards.len(), 10);
    let volume = shards.iter().map(|v| v.volume).sum::<f64>();
    assert!((volume - source.volume).abs() < 1e-4);
    let world = PhysicsWorld3D::new(Vector3D::new(0., -9.81, 0.), 1. / 120.);
    let floor = world.add_body(
        Point3D::new(0., -0.1, 0.),
        Vector3D::default(),
        PhysicsCollider3D::from_shapes(vec![
            PhysicsShape3D::new(
                "box",
                Point3D::default(),
                Vector3D::new(18., 0.2, 18.),
                [0.; 3],
            )
            .unwrap(),
        ]),
        0.,
        0.7,
        0.32,
    );
    assert_ne!(floor, 0);
    assert!(world.set_contact_reports(floor, true, false));
    let mut group = BodySet::attach(
        &world,
        shards,
        Settings {
            density: 10.,
            layer: 2,
            mask: 1,
            lifetime: 1.6,
            impact: source.center,
            ..Default::default()
        },
    )?;
    let mass = group
        .handles()
        .iter()
        .map(|&id| world.mass(id))
        .sum::<f64>();
    assert!((mass - 20.).abs() < 0.01, "{mass}");
    let initial = group.scene("splinter")?;
    assert_eq!(initial.objects().len(), 10);
    let mut collisions = vec![];
    let first = group.handles()[0];
    for step in 0..200 {
        assert!(world.step());
        collisions.extend(
            group
                .collect(1. / 120., 0.001)?
                .into_iter()
                .filter(|v| v.other == floor),
        );
        if step == 45 {
            let later = group.scene("splinter")?;
            assert_ne!(
                initial.objects()[0].transform_rows(),
                later.objects()[0].transform_rows()
            );
        }
    }
    assert!(!collisions.is_empty());
    let effect = vfx::showcase(vfx::Space::World).compile(vfx::Limits::default())?;
    assert!(
        collisions[0]
            .event(&effect, &vfx::Signal::Collision)?
            .valid(&effect)
    );
    assert!(group.handles().is_empty());
    assert!(!world.remove(first) && world.remove(floor));
    Ok(())
}
#[test]
fn open_and_concave_inputs_fail_instead_of_filling_the_shape() {
    let source = box_mesh();
    let mut vertices = source.mesh.vertices().to_vec();
    let open = crate::terrain::surface_mesh(vertices[3..].to_vec(), None).unwrap();
    let MeshAsset::Static(mesh) = open.asset().unwrap() else {
        panic!("Missing surface")
    };
    let mut wall = box_mesh();
    wall.mesh = mesh.clone();
    assert!(Solid::capture(&wall).is_err());
    let corner = vertices[0].position;
    for v in &mut vertices {
        if v.position == corner {
            v.position = scale(v.position, -0.2);
        }
    }
    let concave = crate::terrain::surface_mesh(vertices, None).unwrap();
    let MeshAsset::Static(mesh) = concave.asset().unwrap() else {
        panic!("Missing surface")
    };
    wall.mesh = mesh.clone();
    assert!(Solid::capture(&wall).is_err());
}

fn bracket(rotation: [f64; 3]) -> SceneObject {
    let polygon = crate::art2d::Contour {
        vertices: vec![[0., 0.], [3., 0.], [3., 1.], [1., 1.], [1., 3.], [0., 3.]],
    };
    SceneObject::from_mesh(
        "bracket".into(),
        extrude(&polygon, 1., [1.; 4]).unwrap(),
        [0.; 3],
        [1.; 3],
        rotation,
        Color(0xffffffff),
    )
    .unwrap()
}
#[test]
fn automatic_partition_preserves_an_open_corner_and_rejects_open_surfaces() -> Result<(), String> {
    let object = bracket([0.; 3]);
    assert!(Solid::capture(&object).is_err());
    let group = Assembly::capture(&object, Default::default())?;
    assert_eq!(group.solids.len(), 2);
    assert!(!group.approximate);
    assert!((group.volume - 5.).abs() < 1e-5);
    assert!((group.original_volume - 5.).abs() < 1e-5);
    assert!(group.solids.iter().all(|s| {
        s.faces
            .iter()
            .any(|f| f.signed_distance([2., 2., 0.]) > 0.1)
    }));
    let shards = group.fracture(12, 165, [0.2, 0.08, 0.3, 1.])?;
    assert_eq!(shards.len(), 12);
    assert!((shards.iter().map(|p| p.volume).sum::<f64>() - 5.).abs() < 0.0002);
    for s in shards {
        s.collider()?;
    }
    let mut open = object.clone();
    let asset = crate::terrain::surface_mesh(object.mesh.vertices()[..3].to_vec(), None).unwrap();
    let MeshAsset::Static(mesh) = asset.asset().unwrap() else {
        panic!("No surface")
    };
    open.mesh = mesh.clone();
    assert!(Assembly::capture(&open, Default::default()).is_err());
    Ok(())
}
#[test]
fn oblique_concave_surfaces_use_bounded_vhacd_and_report_the_volume_error() -> Result<(), String> {
    let pose = bracket([7., 14., 21.]);
    let exact = Assembly::capture(&pose, Default::default())?;
    assert!(!exact.approximate && (exact.volume - 5.).abs() < 0.001);
    let points = crate::art2d::Contour {
        vertices: vec![
            [0., 0.],
            [3., 0.],
            [3., 1.],
            [1.25, 0.92],
            [1., 3.],
            [0., 3.],
        ],
    };
    let object = SceneObject::from_mesh(
        "bevel".into(),
        extrude(&points, 1., [1.; 4])?,
        [0.; 3],
        [1.; 3],
        [7., 14., 21.],
        Color(0xffffffff),
    )
    .unwrap();
    let group = Assembly::capture(
        &object,
        Decompose {
            resolution: 32,
            volume_error: 0.15,
            ..Default::default()
        },
    )?;
    assert!(group.approximate && group.solids.len() >= 2);
    assert!((group.volume - group.original_volume).abs() / group.original_volume <= 0.15);
    Ok(())
}

#[test]
fn support_overload_cascades_and_releases_each_cluster_only_once() -> Result<(), String> {
    let support = |x| Member {
        center: [x, 0., 0.],
        mass: 1.,
        anchored: true,
    };
    let load = Member {
        center: [0., 1., 0.],
        mass: 2.,
        anchored: false,
    };
    let material = JointMaterial {
        strength: 15.,
        toughness: 100.,
        transfer: 0.,
    };
    let mut frame = Structure::new(
        vec![support(-1.), support(1.), load],
        vec![
            Bond::between([0, 2], 1., [-1., 0.5, 0.], material),
            Bond::between([1, 2], 1., [1., 0.5, 0.], material),
        ],
    )?;
    assert_eq!(frame.load(10.)?.broken.len(), 0);
    assert_eq!(frame.loads(), [10., 10.]);
    assert!(
        frame
            .strike([-1., 0.5, 0.], 0.4, 20., 10.)?
            .broken
            .is_empty()
    );
    let r = frame.strike([-1., 0.5, 0.], 0.4, 15., 10.)?;
    assert_eq!(r.broken, vec![0, 1]);
    assert_eq!(r.rounds, 2);
    assert_eq!(r.fallen, vec![vec![2]]);
    assert!(frame.load(10.)?.fallen.is_empty());
    assert!(frame.strike([f32::NAN; 3], 1., 1., 1.).is_err());
    Ok(())
}
#[test]
fn fracture_tiers_release_a_welded_section_before_its_children() -> Result<(), String> {
    let solid = Solid::capture(&box_mesh())?;
    let shards = solid.fracture(
        &[
            [-0.75, 3., 0.],
            [-0.25, 3., 0.],
            [0.25, 3., 0.],
            [0.75, 3., 0.],
        ],
        crate::terrain::surface_material(None, false),
        1.,
    )?;
    let cluster = Collection::weld(
        shards,
        &[0, 0, 1, 1],
        1.,
        JointMaterial {
            strength: 100.,
            toughness: 10.,
            transfer: 0.,
        },
        |v| v.center[0] < -0.5,
    )?;
    assert_eq!(cluster.structure.bonds().len(), 3);
    assert!(
        cluster
            .structure
            .bonds()
            .iter()
            .all(|s| (s.area - 1.).abs() < 1e-4)
    );
    assert_eq!(cluster.structure.clusters(1), vec![vec![0, 1], vec![2, 3]]);
    let w = PhysicsWorld3D::new(Vector3D::new(0., -9.8, 0.), 1. / 120.);
    let mut active = cluster.attach(&w, Settings::default())?;
    let first = active.strike([0., 3., 0.], 3., 25., 9.8)?;
    assert_eq!(first.broken, vec![1]);
    assert_eq!(first.fallen, vec![vec![2, 3]]);
    assert!((first.remaining_energy - 15.).abs() < 0.0001);
    let velocity = |i: usize| w.velocity(active.parts().handles()[i]);
    assert_eq!(velocity(2).x, velocity(3).x);
    let second = active.strike([0., 3., 0.], 3., 200., 9.8)?;
    assert_eq!(second.broken, vec![0, 2]);
    assert_eq!(active.state().clusters(0).len(), 4);
    for _ in 0..12 {
        assert!(w.step());
        active.collect(1. / 120., 0.01, 9.8)?;
    }
    assert_eq!(active.parts().handles().len(), 4);
    let dropped = active.remove_support(0, 9.8)?;
    assert_eq!(dropped.fallen, vec![vec![0]]);
    Ok(())
}

#[test]
fn simultaneous_branches_share_one_residual_impact_budget() -> Result<(), String> {
    let source = Solid::capture(&box_mesh())?;
    let shards = source.fracture(
        &[[-0.75, 3., 0.], [0., 3., 0.], [0.75, 3., 0.]],
        crate::terrain::surface_material(None, false),
        1.,
    )?;
    let graph = Collection::weld(
        shards,
        &[0, 1, 2],
        1.,
        JointMaterial {
            strength: 100.,
            toughness: 8.,
            transfer: 0.,
        },
        |s| s.center[0].abs() < 0.3,
    )?;
    let world = PhysicsWorld3D::new(Vector3D::default(), 1. / 60.);
    let mut active = graph.attach(&world, Settings::default())?;
    let event = active.strike([0., 3., 0.], 2., 26., 0.)?;
    assert_eq!(event.fallen.len(), 2);
    assert!((event.remaining_energy - 10.).abs() < 0.0002);
    let kinetic = active
        .parts()
        .handles()
        .iter()
        .map(|&id| {
            let v = world.velocity(id);
            0.5 * world.mass(id) * (v.x * v.x + v.y * v.y + v.z * v.z)
        })
        .sum::<f64>();
    assert!((kinetic - 10.).abs() < 0.01, "{kinetic}");
    Ok(())
}
