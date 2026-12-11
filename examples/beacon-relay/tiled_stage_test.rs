use stage_campaign_ui::{BranchingStageCampaignDemo, StageCampaignDemo};
use tiled_player_ui::{
    DoorTrial, ImportedMultiStage, ImportedStage, ImportedWeightedStage, PortalCrossing,
    PortalRelay,
};
use xrack_assets::decode_png;

#[test]
fn branching_campaign_restores_a_route_and_waits_for_both_branches()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/stage-campaign.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("stage-campaign.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("BranchingStageCampaignDemo")?;
    let mut native = BranchingStageCampaignDemo::new();

    let finish = |native: &mut BranchingStageCampaignDemo,
                  live: &xrack_interpreter::Instance,
                  guided: bool,
                  count: i64|
     -> Result<(), Box<dyn std::error::Error>> {
        let (started, callback) = if guided {
            (native.invoke_guide_to_exit(), "guide-to-exit")
        } else {
            (native.invoke_go_to_exit(), "go-to-exit")
        };
        assert!(started);
        assert_eq!(live.invoke(callback, &[])?, Some(true.into()));
        for _ in 0..360 {
            native.invoke_advance();
            live.invoke("advance", &[])?;
            assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
            if !native.get_walking() {
                break;
            }
        }
        assert!(native.get_level_cleared());
        assert_eq!(native.get_completed_count(), count);
        assert_eq!(live.get("completed-count")?, count.into());
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    let play = |native: &mut BranchingStageCampaignDemo,
                live: &xrack_interpreter::Instance,
                id: &str,
                accepted: bool|
     -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(native.invoke_play_stage(id.to_owned()), accepted);
        assert_eq!(
            live.invoke("play-stage", &[id.to_owned().into()])?,
            Some(accepted.into())
        );
        assert_eq!(live.get("level-id")?, native.get_level_id().into());
        Ok(())
    };

    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    play(&mut native, &live, "crossing", false)?;
    finish(&mut native, &live, true, 1)?;
    play(&mut native, &live, "crossing", true)?;
    finish(&mut native, &live, false, 2)?;
    play(&mut native, &live, "relay", false)?;
    let saved = native.invoke_export_save();
    assert_eq!(live.invoke("export-save", &[])?, Some(saved.clone().into()));
    let progress = saved
        .iter()
        .position(|token| token == "xrack-campaign-3")
        .ok_or("Missing branching campaign version")?;
    assert_eq!(
        &saved[progress + 1..progress + 5],
        ["crossing", "cleared", "doors", "crossing"]
    );

    let mut invalid = saved.clone();
    invalid.swap(progress + 3, progress + 4);
    let revision = native.get_revision();
    assert!(!native.invoke_import_save(invalid.clone()));
    assert_eq!(
        live.invoke("import-save", &[invalid.into()])?,
        Some(false.into())
    );
    assert_eq!(native.get_revision(), revision);
    assert_eq!(live.get("revision")?, revision.into());

    let mut resumed = BranchingStageCampaignDemo::new();
    let fresh = program.create("BranchingStageCampaignDemo")?;
    assert!(resumed.invoke_import_save(saved.clone()));
    assert_eq!(
        fresh.invoke("import-save", &[saved.into()])?,
        Some(true.into())
    );
    assert_eq!(resumed.get_level_id(), "crossing");
    assert_eq!(resumed.get_checkpoint_id(), "dock");
    assert_eq!(fresh.get("checkpoint-id")?, "dock".to_owned().into());
    assert!(resumed.invoke_advance_level());
    assert_eq!(fresh.invoke("advance-level", &[])?, Some(true.into()));
    assert_eq!(resumed.get_level_id(), "one-way");
    finish(&mut resumed, &fresh, true, 3)?;
    play(&mut resumed, &fresh, "relay", true)?;
    finish(&mut resumed, &fresh, false, 4)?;
    assert!(resumed.get_campaign_finished());
    assert_eq!(fresh.get("campaign-finished")?, true.into());

    // A live run retains its frozen rules when a new authoring change is cyclic.
    let requirements = resumed.model_requirements();
    let mut first = requirements.row_at(0).ok_or("Missing first prerequisite")?;
    first.prerequisite = "relay".to_owned();
    assert!(requirements.set_row(0, first));
    let requirements = fresh.record_model("requirements")?;
    let first = requirements
        .model()
        .row_at(0)
        .ok_or("Missing interpreted prerequisite")?;
    assert!(requirements.model().set_row(
        0,
        first.with_overrides(vec![("prerequisite", "relay".to_owned().into()),])
    ));
    assert!(!resumed.invoke_start_campaign());
    assert_eq!(fresh.invoke("start-campaign", &[])?, Some(false.into()));
    assert!(resumed.get_campaign_finished());
    assert_eq!(fresh.get("campaign-finished")?, true.into());
    play(&mut resumed, &fresh, "one-way", true)?;
    Ok(())
}

