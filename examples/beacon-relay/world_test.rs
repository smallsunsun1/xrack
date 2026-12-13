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
            ("crate-ticket", a.get_crate_ticket().into()),
            ("light-ticket", a.get_light_ticket().into()),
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
        assert!(a.get_consistent() && !a.get_nested_write());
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
            "lift" => self.app.invoke_lift(),
            "charge-cell" => self.app.invoke_charge_cell(),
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
    assert_eq!(&g.keys()?[..3], &keys[..3]);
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
        "pocket-port/1",
        "Battery",
        "cell",
        "power-box",
        "xrack-world-1",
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
    assert_eq!(g.app.get_count(), 8);
    assert_eq!(before, &g.keys()?[..6]);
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
    assert_eq!(other.app.get_count(), 8);

    let keys = g.keys()?;
    let ticket = g.app.get_spare_ticket();
    let standing = g.save()?;
    g.event("retire-beacon", true)?;
    assert!(g.app.get_retired());
    let gone = g.save()?;
    other.load(&gone, true)?;
    assert!(other.app.get_retired());
    other.respawn("reserve", true)?;
    assert_eq!(other.app.get_parts(), 11);
    g.app.set_limit(7);
    g.live.set("limit", 7_i64.into())?;
    g.respawn("reserve", false)?;
    assert!(g.app.get_capacity_error());
    assert_eq!(g.save()?, gone);
    g.app.set_limit(16);
    g.live.set("limit", 16_i64.into())?;
    g.respawn("reserve", true)?;
    assert!(g.app.get_spare_ticket() > ticket);
    assert_eq!(&g.keys()?[..6], &keys[..6]);
    assert_ne!(&g.keys()?[6..], &keys[6..]);
    g.event("write-stale", false)?;
    g.respawn("reserve", false)?;
    assert_eq!(g.app.get_parts(), 11);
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
    assert_eq!(g.app.get_parts(), 9);
    assert_eq!(g.app.get_count(), 6);
    assert!(g.app.get_light_ticket() > ticket);
    assert_eq!(g.app.get_charge(), 0);
    assert_eq!(g.app.get_address(), "");
    assert!(!g.app.get_carrying());
    g.respawn("power-box", false)?;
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
