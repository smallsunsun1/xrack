use super::*;

#[test]
fn two_live_studios_follow_the_same_authority() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async {
        let dir = std::env::temp_dir().join(format!("studio-pair-{}", std::process::id()));
        projects::create(&dir, "empty")?;
        let path = dir.join("scene.xrscene");
        let mut host = studio::Authority::open("127.0.0.1:0".parse()?, &path).await?;
        let addr = host.address()?;
        let server = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        let (mut first, _a) = studio::join(addr, dir.join("first.xrscene"), &[]).await?;
        let (mut second, _b) = studio::join(addr, dir.join("second.xrscene"), &[]).await?;
        assert!(first.get_online() && second.get_online());
        let start = first.get_points()[0].x;
        first.invoke_send("move".into(), 1., 0., 0., 0.);
        let moved = first.get_points()[0].x;
        assert!(moved > start);
        for _ in 0..100 {
            first.invoke_action("sync-tick".into());
            second.invoke_action("sync-tick".into());
            if second.get_points()[0].x == moved && !first.get_dirty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        assert_eq!(second.get_points()[0].x, moved);
        assert!(!first.get_dirty());
        assert!(second.get_room().contains("r2"));
        for _ in 0..50 {
            first.invoke_send("sync-tick".into(), 390., 230., 1., 0.);
            second.invoke_action("sync-tick".into());
            if !second.get_peers().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        second.invoke_action("peer-follow".into());
        assert!(second.get_follow_id() > 0, "{}", second.get_notice());
        second.invoke_action("peer-follow".into());
        assert_eq!(second.get_follow_id(), 0);
        assert!(!second.get_dirty());
        let (reopened, _scope) = studio::open(&path, &[])?;
        assert_eq!(reopened.get_points()[0].x, moved);
        assert!(!dir.join("first.xrscene").exists());
        second.invoke_action("save".into());
        assert!(dir.join("second.xrscene").exists());
        server.abort();
        std::fs::remove_dir_all(dir)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn shared_project_transfers_assets_and_isolates_scene_cursors()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    tokio::task::LocalSet::new().block_on(&runtime, async {
        let dir = std::env::temp_dir().join(format!("studio-project-{}", std::process::id()));
        projects::create(&dir, "arena")?;
        let mut host = studio::Authority::project("127.0.0.1:0".parse()?, &dir).await?;
        let addr = host.address()?;
        let server = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        // The document authority published an immutable snapshot. Remove
        // this fixture's source files so clients cannot rely on server paths.
        std::fs::remove_dir_all(dir.join("assets"))?;
        let (mut first, a) = studio::join(addr, dir.join("a.xrscene"), &[]).await?;
        let (mut second, b) =
            studio::join_scene(addr, dir.join("b.xrscene"), &[], None, Some("arena")).await?;
        let (mut third, c) =
            studio::join_scene(addr, dir.join("c.xrscene"), &[], None, Some("scene")).await?;
        assert!(first.get_room().contains("arena"));
        assert!(third.get_room().contains("scene"));
        assert!(
            second
                .get_points()
                .iter()
                .any(|p| p.file && p.model.is_loaded())
        );
        assert_ne!(second.get_points()[0].x, third.get_points()[0].x);
        let start = third.get_points()[0].x;
        first.invoke_send("sync-tick".into(), 360., 240., 1., 0.);
        for _ in 0..80 {
            second.invoke_action("sync-tick".into());
            third.invoke_action("sync-tick".into());
            if !second.get_peers().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        let cursor = &second.get_peers()[0];
        assert!((cursor.x - 360.).abs() < 1. && (cursor.y - 240.).abs() < 1.);
        assert!(third.get_peers().is_empty());
        assert!(second.get_room().contains("r1"));
        first.invoke_send("move".into(), 1., 0., 0., 0.);
        for _ in 0..100 {
            first.invoke_action("sync-tick".into());
            second.invoke_action("sync-tick".into());
            third.invoke_action("sync-tick".into());
            if second.get_room().contains("r2") && second.get_peers().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        assert_eq!(first.get_points()[0].x, second.get_points()[0].x);
        assert!(
            second.get_room().contains("r2"),
            "{} / {}",
            second.get_room(),
            first.get_notice()
        );
        assert_eq!(third.get_points()[0].x, start);
        assert!(third.get_room().contains("r1"));
        assert!(second.get_peers().is_empty());
        drop((a, b, c));
        server.abort();
        std::fs::remove_dir_all(dir)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn loopback_play_instances_recover_missed_steps_and_keep_source_untouched()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let original = std::fs::read(root.join("arena.xrscene"))?;
    app.invoke_action("lab-open".into());
    let windows = app.secondary_windows().unwrap();
    let mut ui = UiDriver::headless(windows[0].mount().unwrap(), Size::new(982., 750.));
    ui.click("lab-start");
    assert!(app.get_lab_active(), "{}", app.get_lab_message());
    assert_eq!(app.get_lab_instances().len(), 3);
    app.invoke_send("lab-instance".into(), 1., 0., 0., 0.);
    assert!(app.get_lab_instances()[1].chosen);
    let actor = app.get_lab_actors()[0].key;
    app.invoke_send("lab-actor".into(), actor as f64, 0., 0., 0.);
    assert!(!app.get_lab_fields().is_empty());
    ui.update(|_| {});
    ui.click("lab-right");
    ui.click("lab-lag");
    assert_eq!(app.get_lab_lag(), 2);
    ui.click("lab-step");
    assert_eq!(app.get_lab_frame(), 1, "{}", app.get_lab_message());
    assert_eq!(app.get_lab_bars()[0].age, 1);
    app.set_lab_loss(40);
    for _ in 0..30 {
        app.invoke_action("lab-step".into());
        assert!(!app.get_lab_failed(), "{}", app.get_lab_message());
    }
    assert!(app.get_lab_dropped() > 0 && app.get_lab_bytes() > 0);
    app.set_lab_loss(0);
    app.set_lab_lag(0);
    for _ in 0..3 {
        app.invoke_action("lab-step".into());
    }
    let frame = app.get_lab_frame();
    for _ in 0..100 {
        if !app.get_lab_waiting() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        app.invoke_action("lab-poll".into());
    }
    assert_eq!(app.get_lab_frame(), frame);
    assert_eq!(app.get_lab_bars().last().unwrap().age, 0);
    assert!(
        app.get_lab_network().ends_with("0.0000"),
        "{}",
        app.get_lab_network()
    );
    app.invoke_action("lab-stop".into());
    assert!(!app.get_lab_active());
    assert!(!app.get_dirty() && !app.get_playing());
    assert_eq!(std::fs::read(root.join("arena.xrscene"))?, original);
    Ok(())
}

#[test]
fn two_collaborators_respect_authoritative_cell_locks() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        collaboration::{Collaborator, DocumentServer},
        map::{MapFile, WorldMap},
    };
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("map.xrscene");
    let mut map = WorldMap::new([16, 16], [32, 32])?;
    let a = map.place("a", [33, 32])?;
    let b = map.place("b", [256, 256])?;
    MapFile::new(&path).save(&map)?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?
        .block_on(async {
            let reg = xrack_ecs::Registry::default();
            let mut host =
                DocumentServer::open("127.0.0.1:0".parse().unwrap(), 4, &path, &reg).await?;
            let addr = host.address()?;
            let connect = tokio::spawn(async move {
                Ok::<_, std::io::Error>((
                    Collaborator::connect(addr).await?,
                    Collaborator::connect(addr).await?,
                ))
            });
            let wait = || tokio::time::sleep(std::time::Duration::from_millis(2));
            for _ in 0..200 {
                host.poll(&reg, |_| Ok(()))?;
                if connect.is_finished() {
                    break;
                }
                wait().await;
            }
            assert!(connect.is_finished());
            let (mut owner, mut other) = connect.await??;
            assert!(owner.reserve_cells((0..65).map(|x| [x, 0])).is_err());
            use xrack_game::collaboration::CellLeaseStatus;
            owner.reserve_cells([[0, 0], [1, 0], [1, 0]])?;
            assert_eq!(owner.cell_lease_status(), CellLeaseStatus::Pending);
            for _ in 0..100 {
                host.poll(&reg, |_| Ok(()))?;
                owner.sync(&map, &reg)?;
                other.sync(&map, &reg)?;
                if other.reserved_cells().count() == 2 && owner.reserved_cells().count() == 2 {
                    break;
                }
                wait().await;
            }
            assert!(owner.reserved_cells().any(|(_, _, own)| own));
            assert!(other.reserved_cells().any(|(_, _, own)| !own));
            assert_eq!(other.reserved_cells().count(), 2);
            other.reserve_cells([[1, 0], [2, 0]])?;
            for _ in 0..100 {
                host.poll(&reg, |_| Ok(()))?;
                owner.sync(&map, &reg)?;
                other.sync(&map, &reg)?;
                if other.cell_lease_status() == CellLeaseStatus::Occupied {
                    break;
                }
                wait().await;
            }
            assert_eq!(owner.cell_lease_status(), CellLeaseStatus::Held);
            assert_eq!(other.cell_lease_status(), CellLeaseStatus::Occupied);
            let mut edit = map.clone();
            edit.get_mut(b).unwrap().at = [140, 35];
            for _ in 0..100 {
                other.sync(&edit, &reg)?;
                host.poll(&reg, |_| Ok(()))?;
                if other.conflicted() {
                    break;
                }
                wait().await;
            }
            assert!(other.conflicted());
            assert_eq!(other.reserved_cells().count(), 2);
            assert!(!other.reserved_cells().any(|(_, _, own)| own));
            assert_eq!(host.document(), &map);
            let mut unlocked = other.accept_remote()?;
            owner.reserve_cell(None)?;
            for _ in 0..100 {
                host.poll(&reg, |_| Ok(()))?;
                other.sync(&unlocked, &reg)?;
                if other.reserved_cells().next().is_none() {
                    break;
                }
                wait().await;
            }
            assert!(other.reserved_cells().next().is_none());
            let baseline = host.revision();
            unlocked.get_mut(a).unwrap().at = [61, 42];
            for _ in 0..100 {
                other.sync(&unlocked, &reg)?;
                host.poll(&reg, |_| Ok(()))?;
                if host.revision() > baseline {
                    break;
                }
                wait().await;
            }
            assert_eq!(host.document(), &unlocked);
            Ok::<_, std::io::Error>(())
        })?;
    Ok(())
}

#[test]
fn play_lab_retries_delayed_inputs_and_rejoins_after_history_eviction()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("game");
    projects::create(&dir, "arena")?;
    let (mut a, _scope) = studio::open_project(&dir, false)?;
    a.invoke_action("lab-open".into());
    a.invoke_action("lab-start".into());
    a.invoke_send("lab-instance".into(), 1., 0., 0., 0.);
    a.invoke_send("lab-actor".into(), 2., 0., 0., 0.);
    a.invoke_action("lab-possess".into());
    assert_eq!(a.get_lab_control(), 2);
    a.invoke_send("lab-instance".into(), 2., 0., 0., 0.);
    a.invoke_action("lab-possess".into());
    assert!(a.get_lab_failed());
    a.invoke_send("lab-instance".into(), 1., 0., 0., 0.);
    a.set_lab_input_lag(2);
    a.set_lab_uplink_loss(80);
    a.set_lab_jitter(4);
    a.invoke_send("lab-input".into(), 1., 0., 0., 0.);
    let step = |a: &mut Studio| {
        a.invoke_action("lab-step".into());
        assert!(!a.get_lab_failed(), "{}", a.get_lab_message());
    };
    step(&mut a);
    step(&mut a);
    assert_eq!(a.get_lab_up_dropped(), 0);
    for _ in 0..18 {
        step(&mut a);
    }
    assert!(a.get_lab_up_dropped() > 0 && a.get_lab_retries() > 0);
    a.set_lab_uplink_loss(0);
    for _ in 0..8 {
        step(&mut a);
    }
    a.invoke_action("lab-connect".into());
    assert!(!a.get_lab_connected());
    a.invoke_send("lab-input".into(), 0., 0., 0., 0.);
    assert!(a.get_lab_failed());
    for _ in 0..75 {
        step(&mut a);
    }
    assert!(a.get_lab_instances()[1].label.contains("Disconnect"));
    a.invoke_action("lab-connect".into());
    assert!(a.get_lab_connected(), "{}", a.get_lab_message());
    assert_eq!(a.get_lab_rejoins(), 1);
    a.set_lab_jitter(0);
    for _ in 0..5 {
        step(&mut a);
    }
    assert_eq!(a.get_lab_frame(), 108);
    a.invoke_action("lab-export".into());
    let csv = std::fs::read_to_string(a.get_lab_capture())?;
    assert_eq!(csv.lines().count(), 1 + 108 * 2);
    let last = csv
        .lines()
        .rev()
        .nth(1)
        .unwrap()
        .split(',')
        .collect::<Vec<_>>();
    assert_eq!(last.len(), 17);
    assert_eq!(last[14], "1");
    assert!(csv.lines().any(|r| r.contains(",false,")));
    assert!(
        a.get_lab_network().ends_with("0.0000"),
        "{}",
        a.get_lab_network()
    );
    a.invoke_action("lab-stop".into());
    assert!(!a.get_dirty());
    Ok(())
}

#[test]
fn authoritative_preview_assigns_seats_replays_input_and_checks_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let p = root.path().join("local");
    let other = root.path().join("different");
    projects::create(&p, "empty")?;
    projects::create(&other, "empty")?;
    let path = p.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.place("spawn", [420, 320])?;
    std::fs::write(path, map.to_scene()?)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&rt, async {
        assert!(
            studio::PlayServer::bind(&p, "0.0.0.0:0".parse()?, None)
                .await
                .is_err()
        );
        let host = studio::PlayServer::bind(&p, "127.0.0.1:0".parse()?, None).await?;
        let addr = host.address()?;
        let service = tokio::task::spawn_local(host.run());
        let (mut a, _owner) = studio::join_play(&p, addr, None, None).await?;
        let (mut b, _other) = studio::join_play(&p, addr, None, None).await?;
        assert!(
            a.get_remote_info().contains("#1"),
            "{}",
            a.get_remote_info()
        );
        assert!(b.get_remote_info().contains("#2"));
        assert!(studio::join_play(&other, addr, None, None).await.is_err());
        let (mut spectator, _watch) = studio::join_play(&p, addr, None, None).await?;
        assert!(spectator.get_remote_info().contains("Spectate"));
        spectator.invoke_send("canvas".into(), 0., 0., 440., 240.);
        assert!(spectator.get_failed());
        let initial = a.get_points()[0].x;
        a.invoke_send("canvas".into(), 0., 0., 440., 240.);
        assert_eq!(a.get_input_pending(), 1);
        assert!(a.get_prediction_steps() > 0);
        assert_ne!(a.get_points()[0].x, initial);
        a.invoke_action("remote-predict".into());
        assert_eq!(a.get_points()[0].x, initial);
        a.invoke_action("remote-predict".into());
        a.invoke_send("canvas".into(), 0., 0., 470., 240.);
        assert_eq!(a.get_input_pending(), 2);
        for _ in 0..20 {
            tokio::time::sleep(std::time::Duration::from_millis(16)).await;
            for client in [&mut a, &mut b, &mut spectator] {
                client.invoke_action("tick".into());
            }
        }
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert!(!b.get_failed(), "{}", b.get_notice());
        assert!((a.get_points()[0].x - initial).abs() > 0.01);
        assert!((b.get_points()[0].x - initial).abs() > 0.01);
        assert_eq!(a.get_input_pending(), 0);
        assert_eq!(a.get_input_ack(), 2);
        assert_eq!(
            b.get_prediction_steps(),
            0,
            "a peer must not replay another seat's inputs"
        );
        assert_eq!(spectator.get_prediction_steps(), 0);
        assert!(b.get_remote_info().contains("Corrections 0"));
        b.set_remote_panel(true);
        b.invoke_action("tick".into());
        assert!(
            b.get_remote_stats().contains("P95") && !b.get_remote_stats().contains("Sampling"),
            "{}",
            b.get_remote_stats()
        );
        b.invoke_action("remote-export".into());
        let csv = std::fs::read_to_string(b.get_remote_report())?;
        assert!(csv.starts_with("frame,rtt_us,rx_bytes,checked_actors,mismatch_actor"));
        assert!(csv.lines().skip(1).any(|l| l.ends_with(",2,0")));
        b.invoke_action("remote-sync".into());
        for _ in 0..40 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            b.invoke_action("tick".into());
            if b.get_remote_info().contains("Corrections 1") {
                break;
            }
        }
        assert!(
            b.get_remote_info().contains("Corrections 1"),
            "{}",
            b.get_notice()
        );
        b.invoke_send("canvas".into(), 0., 0., 414., 250.);
        b.invoke_action("remote-rollback".into());
        for _ in 0..75 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            b.invoke_action("tick".into());
            if b.get_verified_rollbacks() != 0 || b.get_replay_fallbacks() != 0 {
                break;
            }
        }
        assert_eq!(
            b.get_verified_rollbacks(),
            1,
            "{} {}",
            b.get_notice(),
            b.get_remote_stats()
        );
        assert!((1..=32).contains(&b.get_replayed_frames()));
        assert_eq!(b.get_input_pending(), 0);
        assert_eq!(b.get_replay_fallbacks(), 0);
        b.invoke_action("remote-tape".into());
        let path = std::path::PathBuf::from(b.get_remote_report());
        assert!(path.is_file(), "{}", b.get_notice());
        assert!(studio::verify_replay(&p, &path)? > 0);
        assert!(studio::verify_replay(&other, &path).is_err());
        service.abort();
        let _ = service.await;
        for _ in 0..50 {
            a.invoke_action("tick".into());
            if a.get_failed() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(a.get_failed());
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn multiplayer_conflicts_keep_other_edits_and_create_a_recovery_copy()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("review");
    projects::create(&root, "empty")?;
    let path = root.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&path)?)?;
    map.place("oak", [200, 205])?;
    std::fs::write(&path, map.to_scene()?)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    tokio::task::LocalSet::new().block_on(&rt, async {
        let mut host = studio::Authority::open("127.0.0.1:0".parse()?, &path).await?;
        let address = host.address()?;
        let task = tokio::task::spawn_local(async move {
            loop {
                host.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        let (mut a, _s1) = studio::join(address, root.join("first.xrscene"), &[]).await?;
        let (mut b, _s2) = studio::join(address, root.join("second.xrscene"), &[]).await?;
        let old = b.get_points()[0].x;
        a.invoke_send("move".into(), 1., 0., 0., 0.);
        a.invoke_send("select".into(), 2., 0., 0., 0.);
        a.invoke_send("move".into(), 0., 1., 0., 0.);
        let y = a.get_points()[1].z;
        b.invoke_send("move".into(), -1., 0., 0., 0.);
        let local = b.get_points()[0].x;
        assert!(local < old);
        for _ in 0..100 {
            a.invoke_action("sync-tick".into());
            if !a.get_dirty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        for _ in 0..100 {
            b.invoke_action("sync-tick".into());
            if b.get_conflict() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        assert!(b.get_conflict(), "{}", b.get_notice());
        b.invoke_action("resolve-open".into());
        assert!(b.get_resolve_open(), "{}", b.get_notice());
        assert_ne!(b.get_resolve_local(), b.get_resolve_remote());
        b.invoke_action("resolve-apply".into());
        assert!(b.get_failed() && b.get_conflict());
        b.invoke_action("resolve-local".into());
        b.invoke_action("resolve-apply".into());
        assert!(!b.get_failed() && !b.get_conflict(), "{}", b.get_notice());
        assert_eq!(b.get_points()[0].x, local);
        assert_eq!(b.get_points()[1].z, y);
        assert!(
            std::fs::read_dir(&root)?
                .flatten()
                .any(|f| f.file_name().to_string_lossy().starts_with("second.r"))
        );
        for _ in 0..100 {
            b.invoke_action("sync-tick".into());
            a.invoke_action("sync-tick".into());
            if a.get_points()[0].x == local && !b.get_dirty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        assert_eq!(a.get_points()[0].x, local);
        assert_eq!(a.get_points()[1].z, y);
        task.abort();
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}

#[test]
fn physical_replay_rebuilds_gravity_and_reports_first_divergence()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("physical");
    let tape = temp.path().join("flight.xrreplay");
    projects::create(&root, "empty")?;
    let file = root.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let id = map.place("box", [200, 200])?;
    map.set_components(
        id,
        [(
            "Motion".into(),
            [
                ("gravity".into(), "true".into()),
                ("height".into(), "5".into()),
                ("speed".into(), "0".into()),
            ]
            .into(),
        )]
        .into(),
    )?;
    std::fs::write(file, map.to_scene()?)?;
    studio::record_replay(&root, &tape, 110)?;
    assert!(studio::record_replay(&root, &tape, 8).is_err());
    assert_eq!(studio::verify_replay(&root, &tape)?, 110);
    let mut data: serde_json::Value = serde_json::from_slice(&std::fs::read(&tape)?)?;
    let byte = data["checks"][0][0].as_u64().unwrap();
    data["checks"][0][0] = (byte ^ 1).into();
    let raw = serde_json::to_vec(&data)?;
    std::fs::write(&tape, raw)?;
    assert!(
        studio::verify_replay(&root, &tape)
            .unwrap_err()
            .to_string()
            .contains("frame 1")
    );
    Ok(())
}

#[test]
fn authoritative_tapes_replay_after_animated_properties_and_falling_bodies()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async {
        for physical in [false, true] {
            let project = tmp.path().join(format!("world-{physical}"));
            projects::create(&project, "arena")?;
            let file = project.join("arena.xrscene");
            let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
            let mut data = map.scene.components(1).unwrap().clone();
            data.insert(
                "XRack".into(),
                [(
                    "source".into(),
                    include_str!("../samples/functions.xr").into(),
                )]
                .into(),
            );
            map.set_components(1, data)?;
            if physical {
                let id = map.place("crate", [376, 257])?;
                map.set_components(
                    id,
                    [(
                        "Motion".into(),
                        [
                            ("height".into(), "8".into()),
                            ("speed".into(), "0".into()),
                            ("gravity".into(), "true".into()),
                        ]
                        .into(),
                    )]
                    .into(),
                )?;
            }
            std::fs::write(file, map.to_scene()?)?;
            let server = studio::PlayServer::bind(&project, "127.0.0.1:0".parse()?, None).await?;
            let addr = server.address()?;
            let server = tokio::task::spawn_local(server.run());
            let tape = project.join("audit.xrreplay");
            let report =
                studio::check_play_recording(&project, addr, None, None, 46, Some(&tape)).await;
            server.abort();
            report?;
            let tick = studio::verify_replay(&project, &tape)?;
            assert!(tick >= 46);
            let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&tape)?)?;
            let base = data["base"]["tick"].as_u64().unwrap();
            assert_eq!(base == 0, physical);
            assert_eq!(tick - base, data["checks"].as_array().unwrap().len() as u64);
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
}
