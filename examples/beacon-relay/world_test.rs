use pocket_port_ui::PocketPort;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{RowKey, Value};
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Game {
    app: PocketPort,
    live: Instance,
}
impl Game {
    fn new() -> TestResult<Self> {
        let path = "examples/beacon-relay/pocket-port.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("pocket-port.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
        let mut game = Self {
            app: PocketPort::new(),
            live: program.create("PocketPort")?,
        };
        game.app.invoke_start();
        game.live.invoke("start", &[])?;
        game.check()?;
        Ok(game)
    }
    fn check(&self) -> TestResult {
        let a = &self.app;
        for (key, value) in [
            ("pilot-ticket", a.get_pilot_ticket().into()),
            ("crew-x", a.get_crew_x().into()),
            ("crew-y", a.get_crew_y().into()),
            ("crew-map-y", a.get_crew_map_y().into()),
            ("lift-speed", a.get_lift_speed().into()),
            ("crew-mass", a.get_crew_mass().into()),
            ("jumping", a.get_jumping().into()),
            ("contact-active", a.get_contact_active().into()),
            ("contact-starts", a.get_contact_starts().into()),
            ("separations", a.get_separations().into()),
            ("landings", a.get_landings().into()),
            ("landing-impulse", a.get_landing_impulse().into()),
            ("contact-impulse", a.get_contact_impulse().into()),
            ("point-count", a.get_point_count().into()),
            ("solved", a.get_solved().into()),
            ("normal-y", a.get_normal_y().into()),
            ("floor-normal-y", a.get_floor_normal_y().into()),
            ("impulse-y", a.get_impulse_y().into()),
            ("floor-impulse-y", a.get_floor_impulse_y().into()),
            ("sole", Value::Point3D(a.get_sole())),
            ("physics-ready", true.into()),
            ("connected", a.get_connected().into()),
            ("travel-height", a.get_travel_height().into()),
            ("target-height", a.get_target_height().into()),
            ("raised", a.get_raised().into()),
            ("lowered", a.get_lowered().into()),
            ("driving", a.get_driving().into()),
            ("active-contacts", a.get_active_contacts().into()),
            ("pack-x", a.get_pack_x().into()),
            ("crate-ticket", a.get_crate_ticket().into()),
            ("light-ticket", a.get_light_ticket().into()),
            ("sensing", true.into()),
            ("shape-count", a.get_shape_count().into()),
            ("map-arrivals", a.get_map_arrivals().into()),
            ("map-departures", a.get_map_departures().into()),
            ("scene-arrivals", a.get_scene_arrivals().into()),
            ("scene-departures", a.get_scene_departures().into()),
            ("map-contact", a.get_map_contact().into()),
            ("scene-contact", a.get_scene_contact().into()),
            ("links", a.get_links().into()),
            ("linked", a.get_linked().into()),
            ("extended", a.get_extended().into()),
            ("spark-ticket", a.get_spark_ticket().into()),
            ("room", a.get_room().into()),
            ("count", a.get_count().into()),
            ("charge", a.get_charge().into()),
            ("carrying", a.get_carrying().into()),
            ("delivered", a.get_delivered().into()),
            ("powered", a.get_powered().into()),
            ("address", a.get_address().into()),
            ("light-position", Value::Point3D(a.get_light_position())),
            ("light-map", Value::Point2D(a.get_light_map())),
            ("visit", a.get_visit().into()),
            ("revision", a.get_revision().into()),
            ("spare-ticket", a.get_spare_ticket().into()),
            ("retired", a.get_retired().into()),
            ("parts", a.get_parts().into()),
            ("entered", a.get_entered().into()),
            ("exited", a.get_exited().into()),
            ("consistent", true.into()),
            ("nested-write", false.into()),
            ("capacity-error", a.get_capacity_error().into()),
        ] {
            assert_eq!(self.live.get(key)?, value, "{key}");
        }
        assert!(
            a.get_physics_ready() && a.get_sensing() && a.get_consistent() && !a.get_nested_write()
        );
        assert_eq!(
            a.get_map_arrivals() - a.get_map_departures(),
            i64::from(a.get_map_contact())
        );
        assert_eq!(
            a.get_scene_arrivals() - a.get_scene_departures(),
            i64::from(a.get_scene_contact())
        );
        assert_eq!(
            a.get_contact_starts() - a.get_separations(),
            a.get_active_contacts()
        );
        assert_eq!(a.get_normal_y(), -a.get_floor_normal_y());
        assert_eq!(a.get_impulse_y(), -a.get_floor_impulse_y());
        assert_eq!(a.get_entered() - a.get_exited(), a.get_count());
        assert_eq!(a.get_switches(), a.get_visit());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }
    fn keys(&self) -> TestResult<Vec<(RowKey, RowKey)>> {
        let model = self.app.model_active();
        let Value::RecordList(rows) = self.live.get("active")? else {
            return Err("active rows".into());
        };
        assert_eq!(model.len(), rows.model().len());
        (0..model.len())
            .map(|i| {
                Ok((
                    model.row_key(i).ok_or("key")?,
                    rows.model().row_key(i).ok_or("key")?,
                ))
            })
            .collect()
    }
    fn event(&mut self, command: &str, expected: bool) -> TestResult {
        let result = match command {
            "jump" => self.app.invoke_jump(),
            "remove-platform" => self.app.invoke_remove_platform(),
            "simulate" => self.app.invoke_simulate(),
            "lift" => self.app.invoke_lift(),
            "charge-cell" => self.app.invoke_charge_cell(),
            "slide-arm" => self.app.invoke_slide_arm(),
            "drop" => self.app.invoke_drop(),
            "recall" => self.app.invoke_recall(),
            "remove-crate" => self.app.invoke_remove_crate(),
            "retire-beacon" => self.app.invoke_retire_beacon(),
            "parent-ok" => self.app.invoke_parent_ok(),
            "write-stale" => self.app.invoke_write_stale(),
            _ => return Err("unknown test command".into()),
        };
        assert_eq!(result, expected, "{command}");
        assert_eq!(
            self.live.invoke(command, &[])?,
            Some(expected.into()),
            "{command}"
        );
        self.check()
    }
    fn link(&mut self, keep: bool, ok: bool) -> TestResult {
        let keys = self.keys()?;
        let old = (
            self.app.get_revision(),
            self.app.get_links(),
            self.app.get_visit(),
            self.app.get_light_ticket(),
        );
        assert_eq!(self.app.invoke_link_cell(keep), ok);
        assert_eq!(
            self.live.invoke("link-cell", &[keep.into()])?,
            Some(ok.into())
        );
        let delta = i64::from(ok);
        assert_eq!(self.app.get_revision(), old.0 + delta);
        assert_eq!(self.app.get_links(), old.1 + delta);
        assert_eq!(self.app.get_visit(), old.2);
        assert_eq!(self.app.get_light_ticket(), old.3);
        assert_eq!(self.keys()?, keys);
        self.check()
    }

