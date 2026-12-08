use marker_workshop_ui::MarkerWorkshop;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn pair() -> TestResult<(MarkerWorkshop, Instance)> {
    let source = "examples/beacon-relay/marker-workshop.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("marker-workshop.xr"),
        source,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, source, None)?;
    let live = program.create("MarkerWorkshop")?;
    let mut native = MarkerWorkshop::new();
    native.invoke_setup();
    live.invoke("setup", &[])?;
    check(&native, &live)?;
    Ok((native, live))
}

fn check(native: &MarkerWorkshop, live: &Instance) -> TestResult {
    for (key, value) in [
        ("revision", native.get_revision().into()),
        ("terrain-revision", native.get_terrain_revision().into()),
        ("layer-count", native.get_layer_count().into()),
        ("supply-found", native.get_supply_found().into()),
        ("supply-cell", native.get_supply_cell().into()),
        ("supply-x", native.get_supply_x().into()),
        ("supply-map-x", Value::Length(native.get_supply_map_x())),
        ("actor-cell", native.get_actor_cell().into()),
        ("character", native.get_character().into()),
        ("actor", Value::Point3D(native.get_actor())),
        ("collected", native.get_collected().into()),
        ("walking", native.get_walking().into()),
        ("changes", native.get_changes().into()),
        ("can-undo", native.get_can_undo().into()),
        ("can-redo", native.get_can_redo().into()),
        ("status", Value::String(native.get_status().into())),
    ] {
        assert_eq!(live.get(key)?, value, "{key}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn paint(
    native: &mut MarkerWorkshop,
    live: &Instance,
    first: i64,
    last: i64,
    blocked: bool,
    accepted: bool,
) -> TestResult {
    assert_eq!(native.invoke_paint_rect(first, last, blocked), accepted);
    assert_eq!(
        live.invoke("paint-rect", &[first.into(), last.into(), blocked.into()])?,
        Some(accepted.into())
    );
    check(native, live)
}

fn check_body(native: &mut MarkerWorkshop, live: &Instance, cell: i64) -> TestResult<i64> {
    let body = native.invoke_wall_body(cell);
    assert_eq!(live.invoke("wall-body", &[cell.into()])?, Some(body.into()));
    Ok(body)
}

fn history(
    native: &mut MarkerWorkshop,
    live: &Instance,
    forward: bool,
    accepted: bool,
) -> TestResult {
    let (name, changed) = if forward {
        ("redo-stage", native.invoke_redo_stage())
    } else {
        ("undo-stage", native.invoke_undo_stage())
    };
    assert_eq!(changed, accepted);
    assert_eq!(live.invoke(name, &[])?, Some(accepted.into()));
    check(native, live)
}

fn load(native: &mut MarkerWorkshop, live: &Instance, text: &str, accepted: bool) -> TestResult {
    assert_eq!(native.invoke_load(text.into()), accepted);
    assert_eq!(
        live.invoke("load", &[Value::String(text.into())])?,
        Some(accepted.into())
    );
    check(native, live)
}

#[test]
fn marked_cells_are_protected_and_a_moved_pickup_keeps_identity_and_payload() -> TestResult {
    let (mut native, live) = pair()?;
    assert_eq!(native.get_actor_cell(), 15);
    assert_eq!(native.get_supply_cell(), 17);
    assert_eq!(native.get_supply_x(), 0.0);
    assert_eq!(native.get_supply_map_x().0, 143.5);

    native.invoke_wall(17);
    live.invoke("wall", &[17_i64.into()])?;
    assert_eq!(native.get_status(), "Marker protects this tile");
    assert_eq!(native.get_revision(), 1);
    check(&native, &live)?;

    native.invoke_move_supply(0);
    live.invoke("move-supply", &[0_i64.into()])?;
    assert_eq!(native.get_status(), "Choose a walkable tile");
    assert_eq!(native.get_supply_cell(), 17);
    assert_eq!(native.get_revision(), 1);
    check(&native, &live)?;

    native.invoke_move_supply(18);
    live.invoke("move-supply", &[18_i64.into()])?;
    assert_eq!(native.get_status(), "Supply moved");
    assert_eq!(native.get_supply_cell(), 18);
    assert_eq!(native.get_supply_x(), 1.0);
    assert_eq!(native.get_supply_map_x().0, 184.5);
    check(&native, &live)?;

    native.invoke_wall(17);
    live.invoke("wall", &[17_i64.into()])?;
    assert_eq!(native.get_status(), "Wall added");
    assert_eq!((native.get_revision(), native.get_changes()), (3, 3));
    check(&native, &live)?;
    let exported = native.invoke_export_stage();
    assert!(exported.contains("pickup cell-pack 4 2 battery"));
    assert_eq!(
        live.invoke("export-stage", &[])?,
        Some(Value::String(exported.clone()))
    );
    load(&mut native, &live, &exported, true)?;
    assert_eq!(native.get_supply_cell(), 18);
    assert!(native.invoke_plan());
    assert_eq!(live.invoke("plan", &[])?, Some(true.into()));
    for _ in 0..240 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        check(&native, &live)?;
        if native.get_collected() {
            break;
        }
    }
    assert!(native.get_collected());
    assert_eq!(native.get_actor_cell(), 18);
    assert_eq!(native.get_status(), "Collected battery");
    assert_eq!(native.invoke_export_stage(), exported);
    Ok(())
}

#[test]
fn a_physical_rover_replans_after_a_live_wall_edit_and_protects_its_tile() -> TestResult {
    let (mut native, live) = pair()?;
    let body = native.get_character();
    assert!(body > 0);
    native.invoke_move_supply(18);
    live.invoke("move-supply", &[18_i64.into()])?;
    assert!(native.invoke_plan());
    assert_eq!(live.invoke("plan", &[])?, Some(true.into()));
    check(&native, &live)?;
    let start = native.get_actor();
    let mut moved_through_cell = false;
    for _ in 0..120 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        check(&native, &live)?;
        let x = native.get_actor().x;
        moved_through_cell |= x > start.x + 0.04 && x < start.x + 0.46;
        if native.get_actor_cell() == 16 {
            break;
        }
    }
    assert!(moved_through_cell);
    assert_eq!(native.get_actor_cell(), 16);
    let revision = native.get_revision();
    paint(&mut native, &live, 16, 16, true, false)?;
    assert_eq!(native.get_status(), "An actor occupies a wall tile");
    assert_eq!(native.get_revision(), revision);
    assert_eq!(check_body(&mut native, &live, 16)?, 0);

    let before_edit = native.get_actor();
    paint(&mut native, &live, 17, 17, true, true)?;
    assert_eq!(native.get_actor(), before_edit);
    assert!(native.get_walking());
    let wall = check_body(&mut native, &live, 17)?;
    assert!(wall > 0);
    let mut detoured = false;
    for _ in 0..240 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        check(&native, &live)?;
        let position = native.get_actor();
        detoured |= position.z.abs() > 0.5;
        assert_ne!(native.get_actor_cell(), 17);
        assert!(position.y < 0.5);
        if native.get_collected() {
            break;
        }
    }
    assert!(detoured);
    assert!(native.get_collected(), "{}", native.get_status());
    assert_eq!(native.get_actor_cell(), 18);
    assert_eq!(native.get_character(), body);
    assert_eq!(check_body(&mut native, &live, 17)?, wall);
    Ok(())
}

