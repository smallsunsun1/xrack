use std::{
    thread,
    time::{Duration, Instant},
};

use outpost_traverse_ui::{OutpostRouteState, OutpostTraverse};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{RecordList, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn archive_keeps_planar_spawn_coordinates_typed() -> TestResult {
    let source = r#"
        import { ChunkWorldSaveCodec } from "../../crates/xrack/ui/chunk_stream.xr";
        import { CheckpointSnapshot, CheckpointSpawn } from "../../crates/xrack/ui/checkpoints.xr";
        export component PlanarSaveProbe inherits Rectangle {
            codec := ChunkWorldSaveCodec {}
            public function round-trip() -> point2d {
                let empty: [CheckpointSnapshot] = [];
                let saved = codec.decode("planar-world", codec.encode("planar-world",
                    CheckpointSpawn::At2D(Point2D.new(-75.25px, 211.5px)), empty));
                match saved.spawn {
                    At2D(point) => point, At3D(_) => Point2D.new(0px, 0px), Unset => Point2D.new(0px, 0px),
                }
            }
        }
    "#;
    let preview = xrack_compiler::prepare_preview(
        source,
        "examples/beacon-relay/planar-save-probe.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("PlanarSaveProbe")?;
    assert_eq!(
        live.invoke("round-trip", &[])?,
        Some(Value::Point2D(xrack_runtime::Point2D::new(
            xrack_runtime::Length(-75.25),
            xrack_runtime::Length(211.5),
        )))
    );
    Ok(())
}

#[test]
fn restoring_a_player_on_a_loaded_edge_waits_for_the_adjacent_sector() -> TestResult {
    let mut original = Both::open()?;
    original.go(0, 0, false, true)?;
    original.finish_requests()?;
    original.call(
        "toggle-hatch",
        &[],
        true,
        OutpostTraverse::invoke_toggle_hatch,
    )?;
    original.walk(3.03, 0.0, true)?;
    assert_eq!(original.native.component().get_sector(), "1:0");
    let saved_x = original.native.component().get_player().x;
    assert!((4.0..4.18).contains(&saved_x));
    let tokens = original.export_save()?;
    let archive = xrack_runtime::world::ChunkWorldSave::decode("outpost-traverse-1", &tokens)
        .ok_or("the native chunk decoder rejected the exported world")?;
    let repacked = archive.encode("outpost-traverse-1");
    assert_eq!(repacked, tokens);

    let mut restored = Both::open()?;
    restored.import_save(&repacked, true)?;
    restored.complete(true)?;
    assert!(restored.native.component().get_center_ready());
    assert!(!restored.native.component().get_player_ready());
    assert_eq!(
        restored.native.component().get_save_message(),
        "Loading saved sector…"
    );
    restored.finish_requests()?;
    assert!(restored.native.component().get_player_ready());
    assert_eq!(
        restored.native.component().get_save_message(),
        "World restored"
    );
    assert!((restored.native.component().get_player().x - saved_x).abs() < 1e-5);
    Ok(())
}

struct Both {
    native: UiDriver<OutpostTraverse>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("outpost-traverse.xr"),
            "examples/beacon-relay/outpost-traverse.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("OutpostTraverse")?;
        live.set("automatic", false.into())?;
        let mut native = OutpostTraverse::new();
        native.set_automatic(false);
        let size = Size::new(816.0, 535.0);
        Ok(Self {
            native: UiDriver::headless(native, size),
            live: UiDriver::headless(live, size),
        })
    }

    fn interpreted_rows(&self, name: &str) -> TestResult<RecordList> {
        let Value::RecordList(rows) = self.live.component().get(name)? else {
            return Err(format!("missing stream rows {name}").into());
        };
        Ok(rows)
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (name, expected) in [
            ("sector-column", native.get_sector_column().into()),
            ("sector-row", native.get_sector_row().into()),
            ("sector", native.get_sector().into()),
            ("residents", native.get_residents().into()),
            ("waiting", native.get_waiting().into()),
            ("saved", native.get_saved().into()),
            ("cancellations", native.get_cancellations().into()),
            ("evictions", native.get_evictions().into()),
            ("mounts", native.get_mounts().into()),
            ("unmounts", native.get_unmounts().into()),
            ("center-ready", native.get_center_ready().into()),
            ("hatch-open", native.get_hatch_open().into()),
            ("watching", native.get_watching().into()),
            ("player-ready", native.get_player_ready().into()),
            ("player", native.get_player().into()),
            ("blocked-at-edge", native.get_blocked_at_edge().into()),
            ("blocked-by-terrain", native.get_blocked_by_terrain().into()),
            ("boundary-edges", native.get_boundary_edges().into()),
            ("save-message", native.get_save_message().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        for (name, rows) in [
            ("pending", native.get_pending()),
            ("loaded", native.get_loaded()),
        ] {
            let interpreted_rows = self.interpreted_rows(name)?;
            assert_eq!(interpreted_rows.model().len(), rows.len(), "{name}");
            for (index, row) in rows.into_iter().enumerate() {
                let item = interpreted_rows
                    .model()
                    .row_at(index as i64)
                    .ok_or("missing stream row")?;
                assert_eq!(item.field("key"), Some(&Value::String(row.key)));
                assert_eq!(item.field("ticket"), Some(&Value::Int(row.ticket)));
                let Some(Value::Record(coordinate)) = item.field("coordinate") else {
                    return Err("missing sector coordinate".into());
                };
                assert_eq!(
                    coordinate.field("column"),
                    Some(&row.coordinate.column.into())
                );
                assert_eq!(coordinate.field("row"), Some(&row.coordinate.row.into()));
            }
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn call(
        &mut self,
        method: &str,
        args: &[Value],
        expected: bool,
        action: impl FnOnce(&mut OutpostTraverse) -> bool,
    ) -> TestResult {
        self.native
            .update(|ui| assert_eq!(action(ui), expected, "{method}"));
        let mut result = None;
        self.live
            .update(|ui| result = Some(ui.invoke(method, args)));
        assert_eq!(
            result.ok_or("missing interpreted command")??,
            Some(expected.into()),
            "{method}"
        );
        self.check()
    }

    fn go(&mut self, column: i64, row: i64, planar: bool, expected: bool) -> TestResult {
        self.call(
            "go",
            &[column.into(), row.into(), planar.into()],
            expected,
            |ui| ui.invoke_go(column, row, planar),
        )
    }

    fn complete(&mut self, available: bool) -> TestResult {
        self.call("complete-next", &[available.into()], true, |ui| {
            ui.invoke_complete_next(available)
        })
    }

    fn walk(&mut self, dx: f64, dz: f64, expected: bool) -> TestResult {
        self.call("walk-step", &[dx.into(), dz.into()], expected, |ui| {
            ui.invoke_walk_step(dx, dz)
        })
    }

    fn navigate(&mut self, x: f64, z: f64) -> TestResult {
        self.call("navigate", &[x.into(), z.into()], true, |ui| {
            ui.invoke_navigate(x, z)
        })
    }

    fn advance_route(&mut self) -> TestResult {
        let seconds = 1.0 / 30.0;
        self.native.update(|ui| ui.invoke_advance_route(seconds));
        let mut result = None;
        self.live
            .update(|ui| result = Some(ui.invoke("advance-route", &[seconds.into()])));
        assert_eq!(result.ok_or("missing route step")??, None);
        let aot = self.native.component();
        let live = self.live.component();
        assert_eq!(live.get("destination")?, aot.get_destination().into());
        assert_eq!(live.get("player")?, aot.get_player().into());
        assert_eq!(live.get("sector")?, aot.get_sector().into());
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn export_save(&mut self) -> TestResult<Vec<String>> {
        let mut tokens = Vec::new();
        self.native.update(|ui| tokens = ui.invoke_export_save());
        let live = match self.live.component().invoke("export-save", &[])? {
            Some(Value::StringList(items)) => items,
            Some(Value::StringModel(model)) => model.snapshot(),
            _ => return Err("the preview did not export the world save".into()),
        };
        assert_eq!(live, tokens);
        Ok(tokens)
    }

    fn import_save(&mut self, tokens: &[String], expected: bool) -> TestResult {
        self.call(
            "import-save",
            &[Value::StringList(tokens.to_vec())],
            expected,
            |ui| ui.invoke_import_save(tokens.to_vec()),
        )
    }

    fn compose(&mut self) -> TestResult {
        for _ in 0..14 {
            let native_work = self.native.finish_loader_frame();
            let live_work = self.live.finish_loader_frame();
            if !native_work && !live_work {
                return self.check();
            }
        }
        Err("spatial delegate events did not settle".into())
    }

    fn finish_requests(&mut self) -> TestResult {
        for _ in 0..9 {
            if self.native.component().get_waiting() == 0 {
                break;
            }
            self.complete(true)?;
        }
        assert_eq!(self.native.component().get_waiting(), 0);
        self.compose()
    }

    fn poll_asset_slots(&mut self) -> TestResult {
        xrack_runtime::poll_mesh_loaders();
        self.native.update(|ui| {
            ui.invoke_poll_assets();
            ui.invoke_poll_assets();
        });
        let mut result = None;
        self.live.update(|ui| {
            result = Some(
                ui.invoke("poll-assets", &[])
                    .and_then(|_| ui.invoke("poll-assets", &[])),
            );
        });
        result.ok_or("missing asset poll")??;
        Ok(())
    }

    fn finish_assets(&mut self) -> TestResult {
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            self.poll_asset_slots()?;
            if self.native.component().get_waiting() == 0
                && self.live.component().get("waiting")? == Value::Int(0)
            {
                assert_eq!(self.live.component().take_error(), None);
                return Ok(());
            }
            thread::sleep(Duration::from_millis(4));
        }
        Err("sector file imports did not settle".into())
    }
}

#[test]
fn a_pending_destination_resumes_after_its_sector_arrives() -> TestResult {
    let mut both = Both::open()?;
    both.go(0, 0, false, true)?;
    both.complete(true)?;
    both.navigate(5.0, 3.04)?;
    for _ in 0..100 {
        both.advance_route()?;
        if both.native.component().get_route_state() == OutpostRouteState::Waiting {
            break;
        }
    }
    let native = both.native.component();
    assert_eq!(native.get_route_state(), OutpostRouteState::Waiting);
    assert_eq!(native.get_sector(), "0:0");
    assert!((1.3..4.0).contains(&native.get_player().x));

    both.finish_requests()?;
    for _ in 0..130 {
        both.advance_route()?;
        if both.native.component().get_route_state() == OutpostRouteState::Arrived {
            break;
        }
    }
    let native = both.native.component();
    assert_eq!(native.get_route_state(), OutpostRouteState::Arrived);
    assert_eq!(native.get_sector(), "1:0");
    assert!((native.get_player().x - 5.0).abs() < 0.002);
    assert!((native.get_player().z - 3.04).abs() < 0.002);
    Ok(())
}

#[test]
fn map_route_uses_imported_collision_geometry_and_closed_hatches() -> TestResult {
    xrack_scene_import::install_mesh_importer();
    let mut both = Both::open()?;
    both.go(0, 0, false, true)?;
    both.finish_assets()?;
    assert_eq!(both.native.component().get_imported(), 9);
    both.navigate(5.0, 3.04)?;
    both.advance_route()?;
    let native = both.native.component();
    assert_eq!(native.get_route_state(), OutpostRouteState::Walking);
    let path = native.get_waypoints();
    assert!(
        path.iter()
            .any(|node| node.position.z < 0.27 || node.position.z > 3.73)
    );
    for _ in 0..240 {
        both.advance_route()?;
        if both.native.component().get_route_state() == OutpostRouteState::Arrived {
            break;
        }
    }
    let native = both.native.component();
    assert!(!native.get_hatch_open());
    assert_eq!(native.get_route_state(), OutpostRouteState::Arrived);
    assert_eq!(native.get_sector(), "1:0");
    assert!((native.get_player().x - 5.0).abs() < 0.002);
    assert!((native.get_player().z - 3.04).abs() < 0.002);
    Ok(())
}

#[test]
fn streaming_prioritizes_the_center_and_retires_stale_or_failed_requests() -> TestResult {
    let mut both = Both::open()?;
    both.go(-1, -1, true, true)?;
    let first = both.native.component().get_pending();
    assert_eq!(first.len(), 2, "request budget");
    assert_eq!(first[0].key, "-1:-1");
    assert_eq!(first[1].key, "-2:-2");
    both.call(
        "cache-request",
        &[],
        true,
        OutpostTraverse::invoke_cache_request,
    )?;
    both.go(-1, -1, false, true)?;
    assert_eq!(both.native.component().get_waiting(), 3, "pending capacity");
    assert_eq!(
        both.native.component().get_pending()[0].ticket,
        first[0].ticket
    );
    both.go(i64::MAX, 0, false, false)?;
    assert_eq!(both.native.component().get_sector(), "-1:-1");
    assert_eq!(both.native.component().get_waiting(), 3);

    both.complete(false)?;
    let pending = both.native.component().get_pending();
    let retry = pending
        .iter()
        .find(|entry| entry.key == "-1:-1")
        .ok_or("missing retried sector")?;
    assert!(retry.ticket > first[0].ticket);
    both.call(
        "complete-cached",
        &[],
        false,
        OutpostTraverse::invoke_complete_cached,
    )?;
    both.call(
        "cache-request",
        &[],
        true,
        OutpostTraverse::invoke_cache_request,
    )?;
    both.go(12, -7, false, true)?;
    assert_eq!(both.native.component().get_cancellations(), 3);
    both.call(
        "complete-cached",
        &[],
        false,
        OutpostTraverse::invoke_complete_cached,
    )?;
    both.complete(true)?;
    assert!(both.native.component().get_center_ready());
    assert_eq!(both.native.component().get_loaded()[0].key, "12:-7");
    Ok(())
}

#[test]
fn walking_respects_the_hatch_and_waits_until_the_neighbor_is_loaded() -> TestResult {
    let mut both = Both::open()?;
    both.go(0, 0, false, true)?;
    both.walk(0.5, 0.0, false)?;
    both.complete(true)?;
    assert!(both.native.component().get_player_ready());
    assert_eq!(both.native.component().get_boundary_edges(), 4);

    both.walk(0.0, 0.0, true)?;
    both.walk(2.0, 0.0, true)?;
    assert!(both.native.component().get_blocked_by_terrain());
    assert!(!both.native.component().get_blocked_at_edge());
    assert!(both.native.component().get_player().x < 1.33);

    both.call(
        "toggle-hatch",
        &[],
        true,
        OutpostTraverse::invoke_toggle_hatch,
    )?;
    both.walk(12.0, 0.0, true)?;
    assert!(both.native.component().get_blocked_at_edge());
    let before = both.native.component().get_player();
    assert!(
        (3.65..3.86).contains(&before.x),
        "player should stop at the edge: {before:?}"
    );
    assert_eq!(both.native.component().get_sector(), "0:0");

    both.finish_requests()?;
    assert_eq!(both.native.component().get_boundary_edges(), 12);
    both.walk(0.65, 0.0, true)?;
    let after = both.native.component().get_player();
    assert!(
        after.x > 4.1 && after.x < 4.6,
        "player must continue from the boundary: {after:?}"
    );
    assert_eq!(both.native.component().get_sector(), "1:0");
    assert!(!both.native.component().get_blocked_at_edge());
    Ok(())
}

#[test]
fn a_disk_save_restores_player_position_and_evicted_checkpoints_in_fresh_instances() -> TestResult {
    let mut original = Both::open()?;
    original.go(0, 0, false, true)?;
    original.finish_requests()?;
    original.call(
        "toggle-hatch",
        &[],
        true,
        OutpostTraverse::invoke_toggle_hatch,
    )?;
    original.go(8, 0, false, true)?;
    original.finish_requests()?;
    original.call(
        "toggle-hatch",
        &[],
        true,
        OutpostTraverse::invoke_toggle_hatch,
    )?;
    original.walk(0.32, 0.28, true)?;
    let saved_position = original.native.component().get_player();
    let tokens = original.export_save()?;
    assert!(!tokens.is_empty());
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("outpost.save.json");
    checkpoint_storage::write(&path, &tokens)?;
    drop(original);

    let mut restored = Both::open()?;
    restored.go(0, -3, false, true)?;
    restored.call(
        "cache-request",
        &[],
        true,
        OutpostTraverse::invoke_cache_request,
    )?;
    let pending = restored.native.component().get_pending();
    let mut malformed = checkpoint_storage::read(&path)?;
    malformed.push("Extra trailing data".into());
    restored.import_save(&malformed, false)?;
    assert_eq!(restored.native.component().get_sector(), "0:-3");
    assert_eq!(restored.native.component().get_pending(), pending);
    assert_eq!(restored.native.component().get_saved(), 0);

    let bad_sector: Vec<String> = tokens
        .iter()
        .map(|token| match token.as_str() {
            "chunk:0:0" => "chunk:not-a-coordinate".into(),
            "0:0" => "not-a-coordinate".into(),
            _ => token.clone(),
        })
        .collect();
    assert_ne!(bad_sector, tokens);
    restored.import_save(&bad_sector, false)?;
    assert_eq!(restored.native.component().get_pending(), pending);

    restored.import_save(&checkpoint_storage::read(&path)?, true)?;
    assert_eq!(restored.native.component().get_sector(), "8:0");
    assert_eq!(restored.native.component().get_saved(), 2);
    assert!(!restored.native.component().get_player_ready());
    restored.call(
        "complete-cached",
        &[],
        false,
        OutpostTraverse::invoke_complete_cached,
    )?;
    restored.finish_requests()?;
    let loaded = restored.native.component();
    assert!(loaded.get_player_ready());
    assert!(loaded.get_hatch_open());
    assert_eq!(loaded.get_save_message(), "World restored");
    let player = loaded.get_player();
    for (found, expected) in [
        (player.x, saved_position.x),
        (player.y, saved_position.y),
        (player.z, saved_position.z),
    ] {
        assert!(
            (found - expected).abs() < 1e-5,
            "restored coordinate {found} vs {expected}"
        );
    }

    restored.go(0, 0, true, true)?;
    restored.finish_requests()?;
    assert!(
        restored.native.component().get_hatch_open(),
        "evicted sector checkpoint must also survive"
    );
    Ok(())
}

#[test]
fn adjacent_rows_keep_their_delegate_and_evicted_state_restores_with_a_new_ticket() -> TestResult {
    let mut both = Both::open()?;
    both.go(0, 0, false, true)?;
    both.finish_requests()?;
    assert_eq!(both.native.component().get_residents(), 9);
    assert_eq!(both.native.component().get_mounts(), 9);
    let first = &both.native.component().get_loaded()[0];
    assert_eq!(first.key, "0:0");
    let first_ticket = first.ticket;
    let native_row = both
        .native
        .component()
        .model_loaded()
        .row_key(0)
        .ok_or("missing native data row")?;
    let live_row = both
        .interpreted_rows("loaded")?
        .model()
        .row_key(0)
        .ok_or("missing interpreted data row")?;
    both.call(
        "track-center",
        &[],
        true,
        OutpostTraverse::invoke_track_center,
    )?;
    both.call(
        "toggle-hatch",
        &[],
        true,
        OutpostTraverse::invoke_toggle_hatch,
    )?;
    assert!(both.native.component().get_hatch_open());

    both.go(1, 0, true, true)?;
    both.finish_requests()?;
    assert_eq!(both.native.component().get_residents(), 12);
    assert_eq!(both.native.component().get_unmounts(), 0);
    assert!(both.native.component().get_watching());
    assert_eq!(
        both.native.component().model_loaded().row_key(0),
        Some(native_row)
    );
    assert_eq!(
        both.interpreted_rows("loaded")?.model().row_key(0),
        Some(live_row)
    );

    both.go(8, 0, false, true)?;
    both.compose()?;
    assert_eq!(both.native.component().get_evictions(), 12);
    assert_eq!(both.native.component().get_unmounts(), 12);
    assert!(!both.native.component().get_watching());
    both.call(
        "try-cached-write",
        &[],
        false,
        OutpostTraverse::invoke_try_cached_write,
    )?;
    assert_eq!(both.native.component().get_saved(), 1);
    both.finish_requests()?;
    assert!(!both.native.component().get_hatch_open());

    both.go(0, 0, true, true)?;
    both.finish_requests()?;
    let replacement = &both.native.component().get_loaded()[0];
    assert_eq!(replacement.key, "0:0");
    assert!(replacement.ticket > first_ticket);
    assert_ne!(
        both.native.component().model_loaded().row_key(0),
        Some(native_row)
    );
    assert_ne!(
        both.interpreted_rows("loaded")?.model().row_key(0),
        Some(live_row)
    );
    assert!(both.native.component().get_hatch_open());
    both.call(
        "try-cached-write",
        &[],
        false,
        OutpostTraverse::invoke_try_cached_write,
    )?;
    assert!(both.native.component().get_hatch_open());
    Ok(())
}

#[test]
fn changing_sectors_during_real_imports_discards_the_old_results() -> TestResult {
    xrack_scene_import::install_mesh_importer();
    let mut both = Both::open()?;
    both.go(0, 0, false, true)?;
    both.poll_asset_slots()?;
    assert_eq!(both.native.component().get_importing(), 2);
    assert_eq!(both.live.component().get("importing")?, Value::Int(2));
    both.go(8, 0, false, true)?;
    assert_eq!(both.native.component().get_import_cancellations(), 2);
    assert_eq!(
        both.live.component().get("import-cancellations")?,
        Value::Int(2)
    );
    both.finish_assets()?;

    let native = both.native.component();
    let live = both.live.component();
    assert_eq!(native.get_imported(), 9);
    assert_eq!(native.get_residents(), 9);
    assert_eq!(native.get_import_errors(), 0);
    assert!(native.get_center_file_ready());
    assert_eq!(live.get("imported")?, Value::Int(9));
    assert_eq!(live.get("residents")?, Value::Int(9));
    assert_eq!(live.get("import-errors")?, Value::Int(0));
    assert_eq!(live.get("center-file-ready")?, true.into());
    let mut native_keys: Vec<_> = native
        .get_loaded()
        .into_iter()
        .map(|sector| sector.key)
        .collect();
    let live_rows = both.interpreted_rows("loaded")?;
    let mut live_keys = Vec::new();
    for item in live_rows.model().snapshot() {
        let Some(Value::String(key)) = item.field("key") else {
            return Err("sector row is missing its key".into());
        };
        live_keys.push(key.clone());
    }
    native_keys.sort_unstable();
    live_keys.sort_unstable();
    let mut expected: Vec<_> = (7..=9)
        .flat_map(|column| (-1..=1).map(move |row| format!("{column}:{row}")))
        .collect();
    expected.sort_unstable();
    assert_eq!(native_keys, expected);
    assert_eq!(live_keys, expected);
    Ok(())
}

#[test]
fn failed_sector_files_wait_for_an_explicit_retry_without_blocking_other_sectors() -> TestResult {
    xrack_scene_import::install_mesh_importer();
    let mut both = Both::open()?;
    let unavailable = "sector-assets/unavailable.gltf";
    both.native
        .update(|ui| ui.set_ridge_file(unavailable.into()));
    both.live
        .component()
        .set("ridge-file", Value::String(unavailable.into()))?;
    both.go(0, 0, true, true)?;
    both.finish_assets()?;
    assert_eq!(both.native.component().get_import_errors(), 5);
    assert_eq!(both.native.component().get_imported(), 4);
    assert!(!both.native.component().get_center_ready());
    assert!(!both.native.component().get_load_error().is_empty());
    assert_eq!(both.live.component().get("import-errors")?, Value::Int(5));
    assert_eq!(both.live.component().get("imported")?, Value::Int(4));
    assert_eq!(both.live.component().get("center-ready")?, false.into());

    let ridge = "sector-assets/ridge.gltf";
    both.native.update(|ui| {
        ui.set_ridge_file(ridge.into());
        ui.invoke_retry_files();
    });
    both.live
        .component()
        .set("ridge-file", Value::String(ridge.into()))?;
    let mut result = None;
    both.live
        .update(|ui| result = Some(ui.invoke("retry-files", &[])));
    result.ok_or("missing retry command")??;
    both.finish_assets()?;
    assert_eq!(both.native.component().get_import_errors(), 0);
    assert_eq!(both.native.component().get_imported(), 9);
    assert!(both.native.component().get_center_file_ready());
    assert_eq!(both.live.component().get("import-errors")?, Value::Int(0));
    assert_eq!(both.live.component().get("imported")?, Value::Int(9));
    assert_eq!(both.live.component().get("center-file-ready")?, true.into());

    both.native.update(|ui| assert!(ui.invoke_go(1, 0, false)));
    let mut moved = None;
    both.live
        .update(|ui| moved = Some(ui.invoke("go", &[1_i64.into(), 0_i64.into(), false.into()])));
    assert_eq!(moved.ok_or("missing move result")??, Some(true.into()));
    for (dx, dz) in [(0.0, 0.0), (-0.5, 0.0)] {
        both.native
            .update(|ui| assert!(ui.invoke_walk_step(dx, dz)));
        let mut walked = None;
        both.live
            .update(|ui| walked = Some(ui.invoke("walk-step", &[dx.into(), dz.into()])));
        assert_eq!(walked.ok_or("missing walk result")??, Some(true.into()));
    }
    let native = both.native.component();
    assert!(
        native.get_blocked_by_terrain(),
        "the imported basin rail should block the player"
    );
    assert!(!native.get_blocked_at_edge());
    assert!((4.74..4.92).contains(&native.get_player().x));
    assert_eq!(
        both.live.component().get("player")?,
        native.get_player().into()
    );
    assert_eq!(
        both.live.component().get("blocked-by-terrain")?,
        true.into()
    );
    Ok(())
}
