use stride_run_ui::StrideRun;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn program() -> TestResult<Program> {
    let path = "examples/relay-outpost/stride-run.xr";
    let source =
        xrack_compiler::prepare_preview(include_str!("stride-run.xr"), path, Default::default())?;
    Ok(Program::from_module_with_file_resources(&source.module, path, None)?.0)
}

fn compare(game: &StrideRun, live: &Instance) -> TestResult {
    for (key, expected) in [
        ("phase", game.get_phase().into()),
        ("clip", game.get_clip().into()),
        ("contacts", game.get_contacts().into()),
        ("score", game.get_score().into()),
        ("steps", game.get_steps().into()),
        ("frame-index", game.get_frame_index().into()),
        ("navigating", game.get_navigating().into()),
        ("blocked", game.get_blocked().into()),
        ("waypoints", game.get_waypoints().into()),
        ("waypoint", Value::Point3D(game.get_waypoint())),
        ("won", game.get_won().into()),
        (
            "character-center",
            Value::Point3D(game.get_character_center()),
        ),
        ("map-position", Value::Point2D(game.get_map_position())),
    ] {
        assert_eq!(
            live.get(key)?,
            expected,
            "{key} at frame {}",
            game.get_steps()
        );
    }
    let point = game.get_map_position();
    let body = game.get_character_center();
    assert!((point.x.0 / 32. - body.x).abs() < 1e-6 && (point.y.0 / 32. - body.z).abs() < 1e-6);
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn route(game: &mut StrideRun, live: &Instance, x: f64, z: f64, limit: usize) -> TestResult {
    assert!(game.invoke_target(x, z));
    assert_eq!(
        live.invoke("target", &[x.into(), z.into()])?,
        Some(true.into())
    );
    for _ in 0..limit {
        if !game.get_navigating() {
            break;
        }
        assert!(game.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        compare(game, live)?;
    }
    Ok(())
}

#[test]
fn hitting_a_crate_then_following_the_marked_route_keeps_the_map_in_sync() -> TestResult {
    let mut game = StrideRun::new();
    let live = program()?.create("StrideRun")?;
    assert!(game.invoke_initialize());
    assert_eq!(live.invoke("initialize", &[])?, Some(true.into()));
    for _ in 0..100 {
        assert!(game.invoke_move(1., 0.));
        assert_eq!(
            live.invoke("move", &[1.0.into(), 0.0.into()])?,
            Some(true.into())
        );
        compare(&game, &live)?;
        if game.get_blocked() {
            break;
        }
    }
    assert!(game.get_blocked() && !game.get_navigating());
    assert_eq!(game.get_score(), 0);
    let wall = game.get_world_x();
    assert!((2.76..2.79).contains(&wall));
    route(&mut game, &live, 1.25, 1.25, 1)?;
    assert!(game.get_world_x() < wall && game.get_world_x() > wall - 0.04);
    for (index, (x, z)) in [(1.25, 1.25), (6.75, 1.25), (6.75, 3.75)]
        .into_iter()
        .enumerate()
    {
        route(&mut game, &live, x, z, 215)?;
        assert_eq!(game.get_score(), index as i64 + 1);
        assert!(!game.get_navigating());
        assert!(!game.get_blocked());
    }
    assert!(game.get_won());
    assert!(!game.invoke_target(2., 2.));
    assert_eq!(
        live.invoke("target", &[2.0.into(), 2.0.into()])?,
        Some(false.into())
    );
    let snapshot = game.invoke_export_save();
    assert_eq!(
        live.invoke("export-save", &[])?,
        Some(Value::StringList(snapshot.clone()))
    );
    let mut restored = StrideRun::new();
    assert!(restored.invoke_import_save(snapshot));
    compare(&restored, &live)?;
    Ok(())
}

#[test]
fn a_mid_stride_save_resumes_the_next_delta_without_an_extra_contact() -> TestResult {
    let mut game = StrideRun::new();
    let program = program()?;
    let live = program.create("StrideRun")?;
    route(&mut game, &live, 1.25, 1.25, 42)?;
    let saved = game.invoke_export_save();
    assert_eq!(
        live.invoke("export-save", &[])?,
        Some(Value::StringList(saved.clone()))
    );
    assert!(game.get_navigating());
    for (index, value) in [
        (0, "other"),
        (1, "-1"),
        (3, "1"),
        (4, "3"),
        (5, "-1"),
        (6, "9999"),
        (8, "bad"),
        (11, "nan"),
        (13, "2"),
    ] {
        let mut invalid = saved.clone();
        invalid[index] = value.to_owned();
        assert!(
            !game.invoke_import_save(invalid.clone()),
            "accepted field {index}"
        );
        assert_eq!(
            live.invoke("import-save", &[Value::StringList(invalid)])?,
            Some(false.into())
        );
        assert_eq!(game.invoke_export_save(), saved);
        compare(&game, &live)?;
    }
    let mut inside = saved.clone();
    inside[1] = "4".into();
    inside[2] = "3".into();
    assert!(!game.invoke_import_save(inside));
    let reopened = program.create("StrideRun")?;
    assert_eq!(
        reopened.invoke("import-save", &[Value::StringList(saved.clone())])?,
        Some(true.into())
    );
    compare(&game, &reopened)?;
    let mut cold = StrideRun::new();
    assert!(cold.invoke_import_save(saved));
    for _ in 0..70 {
        let moved = game.invoke_advance();
        assert_eq!(cold.invoke_advance(), moved);
        assert_eq!(reopened.invoke("advance", &[])?, Some(moved.into()));
        compare(&cold, &reopened)?;
        let a = game.get_character_center();
        let b = cold.get_character_center();
        assert!((a.x - b.x).abs() < 0.001 && (a.z - b.z).abs() < 0.001);
        assert_eq!(game.get_contacts(), cold.get_contacts());
        assert_eq!(game.get_score(), cold.get_score());
        if !moved {
            break;
        }
    }
    assert_eq!(game.get_score(), 1);
    Ok(())
}

#[test]
fn both_backends_round_the_crates_without_skipping_beacons() -> TestResult {
    let mut game = StrideRun::new();
    let live = program()?.create("StrideRun")?;
    route(&mut game, &live, 6.75, 3.75, 0)?;
    assert_eq!(game.get_waypoints(), 3);
    let before = game.invoke_export_save();
    for (x, z) in [(4., 3.), (0.12, 1.5), (2.9, 3.), (9., 3.)] {
        assert!(!game.invoke_target(x, z));
        assert_eq!(
            live.invoke("target", &[x.into(), z.into()])?,
            Some(false.into())
        );
        assert_eq!(game.invoke_export_save(), before);
        compare(&game, &live)?;
    }
    let mut remaining = vec![3];
    for _ in 0..270 {
        assert!(game.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        compare(&game, &live)?;
        let point = game.get_character_center();
        if (3.0..=5.0).contains(&point.x) {
            assert!(point.z >= 4.22);
        }
        assert!(!game.get_blocked());
        if remaining.last() != Some(&game.get_waypoints()) {
            remaining.push(game.get_waypoints());
        }
        if !game.get_navigating() {
            break;
        }
    }
    assert_eq!(remaining, [3, 2, 1, 0]);
    assert_eq!(game.get_score(), 0);
    assert!((game.get_world_x() - 6.75).hypot(game.get_world_z() - 3.75) < 0.04);
    route(&mut game, &live, 1.25, 1.25, 22)?;
    assert_eq!(game.get_waypoints(), 2);
    // Redirect mid-leg to a point that is not a grid center.
    route(&mut game, &live, 6.62, 1.16, 130)?;
    assert_eq!(game.get_waypoints(), 0);
    assert!((game.get_world_x() - 6.62).hypot(game.get_world_z() - 1.16) < 0.04);
    assert_eq!(game.get_score(), 0);
    Ok(())
}

#[test]
fn a_detour_save_validates_all_legs_before_replacing_the_live_route() -> TestResult {
    let mut original = StrideRun::new();
    let program = program()?;
    let live = program.create("StrideRun")?;
    route(&mut original, &live, 6.75, 3.75, 53)?;
    let saved = original.invoke_export_save();
    assert_eq!(saved[0], "stride-run/2");
    assert_eq!(saved.len(), 18);
    assert_eq!(
        live.invoke("export-save", &[])?,
        Some(Value::StringList(saved.clone()))
    );
    let mut cold = StrideRun::new();
    let opened = program.create("StrideRun")?;
    assert!(cold.invoke_import_save(saved.clone()));
    assert_eq!(
        opened.invoke("import-save", &[Value::StringList(saved.clone())])?,
        Some(true.into())
    );
    compare(&cold, &opened)?;
    assert_eq!(cold.get_waypoint(), original.get_waypoint());
    let mut inside = saved.clone();
    inside[14] = "4".into();
    inside[15] = "3".into();
    let mut crossed = saved.clone();
    crossed[16] = "5.5".into();
    crossed[17] = "1.5".into();
    for invalid in [inside, crossed, saved[..17].to_vec(), saved[..14].to_vec()] {
        assert!(!original.invoke_import_save(invalid.clone()));
        assert_eq!(
            live.invoke("import-save", &[Value::StringList(invalid)])?,
            Some(false.into())
        );
        assert_eq!(original.invoke_export_save(), saved);
        compare(&original, &live)?;
    }
    for _ in 0..220 {
        if !original.get_navigating() {
            break;
        }
        assert!(original.invoke_advance());
        assert!(cold.invoke_advance());
        assert_eq!(opened.invoke("advance", &[])?, Some(true.into()));
        compare(&cold, &opened)?;
        assert_eq!(original.get_contacts(), cold.get_contacts());
        assert_eq!(original.get_waypoints(), cold.get_waypoints());
        assert!(
            (original.get_world_x() - cold.get_world_x())
                .hypot(original.get_world_z() - cold.get_world_z())
                < 0.001
        );
    }
    assert!(!original.get_navigating() && !original.get_blocked());
    // Version one saves have no corners. Resolve the old destination against
    // the current collision grid instead of restoring a straight line.
    let mut old = saved[..14].to_vec();
    old[0] = "stride-run/1".into();
    assert!(original.invoke_import_save(old.clone()));
    assert_eq!(
        live.invoke("import-save", &[Value::StringList(old)])?,
        Some(true.into())
    );
    assert!(original.get_waypoints() > 1);
    compare(&original, &live)?;
    Ok(())
}

#[test]
fn every_open_deck_cell_can_reach_every_other_without_slicing_a_corner() -> TestResult {
    let mut game = StrideRun::new();
    assert!(game.invoke_initialize());
    let mut start = game.invoke_export_save();
    let cells: Vec<_> = (0..40)
        .filter(|i| !(3..5).contains(&(i % 8)) || !(2..4).contains(&(i / 8)))
        .map(|i| (f64::from(i % 8) + 0.5, f64::from(i / 8) + 0.5))
        .collect();
    assert_eq!(cells.len(), 36);
    for &(x, z) in &cells {
        start[1] = x.to_string();
        start[2] = z.to_string();
        assert!(game.invoke_import_save(start.clone()));
        for &(tx, tz) in &cells {
            assert!(game.invoke_target(tx, tz), "from {x} {z} to {tx} {tz}");
            let path = game.invoke_export_save();
            let mut a = (x, z);
            let (corners, tail) = path[14..].as_chunks::<2>();
            assert!(tail.is_empty());
            let goal: &[String; 2] = path[9..11].try_into()?;
            for leg in corners.iter().chain(std::iter::once(goal)) {
                let b = (leg[0].parse::<f64>()?, leg[1].parse::<f64>()?);
                // Independent of Physics3D, check a dense set of center points
                // against the known box dilated by the character's radius.
                for index in 0..=128 {
                    let t = f64::from(index) / 128.;
                    let dx = ((a.0 + (b.0 - a.0) * t - 4.).abs() - 1.).max(0.);
                    let dz = ((a.1 + (b.1 - a.1) * t - 3.).abs() - 1.).max(0.);
                    assert!(dx.hypot(dz) >= 0.2199, "unsafe leg {a:?} to {b:?}");
                }
                a = b;
            }
            assert_eq!(a, (tx, tz));
        }
    }
    Ok(())
}