#[test]
fn rejects_invalid_object_lines_and_preserves_the_previous_stage() -> TestResult {
    let (mut native, live) = pair()?;
    let valid = native.invoke_export_stage();
    for (kind, text, line) in [
        (
            "duplicate",
            valid.replace("pickup cell-pack", "pickup hero"),
            8,
        ),
        ("wall", valid.replace("cell-pack 3 2", "cell-pack 0 0"), 8),
        ("column", valid.replace("cell-pack 3 2", "cell-pack 7 2"), 8),
        (
            "integer range",
            valid.replace("cell-pack 3 2", "cell-pack 3 9223372036854775807"),
            8,
        ),
        (
            "kind",
            valid.replace("pickup cell-pack", "unknown cell-pack"),
            8,
        ),
        ("section", format!("{valid}\n[markers]"), 11),
    ] {
        load(&mut native, &live, &text, false)?;
        assert_eq!(
            native.get_status(),
            format!("Stage line {line} rejected"),
            "{kind}"
        );
        assert_eq!(native.get_revision(), 1);
        assert_eq!(native.invoke_export_stage(), valid);
    }
    load(&mut native, &live, "S . G\r\n. . .", true)?;
    assert_eq!(native.get_actor_cell(), 0);
    assert!(!native.get_supply_found());
    assert_eq!(native.invoke_export_stage(), "S . G\n. . .");
    Ok(())
}