    fn shift(&mut self, distance: f64, expected: bool) -> TestResult {
        let revision = self.app.get_revision();
        let keys = self.keys()?;
        assert_eq!(self.app.invoke_shift_crew(distance), expected);
        assert_eq!(
            self.live.invoke("shift-crew", &[Value::Float(distance)])?,
            Some(expected.into())
        );
        assert_eq!(self.app.get_revision(), revision + i64::from(expected));
        assert_eq!(self.keys()?, keys);
        self.check()
    }
    fn adjust(&mut self, roll: f64, height: f64, expected: bool) -> TestResult {
        let revision = self.app.get_revision();
        assert_eq!(self.app.invoke_adjust_battery(roll, height), expected);
        assert_eq!(
            self.live.invoke(
                "adjust-battery",
                &[Value::Float(roll), Value::Float(height)]
            )?,
            Some(expected.into())
        );
        assert_eq!(self.app.get_revision(), revision + i64::from(expected));
        self.check()
    }

    fn respawn(&mut self, id: &str, expected: bool) -> TestResult {
        let revision = self.app.get_revision();
        let visit = self.app.get_visit();
        assert_eq!(self.app.invoke_respawn(id.into()), expected);
        assert_eq!(
            self.live.invoke("respawn", &[Value::String(id.into())])?,
            Some(expected.into())
        );
        assert_eq!(self.app.get_revision(), revision + i64::from(expected));
        assert_eq!(self.app.get_visit(), visit);
        self.check()
    }
    fn go(&mut self, name: &str, expected: bool) -> TestResult {
        assert_eq!(self.app.invoke_travel(name.into()), expected);
        assert_eq!(
            self.live.invoke("travel", &[Value::String(name.into())])?,
            Some(expected.into())
        );
        self.check()
    }
    fn save(&mut self) -> TestResult<Vec<String>> {
        let data = self.app.invoke_export_save();
        let Some(Value::StringList(other)) = self.live.invoke("export-save", &[])? else {
            return Err("save".into());
        };
        assert!(!data.is_empty());
        assert_eq!(data, other);
        Ok(data)
    }
    fn load(&mut self, data: &[String], ok: bool) -> TestResult {
        assert_eq!(self.app.invoke_import_save(data.to_vec()), ok);
        assert_eq!(
            self.live
                .invoke("import-save", &[Value::StringList(data.to_vec())])?,
            Some(ok.into())
        );
        self.check()
    }
}

#[test]
fn rust_edits_a_checkpoint_shared_by_both_backends() -> TestResult {
    let mut game = Game::new()?;
    let mut snapshot = xrack_runtime::world::WorldSnapshot::decode(&game.save()?)
        .ok_or("Rust could not decode the game checkpoint")?;
    assert_eq!(snapshot.room, "harbor");
    let cell = snapshot
        .items
        .iter_mut()
        .find(|item| item.id == "power-box" && item.part == "cell")
        .ok_or("no battery cell")?;
    cell.value = 1;
    cell.data = vec!["ridge".into(), "part/0".into(), "".into(), "🌱".into()];
    let archive = snapshot.encode();
    game.load(&archive, true)?;
    assert_eq!(game.app.get_charge(), 1);
    assert_eq!(game.save()?, archive);
    Ok(())
}

#[test]
fn persistent_rows_survive_travel_while_room_and_visit_handles_expire() -> TestResult {
    let mut g = Game::new()?;
    let keys = g.keys()?;
    assert_eq!(g.app.get_revision(), 1);
    let pilot = g.app.get_pilot_ticket();
    let spark = g.app.get_spark_ticket();
    let lamp = g.app.get_light_ticket();
    g.event("charge-cell", true)?;
    assert_eq!(g.app.get_revision(), 4); // remove, value, data
    g.event("lift", true)?;
    assert_eq!(g.app.get_revision(), 6); // carry, move
    g.event("parent-ok", true)?;
    assert!((g.app.get_light_position().y - 1.69).abs() < 1e-6);
    assert!((g.app.get_light_map().y.0 - 81.24).abs() < 1e-5);
    g.go("ridge", true)?;
    assert_eq!(&g.keys()?[..4], &keys[..4]);
    assert_eq!(g.app.get_light_ticket(), lamp);
    assert_eq!(g.app.get_revision(), 7);
    g.event("drop", true)?;
    assert_eq!(g.app.get_revision(), 10); // park, move, power
    assert!(g.app.get_delivered());
    g.app.invoke_hold_lamp();
    g.live.invoke("hold-lamp", &[])?;
    g.go("harbor", true)?;
    assert_eq!(g.app.get_light_ticket(), 0);
    assert_ne!(g.app.get_spark_ticket(), spark);
    assert_eq!(g.app.get_pilot_ticket(), pilot);
    assert_eq!(g.keys()?[0], keys[0]);
    g.go("ridge", true)?;
    g.event("parent-ok", true)?;
    g.event("write-stale", false)?;
    assert_ne!(g.app.get_light_ticket(), lamp);
    assert!(g.app.get_powered() && g.app.get_delivered());
    assert_eq!(g.app.get_address(), "ridge");
    assert!((g.app.get_light_position().x - 1.45).abs() < 1e-6);
    g.event("remove-crate", true)?;
    g.go("harbor", true)?;
    g.go("ridge", true)?;
    assert_eq!(g.app.get_light_ticket(), 0);
    assert_eq!(g.app.get_crate_ticket(), 0);
    Ok(())
}

#[test]
fn failed_room_commits_preserve_the_entire_active_tree() -> TestResult {
    let mut g = Game::new()?;
    g.event("lift", true)?;
    let keys = g.keys()?;
    let before = g.save()?;
    let revision = g.app.get_revision();
    g.app.set_limit(4);
    g.live.set("limit", 4_i64.into())?;
    g.go("ridge", false)?;
    assert!(g.app.get_capacity_error());
    g.app.set_limit(16);
    g.live.set("limit", 16_i64.into())?;
    g.app.set_reject(true);
    g.live.set("reject", true.into())?;
    g.go("ridge", false)?;
    g.go("unknown", false)?;
    assert_eq!(g.keys()?, keys);
    assert_eq!(g.save()?, before);
    assert_eq!(g.app.get_revision(), revision);
    assert_eq!(g.app.get_visit(), 1);
    assert_eq!(g.app.get_exited(), 0);
    g.event("parent-ok", true)?;
    Ok(())
}

