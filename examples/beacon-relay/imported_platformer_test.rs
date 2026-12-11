use imported_platformer_ui::ImportedPlatformStage;

#[test]
fn the_imported_atlas_collision_and_route_agree_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "examples/beacon-relay/imported_platformer/stage.xr";
    let source = include_str!("imported_platformer/stage.xr");
    let preview = xrack_compiler::prepare_preview(source, path, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, path, None)?;
    let live = program.create("ImportedPlatformStage")?;
    let mut native = ImportedPlatformStage::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;

    let tiles = native.model_tiles().snapshot();
    assert_eq!(tiles, live.int_model("tiles")?.snapshot());
    assert_eq!((tiles[28], tiles[51], tiles[54]), (2, 3, 4));
    let artwork = native
        .model_artwork()
        .row_at(0)
        .ok_or("missing artwork layer")?;
    assert_eq!(artwork.frames.row_at(51), Some(2));
    assert_eq!(artwork.frames.row_at(54), Some(2));
    assert_eq!(artwork.transforms.row_at(54), Some(1));

    assert!(native.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    for (east, expected) in [(true, 420.0), (false, 60.0)] {
        assert!(native.invoke_go(east));
        assert_eq!(live.invoke("go", &[east.into()])?, Some(true.into()));
        for _ in 0..420 {
            native.invoke_advance();
            live.invoke("advance", &[])?;
            assert_eq!(live.get("position")?, native.get_position().into());
            assert_eq!(live.get("support")?, native.get_support().into());
            if !native.get_moving() {
                break;
            }
        }
        assert!(native.get_arrived());
        assert_eq!(live.get("arrived")?, true.into());
        assert!((native.get_position().x.0 - expected).abs() < 1e-6);
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn a_recompiled_stage_resumes_a_safe_position_and_replans_against_the_new_exit()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "examples/beacon-relay/imported_platformer/stage.xr";
    let source = include_str!("imported_platformer/stage.xr");
    let preview = xrack_compiler::prepare_preview(source, path, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, path, None)?;
    let before = program.create("ImportedPlatformStage")?;
    let mut native = ImportedPlatformStage::new();
    native.set_realtime(false);
    before.set("realtime", false.into())?;
    assert!(native.invoke_go(true));
    assert_eq!(before.invoke("go", &[true.into()])?, Some(true.into()));
    for _ in 0..27 {
        native.invoke_advance();
        before.invoke("advance", &[])?;
    }
    let position = native.get_position();
    let mut exit = native.get_exit();
    exit.x.0 = 380.0;
    assert!(position.x.0 > 60.0 && native.get_moving());

    let live = program.create("ImportedPlatformStage")?;
    live.restore_preview_state(&before)?;
    live.set("exit", exit.into())?;
    let mut updated = ImportedPlatformStage::new();
    updated.set_exit(exit);
    updated.set_run_state(native.get_run_state());
    assert!(updated.invoke_resume());
    assert_eq!(live.invoke("resume", &[])?, Some(true.into()));
    assert_eq!(updated.get_position(), position);
    assert_eq!(live.get("position")?, position.into());

    for _ in 0..420 {
        updated.invoke_tick(1.0 / 60.0);
        live.invoke("tick", &[(1.0_f64 / 60.0).into()])?;
        assert_eq!(live.get("position")?, updated.get_position().into());
        if updated.get_arrived() {
            break;
        }
    }
    assert!(updated.get_arrived());
    assert!((updated.get_position().x.0 - 380.0).abs() <= 1e-6);
    assert_eq!(live.take_error(), None);

    let mut blocked = ImportedPlatformStage::new();
    blocked.set_run_state(updated.get_run_state());
    let fresh = program.create("ImportedPlatformStage")?;
    fresh.restore_preview_state(&live)?;
    fresh.set("exit", blocked.get_exit().into())?;
    let mut tiles = updated.model_tiles().snapshot();
    tiles[4 * 12 + 9] = 1;
    blocked.set_tiles(tiles.clone());
    fresh.set("tiles", xrack_interpreter::HostValue::IntList(tiles))?;
    assert!(blocked.invoke_resume());
    assert_eq!(fresh.invoke("resume", &[])?, Some(true.into()));
    assert!((blocked.get_position().x.0 - 60.0).abs() <= 1e-6);
    assert_eq!(fresh.get("position")?, blocked.get_position().into());
    Ok(())
}

#[test]
fn pickups_checkpoint_and_hazard_survive_a_resume_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use imported_platformer_objects_ui::ImportedPlatformStage as Game;

    let filename = "examples/beacon-relay/imported_platformer_objects/stage.xr";
    let source = include_str!("imported_platformer_objects/stage.xr");
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        filename,
        None,
    )?;
    let live = program.create("ImportedPlatformStage")?;
    let mut native = Game::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    assert!(native.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));

    let step = |native: &mut Game,
                live: &xrack_interpreter::Instance,
                seconds: f64,
                jump: bool|
     -> Result<(), Box<dyn std::error::Error>> {
        native.invoke_step_rover(seconds, 1.0, jump, false);
        live.invoke(
            "step-rover",
            &[seconds.into(), 1.0_f64.into(), jump.into(), false.into()],
        )?;
        assert_eq!(live.get("position")?, native.get_position().into());
        assert_eq!(
            live.get("checkpoint-id")?,
            native.get_checkpoint_id().into()
        );
        assert_eq!(live.get("pickups")?, native.get_pickups().into());
        assert_eq!(live.get("respawns")?, native.get_respawns().into());
        Ok(())
    };
    let clock = 1.0 / 60.0;
    for _ in 0..230 {
        step(&mut native, &live, clock, false)?;
        if native.get_respawns() == 1 {
            break;
        }
    }
    assert_eq!(native.get_respawns(), 1);
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(native.get_checkpoint_id(), "Cache");
    assert!((native.get_position().x.0 - 101.0).abs() < 1e-6);

    let mut restored = Game::new();
    restored.set_run_state(native.get_run_state());
    restored.set_realtime(false);
    let resumed = program.create("ImportedPlatformStage")?;
    resumed.restore_preview_state(&live)?;

    let objects = restored.model_objects();
    let mut checkpoint = objects.row_at(1).ok_or("missing checkpoint")?;
    checkpoint.position.x.0 = 106.0;
    let position = checkpoint.position;
    assert!(objects.set_row(1, checkpoint));
    let objects = resumed.record_model("objects")?;
    let checkpoint = objects
        .model()
        .row_at(1)
        .ok_or("missing interpreted checkpoint")?;
    assert!(objects.model().set_row(
        1,
        checkpoint.with_overrides(vec![("position", position.into())])
    ));
    assert!(restored.invoke_resume());
    assert_eq!(resumed.invoke("resume", &[])?, Some(true.into()));
    assert_eq!(restored.get_pickups(), 1);
    assert_eq!(restored.get_checkpoint_id(), "Cache");
    assert_eq!(restored.get_respawns(), 1);

    for _ in 0..230 {
        step(&mut restored, &resumed, clock, false)?;
        if restored.get_position().x.0 >= 285.0 {
            break;
        }
    }
    assert!(restored.get_position().x.0 >= 285.0);
    // One long step sweeps across the hazard and the second pickup. The earlier
    // hazard must stop the sweep before the pickup can be granted.
    step(&mut restored, &resumed, 1.0, false)?;
    assert_eq!(restored.get_respawns(), 2);
    assert_eq!(restored.get_pickups(), 1);
    assert!((restored.get_position().x.0 - 106.0).abs() < 1e-6);

    for _ in 0..230 {
        step(&mut restored, &resumed, clock, false)?;
        if restored.get_position().x.0 >= 285.0 {
            break;
        }
    }
    step(&mut restored, &resumed, clock, true)?;
    for _ in 0..120 {
        step(&mut restored, &resumed, clock, false)?;
        if restored.get_arrived() {
            break;
        }
    }
    assert!(restored.get_arrived());
    assert_eq!(restored.get_pickups(), 2);
    assert_eq!(restored.get_respawns(), 2);
    assert_eq!(resumed.take_error(), None);
    Ok(())
}