#[test]
fn a_wall_stroke_has_one_revision_and_rejects_invalid_drafts_atomically() -> TestResult {
    let (mut native, live) = pair()?;
    let original = native.invoke_export_stage();
    let border = check_body(&mut native, &live, 0)?;
    assert!(border > 0);

    paint(&mut native, &live, 18, 16, true, false)?;
    assert_eq!(native.get_status(), "Marker protects this tile");
    assert_eq!(check_body(&mut native, &live, 16)?, 0);
    assert!(check_body(&mut native, &live, 18)? == 0);
    paint(&mut native, &live, 11, 25, true, false)?;
    assert_eq!(
        native.get_status(),
        "The entrance needs a route to the exit"
    );
    assert_eq!(native.get_revision(), 1);
    assert!(!native.get_can_undo());
    assert_eq!(native.invoke_export_stage(), original);

    paint(&mut native, &live, 24, 22, true, true)?;
    assert_eq!((native.get_revision(), native.get_changes()), (2, 2));
    let wall = check_body(&mut native, &live, 22)?;
    assert!(wall > 0);
    for cell in [23, 24] {
        assert_eq!(check_body(&mut native, &live, cell)?, wall);
    }
    assert_eq!(check_body(&mut native, &live, 0)?, border);
    let with_wall = native.invoke_export_stage();

    history(&mut native, &live, false, true)?;
    assert_eq!(native.invoke_export_stage(), original);
    assert_eq!(check_body(&mut native, &live, 23)?, 0);
    assert!(!native.get_can_undo() && native.get_can_redo());
    paint(&mut native, &live, 22, 24, false, false)?;
    assert!(native.get_can_redo());
    history(&mut native, &live, true, true)?;
    assert_eq!(native.invoke_export_stage(), with_wall);
    assert!(check_body(&mut native, &live, 23)? > 0);
    assert_eq!(check_body(&mut native, &live, 0)?, border);

    history(&mut native, &live, false, true)?;
    paint(&mut native, &live, 8, 8, true, true)?;
    history(&mut native, &live, true, false)?;
    assert_eq!(check_body(&mut native, &live, 23)?, 0);
    assert!(!native.get_can_redo());
    Ok(())
}

#[test]
fn a_batch_can_move_a_marker_and_wall_off_its_old_cell_in_either_mode() -> TestResult {
    let (mut native, live) = pair()?;
    let initial = native.invoke_export_stage();
    assert!(native.invoke_move_and_seal(18));
    assert_eq!(
        live.invoke("move-and-seal", &[18_i64.into()])?,
        Some(true.into())
    );
    check(&native, &live)?;
    assert_eq!((native.get_supply_cell(), native.get_revision()), (18, 2));
    assert!(check_body(&mut native, &live, 17)? > 0);
    let changed = native.invoke_export_stage();
    assert!(changed.contains("pickup cell-pack 4 2 battery"));

    history(&mut native, &live, false, true)?;
    assert_eq!(native.get_supply_cell(), 17);
    assert_eq!(check_body(&mut native, &live, 17)?, 0);
    assert_eq!(native.invoke_export_stage(), initial);
    history(&mut native, &live, true, true)?;
    assert_eq!(native.invoke_export_stage(), changed);
    assert!(native.invoke_import_stage(changed.clone()));
    assert_eq!(
        live.invoke("import-stage", &[Value::String(changed)])?,
        Some(true.into())
    );
    check(&native, &live)?;
    assert!(!native.get_can_undo() && !native.get_can_redo());
    Ok(())
}