#[test]
fn checkpoints_are_detached_and_room_archives_restore_in_fresh_instances() -> TestResult {
    let mut g = Game::new()?;
    g.event("charge-cell", true)?;
    g.app.invoke_remember();
    g.live.invoke("remember", &[])?;
    let saved = g.save()?;
    let mut other = Game::new()?;
    other.go("ridge", true)?;
    other.load(&saved, true)?;
    assert_eq!(other.save()?, saved);
    assert_eq!(other.app.get_address(), "ridge");
    for _ in 0..2 {
        g.event("lift", true)?;
        g.go("ridge", true)?;
        g.event("drop", true)?;
        let delivered = g.save()?;
        other.load(&delivered, true)?;
        assert!(other.app.get_delivered() && other.app.get_powered());
        g.app.invoke_hold_lamp();
        g.live.invoke("hold-lamp", &[])?;
        let revision = g.app.get_revision();
        g.event("recall", true)?;
        g.event("write-stale", false)?;
        assert_eq!(g.app.get_revision(), revision + 1);
        assert_eq!(g.save()?, saved);
        assert!(!g.app.get_carrying());
    }
    let keys = g.keys()?;
    let mut truncated = saved.clone();
    truncated.pop();
    g.load(&truncated, false)?;
    for token in [
        "pocket-port/4",
        "Battery",
        "cell",
        "power-box",
        "xrack-world-4",
    ] {
        let mut bad = saved.clone();
        let i = bad
            .iter()
            .position(|part| part == token)
            .ok_or("missing token")?;
        bad[i] = "invalid".into();
        g.load(&bad, false)?;
    }
    assert_eq!(g.keys()?, keys);
    assert_eq!(g.save()?, saved);
    Ok(())
}

#[test]
fn runtime_prefabs_remount_by_identity_without_replacing_existing_rows() -> TestResult {
    let mut g = Game::new()?;
    let before = g.keys()?;
    for (id, kind, ok) in [
        ("bad", "Missing", false),
        ("scout", "Beacon", false),
        ("reserve", "Beacon", true),
        ("reserve", "Beacon", false),
    ] {
        let revision = g.app.get_revision();
        assert_eq!(g.app.invoke_deploy(id.into(), kind.into()), ok);
        assert_eq!(g.app.get_revision(), revision + i64::from(ok));
        assert_eq!(
            g.live.invoke(
                "deploy",
                &[Value::String(id.into()), Value::String(kind.into())]
            )?,
            Some(ok.into())
        );
        g.check()?;
    }
    assert_eq!(g.app.get_visit(), 1);
    assert_eq!(g.app.get_count(), 11);
    assert_eq!(before, &g.keys()?[..9]);
    let ticket = g.app.get_spare_ticket();
    assert!(ticket > 0);
    g.go("ridge", true)?;
    assert_eq!(g.app.get_spare_ticket(), 0);
    let archive = g.save()?;
    let mut other = Game::new()?;
    other.load(&archive, true)?;
    assert_eq!(other.save()?, archive);
    other.go("harbor", true)?;
    assert!(other.app.get_spare_ticket() > 0);
    g.go("harbor", true)?;
    assert!(g.app.get_spare_ticket() > ticket);
    assert_eq!(other.app.get_count(), 11);

    let keys = g.keys()?;
    let ticket = g.app.get_spare_ticket();
    let standing = g.save()?;
    g.event("retire-beacon", true)?;
    assert!(g.app.get_retired());
    let gone = g.save()?;
    other.load(&gone, true)?;
    assert!(other.app.get_retired());
    other.respawn("reserve", true)?;
    assert_eq!(other.app.get_parts(), 14);
    g.app.set_limit(7);
    g.live.set("limit", 7_i64.into())?;
    g.respawn("reserve", false)?;
    assert!(g.app.get_capacity_error());
    assert_eq!(g.save()?, gone);
    g.app.set_limit(16);
    g.live.set("limit", 16_i64.into())?;
    g.respawn("reserve", true)?;
    assert!(g.app.get_spare_ticket() > ticket);
    assert_eq!(&g.keys()?[..9], &keys[..9]);
    assert_ne!(&g.keys()?[9..], &keys[9..]);
    g.event("write-stale", false)?;
    g.respawn("reserve", false)?;
    assert_eq!(g.app.get_parts(), 14);
    assert_eq!(g.save()?, standing);
    Ok(())
}

#[test]
fn respawning_an_authored_subtree_uses_its_initial_room_and_resets_state() -> TestResult {
    let mut g = Game::new()?;
    g.event("charge-cell", true)?;
    g.event("lift", true)?;
    g.go("ridge", true)?;
    g.event("drop", true)?;
    g.app.invoke_hold_lamp();
    g.live.invoke("hold-lamp", &[])?;
    let ticket = g.app.get_light_ticket();
    g.event("remove-crate", true)?;
    let before = g.save()?;
    g.respawn("power-box", false)?;
    g.respawn("unknown", false)?;
    assert_eq!(g.save()?, before);
    g.go("harbor", true)?;
    let keys = g.keys()?;
    g.respawn("power-box", true)?;
    assert_eq!(&g.keys()?[..keys.len()], keys);
    g.event("parent-ok", true)?;
    g.event("write-stale", false)?;
    assert_eq!(g.app.get_parts(), 12);
    assert_eq!(g.app.get_count(), 9);
    assert!(g.app.get_light_ticket() > ticket);
    assert_eq!(g.app.get_charge(), 0);
    assert_eq!(g.app.get_address(), "");
    assert!(!g.app.get_carrying());
    g.respawn("power-box", false)?;
    Ok(())
}

#[test]
fn crew_edits_commit_once_and_do_not_partially_move_on_a_stale_member() -> TestResult {
    let mut g = Game::new()?;
    g.adjust(30., 1.5, true)?;
    let lamp = g.app.get_light_position();
    let map = g.app.get_light_map();
    g.shift(0.5, true)?;
    assert_eq!(g.app.get_crew_x(), 0.5);
    assert!((g.app.get_pack_x() - lamp.x - 0.5).abs() < 1e-6);
    assert!((g.app.get_light_map().x.0 - map.x.0 - 17.5).abs() < 1e-6);
    assert_eq!(g.app.get_light_position().y, lamp.y);
    let saved = g.save()?;
    g.go("ridge", true)?;
    let absent = g.save()?;
    g.shift(0.5, false)?;
    assert_eq!(g.save()?, absent);
    assert_eq!(g.app.get_crew_x(), 0.5);
    g.load(&saved, true)?;
    assert_eq!(g.save()?, saved);
    g.shift(-0.5, true)?;
    assert_eq!(g.app.get_crew_x(), 0.);
    assert_eq!(g.app.get_light_position(), lamp);
    Ok(())
}