#[test]
fn tiled_campaign_unlocks_stages_and_restores_the_current_checkpoint()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/stage-campaign.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("stage-campaign.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("StageCampaignDemo")?;
    let mut native = StageCampaignDemo::new();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    assert_eq!(native.get_level_count(), 3);
    assert_eq!(live.get("level-count")?, 3_i64.into());
    assert!(!native.invoke_play_stage("one-way".into()));
    assert_eq!(
        live.invoke("play-stage", &["one-way".to_owned().into()])?,
        Some(false.into())
    );
    assert!(!native.invoke_advance_level());
    assert_eq!(live.invoke("advance-level", &[])?, Some(false.into()));

    let clear = |native: &mut StageCampaignDemo,
                 index: i64,
                 id: &str|
     -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(native.get_level_id(), id);
        assert_eq!(live.get("level-id")?, id.to_owned().into());
        assert_eq!(native.get_level_index(), index);
        assert!(!native.get_level_cleared());
        let route = if id == "crossing" {
            assert!(native.invoke_go_to_exit());
            "go-to-exit"
        } else {
            assert!(native.invoke_guide_to_exit());
            "guide-to-exit"
        };
        assert_eq!(live.invoke(route, &[])?, Some(true.into()));
        for _ in 0..360 {
            native.invoke_advance();
            live.invoke("advance", &[])?;
            assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
            if !native.get_walking() {
                break;
            }
        }
        assert!(native.get_reached_exit() && native.get_level_cleared());
        assert_eq!(live.get("level-cleared")?, true.into());
        assert_eq!(native.get_completed_count(), index + 1);
        assert_eq!(live.get("completed-count")?, (index + 1).into());
        assert_eq!(native.get_can_advance(), index < 2);
        assert_eq!(live.get("can-advance")?, (index < 2).into());
        Ok(())
    };

    clear(&mut native, 0, "doors")?;
    let saved = native.invoke_export_save();
    assert_eq!(live.invoke("export-save", &[])?, Some(saved.clone().into()));
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("campaign.save.json");
    checkpoint_storage::write(&file, &saved)?;
    let saved = checkpoint_storage::read(&file)?;

    assert!(native.invoke_advance_level());
    assert_eq!(live.invoke("advance-level", &[])?, Some(true.into()));
    for (old, new) in [
        ("relay-trials", "other-campaign"),
        ("dock", "missing-checkpoint"),
    ] {
        let mut invalid = saved.clone();
        let token = invalid
            .iter_mut()
            .find(|token| token.as_str() == old)
            .ok_or_else(|| format!("Missing saved token {old}"))?;
        *token = new.to_owned();
        let revision = native.get_revision();
        assert!(!native.invoke_import_save(invalid.clone()));
        assert_eq!(
            live.invoke("import-save", &[invalid.into()])?,
            Some(false.into())
        );
        assert_eq!(native.get_level_id(), "one-way");
        assert_eq!(live.get("level-id")?, "one-way".to_owned().into());
        assert_eq!(native.get_revision(), revision);
        assert_eq!(live.get("revision")?, revision.into());
    }
    clear(&mut native, 1, "one-way")?;
    assert!(native.invoke_advance_level());
    assert_eq!(live.invoke("advance-level", &[])?, Some(true.into()));
    clear(&mut native, 2, "crossing")?;
    assert!(native.get_campaign_finished());
    assert_eq!(live.get("campaign-finished")?, true.into());
    assert!(!native.invoke_advance_level());
    assert_eq!(live.invoke("advance-level", &[])?, Some(false.into()));

    let mut restored = StageCampaignDemo::new();
    let fresh = program.create("StageCampaignDemo")?;
    assert!(restored.invoke_import_save(saved.clone()));
    assert_eq!(
        fresh.invoke("import-save", &[saved.clone().into()])?,
        Some(true.into())
    );
    assert_eq!(restored.get_level_id(), "doors");
    assert_eq!(restored.get_checkpoint_id(), "dock");
    assert_eq!(fresh.get("checkpoint-id")?, "dock".to_owned().into());
    assert_eq!(restored.get_actor_cell(), 14);
    assert_eq!(fresh.get("actor-cell")?, 14_i64.into());
    assert_eq!(restored.get_pickups(), 1);
    assert_eq!(fresh.get("pickups")?, 1_i64.into());
    assert_eq!(restored.get_opened_door_count(), 1);
    assert_eq!(fresh.get("opened-door-count")?, 1_i64.into());
    assert!(restored.get_can_advance());
    assert_eq!(fresh.get("can-advance")?, true.into());
    assert_eq!(restored.invoke_export_save(), saved);
    assert_eq!(
        fresh.invoke("export-save", &[])?,
        Some(saved.clone().into())
    );

    assert!(restored.invoke_restart_stage());
    assert_eq!(fresh.invoke("restart-stage", &[])?, Some(true.into()));
    assert_eq!(restored.get_completed_count(), 1);
    assert_eq!(fresh.get("completed-count")?, 1_i64.into());
    assert_eq!(restored.get_opened_door_count(), 0);
    assert_eq!(fresh.get("opened-door-count")?, 0_i64.into());
    assert!(restored.invoke_play_stage("one-way".into()));
    assert_eq!(
        fresh.invoke("play-stage", &["one-way".to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(live.take_error(), None);
    assert_eq!(fresh.take_error(), None);

    let mut broken = StageCampaignDemo::new();
    let interpreted = program.create("StageCampaignDemo")?;
    let invalid = "Invalid tiles";
    let stages = broken.model_stages();
    let mut second = stages.row_at(1).ok_or("Missing second campaign stage")?;
    second.contents = invalid.to_owned();
    assert!(stages.set_row(1, second));
    let stages = interpreted.record_model("stages")?;
    let second = stages
        .model()
        .row_at(1)
        .ok_or("Missing interpreted campaign stage")?;
    assert!(stages.model().set_row(
        1,
        second.with_overrides(vec![("contents", invalid.to_owned().into())])
    ));
    assert!(broken.invoke_start_campaign());
    assert_eq!(
        interpreted.invoke("start-campaign", &[])?,
        Some(true.into())
    );
    assert!(broken.invoke_guide_to_exit());
    assert_eq!(interpreted.invoke("guide-to-exit", &[])?, Some(true.into()));
    for _ in 0..360 {
        broken.invoke_advance();
        interpreted.invoke("advance", &[])?;
        if !broken.get_walking() {
            break;
        }
    }
    assert!(broken.get_can_advance());
    assert_eq!(interpreted.get("can-advance")?, true.into());
    let revision = broken.get_revision();
    assert!(!broken.invoke_advance_level());
    assert_eq!(
        interpreted.invoke("advance-level", &[])?,
        Some(false.into())
    );
    assert_eq!(broken.get_level_id(), "doors");
    assert_eq!(interpreted.get("level-id")?, "doors".to_owned().into());
    assert_eq!(broken.get_revision(), revision);
    assert_eq!(interpreted.get("revision")?, revision.into());
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn authored_portals_land_once_and_remain_reusable_after_a_live_retarget()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("PortalRelay")?;
    let mut native = PortalRelay::new();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    let source = include_str!("portal-relay.xrstage").trim_end();
    assert_eq!(native.invoke_export_stage(), source);
    assert_eq!(
        live.invoke("export-stage", &[])?,
        Some(source.to_owned().into())
    );

    let walk = |native: &mut PortalRelay,
                target: i64,
                arrival: i64|
     -> Result<(), Box<dyn std::error::Error>> {
        assert!(native.invoke_go(target));
        assert_eq!(live.invoke("go", &[target.into()])?, Some(true.into()));
        for _ in 0..240 {
            native.invoke_advance();
            live.invoke("advance", &[])?;
            assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
            assert_eq!(live.get("transits")?, native.get_transits().into());
            assert_eq!(live.get("pickups")?, native.get_pickups().into());
            if !native.get_walking() {
                break;
            }
        }
        assert!(!native.get_walking());
        assert_eq!(native.get_actor_cell(), arrival);
        assert_eq!(live.get("landing")?, native.get_landing().into());
        assert_eq!(live.get("last-portal")?, native.get_last_portal().into());
        Ok(())
    };
    walk(&mut native, 1, 19)?;
    assert_eq!(native.get_transits(), 1);
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(native.get_landing(), "east");
    assert_eq!(native.get_last_portal(), "west");
    walk(&mut native, 18, 18)?;
    assert_eq!(native.get_transits(), 1);
    walk(&mut native, 19, 1)?;
    assert_eq!(native.get_transits(), 2);
    assert_eq!(native.get_last_portal(), "east");

    for invalid in [
        source.replace("west 1 0 east", "west 1 0 missing"),
        source.replace("west 1 0 east", "west 1 0 west"),
        source.replace("west 1 0 east", "west 1 0 charge"),
        format!("{source}\nportal overlap 1 0 east"),
    ] {
        assert!(!native.invoke_reload_stage(invalid.as_str().into()));
        assert_eq!(
            live.invoke("reload-stage", &[invalid.into()])?,
            Some(false.into())
        );
        assert_eq!(native.invoke_export_stage(), source);
        assert_eq!(native.get_actor_cell(), 1);
    }
    let draft = source.replace("portal west 1 0 east", "portal west 1 0 overlook");
    assert!(native.invoke_reload_stage(draft.clone()));
    assert_eq!(
        live.invoke("reload-stage", &[draft.into()])?,
        Some(true.into())
    );
    assert_eq!(native.get_actor_cell(), 1);
    assert_eq!(native.get_transits(), 2);
    walk(&mut native, 0, 0)?;
    walk(&mut native, 1, 12)?;
    assert_eq!(native.get_transits(), 3);
    assert_eq!(native.get_landing(), "overlook");
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn routes_cross_disconnected_rooms_and_replan_after_a_live_portal_edit()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("PortalCrossing")?;
    let mut native = PortalCrossing::new();
    let source = include_str!("portal-crossing.xrstage").trim_end();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    assert_eq!(native.invoke_export_stage(), source);
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    let first = native.model_route().snapshot();
    assert_eq!(&first[..7], &[0, 1, -1, 12, 13, -1, 24]);
    assert_eq!(
        live.get("route")?,
        xrack_interpreter::HostValue::IntList(first)
    );
    let tick = |native: &mut PortalCrossing| -> Result<(), Box<dyn std::error::Error>> {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
        assert_eq!(live.get("transits")?, native.get_transits().into());
        assert_eq!(live.get("pickups")?, native.get_pickups().into());
        assert_eq!(live.get("walking")?, native.get_walking().into());
        Ok(())
    };
    for _ in 0..240 {
        tick(&mut native)?;
        if native.get_transits() == 1 {
            break;
        }
    }
    assert_eq!(native.get_actor_cell(), 12);
    assert_eq!(native.get_pickups(), 1);
    assert!(native.get_walking());

    let blocked = source.replace("gate-two 4 1 landing-two", "gate-two 4 1 landing-one");
    assert!(!native.invoke_reload_stage(blocked.as_str().into()));
    assert_eq!(
        live.invoke("reload-stage", &[blocked.into()])?,
        Some(false.into())
    );
    assert_eq!(native.invoke_export_stage(), source);
    assert!(native.get_walking());
    let edited = source.replace("gate-two 4 1 landing-two", "gate-two 4 1 platform");
    assert!(native.invoke_reload_stage(edited.as_str().into()));
    assert_eq!(
        live.invoke("reload-stage", &[edited.into()])?,
        Some(true.into())
    );
    assert_eq!(native.get_actor_cell(), 12);
    assert_eq!(native.get_destination(), 8);
    assert_eq!(&native.model_route().snapshot()[..4], &[12, 13, -1, 15]);

    for _ in 0..360 {
        tick(&mut native)?;
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(live.get("reached-exit")?, true.into());
    assert_eq!(native.get_actor_cell(), 8);
    assert_eq!(native.get_transits(), 2);
    assert_eq!(native.get_landing(), "platform");
    assert_eq!(native.get_pickups(), 1);
    assert!(!native.invoke_go(0));
    assert_eq!(live.invoke("go", &[0_i64.into()])?, Some(false.into()));
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn checkpoint_respawn_uses_the_latest_authored_cell_without_losing_pickups()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("PortalCrossing")?;
    let mut native = PortalCrossing::new();
    let check = |native: &PortalCrossing| -> Result<(), Box<dyn std::error::Error>> {
        for (name, value) in [
            ("actor-cell", native.get_actor_cell()),
            ("checkpoint-cell", native.get_checkpoint_cell()),
            ("pickups", native.get_pickups()),
            ("respawns", native.get_respawns()),
            (
                "checkpoint-activations",
                native.get_checkpoint_activations(),
            ),
            ("last-spawn", native.get_last_spawn()),
        ] {
            assert_eq!(live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(
            live.get("checkpoint-id")?,
            native.get_checkpoint_id().into()
        );
        assert_eq!(live.get("walking")?, native.get_walking().into());
        assert_eq!(live.get("reached-exit")?, native.get_reached_exit().into());
        Ok(())
    };
    let respawn = |native: &mut PortalCrossing,
                   cell: i64,
                   pickups: i64|
     -> Result<(), Box<dyn std::error::Error>> {
        assert!(native.invoke_respawn());
        assert_eq!(live.invoke("respawn", &[])?, Some(true.into()));
        check(native)?;
        assert_eq!(
            (native.get_actor_cell(), native.get_pickups()),
            (cell, pickups)
        );
        assert_eq!(native.get_last_spawn(), cell);
        assert!(!native.get_walking() && !native.get_reached_exit());
        Ok(())
    };
    let reload = |native: &mut PortalCrossing,
                  text: &str,
                  accepted: bool|
     -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(native.invoke_reload_stage(text.into()), accepted);
        assert_eq!(
            live.invoke("reload-stage", &[text.to_owned().into()])?,
            Some(accepted.into())
        );
        check(native)
    };

    assert!(!native.invoke_respawn());
    assert_eq!(live.invoke("respawn", &[])?, Some(false.into()));
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    respawn(&mut native, 0, 0)?;
    assert_eq!(native.get_checkpoint_cell(), -1);
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    for _ in 0..360 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        check(&native)?;
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(native.get_checkpoint_id(), "dock");
    assert_eq!(native.get_checkpoint_activations(), 1);
    respawn(&mut native, 12, 1)?;
    assert_eq!(native.get_checkpoint_activations(), 1);

    let source = include_str!("portal-crossing.xrstage").trim_end();
    let moved = source.replace("checkpoint dock 3 1", "checkpoint dock 4 2");
    reload(&mut native, &moved, true)?;
    assert_eq!(native.get_actor_cell(), 12);
    assert_eq!(native.get_checkpoint_cell(), 22);
    let duplicate = format!("{moved}\ncheckpoint overlap 4 2");
    reload(&mut native, &duplicate, false)?;
    assert_eq!(native.invoke_export_stage(), moved);
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    native.invoke_advance();
    live.invoke("advance", &[])?;
    assert!(native.get_walking());
    respawn(&mut native, 22, 1)?;
    assert_eq!(native.get_checkpoint_activations(), 1);
    let removed = moved.replace("checkpoint dock 4 2\n", "");
    reload(&mut native, &removed, true)?;
    assert_eq!(native.get_checkpoint_id(), "");
    reload(&mut native, &moved, true)?;
    assert_eq!(native.get_checkpoint_cell(), -1);
    respawn(&mut native, 0, 1)?;
    assert_eq!(native.get_respawns(), 4);
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    check(&native)?;
    assert_eq!(native.get_pickups(), 0);
    assert_eq!(native.get_checkpoint_id(), "");
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn save_file_restores_a_named_checkpoint_and_claimed_pickups_in_fresh_players()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("PortalCrossing")?;
    let mut native = PortalCrossing::new();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    for _ in 0..360 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(native.get_checkpoint_id(), "dock");
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(native.get_actor_cell(), 8);
    let saved = native.invoke_export_save();
    assert!(!saved.is_empty());
    assert_eq!(live.invoke("export-save", &[])?, Some(saved.clone().into()));
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("portal.save.json");
    checkpoint_storage::write(&file, &saved)?;
    assert_eq!(checkpoint_storage::read(&file)?, saved);

    let check = |native: &PortalCrossing, live: &xrack_interpreter::Instance, cell: i64| {
        assert_eq!(native.get_actor_cell(), cell);
        assert_eq!(live.get("actor-cell").unwrap(), cell.into());
        assert_eq!(native.get_pickups(), 1);
        assert_eq!(live.get("pickups").unwrap(), 1_i64.into());
        assert_eq!(native.get_checkpoint_id(), "dock");
        assert_eq!(live.get("checkpoint-id").unwrap(), "dock".to_owned().into());
        assert!(!native.get_walking() && !native.get_reached_exit());
    };
    let mut restored = PortalCrossing::new();
    let fresh = program.create("PortalCrossing")?;
    assert!(restored.invoke_import_save(checkpoint_storage::read(&file)?));
    assert_eq!(
        fresh.invoke("import-save", &[saved.clone().into()])?,
        Some(true.into())
    );
    check(&restored, &fresh, 12);
    assert_eq!(restored.get_checkpoint_activations(), 0);
    assert_eq!(fresh.get("checkpoint-activations")?, 0_i64.into());
    assert_eq!(restored.get_respawns(), 0);
    assert_eq!(fresh.get("respawns")?, 0_i64.into());

    let mut foreign = PortalRelay::new();
    let other = program.create("PortalRelay")?;
    assert!(!foreign.invoke_import_save(saved.clone()));
    assert_eq!(
        other.invoke("import-save", &[saved.clone().into()])?,
        Some(false.into())
    );
    assert_eq!(foreign.get_actor_cell(), -1);
    assert_eq!(other.get("actor-cell")?, (-1_i64).into());

    let mut bad_claim = saved.clone();
    let claim = bad_claim
        .iter()
        .position(|token| token == "stage-objects-1")
        .unwrap();
    bad_claim[claim + 1] = "different-stage".into();
    let mut bad_checkpoint = saved.clone();
    let id = bad_checkpoint
        .iter()
        .position(|token| token == "dock")
        .unwrap();
    bad_checkpoint[id] = "missing".into();
    assert!(restored.invoke_go_to_exit());
    assert_eq!(fresh.invoke("go-to-exit", &[])?, Some(true.into()));
    for rejected in [bad_claim, bad_checkpoint] {
        assert!(!restored.invoke_import_save(rejected.clone()));
        assert_eq!(
            fresh.invoke("import-save", &[rejected.into()])?,
            Some(false.into())
        );
        assert!(restored.get_walking());
        assert_eq!(fresh.get("walking")?, true.into());
        assert_eq!(restored.get_actor_cell(), 12);
        assert_eq!(restored.get_pickups(), 1);
    }

    let named_id = "portal-crossing/v1";
    restored.set_save_stage_id(named_id.into());
    fresh.set("save-stage-id", named_id.to_owned().into())?;
    let named = restored.invoke_export_save();
    assert_eq!(
        fresh.invoke("export-save", &[])?,
        Some(named.clone().into())
    );
    let stage = include_str!("portal-crossing.xrstage");
    let moved = stage.replace("checkpoint dock 3 1", "checkpoint dock 4 2");
    assert!(restored.invoke_reload_stage(moved.clone()));
    assert_eq!(
        fresh.invoke("reload-stage", &[moved.into()])?,
        Some(true.into())
    );
    assert!(restored.invoke_import_save(named.clone()));
    assert_eq!(
        fresh.invoke("import-save", &[named.into()])?,
        Some(true.into())
    );
    check(&restored, &fresh, 22);
    assert_eq!(fresh.take_error(), None);
    Ok(())
}

#[test]
fn authored_switch_opens_the_live_door_and_round_trips_its_latch()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("DoorTrial")?;
    let mut native = DoorTrial::new();
    let stage = include_str!("stage-doors.xrstage").trim_end();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    let closed = native.invoke_export_save();
    assert!(!native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(false.into()));
    assert_eq!(native.get_opened_door_count(), 0);
    assert_eq!(native.invoke_export_stage(), stage);
    assert!(!native.invoke_open_door("unknown".into()));
    assert_eq!(
        live.invoke("open-door", &["unknown".to_owned().into()])?,
        Some(false.into())
    );

    let advance = |native: &mut DoorTrial| -> Result<(), Box<dyn std::error::Error>> {
        for _ in 0..280 {
            native.invoke_advance();
            live.invoke("advance", &[])?;
            assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
            assert_eq!(
                live.get("opened-door-count")?,
                native.get_opened_door_count().into()
            );
            assert_eq!(live.get("walking")?, native.get_walking().into());
            if !native.get_walking() {
                return Ok(());
            }
        }
        Err("rover did not reach the target".into())
    };
    assert!(native.invoke_go(11));
    assert_eq!(live.invoke("go", &[11_i64.into()])?, Some(true.into()));
    advance(&mut native)?;
    assert_eq!(native.get_actor_cell(), 11);
    assert_eq!(native.get_opened_door_count(), 1);
    assert_eq!(native.get_door_events(), 1);
    assert_eq!(live.get("door-events")?, 1_i64.into());
    assert_eq!(native.invoke_export_stage(), stage);
    assert_eq!(
        live.invoke("export-stage", &[])?,
        Some(stage.to_owned().into())
    );

    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    advance(&mut native)?;
    assert!(native.get_reached_exit());
    assert_eq!(native.get_pickups(), 1);
    let saved = native.invoke_export_save();
    assert_eq!(live.invoke("export-save", &[])?, Some(saved.clone().into()));
    assert_eq!(saved.last().map(String::as_str), Some("gate"));

    let mut resumed = DoorTrial::new();
    let reopened = program.create("DoorTrial")?;
    assert!(resumed.invoke_import_save(saved.clone()));
    assert_eq!(
        reopened.invoke("import-save", &[saved.clone().into()])?,
        Some(true.into())
    );
    assert_eq!(
        (
            resumed.get_actor_cell(),
            resumed.get_pickups(),
            resumed.get_opened_door_count()
        ),
        (14, 1, 1)
    );
    assert_eq!(reopened.get("opened-door-count")?, 1_i64.into());
    assert_eq!(resumed.get_door_events(), 0);

    let mut malformed = saved;
    *malformed.last_mut().unwrap() = "missing".into();
    assert!(!resumed.invoke_import_save(malformed.clone()));
    assert_eq!(
        reopened.invoke("import-save", &[malformed.into()])?,
        Some(false.into())
    );
    assert_eq!(
        (
            resumed.get_actor_cell(),
            resumed.get_pickups(),
            resumed.get_opened_door_count()
        ),
        (14, 1, 1)
    );

    assert!(resumed.invoke_import_save(closed.clone()));
    assert_eq!(
        reopened.invoke("import-save", &[closed.into()])?,
        Some(true.into())
    );
    assert_eq!(
        (
            resumed.get_actor_cell(),
            resumed.get_pickups(),
            resumed.get_opened_door_count()
        ),
        (9, 0, 0)
    );
    assert!(!resumed.invoke_go_to_exit());
    assert_eq!(reopened.invoke("go-to-exit", &[])?, Some(false.into()));

    let moved = stage.replace("door gate 3 1", "door gate 4 1");
    assert!(native.invoke_reload_stage(moved.clone()));
    assert_eq!(
        live.invoke("reload-stage", &[moved.into()])?,
        Some(true.into())
    );
    assert_eq!(native.get_opened_door_count(), 1);
    assert_eq!(native.get_door_events(), 1);
    assert_eq!(live.take_error(), None);
    assert_eq!(reopened.take_error(), None);
    Ok(())
}

#[test]
fn the_stage_codec_rejects_unreachable_switches_and_one_way_traps()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("DoorTrial")?;
    let mut native = DoorTrial::new();
    let load = |native: &mut DoorTrial,
                stage: &str,
                accepted: bool|
     -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(native.invoke_reload_stage(stage.into()), accepted);
        assert_eq!(
            live.invoke("reload-stage", &[stage.to_owned().into()])?,
            Some(accepted.into())
        );
        Ok(())
    };
    let chained = include_str!("stage-one-way.xrstage").trim_end();
    load(&mut native, chained, true)?;
    let trapped = chained.replace("\nportal return 5 0 home", "");
    load(&mut native, &trapped, false)?;
    let blocking = include_str!("stage-doors.xrstage")
        .replace("switch plate 2 1 gate", "switch plate 4 1 gate");
    load(&mut native, &blocking, false)?;
    assert_eq!(native.invoke_export_stage(), chained);
    assert_eq!(
        live.invoke("export-stage", &[])?,
        Some(chained.to_owned().into())
    );
    native.set_require_authored_route(false);
    live.set("require-authored-route", false.into())?;
    load(&mut native, &blocking, true)?;
    assert!(native.invoke_open_door("gate".into()));
    assert_eq!(
        live.invoke("open-door", &["gate".to_owned().into()])?,
        Some(true.into())
    );
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn guide_follows_switches_and_portals_and_replans_during_an_authored_edit()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("DoorTrial")?;
    let mut native = DoorTrial::new();
    let stage = include_str!("stage-one-way.xrstage");
    assert!(native.invoke_import_stage(stage.into()));
    assert_eq!(
        live.invoke("import-stage", &[stage.to_owned().into()])?,
        Some(true.into())
    );
    assert!(!native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(false.into()));
    assert!(native.invoke_guide_to_exit());
    assert_eq!(live.invoke("guide-to-exit", &[])?, Some(true.into()));
    let route = native.model_route().snapshot();
    assert_eq!(route, [1, 0, -1, 4, 5, -1, 1, 2, -1, 7, 8, 9, 10]);
    assert_eq!(
        live.get("route")?,
        xrack_interpreter::HostValue::IntList(route)
    );

    let moved_return = stage.replace("portal return 5 0 home", "portal return 4 0 home");
    assert!(native.invoke_reload_stage(moved_return.as_str().into()));
    assert_eq!(
        live.invoke("reload-stage", &[moved_return.into()])?,
        Some(true.into())
    );
    let route = native.model_route().snapshot();
    assert_eq!(&route[..8], &[1, 0, -1, 4, 5, 4, -1, 1]);
    assert_eq!(
        live.get("route")?,
        xrack_interpreter::HostValue::IntList(route)
    );
    let mut transits = Vec::new();
    for _ in 0..360 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
        assert_eq!(
            live.get("opened-door-count")?,
            native.get_opened_door_count().into()
        );
        assert_eq!(live.get("walking")?, native.get_walking().into());
        let last = native.get_last_portal().to_string();
        if !last.is_empty() && transits.last() != Some(&last) {
            transits.push(last);
        }
        if native.get_reached_exit() {
            break;
        }
    }
    assert_eq!(transits, ["left", "return", "right"]);
    assert_eq!(native.get_actor_cell(), 10);
    assert_eq!(native.get_door_events(), 1);
    assert!(native.get_reached_exit());
    assert_eq!(live.get("reached-exit")?, true.into());
    assert_eq!(live.take_error(), None);

    let plain = include_str!("stage-doors.xrstage");
    assert!(native.invoke_import_stage(plain.into()));
    assert_eq!(
        live.invoke("import-stage", &[plain.to_owned().into()])?,
        Some(true.into())
    );
    assert!(native.invoke_guide_to_exit());
    assert_eq!(live.invoke("guide-to-exit", &[])?, Some(true.into()));
    for _ in 0..360 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(native.get_actor_cell(), 17);
    assert_eq!(live.get("actor-cell")?, 17_i64.into());
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(live.get("pickups")?, 1_i64.into());
    Ok(())
}

