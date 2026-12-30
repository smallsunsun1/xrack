use super::*;
#[test]
fn sealed_tanks_preserve_mass_reduce_divergence_and_restore_both_dimensions() -> Result<(), String>
{
    for depth in [1, 9] {
        let tank = Tank {
            cells: [14, 12, depth],
            spacing: 0.2,
            iterations: 28,
            ..Default::default()
        };
        let mut water = Liquid::new(tank)?;
        let n = water.fill(
            [1, 0, 0],
            [8, 8, if depth == 1 { 1 } else { 6 }],
            [0.8, -0.2, 0.],
        )?;
        let volume = water.volume();
        let mut first = 0.;
        for _ in 0..24 {
            let r = water.step(1. / 60., &[])?;
            assert!(r.divergence_after <= r.divergence_before + 0.001, "{r:?}");
            first += r.divergence_before;
        }
        assert!(first > 0.5);
        assert_eq!(water.particles().len(), n);
        assert_eq!(water.volume(), volume);
        assert!(water.particles().iter().all(|p| {
            p.position
                .iter()
                .enumerate()
                .all(|(i, &x)| x >= 0. && x <= tank.max()[i])
        }));
        let snapshot = serde_json::to_vec(water.state()).unwrap();
        let mut restored = Liquid::restore(serde_json::from_slice(&snapshot).unwrap())?;
        restored.step(1. / 60., &[])?;
        water.step(1. / 60., &[])?;
        assert_eq!(restored.state(), water.state());
        if depth == 1 {
            water.canvas(0.35)?.unwrap().validate()?;
        } else {
            let mesh = water.mesh(WaterSkin::default())?.unwrap();
            assert!(mesh.vertices().len() > 20);
            assert!(
                mesh.vertices()
                    .iter()
                    .all(|v| v.normal.iter().all(|x| x.is_finite()))
            );
        }
    }
    Ok(())
}
#[test]
fn liquid_contacts_push_back_into_the_rigid_body_world() -> Result<(), String> {
    use xrack_runtime::{PhysicsCollider3D, PhysicsShape3D, Point3D};
    let mut liquid = Liquid::new(Tank {
        spacing: 0.1,
        cells: [30, 18, 1],
        density: 5.,
        gravity: [0.; 3],
        ..Default::default()
    })?;
    liquid.fill([0, 0, 0], [14, 14, 1], [0.; 3])?;
    let world = PhysicsWorld3D::new(Vector3D::default(), 1. / 60.);
    let actor = world.add_body(
        Point3D::new(1.52, 0.7, 0.05),
        Vector3D::default(),
        PhysicsCollider3D::from_shapes(vec![
            PhysicsShape3D::new(
                "box",
                Point3D::default(),
                Vector3D::new(0.4, 0.6, 0.2),
                [0.; 3],
            )
            .unwrap(),
        ]),
        30.,
        0.3,
        0.,
    );
    assert!(world.set_linear_velocity(actor, Vector3D::new(-1., 0., 0.)));
    let report = liquid.coupled(
        &world,
        &[(
            actor,
            Shape::Box {
                half: [0.2, 0.3, 0.1],
            },
        )],
        1. / 60.,
    )?;
    let r = report.reactions[0];
    assert!(r.contacts > 0 && r.impulse[0] > 0., "{r:?}");
    assert!(world.velocity(actor).x > -1.);
    assert!(liquid.particles().iter().any(|p| p.velocity[0] < -0.15));
    assert!(world.step());
    let before = liquid.state().clone();
    assert!(
        liquid
            .coupled(&world, &[(actor, Shape::Ball { radius: -1. })], 1. / 60.)
            .is_err()
    );
    assert_eq!(&before, liquid.state());
    Ok(())
}
#[test]
fn sloped_shore_stays_at_rest_and_a_dam_break_wets_dry_cells() -> Result<(), String> {
    let mut sea = Basin::lake([48, 10], 0.2, 1., |x, _| {
        if x < 16 {
            0.2
        } else if x < 32 {
            0.5
        } else {
            1.1
        }
    })?;
    let start = sea.volume();
    for _ in 0..30 {
        sea.step(1. / 60.)?;
    }
    assert!((start - sea.volume()).abs() < 1e-4);
    assert!(
        sea.cells
            .iter()
            .all(|c| c.momentum.iter().all(|u| u.abs() < 1e-4))
    );
    for i in 0..sea.cells.len() {
        if i % 48 >= 32 {
            sea.cells[i].bed = 0.2;
        }
    }
    let mut r = Shore::default();
    for _ in 0..24 {
        r = sea.step(1. / 60.)?;
    }
    assert!(r.wet_cells > 320);
    assert!((start - r.volume).abs() < 2e-4, "{r:?}");
    sea.pulse([1., 1.], 0.45, 0.4, [0.02, 0.07])?;
    assert!((sea.volume() - start - 0.4).abs() < 2e-4);
    let mut buoy = Object::fixed(12, [0.9, 0.95, 1.], Shape::Ball { radius: 0.42 });
    buoy.velocity = [1., 0., 0.];
    let react = sea.floating_ball(buoy, 1000., 0.9, 1. / 60.)?;
    assert!(react.impulse[1] > 0. && react.impulse[0] < 0.);
    assert!(sea.mesh(WaterSkin::default())?.is_some());
    Ok(())
}
#[test]
fn cfl_limits_and_invalid_fields_leave_the_previous_frame_intact() -> Result<(), String> {
    let mut system = Liquid::new(Tank::default())?;
    system.fill([0; 3], [3, 2, 1], [100., 0., 0.])?;
    let old = system.state().clone();
    assert!(system.step(0.25, &[]).is_err());
    assert_eq!(*system.state(), old);
    let mut bad = old;
    bad.particles[0].position[0] = f32::NAN;
    assert!(Liquid::restore(bad).is_err());
    Ok(())
}