#[test]
fn rigid_motion_is_shared_by_the_map_and_scene_and_keeps_its_ticket() -> TestResult {
    let mut g = Game::new()?;
    let original = g.save()?;
    assert!((g.app.get_crew_mass() - 1.).abs() < 1e-5);
    g.event("jump", true)?;
    g.event("jump", false)?;
    assert!((g.app.get_lift_speed() - 4.8).abs() < 1e-4);
    let ticket = g.app.get_pilot_ticket();
    let mut bounced = false;
    for tick in 1..=90 {
        let revision = g.app.get_revision();
        g.event("simulate", true)?;
        assert_eq!(g.app.get_revision(), revision + 1);
        let y = g.app.get_crew_y();
        assert!((g.app.get_crew_map_y() - (133. - 32. * y)).abs() < 0.001);
        assert!(y > -0.005 && y < 1.4, "ground {tick}: {y}");
        if tick == 12 {
            assert!(y > 0.6 && g.app.get_lift_speed() > 2.);
            let speed = g.app.get_lift_speed();
            let airborne = g.save()?;
            let mut resumed = Game::new()?;
            resumed.load(&airborne, true)?;
            assert!(resumed.app.get_jumping());
            assert_eq!(resumed.app.get_lift_speed(), speed);
            assert_eq!(resumed.app.get_crew_y(), y);
            resumed.event("simulate", true)?;
            assert!(resumed.app.get_crew_y() > y);
            let mut corrupt = airborne;
            let header = corrupt
                .iter()
                .position(|s| s == "motion/0")
                .ok_or("missing motion")?;
            corrupt[header + 2] = "dock".into();
            resumed.load(&corrupt, false)?;
            g.go("ridge", true)?;
            g.go("harbor", true)?;
            assert_eq!(g.app.get_pilot_ticket(), ticket);
            assert!((g.app.get_lift_speed() - speed).abs() < 0.0001);
        }
        if tick == 59 {
            assert!(g.app.get_contact_active());
            assert_eq!(g.app.get_landings(), 1);
            assert_eq!(g.app.get_solved(), 1);
            assert!(g.app.get_normal_y() > 0.99);
            assert!(g.app.get_sole().y.abs() < 0.04);
            assert!(g.app.get_impulse_y() > 0.);
            assert!(g.app.get_contact_impulse() > 4.);
            assert!(g.app.get_point_count() > 0);
        }
        bounced |= tick > 50 && g.app.get_lift_speed() > 0.25;
    }
    assert!(bounced);
    assert_eq!(g.app.get_landings(), 1);
    assert!(g.app.get_contact_active());
    let last = g.app.get_separations();
    let count = g.app.get_solved();
    g.event("slide-arm", true)?;
    assert_eq!(g.app.get_solved(), count);
    assert!(g.app.get_contact_active());
    g.shift(0.25, true)?;
    assert_eq!(g.app.get_separations(), last + 1);
    assert!(!g.app.get_contact_active());
    assert_eq!(g.app.get_point_count(), 0);
    assert!(g.app.get_crew_y().abs() < 0.02);
    g.load(&original, true)?;
    assert_ne!(g.app.get_pilot_ticket(), ticket);
    assert_eq!(g.app.get_lift_speed(), 0.);
    assert_eq!(g.app.get_crew_y(), 0.);
    Ok(())
}

#[test]
fn sleeping_contacts_outlive_force_reports_and_clear_on_disable_and_restore() -> TestResult {
    let mut g = Game::new()?;
    let original = g.save()?;
    for _ in 0..65 {
        assert!(g.app.invoke_simulate());
        assert_eq!(g.live.invoke("simulate", &[])?, Some(true.into()));
    }
    g.check()?;
    assert_eq!(g.app.get_contact_starts(), 1);
    assert_eq!(g.app.get_point_count(), 0);
    assert!(g.app.get_contact_active());
    g.app.set_reports(false);
    g.live.set("reports", false.into())?;
    g.event("simulate", true)?;
    assert_eq!(g.app.get_separations(), 1);
    g.app.set_reports(true);
    g.live.set("reports", true.into())?;
    g.event("simulate", true)?;
    assert_eq!(g.app.get_contact_starts(), 2);
    g.load(&original, true)?;
    assert!(!g.app.get_contact_active());
    assert_eq!(g.app.get_separations(), 2);
    Ok(())
}

#[test]
fn sensor_pairs_track_committed_poses_and_are_rebuilt_after_restore() -> TestResult {
    let mut g = Game::new()?;
    assert_eq!(g.app.get_shape_count(), 5);
    let hit = |g: &Game| (g.app.get_map_contact(), g.app.get_scene_contact());
    assert_eq!(hit(&g), (false, false));
    g.shift(1., true)?;
    assert_eq!(hit(&g), (false, false));
    // At x=1.37 only the scene reaches the post (0.95 vs 32/35).
    g.shift(0.37, true)?;
    assert_eq!(hit(&g), (false, true));
    g.shift(0.13, true)?;
    assert_eq!(hit(&g), (true, true));
    // No second entrance when another pose change leaves the same pair intact.
    g.shift(0.05, true)?;
    g.shift(-0.05, true)?;
    assert_eq!(g.app.get_map_arrivals(), 1);
    assert_eq!(g.app.get_scene_arrivals(), 1);
    let saved = g.save()?;
    let ticket = g.app.get_pilot_ticket();
    g.shift(4., false)?;
    assert_eq!(hit(&g), (true, true));
    g.go("ridge", true)?;
    assert_eq!(hit(&g), (true, true));
    g.go("harbor", true)?;
    g.shift(-1., true)?;
    assert_eq!(hit(&g), (false, false));
    g.load(&saved, true)?;
    assert_ne!(ticket, g.app.get_pilot_ticket());
    assert_eq!(hit(&g), (true, true));
    assert_eq!(g.app.get_map_arrivals(), 4);
    assert_eq!(g.app.get_scene_arrivals(), 4);
    g.shift(-0.5, true)?;
    assert_eq!(hit(&g), (false, false));
    Ok(())
}