#[test]
fn imported_tiled_stage_plays_to_the_exit_in_both_modes() -> Result<(), Box<dyn std::error::Error>>
{
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("ImportedStage")?;
    let mut native = ImportedStage::new();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));

    let stage = native.invoke_export_stage();
    assert_eq!(stage, include_str!("tiled-stage.xrstage"));
    assert!(stage.contains("0@6 1@2"));
    assert!(stage.contains("2@7"));
    assert_eq!(live.invoke("export-stage", &[])?, Some(stage.into()));
    assert_eq!(native.get_actor_cell(), 14);
    assert!(!native.invoke_go(0));
    assert_eq!(live.invoke("go", &[0_i64.into()])?, Some(false.into()));
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));

    for _ in 0..240 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
        assert_eq!(live.get("pickups")?, native.get_pickups().into());
        assert_eq!(live.get("last-marker")?, native.get_last_marker().into());
        assert_eq!(live.get("reached-exit")?, native.get_reached_exit().into());
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(native.get_actor_cell(), 20);
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(native.get_last_marker(), "relay");
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn authored_entry_objective_and_pickup_change_the_same_game_in_both_modes()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("ImportedStage")?;
    let mut native = ImportedStage::new();
    let draft = ". . . .\nS . . G\n[markers]\nspawn scout 1 1\npickup cell-pack 2 1 battery\n// Keep the canopy\n[layer art above]\n. . 0 .\n. . . .";
    assert!(native.invoke_import_stage(draft.into()));
    assert_eq!(
        live.invoke("import-stage", &[draft.to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(native.get_actor_cell(), 4);
    assert_eq!(live.get("actor-cell")?, 4_i64.into());
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    for _ in 0..240 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
        assert_eq!(live.get("pickups")?, native.get_pickups().into());
        assert_eq!(live.get("last-marker")?, native.get_last_marker().into());
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(live.get("reached-exit")?, true.into());
    assert_eq!(native.get_actor_cell(), 7);
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(native.get_last_marker(), "cell-pack");
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn live_stage_edits_preserve_rover_pickups_and_replan_the_route_in_both_modes()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        filename,
        None,
    )?;
    let live = program.create("ImportedStage")?;
    let mut native = ImportedStage::new();
    let initial =
        "S . . . . . G\n. . . . . . .\n. . . . . . .\n[markers]\npickup battery 1 0 charge";
    assert!(native.invoke_import_stage(initial.into()));
    assert_eq!(
        live.invoke("import-stage", &[initial.to_owned().into()])?,
        Some(true.into())
    );
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    let advance = |native: &mut ImportedStage| -> Result<(), Box<dyn std::error::Error>> {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
        assert_eq!(live.get("pickups")?, native.get_pickups().into());
        assert_eq!(live.get("destination")?, native.get_destination().into());
        assert_eq!(live.get("walking")?, native.get_walking().into());
        Ok(())
    };
    for _ in 0..120 {
        advance(&mut native)?;
        if native.get_pickups() == 1 {
            break;
        }
    }
    assert_eq!(native.get_actor_cell(), 1);
    assert_eq!(native.get_pickups(), 1);
    assert!(native.get_walking());
    let revision = native.get_revision();
    let before = native.invoke_export_stage();

    let occupied = initial
        .replace("S .", "S #")
        .replace("battery 1 0", "battery 4 1");
    assert!(!native.invoke_reload_stage(occupied.as_str().into()));
    assert_eq!(
        live.invoke("reload-stage", &[occupied.into()])?,
        Some(false.into())
    );
    assert_eq!(native.get_revision(), revision);
    assert_eq!(native.invoke_export_stage(), before);
    assert_eq!(live.invoke("export-stage", &[])?, Some(before.into()));
    assert!(native.get_walking());

    let reroute =
        "S . . # . . .\n. . . . . . G\n. . . . . . .\n[markers]\npickup battery 4 1 charge";
    assert!(native.invoke_reload_stage(reroute.into()));
    assert_eq!(
        live.invoke("reload-stage", &[reroute.to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(native.get_actor_cell(), 1);
    assert_eq!(live.get("actor-cell")?, 1_i64.into());
    assert_eq!(native.get_pickups(), 1);
    assert!(native.get_walking());
    assert_eq!(native.get_revision(), revision + 1);
    assert_eq!(native.get_destination(), 13);
    let route = native.model_route().snapshot();
    assert!(route.contains(&11) && !route.contains(&3), "{route:?}");
    assert_eq!(
        live.get("route")?,
        xrack_interpreter::HostValue::IntList(route)
    );
    for _ in 0..360 {
        advance(&mut native)?;
        assert_ne!(native.get_actor_cell(), 3);
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(live.get("reached-exit")?, true.into());
    assert_eq!(native.get_actor_cell(), 13);
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(native.get_last_marker(), "battery");

    let resized = "S . G\n. . .";
    assert!(native.invoke_reload_stage(resized.into()));
    assert_eq!(
        live.invoke("reload-stage", &[resized.to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(native.get_actor_cell(), 0);
    assert_eq!(live.get("actor-cell")?, 0_i64.into());
    assert_eq!(native.get_pickups(), 0);
    assert_eq!(live.get("pickups")?, 0_i64.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn a_mixed_tileset_keeps_pixels_layer_order_and_playability_in_both_modes()
-> Result<(), Box<dyn std::error::Error>> {
    let packed = decode_png(include_bytes!("tiled-multi-atlas.png"))?;
    let rover = decode_png(include_bytes!("rover-atlas.png"))?;
    let terrain = decode_png(include_bytes!("terrain-atlas.png"))?;
    assert_eq!(packed.size, [32, 32]);
    for (frame, (source, x, y)) in [(&rover, 0, 0), (&rover, 0, 16), (&terrain, 16, 0)]
        .into_iter()
        .enumerate()
    {
        let dest_x = frame % 2 * 16;
        let dest_y = frame / 2 * 16;
        for row in 0..16 {
            let from = ((y + row) * source.size[0] as usize + x) * 4;
            let to = ((dest_y + row) * packed.size[0] as usize + dest_x) * 4;
            assert_eq!(&packed.rgba[to..to + 64], &source.rgba[from..from + 64]);
        }
    }
    let unused = (16 * 32 + 16) * 4;
    assert_eq!(&packed.rgba[unused..unused + 4], &[0; 4]);

    let filename = "examples/beacon-relay/tiled-play.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        filename,
        None,
    )?;
    let live = program.create("ImportedMultiStage")?;
    let mut native = ImportedMultiStage::new();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    let stage = native.invoke_export_stage();
    assert_eq!(stage, include_str!("tiled-multi.xrstage"));
    assert!(stage.contains("0@6 2@2") && stage.contains("1@7"));
    assert_eq!(live.invoke("export-stage", &[])?, Some(stage.into()));

    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));
    for _ in 0..240 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
        assert_eq!(live.get("pickups")?, native.get_pickups().into());
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(live.get("reached-exit")?, true.into());
    Ok(())
}

#[test]
fn the_live_terrain_weight_change_replans_from_the_physical_character()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/tiled-play.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("tiled-play.xr"),
        filename,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        filename,
        None,
    )?;
    let live = program.create("ImportedWeightedStage")?;
    let mut native = ImportedWeightedStage::new();
    assert!(native.invoke_load_stage());
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    assert!(native.invoke_go_to_exit());
    assert_eq!(live.invoke("go-to-exit", &[])?, Some(true.into()));

    let initial = native.model_route().snapshot();
    assert!(!initial.contains(&17), "{initial:?}");
    assert_eq!(
        live.get("route")?,
        xrack_interpreter::HostValue::IntList(initial)
    );
    for _ in 0..5 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
    }
    let cell = native.get_actor_cell();
    let revision = native.get_revision();
    native.invoke_switch_terrain();
    live.invoke("switch-terrain", &[])?;
    assert_eq!(native.get_actor_cell(), cell);
    native.invoke_advance();
    live.invoke("advance", &[])?;
    let changed = native.model_route().snapshot();
    assert_eq!(changed.first(), Some(&cell));
    assert!(changed.contains(&17), "{changed:?}");
    assert_eq!(
        live.get("route")?,
        xrack_interpreter::HostValue::IntList(changed)
    );
    assert_eq!(native.get_revision(), revision);

    for _ in 0..240 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("actor-cell")?, native.get_actor_cell().into());
        assert_eq!(live.get("pickups")?, native.get_pickups().into());
        if native.get_reached_exit() {
            break;
        }
    }
    assert!(native.get_reached_exit());
    assert_eq!(native.get_pickups(), 1);
    assert_eq!(live.get("reached-exit")?, true.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}
