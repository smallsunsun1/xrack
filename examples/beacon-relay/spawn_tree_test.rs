use spawn_tree_probe_ui::SpawnTreeProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{RowKey, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Tree {
    aot: SpawnTreeProbe,
    live: Instance,
}

impl Tree {
    fn open(count: i64) -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("spawn-tree-probe.xr"),
            "examples/beacon-relay/spawn-tree-probe.xr",
            Default::default(),
        )?;
        let mut tree = Self {
            aot: SpawnTreeProbe::new(),
            live: Program::from_module(&preview.module)?.create("SpawnTreeProbe")?,
        };
        assert!(tree.aot.invoke_make(count));
        assert_eq!(
            tree.live.invoke("make", &[count.into()])?,
            Some(true.into())
        );
        tree.check()?;
        Ok(tree)
    }

    fn check(&self) -> TestResult {
        for (key, value) in [
            ("links", self.aot.get_links()),
            ("queued", self.aot.get_queued()),
            ("active-count", self.aot.get_active_count()),
        ] {
            assert_eq!(self.live.get(key)?, Value::Int(value), "{key}");
        }
        let Value::RecordList(slots) = self.live.get("slots")? else {
            return Err("no slots".into());
        };
        let native = self.aot.model_slots();
        assert_eq!(slots.model().len(), native.len());
        for i in 0..native.len() {
            let row = native.row(i).ok_or("missing slot")?;
            let other = slots.model().row(i).ok_or("missing live slot")?;
            for (field, value) in [
                ("ticket", Value::Int(row.ticket)),
                ("active", Value::Bool(row.active)),
                ("center", Value::Point2D(row.center)),
                ("position", Value::Point3D(row.position)),
                ("orientation", Value::Quaternion3D(row.orientation)),
            ] {
                assert_eq!(other.field(field), Some(&value), "slot {i} {field}");
            }
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn keys(&self) -> TestResult<Vec<(RowKey, RowKey)>> {
        let native = self.aot.model_instances();
        let Value::RecordList(live) = self.live.get("instances")? else {
            return Err("no instances".into());
        };
        (0..native.len())
            .map(|i| {
                Ok((
                    native.row_key(i).ok_or("missing AOT key")?,
                    live.model().row_key(i).ok_or("missing live key")?,
                ))
            })
            .collect()
    }

    fn point(&self, slot: usize, x: f64, z: f64, center: f64) -> TestResult {
        let row = self.aot.model_slots().row(slot).ok_or("missing slot")?;
        assert!(row.active);
        assert!(
            (row.position.x - x).abs() < 1e-9 && (row.position.z - z).abs() < 1e-9,
            "slot {slot}: {:?}, expected {x}, {z}",
            row.position
        );
        assert!(
            (row.center.x.0 - center).abs() < 1e-9,
            "slot {slot} {:?}",
            row.center
        );
        Ok(())
    }

    fn save(&mut self) -> TestResult<Vec<String>> {
        let data = self.aot.invoke_export_save();
        assert!(!data.is_empty());
        assert_eq!(
            self.live.invoke("export-save", &[])?,
            Some(Value::StringList(data.clone()))
        );
        Ok(data)
    }

    fn restore(&mut self, data: Vec<String>, expected: bool) -> TestResult {
        assert_eq!(self.aot.invoke_import_save(data.clone()), expected);
        assert_eq!(
            self.live
                .invoke("import-save", &[Value::StringList(data)])?,
            Some(expected.into())
        );
        self.check()
    }
}

macro_rules! call {
    ($tree:ident, $name:literal, $method:ident($($arg:expr),*), $expected:expr) => {{
        let expected=$expected;
        assert_eq!($tree.aot.$method($($arg),*),expected,$name);
        assert_eq!($tree.live.invoke($name,&[$(Value::from($arg)),*])?,Some(Value::from(expected)),$name);
        $tree.check()?;
    }};
}

#[test]
fn native_pool_and_both_frontends_exchange_the_same_checkpoint() -> TestResult {
    use xrack_runtime::world::{GameSpawnPool, GameSpawnSave};
    let mut tree = Tree::open(4)?;
    let archive = tree.save()?;
    let mut saved = GameSpawnSave::decode("tree", &archive).ok_or("native decode")?;
    let mut pool = GameSpawnPool::new();
    assert!(pool.restore(&saved.pool));
    let branch = pool.handle_at(1).ok_or("branch")?;
    let prior = pool.local_pose(branch).ok_or("missing local pose")?;
    assert!(pool.detach(branch));
    assert!(pool.queue_release(branch));
    saved.pool = pool.snapshot();
    let edited = saved.encode("tree");
    tree.restore(edited.clone(), true)?;
    assert_eq!(tree.aot.get_links(), 2);
    assert_eq!(tree.aot.get_queued(), 1);
    assert_eq!(tree.save()?, edited);
    assert_ne!(pool.local_pose(branch), Some(prior));
    assert_eq!(pool.flush_releases(), 1);
    call!(tree, "flush", invoke_flush(), 1);
    assert_eq!(
        GameSpawnSave::decode("tree", &tree.save()?)
            .ok_or("decode after flush")?
            .pool,
        pool.snapshot()
    );
    Ok(())
}

#[test]
fn world_and_local_edits_propagate_without_recreating_visual_rows() -> TestResult {
    let mut t = Tree::open(4)?;
    let keys = t.keys()?;
    t.point(0, 6., 0., 60.)?;
    call!(t, "turn", invoke_turn(3, 3., 90.), true);
    t.point(0, 3., -3., 60.)?;
    call!(t, "turn", invoke_turn(1, 6., 0.), true);
    t.point(0, 7., 0., 70.)?;
    assert!((t.aot.invoke_offset(1) + 1.).abs() < 1e-9);
    call!(t, "turn", invoke_turn(3, 0., 0.), true);
    t.point(0, 0., 4., 40.)?;
    call!(t, "switch-owner", invoke_switch_owner(0, 3), true);
    t.point(0, 0., 4., 40.)?;
    call!(t, "turn", invoke_turn(3, 0., 90.), true);
    t.point(0, 4., 0., 40.)?;
    call!(t, "local", invoke_local(0, 2., 90.), true);
    t.point(0, 0., -2., 20.)?;
    call!(t, "unhook", invoke_unhook(0), true);
    call!(t, "unhook", invoke_unhook(0), false);
    call!(t, "turn", invoke_turn(3, -1., 0.), true);
    t.point(0, 0., -2., 20.)?;
    assert_eq!(keys, t.keys()?);
    Ok(())
}

#[test]
fn reusing_or_expiring_a_parent_does_not_capture_its_old_children() -> TestResult {
    let mut t = Tree::open(4)?;
    call!(t, "replace-owner", invoke_replace_owner(), true);
    call!(t, "owner", invoke_owner(0), -1);
    t.point(0, 6., 0., 60.)?;
    call!(t, "connect", invoke_connect(0, 1), true);
    t.point(0, 41., 0., 410.)?;
    call!(t, "expire", invoke_expire(), 1);
    call!(t, "owner", invoke_owner(0), -1);
    t.point(0, 41., 0., 410.)?;
    assert_eq!(t.aot.get_links(), 1);
    Ok(())
}

#[test]
fn a_branch_queue_and_non_topological_snapshot_survive_restore() -> TestResult {
    let mut t = Tree::open(4)?;
    call!(t, "connect", invoke_connect(0, 2), true);
    call!(t, "queue", invoke_queue(2), 3);
    call!(t, "queue", invoke_queue(2), 0);
    call!(t, "cancel", invoke_cancel(1), true);
    let keys = t.keys()?;
    let save = t.save()?;
    assert_eq!(save[4], "spawn-pool-3");
    let mut fresh = Tree::open(2)?;
    fresh.restore(save.clone(), true)?;
    assert_eq!(fresh.save()?, save);
    t.restore(save.clone(), true)?;
    assert_eq!(t.save()?, save);
    for (before, after) in keys.iter().zip(t.keys()?) {
        assert_ne!(before.0, after.0);
        assert_ne!(before.1, after.1);
    }
    call!(t, "stale-rejected", invoke_stale_rejected(), true);
    call!(t, "flush", invoke_flush(), 2);
    call!(fresh, "flush", invoke_flush(), 2);
    assert_eq!(t.aot.get_links(), 0);
    assert_eq!(t.aot.get_active_count(), 2);
    call!(t, "owner", invoke_owner(1), -1);
    assert_eq!(t.save()?, fresh.save()?);
    assert_eq!(t.save()?[4], "spawn-pool-1");
    Ok(())
}

#[test]
fn invalid_topology_and_overflow_are_atomic() -> TestResult {
    let mut t = Tree::open(3)?;
    let keys = t.keys()?;
    let state = t.save()?;
    call!(t, "connect", invoke_connect(2, 0), false);
    call!(t, "switch-owner", invoke_switch_owner(1, 0), false);
    call!(t, "connect", invoke_connect(1, 1), false);
    call!(t, "connect", invoke_connect(0, 3), false);
    call!(t, "local", invoke_local(1, f64::INFINITY, 0.), false);
    for owners in [
        vec![0, 2, -1, -1],
        vec![1, 0, -1, -1],
        vec![1, 2, 0, -1],
        vec![1, 3, -1, -1],
        vec![1, 2, -1, 0],
        vec![-2, 2, -1, -1],
        vec![1, 4, -1, -1],
        vec![1, 2, -1],
    ] {
        assert!(!t.aot.invoke_restore_parents(owners.clone()));
        assert_eq!(
            t.live
                .invoke("restore-parents", &[Value::IntModel(owners.into())])?,
            Some(false.into())
        );
        assert_eq!(t.save()?, state);
    }
    for (index, value) in [
        (0, "-2"),
        (0, "0"),
        (0, "999"),
        (0, "broken"),
        (2, "0"),
        (3, "1"),
    ] {
        let mut corrupt = state.clone();
        let start = corrupt.len() - 4;
        corrupt[start + index] = value.into();
        t.restore(corrupt, false)?;
        assert_eq!(t.save()?, state);
    }
    call!(t, "overflow", invoke_overflow(), true);
    assert_eq!(keys, t.keys()?);
    Ok(())
}

#[test]
fn deep_trees_do_not_recurse_through_the_call_stack() -> TestResult {
    let mut t = Tree::open(64)?;
    call!(t, "turn", invoke_turn(63, 0., 90.), true);
    t.point(0, 0., -63., 630.)?;
    let save = t.save()?;
    t.restore(save.clone(), true)?;
    assert_eq!(t.save()?, save);
    call!(t, "queue", invoke_queue(63), 64);
    call!(t, "flush", invoke_flush(), 64);
    assert_eq!(t.aot.get_links(), 0);
    Ok(())
}

#[test]
fn rig_control_preserves_body_ids_and_momentum_across_pool_changes() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("spawn-tree-probe.xr"),
        "examples/beacon-relay/spawn-tree-probe.xr",
        Default::default(),
    )?;
    let program = Program::from_module(&preview.module)?;
    for flat in [false, true] {
        let live = program.create("SpawnDriveProbe")?;
        let mut app = spawn_tree_probe_ui::SpawnDriveProbe::new();
        app.set_flat(flat);
        live.set("flat", flat.into())?;
        macro_rules! both {
            ($name:literal, $method:ident) => {
                assert!(app.$method(), "AOT {}", $name);
                assert_eq!(
                    live.invoke($name, &[])?,
                    Some(true.into()),
                    "live {}",
                    $name
                );
                assert_eq!(live.take_error(), None);
            };
        }
        both!("start", invoke_start);
        let ids = [app.get_carrier(), app.get_payload()];
        let Value::PhysicsWorld3D(other) = live.get("world")? else {
            return Err("missing world".into());
        };
        let worlds = [app.get_world(), other];
        assert!(ids[0] > 0 && ids[1] > 0 && ids[0] != ids[1]);
        both!("shift", invoke_shift);
        both!("add-sibling", invoke_add_sibling);
        assert_eq!(ids, [app.get_carrier(), app.get_payload()]);
        assert_eq!(live.get("carrier")?, Value::Int(ids[0]));
        assert_eq!(live.get("payload")?, Value::Int(ids[1]));
        for world in &worlds {
            assert!(world.is_kinematic(ids[0]) && world.is_kinematic(ids[1]));
            assert_eq!(world.position(ids[0]).x, 1.);
            assert_eq!(world.position(ids[1]).x, 3.);
            assert!((world.velocity(ids[1]).x - 10.).abs() < 1e-5);
        }
        both!("release", invoke_release);
        both!("stale", invoke_stale);
        both!("invalid-scale", invoke_invalid_scale);
        for world in &worlds {
            assert!(world.is_dynamic(ids[1]));
            assert!(world.step());
            assert!((world.position(ids[1]).x - 4.).abs() < 1e-5);
        }
        both!("resync", invoke_resync);
        assert_eq!(ids, [app.get_carrier(), app.get_payload()]);
        for world in &worlds {
            assert!(world.is_kinematic(ids[1]));
            assert!(world.step());
            assert!((world.position(ids[1]).x - 3.).abs() < 1e-5);
        }
        both!("resize", invoke_resize);
        let replacement = app.get_payload();
        assert_eq!(app.get_carrier(), ids[0]);
        assert_ne!(replacement, ids[1]);
        assert_eq!(live.get("payload")?, Value::Int(replacement));
        for world in &worlds {
            assert!((world.position(replacement).x - 3.).abs() < 1e-5);
            assert!(world.step());
            assert!(world.velocity(replacement).x.abs() < 1e-5);
        }
    }
    Ok(())
}