#[test]
fn transforms_follow_the_prefab_without_replacing_its_members() -> TestResult {
    let mut g = Game::new()?;
    g.event("charge-cell", true)?;
    let keys = g.keys()?;
    let identity = g.save()?;
    for bad in [0., -1., 100.01] {
        g.adjust(20., bad, false)?;
    }
    assert_eq!(g.save()?, identity);
    g.adjust(90., 2., true)?;
    assert_eq!(g.keys()?, keys);
    let position = g.app.get_light_position();
    let map = g.app.get_light_map();
    assert!(
        (position.x + 3.02).abs() < 1e-5 && (position.y - 0.38).abs() < 1e-5,
        "{position:?}"
    );
    assert!(
        (map.x.0 - 60.).abs() < 1e-5 && (map.y.0 - 120.84).abs() < 1e-5,
        "{map:?}"
    );
    let origin = g.app.invoke_lamp_origin();
    assert_eq!(
        g.live.invoke("lamp-origin", &[])?,
        Some(Value::Point3D(origin))
    );
    assert!((origin.x - position.x).abs() < 1e-5 && (origin.y - position.y).abs() < 1e-5);
    let saved = g.save()?;
    g.go("ridge", true)?;
    g.adjust(0., 1., false)?;
    g.go("harbor", true)?;
    assert_eq!(g.app.get_light_position(), position);
    g.adjust(0., 1., true)?;
    g.load(&saved, true)?;
    assert_eq!(g.app.get_light_position(), position);
    assert_eq!(g.app.get_light_map(), map);
    for bad in ["0", "-2", "NaN", "101", "bad"] {
        let mut tokens = saved.clone();
        let index = tokens.iter().position(|v| v == "part/1").ok_or("battery")?;
        tokens[index + 2 + 22] = bad.into();
        g.load(&tokens, false)?;
        assert_eq!(g.save()?, saved);
    }
    // The first archive layout ended every root pose before the custom payload.
    let mut old = saved.clone();
    // Remove the one motor section for v3, then both body motions for v2.
    assert_eq!(old[9], "1");
    let motor = old.iter().position(|s| s == "motor/0").ok_or("motor")?;
    old.drain(motor..motor + 4);
    old.remove(9);
    old[1] = (old[1].parse::<usize>()? - 1).to_string();
    old[3] = "5".into();
    old[4] = "xrack-world-3".into();
    g.load(&old, true)?;
    assert_eq!(g.save()?, saved);
    assert_eq!(old[8], "2");
    assert_eq!(old[9], "motion/0");
    old.drain(8..27);
    old[1] = (old[1].parse::<usize>()? - 2).to_string();
    old[3] = "4".into();
    old[4] = "xrack-world-2".into();
    g.load(&old, true)?;
    assert_eq!(g.save()?, saved);
    old[4] = "xrack-world-1".into();
    let mut cursor = 2;
    while cursor < old.len() {
        let mut length = old[cursor + 1].parse::<usize>()?;
        if old[cursor].starts_with("part/") && old[cursor + 2 + 4] == "-1" {
            old.drain(cursor + 2 + 18..cursor + 2 + 24);
            length -= 6;
            old[cursor + 1] = length.to_string();
        }
        cursor += length + 2;
    }
    g.load(&old, true)?;
    assert_eq!(g.save()?, identity);
    assert_eq!(g.app.get_address(), "ridge");
    g.adjust(45., 1.7, true)?;
    g.event("remove-crate", true)?;
    g.respawn("power-box", true)?;
    assert!((g.app.get_light_position().x + 2.).abs() < 1e-5);
    assert!((g.app.get_light_map().y.0 - 106.84).abs() < 1e-5);
    Ok(())
}

#[test]
fn links_keep_the_selected_frame_across_room_round_trips_and_archives() -> TestResult {
    let mut g = Game::new()?;
    let start = g.app.get_light_position();
    let center = g.app.get_light_map();
    g.link(true, true)?;
    assert!(g.app.get_linked());
    assert_eq!(g.app.get_light_position(), start);
    assert_eq!(g.app.get_light_map(), center);
    assert_eq!(g.app.get_links(), 1);
    g.event("slide-arm", true)?;
    let moved = g.app.get_light_position();
    assert!((moved.y - start.y - 0.6).abs() < 1e-6);
    assert!((g.app.get_light_map().y.0 - center.y.0 + 18.).abs() < 1e-6);
    let data = g.save()?;
    g.go("ridge", true)?;
    g.link(true, false)?;
    g.go("harbor", true)?;
    assert!(g.app.get_linked() && g.app.get_extended());
    assert!((g.app.get_light_position().y - moved.y).abs() < 1e-6);
    let mut restored = Game::new()?;
    restored.load(&data, true)?;
    assert_eq!(restored.save()?, data);
    assert!(restored.app.get_linked());
    restored.link(true, true)?;
    restored.event("slide-arm", true)?;
    assert!((restored.app.get_light_position().y - moved.y).abs() < 1e-6);
    restored.event("remove-crate", true)?;
    restored.respawn("power-box", true)?;
    assert!(!restored.app.get_linked());
    restored.link(false, true)?;
    assert!((restored.app.get_light_position().x - start.x - 0.14).abs() < 1e-6);
    assert!((restored.app.get_light_map().x.0 - center.x.0 - 22.).abs() < 1e-6);
    restored.link(false, true)?;
    assert_eq!(restored.app.get_light_position(), start);
    restored.adjust(43., 1.8, true)?;
    let scaled = restored.app.get_light_position();
    restored.link(true, true)?;
    assert_eq!(restored.app.get_light_position(), scaled);
    Ok(())
}

#[test]
fn corrupt_parent_edges_cannot_replace_the_active_world() -> TestResult {
    let mut g = Game::new()?;
    g.link(true, true)?;
    let saved = g.save()?;
    let keys = g.keys()?;
    let revision = g.app.get_revision();
    // The cell (row 2) already belongs to the arm (row 3).
    for (row, parent) in [
        (3, "2"),
        (2, "2"),
        (2, "0"),
        (2, "-1"),
        (1, "3"),
        (2, "-2"),
        (2, "999999"),
    ] {
        let mut bad = saved.clone();
        let offset = bad
            .iter()
            .position(|v| v == &format!("part/{row}"))
            .ok_or("missing part")?;
        bad[offset + 2 + 4] = parent.into();
        g.load(&bad, false)?;
        assert_eq!(g.keys()?, keys);
        assert_eq!(g.app.get_revision(), revision);
        assert_eq!(g.save()?, saved);
    }
    Ok(())
}

#[test]
fn invalid_prefab_structure_never_commits_a_partial_room() -> TestResult {
    let path = "examples/beacon-relay/world-validation.xr";
    let text = r#"import { GameWorld, WorldPlacement, WorldLifetime, GamePrefab, PrefabPart, WorldStatus } from "../../crates/xrack/ui/game_world.xr";
        import { GameSpawnPose } from "../../crates/xrack/ui/spawn_pool.xr";
        export component Probe inherits Window {
            in-out property <string> owner: "hub";
            private property <GameSpawnPose> origin: GameSpawnPose {
                center: Point2D.new(10px,0px), position: Point3D.new(1,0,0), orientation: Quaternion3D.identity(),
            };
            out property <bool> rejected <- store.status == WorldStatus::InvalidPrefab;
            out property <int> count <- store.count;
            out property <int> visit <- store.visit;
            store := GameWorld {
                world-id: "probe"; rooms: ["one","two"];
                prefabs <- [GamePrefab {id:"station", parts:[
                    PrefabPart { id:"hub",parent:"",kind:"base",offset:root.origin,value:1 },
                    PrefabPart { id:"cell",parent:root.owner,kind:"light",offset:root.origin,value:2 },
                ]}];
                placements:[WorldPlacement {id:"tower",room:"one",lifetime:WorldLifetime::Room,prefab:"station",pose:root.origin}];
            }
            public function start() -> bool { store.start("one") }
        }"#;
    let preview = xrack_compiler::prepare_preview(text, path, Default::default())?;
    let live = Program::from_module(&preview.module)?.create("Probe")?;
    assert_eq!(live.invoke("start", &[])?, Some(true.into()));
    for parent in ["cell", "missing", ""] {
        live.set("owner", Value::String(parent.into()))?;
        assert_eq!(live.invoke("start", &[])?, Some(false.into()));
        assert_eq!(live.get("rejected")?, true.into());
        assert_eq!(live.get("count")?, Value::Int(2));
        assert_eq!(live.get("visit")?, Value::Int(1));
    }
    live.set("owner", Value::String("hub".into()))?;
    assert_eq!(live.invoke("start", &[])?, Some(true.into()));
    assert_eq!(live.get("visit")?, Value::Int(2));
    Ok(())
}