#[test]
fn external_water_recipes_replay_the_same_pulses_after_a_rewind() -> Result<(), String> {
    let asset = Recipe {
        source: Source::Shore(Basin::lake([24, 16], 0.1, 0.5, |_, _| 0.)?),
        duration: 90,
        material: Default::default(),
        splashes: vec![Splash {
            tick: 5,
            at: [0.5, 0., 0.5],
            radius: 0.16,
            velocity: [0.03, 0., 0.],
            volume: 0.03,
        }],
    };
    let cooked = Recipe::decode(&asset.encode()?)?;
    let mut wave = cooked.start()?;
    wave.seek(&cooked, 30)?;
    let first = wave.volume();
    wave.seek(&cooked, 4)?;
    assert!(first - wave.volume() > 0.02);
    wave.seek(&cooked, 30)?;
    assert_eq!(wave.volume(), first);
    Ok(())
}

#[test]
fn shoreline_meets_the_sloping_bed_and_closes_the_domain() -> Result<(), String> {
    let mut b = Basin::lake([3, 2], 1., 1., |x, _| if x == 0 { 0. } else { 2. })?;
    let dry = [0.7, 0.5, 0.3, 1.];
    let terrain = b.bed_mesh([0.15, 0.3, 0.25, 1.], dry)?.unwrap();
    assert!(
        terrain
            .vertices()
            .iter()
            .any(|v| v.position[1] == 2. && v.color == dry)
    );
    assert!(terrain.vertices().iter().all(|v| v.normal[1] > 0.));
    let liquid = b.mesh(Default::default())?.unwrap();
    // The old all-wet triangle test skipped this entire basin.
    assert!(
        liquid
            .vertices()
            .iter()
            .any(|v| v.position == [1., 1., 0.5])
    );
    assert!(
        liquid
            .vertices()
            .iter()
            .any(|v| v.position == [0.5, 0., 0.5])
    );
    assert!(
        liquid
            .vertices()
            .iter()
            .all(|v| v.position[0] <= 1. && v.position[1] <= 1.)
    );
    for cell in &mut b.cells {
        cell.depth = 0.;
    }
    assert!(b.mesh(Default::default())?.is_none());
    assert!(b.bed_mesh(dry, dry)?.is_some());
    Ok(())
}

#[test]
fn obstacle_pose_tracks_spin_and_failed_seek_commits_no_impulse() -> Result<(), String> {
    let mut b = Object::fixed(
        9,
        [0.; 3],
        Shape::Box {
            half: [1., 0.1, 0.1],
        },
    );
    b.spin = [0., 0., std::f32::consts::PI];
    b.velocity = [1., 0., 0.];
    let p = b.pose_at(0.5)?;
    assert_eq!(p.center, [0.5, 0., 0.]);
    assert!(p.distance([0.5, 0.95, 0.], 2).0 < 0.);
    assert!(p.distance([0.9, 0., 0.], 2).0 > 0.);
    assert!(b.pose_at(f32::NAN).is_err());

    let recipe = Recipe {
        source: Source::Tank {
            domain: Tank::default(),
            fill: vec![Fill {
                from: [0; 3],
                to: [3, 3, 1],
                velocity: [0.; 3],
            }],
            obstacles: vec![],
        },
        duration: 20,
        material: Default::default(),
        splashes: vec![Splash {
            tick: 2,
            at: [0., 0., 0.],
            radius: 40.,
            velocity: [50_000., 0., 0.],
            volume: 0.,
        }],
    };
    let mut run = recipe.start()?;
    run.seek(&recipe, 1)?;
    let state = |r: &Playback| {
        if let Reservoir::Flip(v) = &r.water {
            Some(v.state().clone())
        } else {
            None
        }
    };
    let first = state(&run);
    assert!(run.seek(&recipe, 6).is_err());
    assert_eq!(run.cursor, 1);
    assert_eq!(state(&run), first);
    run.seek(&recipe, 2)?;
    let second = state(&run);
    assert!(run.seek(&recipe, 3).is_err());
    assert_eq!(state(&run), second);
    Ok(())
}

#[test]
fn studio_sections_match_rotated_box_capsule_and_sphere() -> Result<(), String> {
    for shape in [
        Shape::Box {
            half: [0.7, 0.3, 0.5],
        },
        Shape::Ball { radius: 0.4 },
        Shape::Capsule {
            radius: 0.2,
            half_length: 0.5,
        },
    ] {
        let mut object = Object::fixed(1, [0.12, -0.28, 0.8], shape);
        object.spin = [0., 0., 0.73];
        let sample = object.pose_at(0.55)?;
        let face = sample.mesh()?;
        assert!(!face.vertices().is_empty());
        assert!(
            face.vertices()
                .iter()
                .all(|v| sample.distance(v.position, 3).0.abs() < 0.001)
        );
        let cut = sample.section(sample.center[2])?.unwrap();
        cut.validate()?;
        assert!(
            cut.points
                .iter()
                .all(|p| sample.distance([p[0], p[1], 0.8], 3).0 < 0.001)
        );
        assert!(sample.section(2.2)?.is_none());
    }
    Ok(())
}
