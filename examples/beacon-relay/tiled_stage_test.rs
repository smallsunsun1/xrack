use tiled_player_ui::{ImportedMultiStage, ImportedStage, ImportedWeightedStage};
use xrack_assets::decode_png;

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