#[test]
fn a_rejected_batch_cannot_move_a_valid_prefix_or_an_attached_child() -> TestResult {
    let path = "examples/beacon-relay/pocket-port.xr";
    let mut text = include_str!("pocket-port.xr").trim_end().to_string();
    assert_eq!(text.pop(), Some('}'));
    text.push_str(r#"
        public function invalid-batch(mode:int) -> bool {
            let a = world.edit-of(root.pilot);
            let b = world.edit-of(root.lamp);
            let shift = WorldEdit {center:Point2D.new(5px,7px),position:Point3D.new(8,9,10),..a};
            if mode == 0 {return world.apply-edits([shift, a]);}
            if mode == 1 {return world.apply-edits([shift, WorldEdit {ticket:b.ticket + 1, ..b}]);}
            if mode == 2 {return world.apply-edits([shift, WorldEdit {scale:Vector3D.new(1,0,1), ..b}]);}
            if mode == 3 {return world.apply-edits([shift, WorldEdit {index:b.index + 1, ticket:root.lamp.ticket, ..b}]);}
            world.apply-edits([])
        }
    }"#);
    let preview = xrack_compiler::prepare_preview(&text, path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let app = program.create("PocketPort")?;
    app.invoke("start", &[])?;
    let before = app.invoke("export-save", &[])?;
    for mode in 0..5 {
        assert_eq!(
            app.invoke("invalid-batch", &[Value::Int(mode)])?,
            Some(Value::Bool(false))
        );
        assert_eq!(app.get("revision")?, Value::Int(1));
        assert_eq!(app.get("crew-x")?, Value::Float(0.));
        assert_eq!(app.get("pack-x")?, Value::Float(-2.));
        assert_eq!(app.invoke("export-save", &[])?, before);
        assert!(app.take_error().is_none());
    }
    Ok(())
}

#[test]
fn forward_links_and_relative_offsets_are_independent_of_placement_coordinates() -> TestResult {
    let path = "examples/beacon-relay/hierarchy-probe.xr";
    let source = r#"import { GameWorld, WorldPlacement, WorldLifetime, GamePrefab, PrefabPart } from "../../crates/xrack/ui/game_world.xr";
        import { GameSpawnPose, GameSpawnHandle } from "../../crates/xrack/ui/spawn_pool.xr";
        export component Probe inherits Window {
            private pure function at(x:float) -> GameSpawnPose {
                GameSpawnPose {center:Point2D.new(x * 1px,0px), position:Point3D.new(x,0,0), orientation:Quaternion3D.identity()}
            }
            in-out property <string> owner: "body";
            world := GameWorld {
                world-id:"topology"; rooms:["one","two"];
                prefabs <- [GamePrefab {id:"rig",parts:[
                    PrefabPart{id:"body",parent:"",kind:"root",offset:root.at(0),value:0},
                    PrefabPart{id:"tip",parent:"distal",kind:"tip",offset:root.at(1),value:0},
                    PrefabPart{id:"sibling",parent:"joint",kind:"sibling",offset:root.at(0.25),value:0},
                    PrefabPart{id:"distal",parent:"joint",kind:"distal",offset:root.at(0.5),value:0},
                    PrefabPart{id:"joint",parent:root.owner,kind:"joint",offset:root.at(4),value:0},
                ]}];
                placements:[
                    WorldPlacement{id:"a",room:"one",lifetime:WorldLifetime::Room,prefab:"rig",pose:root.at(0)},
                    WorldPlacement{id:"b",room:"one",lifetime:WorldLifetime::Room,prefab:"rig",pose:root.at(1e18)},
                ];
            }
            private property <GameSpawnHandle> tip <- world.find("a","tip");
            private property <GameSpawnHandle> distal <- world.find("a","distal");
            private property <GameSpawnHandle> joint <- world.find("a","joint");
            out property <int> revision <- world.revision;
            public function start()->bool {world.start("one")}
            public pure function tip-x()->float {
                let p=world.spatial(root.tip);
                p.position.x
            }
            public pure function local-x(id:string)->float {
                let p=world.relative-pose(world.find(id,"tip"),world.find(id,"sibling"));
                p.position.x + p.center.x / 1px
            }
            public function reject-cycle()->bool { world.reparent(root.joint,root.tip,true) }
            public function reject-self()->bool { world.reparent(root.tip,root.tip,false) }
            public function reject-owner()->bool { world.reparent(root.tip,root.distal,true) }
            public function reject-cross()->bool { world.reparent(root.tip,world.find("b","body"),true) }
            public function reject-root()->bool { world.reparent(world.find("a","body"),root.distal,false) }
            public function transfer()->bool { world.reparent(root.distal,world.find("a","sibling"),true) }
            public function slide()->bool { world.move-local(world.find("a","sibling"),root.at(1.25)) }
        }"#;
    let preview = xrack_compiler::prepare_preview(source, path, Default::default())?;
    let app = Program::from_module(&preview.module)?.create("Probe")?;
    assert_eq!(app.invoke("start", &[])?, Some(true.into()));
    assert_eq!(app.invoke("tip-x", &[])?, Some(Value::Float(5.5)));
    for id in ["a", "b"] {
        assert_eq!(
            app.invoke("local-x", &[Value::String(id.into())])?,
            Some(Value::Float(2.5))
        );
    }
    for action in [
        "reject-cycle",
        "reject-cross",
        "reject-self",
        "reject-owner",
        "reject-root",
    ] {
        assert_eq!(app.invoke(action, &[])?, Some(false.into()), "{action}");
        assert_eq!(app.get("revision")?, Value::Int(1));
    }
    app.set("owner", Value::String("tip".into()))?;
    assert_eq!(app.invoke("start", &[])?, Some(false.into()));
    assert_eq!(app.get("revision")?, Value::Int(1));
    assert_eq!(app.invoke("transfer", &[])?, Some(true.into()));
    assert_eq!(app.invoke("tip-x", &[])?, Some(Value::Float(5.5)));
    assert_eq!(app.invoke("slide", &[])?, Some(true.into()));
    assert_eq!(app.invoke("tip-x", &[])?, Some(Value::Float(6.5)));
    assert_eq!(app.take_error(), None);
    Ok(())
}

#[test]
fn compound_colliders_validate_before_mount_and_filter_both_sides() -> TestResult {
    let source = r#"import {GameWorld, WorldPlacement, WorldLifetime, GamePrefab, PrefabPart, WorldCollider, WorldShape, WorldShapeKind, WorldStatus}
        from "../../crates/xrack/ui/game_world.xr";
        import { GameSpawnPose } from "../../crates/xrack/ui/spawn_pool.xr";
        export component Probe inherits Window {
            in-out property <string> target: "tip";
            in-out property <int> filter: 2;
            in-out property <float> size: 1;
            in-out property <float> gap: 0;
            in-out property <float> radius-check: 1;
            in-out property <float> height-check: 2;
            in-out property <bool> empty: false;
            private property <[WorldShape]> none;
            private property <GameSpawnPose> origin: GameSpawnPose {
                center:Point2D.new(0px,0px), position:Point3D.new(0,0,0), orientation:Quaternion3D.identity()
            };
            store := GameWorld {
                world-id:"sensor"; rooms:["a","b"];
                overlap-changed(pair, planar, entering) => {
                    if store.set-value(pair.body,123) { root.reentrant = true; }
                }
                prefabs:[GamePrefab {id:"arm", parts:[
                    PrefabPart {id:"hub",parent:"",kind:"hub",offset:root.origin,value:0},
                    PrefabPart {id:"tip",parent:"hub",kind:"end",offset:root.origin,value:0},
                ]}];
                placements:[WorldPlacement {id:"robot",prefab:"arm",room:"a",lifetime:WorldLifetime::Room,pose:root.origin}];
                colliders <- [
                    WorldCollider {id:"robot",part:"hub",sensor:true,layer:2,mask:1,shapes: [
                        WorldShape {kind:WorldShapeKind::Box,
                            map-size:Vector2D.new(20px,20px),map-offset:Vector2D.new(0px,0px),
                            size:Vector3D.new(root.size,1,1),offset:Vector3D.new(0,0,0)}
                    ]},
                    WorldCollider {id:"robot",part:root.target,sensor:false,layer:1,mask:root.filter,
                        shapes:root.empty ? root.none : [
                            WorldShape {kind:WorldShapeKind::Sphere,
                                map-size:Vector2D.new(10px,10px),map-offset:Vector2D.new(root.gap * 10px,0px),
                                size:Vector3D.new(1,1,root.radius-check),offset:Vector3D.new(root.gap,0,0)},
                            WorldShape {kind:WorldShapeKind::Capsule,
                                map-size:Vector2D.new(10px,20px),map-offset:Vector2D.new(-root.gap * 10px,0px),
                                size:Vector3D.new(1,root.height-check,1),offset:Vector3D.new(-root.gap,0,0)},
                        ]},
                ];
            }
            out property <int> revision <- store.revision;
            out property <bool> invalid <- store.status == WorldStatus::InvalidCollider;
            out property <int> contacts <- Model.count(store.scene-overlaps) + Model.count(store.map-overlaps);
            out property <int> boxes <- Model.count(store.volumes);
            out property <bool> reentrant;
            public function mount() -> bool { store.start("a") }
            public function leave() -> bool { store.enter("b") }
            public function reset() -> bool { store.enter("a") }
            public function detach() -> bool { store.remove(store.find("robot","tip")) }
            public function attach() -> bool { let h = store.respawn("robot"); h.ticket > 0 }
        }"#;
    let module = xrack_compiler::prepare_preview(
        source,
        "examples/beacon-relay/sensor.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&module.module)?.create("Probe")?;
    let run = |method, boxes, hits| -> TestResult {
        assert_eq!(live.invoke(method, &[])?, Some(true.into()));
        assert_eq!(live.get("boxes")?, Value::Int(boxes));
        assert_eq!(live.get("contacts")?, Value::Int(hits));
        assert_eq!(live.get("reentrant")?, false.into());
        Ok(())
    };
    run("mount", 3, 2)?;
    for (key, bad, good) in [
        (
            "target",
            Value::String("missing".into()),
            Value::String("tip".into()),
        ),
        (
            "target",
            Value::String("hub".into()),
            Value::String("tip".into()),
        ),
        ("filter", Value::Int(4294967296), Value::Int(2)),
        ("size", Value::Float(0.), Value::Float(1.)),
        ("radius-check", Value::Float(0.9), Value::Float(1.)),
        ("height-check", Value::Float(0.9), Value::Float(2.)),
        ("empty", Value::Bool(true), Value::Bool(false)),
    ] {
        live.set(key, bad)?;
        assert_eq!(live.invoke("mount", &[])?, Some(false.into()));
        assert_eq!(live.get("invalid")?, true.into());
        assert_eq!(live.get("revision")?, Value::Int(1));
        assert_eq!(live.get("contacts")?, Value::Int(2));
        live.set(key, good)?;
    }
    run("leave", 0, 0)?;
    run("reset", 3, 2)?;
    run("detach", 0, 0)?;
    run("attach", 3, 2)?;
    for (mask, hits) in [(1, 0), (0, 0), (4294967295, 2)] {
        live.set("filter", Value::Int(mask))?;
        run("mount", 3, hits)?;
    }
    // The sensor fits inside the gap. At 1.2 units only the map overlaps.
    for (gap, hits) in [(2., 0), (1.2, 1), (0.9, 2)] {
        live.set("gap", Value::Float(gap))?;
        run("mount", 3, hits)?;
    }
    Ok(())
}

#[test]
fn rigid_settings_control_trajectory_and_invalid_profiles_do_not_mount() -> TestResult {
    let path = "examples/beacon-relay/pocket-port.xr";
    let mut source = include_str!("pocket-port.xr").trim_end().to_owned();
    assert_eq!(source.pop(), Some('}'));
    source.push_str(
        r#"
        out property <float> z-position <- root.pilot-slot.position.z;
        out property <bool> invalid-profile <- world.status == WorldStatus::InvalidBody;
        public function mount() -> bool { world.start("harbor") }
        public function kick(x:float,y:float,z:float) -> bool {
            world.apply-impulse(root.pilot,Vector3D.new(x,y,z))
        }
        public function advance(steps:int) -> bool {
            for _ in steps { if !world.step-physics() {return false;} }
            true
        }
    }"#,
    );
    let prepare = |src: &str| -> TestResult<Instance> {
        let module = xrack_compiler::prepare_preview(src, path, Default::default())?;
        let (program, _) = Program::from_module_with_file_resources(&module.module, path, None)?;
        Ok(program.create("PocketPort")?)
    };
    for (from, to) in [
        (
            "mode: Motion::Planar, mass: 1",
            "mode: Motion::Planar, mass: 0",
        ),
        (
            "gravity-scale: 1, friction: 0.45",
            "gravity-scale: 1, friction: -1",
        ),
        ("restitution: 0.25", "restitution: 1.2"),
        ("Rigid { id: \"scout\"", "Rigid { id: \"pier\""),
        ("Rigid { id: \"scout\"", "Rigid { id: \"dock\""),
        (
            "velocity: Vector3D.new(0,0,0)",
            "velocity: Vector3D.new(0,0,1)",
        ),
    ] {
        assert!(source.contains(from));
        let game = prepare(&source.replacen(from, to, 1))?;
        assert_eq!(game.invoke("mount", &[])?, Some(false.into()), "{to}");
        assert_eq!(game.get("invalid-profile")?, true.into());
        assert_eq!(game.get("count")?, Value::Int(0));
    }
    let run = |src: &str, impulse: [f64; 3], ticks: i64, property: &str| -> TestResult<f64> {
        let game = prepare(src)?;
        assert_eq!(game.invoke("mount", &[])?, Some(true.into()));
        assert_eq!(
            game.invoke("kick", &impulse.map(Value::Float))?,
            Some(true.into())
        );
        assert_eq!(
            game.invoke("advance", &[Value::Int(ticks)])?,
            Some(true.into())
        );
        let Value::Float(value) = game.get(property)? else {
            return Err("motion sample".into());
        };
        Ok(value)
    };
    let jump = [0., 4.8, 0.];
    let heavy = source.replacen("mass: 1", "mass: 2", 1);
    assert!((run(&heavy, jump, 1, "lift-speed")? - (2.4 - 9.81 / 60.)).abs() < 0.001);
    let free = source.replacen("gravity-scale: 1", "gravity-scale: 0", 1);
    assert!((run(&free, jump, 12, "lift-speed")? - 4.8).abs() < 0.001);
    let spatial = free.replace("Motion::Planar", "Motion::Spatial");
    assert!(run(&spatial, [0., 0., 1.], 12, "z-position")? > 0.15);
    let smooth = source
        .replace("friction: 0.45", "friction: 0")
        .replace("friction: 0.65", "friction: 0");
    let slide = [2., 0., 0.];
    assert!(run(&smooth, slide, 60, "crew-x")? > run(&source, slide, 60, "crew-x")? + 0.2);
    let bounce = source
        .replace("restitution: 0.25", "restitution: 0.9")
        .replace("restitution: 0.15", "restitution: 0.9");
    let dead = source
        .replace("restitution: 0.25", "restitution: 0")
        .replace("restitution: 0.15", "restitution: 0");
    assert!(run(&bounce, jump, 66, "crew-y")? > run(&dead, jump, 66, "crew-y")? + 0.2);
    Ok(())
}

#[test]
fn two_dynamic_bodies_share_one_solved_pair_with_opposite_directed_samples() -> TestResult {
    // The deck is declared first in the collider list, while the courier
    // mounts first. Reversing the receiver should only flip signed vectors.
    let path = "examples/beacon-relay/pocket-port.xr";
    let mut source = include_str!("pocket-port.xr")
        .replace(
            "Motion::Fixed, mass: 1, gravity-scale: 1",
            "Motion::Planar, mass: 1, gravity-scale: 0",
        )
        .replace(
            "restitution: 0.15, lock-rotation: true, velocity: Vector3D.new(0,0,0)",
            "restitution: 0.15, lock-rotation: true, velocity: Vector3D.new(0,2,0)",
        );
    source = source.trim_end().to_owned();
    assert_eq!(source.pop(), Some('}'));
    source.push_str(r#"
        out property <int> pair-count <- Model.count(world.contacts);
        out property <bool> same-point <- root.shoe.position == root.deck.position;
        out property <bool> same-total <- root.feet.normal-impulse == root.floor-contact.normal-impulse;
        public function retire-deck() -> bool { world.remove(root.dock) }
    }"#);
    let module = xrack_compiler::prepare_preview(&source, path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&module.module, path, None)?;
    let app = program.create("PocketPort")?;
    app.invoke("start", &[])?;
    assert_eq!(app.invoke("simulate", &[])?, Some(true.into()));
    for name in ["pair-count", "contact-starts", "solved"] {
        assert_eq!(app.get(name)?, Value::Int(1), "{name}");
    }
    for name in ["contact-active", "same-point", "same-total"] {
        assert_eq!(app.get(name)?, true.into(), "{name}");
    }
    let Value::Float(y) = app.get("impulse-y")? else {
        return Err("contact impulse".into());
    };
    assert!(y > 0.);
    assert_eq!(app.get("floor-impulse-y")?, Value::Float(-y));
    assert_eq!(app.invoke("retire-deck", &[])?, Some(true.into()));
    assert_eq!(app.get("pair-count")?, Value::Int(0));
    assert_eq!(app.get("separations")?, Value::Int(1));
    assert_eq!(app.get("solved")?, Value::Int(1));
    assert_eq!(app.get("contact-active")?, false.into());
    Ok(())
}

#[test]
fn elevator_motor_retains_live_targets_and_restores_a_loaded_carriage() -> TestResult {
    let mut game = Game::new()?;
    let drive = |g: &mut Game, target: f64, valid: bool| -> TestResult {
        let revision = g.app.get_revision();
        assert_eq!(g.app.invoke_move_platform(target), valid);
        assert_eq!(
            g.live.invoke("move-platform", &[Value::Float(target)])?,
            Some(valid.into())
        );
        assert_eq!(g.app.get_revision(), revision + i64::from(valid));
        g.check()
    };
    assert!(game.app.get_connected() && game.app.get_lowered());
    drive(&mut game, 1.75, false)?;
    drive(&mut game, -0.01, false)?;
    game.shift(3.5, true)?;
    let keys = game.keys()?;
    drive(&mut game, 1.5, true)?;
    for _ in 0..20 {
        game.event("simulate", true)?;
    }
    assert_eq!(keys, game.keys()?);
    let height = game.app.get_travel_height();
    assert!(height > 0.15 && height < 1.);
    let checkpoint = game.save()?;
    let mut corrupt = checkpoint.clone();
    let at = corrupt.iter().position(|s| s == "motor/0").ok_or("motor")?;
    corrupt[at + 3] = "9".into();
    game.load(&corrupt, false)?;
    assert_eq!(game.save()?, checkpoint);
    assert_eq!(keys, game.keys()?);
    game.go("ridge", true)?;
    assert_eq!(game.app.get_target_height(), 1.5);
    game.go("harbor", true)?;
    drive(&mut game, 0., true)?;
    game.load(&checkpoint, true)?;
    assert_eq!(game.app.get_target_height(), 1.5);
    assert!((game.app.get_travel_height() - height).abs() < 1e-5);
    for _ in 0..100 {
        game.event("simulate", true)?;
        assert!((game.app.get_crew_y() - game.app.get_travel_height()).abs() < 0.025);
    }
    assert!(game.app.get_raised());
    drive(&mut game, 0., true)?;
    for _ in 0..95 {
        game.event("simulate", true)?;
        assert!((game.app.get_crew_y() - game.app.get_travel_height()).abs() < 0.025);
    }
    assert!(game.app.get_lowered());
    drive(&mut game, 1.5, true)?;
    game.event("remove-platform", true)?;
    assert!(!game.app.get_connected());
    drive(&mut game, 1., false)?;
    game.respawn("freight", true)?;
    assert!(game.app.get_connected());
    assert_eq!(game.app.get_target_height(), 0.);
    Ok(())
}