#[test]
fn artwork_round_trips_with_undo_history_and_keeps_the_physical_route() -> TestResult {
    let (mut native, live) = pair()?;
    let original = native.invoke_export_stage();
    assert!(!original.contains("[layer"));
    let terrain = native.get_terrain_revision();
    let body = native.get_character();
    let border = check_body(&mut native, &live, 0)?;
    assert!(native.invoke_plan());
    assert_eq!(live.invoke("plan", &[])?, Some(true.into()));
    native.invoke_advance();
    live.invoke("advance", &[])?;
    check(&native, &live)?;
    let before_paint = native.get_actor();

    for (id, above, frame, transform) in [
        ("decals", false, 0_i64, 6_i64),
        ("canopy", true, 3_i64, 5_i64),
    ] {
        assert!(native.invoke_paint_transformed_art(15, 16, above, frame, transform));
        assert_eq!(
            live.invoke(
                "paint-transformed-art",
                &[
                    15_i64.into(),
                    16_i64.into(),
                    above.into(),
                    frame.into(),
                    transform.into()
                ],
            )?,
            Some(true.into())
        );
        check(&native, &live)?;
        assert_eq!(native.invoke_art_frame_at(id.into(), 15), frame);
        assert_eq!(native.invoke_art_frame_at(id.into(), 16), frame);
        assert_eq!(native.invoke_art_transform_at(id.into(), 16), transform);
        assert_eq!(
            live.invoke("art-transform-at", &[id.to_owned().into(), 16_i64.into()])?,
            Some(transform.into())
        );
        assert_eq!(native.get_actor(), before_paint);
        assert_eq!(native.get_terrain_revision(), terrain);
        assert!(native.get_walking());
    }
    assert_eq!((native.get_layer_count(), native.get_revision()), (2, 3));
    assert_eq!(check_body(&mut native, &live, 0)?, border);
    assert_eq!(check_body(&mut native, &live, 15)?, 0);
    let decorated = native.invoke_export_stage();
    assert!(decorated.contains("[layer decals below]"));
    assert!(decorated.contains("[layer canopy above]"));
    assert!(decorated.contains("0@6 0@6"));
    assert!(decorated.contains("3@5 3@5"));
    assert_eq!(
        live.invoke("export-stage", &[])?,
        Some(decorated.clone().into())
    );

    history(&mut native, &live, false, true)?;
    assert_eq!(native.get_layer_count(), 1);
    assert_eq!(native.invoke_art_frame_at("canopy".into(), 15), -1);
    history(&mut native, &live, true, true)?;
    assert_eq!(native.invoke_export_stage(), decorated);
    assert_eq!(native.get_terrain_revision(), terrain);

    for _ in 0..240 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        check(&native, &live)?;
        if native.get_collected() {
            break;
        }
    }
    assert!(native.get_collected());
    assert_eq!(native.get_character(), body);
    assert_eq!(native.get_terrain_revision(), terrain);
    assert_eq!(native.get_actor_cell(), 17);
    assert_eq!(native.invoke_export_stage(), decorated);

    let invalid = decorated.replace("[layer canopy above]", "[layer decals above]");
    load(&mut native, &live, &invalid, false)?;
    assert_eq!(native.invoke_export_stage(), decorated);
    assert_eq!(native.get_terrain_revision(), terrain);
    for invalid in [
        decorated.replacen("0@6", "0@8", 1),
        decorated.replacen("0@6", ".@6", 1),
        decorated.replacen("0@6", "0@", 1),
    ] {
        load(&mut native, &live, &invalid, false)?;
        assert_eq!(native.invoke_export_stage(), decorated);
        assert_eq!(native.get_terrain_revision(), terrain);
    }
    load(&mut native, &live, &decorated, true)?;
    assert_eq!(native.get_layer_count(), 2);
    assert_eq!(native.invoke_art_frame_at("canopy".into(), 16), 3);
    assert_eq!(native.invoke_art_transform_at("canopy".into(), 16), 5);
    assert_eq!(native.invoke_export_stage(), decorated);
    assert!(!native.get_can_undo());
    load(&mut native, &live, &original, true)?;
    assert_eq!(native.get_layer_count(), 0);
    Ok(())
}
