//! Generate short-lived, test-only PEM identities on the host with OpenSSL.
use std::{io, path::Path, process::Command, time::Duration};
use xrack_game::{
    network::room::{Position, RoomClient, motion_room, step_motion},
    transport::Identity,
};

fn tls(dir: &Path, args: &[&str]) -> io::Result<()> {
    let out = Command::new("openssl")
        .current_dir(dir)
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Ok(())
}
fn generate(dir: &Path) -> io::Result<()> {
    for ca in ["root", "other"] {
        tls(
            dir,
            &[
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "1",
                "-subj",
                &format!("/CN={ca}"),
                "-keyout",
                &format!("{ca}.key"),
                "-out",
                &format!("{ca}.pem"),
                "-addext",
                "basicConstraints=critical,CA:TRUE",
            ],
        )?;
    }
    for (id, issuer, role) in [
        ("server", "root", "serverAuth"),
        ("client", "root", "clientAuth"),
        ("observer", "root", "clientAuth"),
        ("east", "root", "clientAuth"),
        ("west", "root", "clientAuth"),
        ("stranger", "other", "clientAuth"),
    ] {
        let path = dir.join(id);
        std::fs::create_dir(&path)?;
        std::fs::copy(dir.join("root.pem"), path.join("ca.pem"))?;
        std::fs::write(
            path.join("extensions"),
            format!(
                "basicConstraints=CA:FALSE\nsubjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage={role}\n"
            ),
        )?;
        tls(
            &path,
            &[
                "req",
                "-new",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-subj",
                &format!("/CN={id}"),
                "-keyout",
                "key.pem",
                "-out",
                "csr",
            ],
        )?;
        tls(
            &path,
            &[
                "x509",
                "-req",
                "-in",
                "csr",
                "-CA",
                &format!("../{issuer}.pem"),
                "-CAkey",
                &format!("../{issuer}.key"),
                "-CAcreateserial",
                "-days",
                "1",
                "-extfile",
                "extensions",
                "-out",
                "cert.pem",
            ],
        )?;
    }
    Ok(())
}
#[test]
fn require_valid_certificate_before_publishing_any_state() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    generate(dir.path())?;
    let identity = |name: &str| Identity::load(&dir.path().join(name));
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(async {
            let mut room =
                motion_room("127.0.0.1:0".parse().unwrap(), 8, Duration::from_millis(20))
                    .await?
                    .require_tls(identity("server")?)?;
            let addr = room.address()?;
            let probe = |creds: Option<Identity>, name: Option<&'static str>| {
                tokio::spawn(async move {
                    let mut client = if let Some(creds) = creds {
                        RoomClient::<Position>::connect_tls(addr, creds, name).await?
                    } else {
                        RoomClient::<Position>::connect(addr).await?
                    };
                    for _ in 0..200 {
                        client.poll()?;
                        if let Some(state) = client.state() {
                            return Ok::<_, io::Error>(state.iter().len());
                        }
                        tokio::time::sleep(Duration::from_millis(3)).await;
                    }
                    Err(io::ErrorKind::TimedOut.into())
                })
            };
            let valid = probe(Some(identity("client")?), None);
            let anonymous = probe(None, None);
            let untrusted = probe(Some(identity("stranger")?), Some("localhost"));
            let wrong_name = probe(Some(identity("client")?), Some("wrong.invalid"));
            // A passive plaintext peer sends no ClientHello and cannot consume a game slot.
            let _idle = tokio::net::TcpStream::connect(addr).await?;
            let mut peak = 0;
            for _ in 0..240 {
                step_motion(&mut room)?;
                peak = peak.max(room.peers());
                if valid.is_finished()
                    && untrusted.is_finished()
                    && wrong_name.is_finished()
                    && anonymous.is_finished()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
            assert_eq!(peak, 1);
            assert_eq!(valid.await??, 1);
            for peer in [anonymous, untrusted, wrong_name] {
                assert!(peer.await?.is_err());
            }
            Ok::<_, io::Error>(())
        })?;
    Ok(())
}

#[test]
fn roles_regions_and_authenticated_recovery() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        network::room::{MotionRoom, Regions},
        replication::NetId,
        transport::Accounts,
    };
    let folder = tempfile::tempdir()?;
    let dir = folder.path();
    generate(dir)?;
    let file = dir.join("access.json");
    std::fs::write(
        &file,
        r#"[{"id":41,"role":"player","certificate":"client/cert.pem"},{"id":52,"role":"viewer","certificate":"observer/cert.pem"}]"#,
    )?;
    let identity = |name: &str| Identity::load(&dir.join(name));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let checks = async {
        async fn pump(
            room: &mut MotionRoom,
            users: &mut [&mut RoomClient<Position>],
            ticks: usize,
        ) -> io::Result<()> {
            for _ in 0..ticks {
                step_motion(room)?;
                tokio::time::sleep(Duration::from_millis(2)).await;
                for client in users.iter_mut() {
                    client.poll()?;
                }
            }
            Ok(())
        }
        async fn connect(
            room: &mut MotionRoom,
            identity: Identity,
        ) -> io::Result<RoomClient<Position>> {
            let addr = room.address()?;
            let join = tokio::spawn(async move {
                RoomClient::connect_tls(addr, identity, Some("localhost")).await
            });
            for _ in 0..100 {
                pump(room, &mut [], 1).await?;
                if join.is_finished() {
                    break;
                }
            }
            let mut client = join.await??;
            pump(room, &mut [&mut client], 8).await?;
            Ok(client)
        }
        let mut service = motion_room("127.0.0.1:0".parse().unwrap(), 8, Duration::from_millis(20))
            .await?
            .require_tls(identity("server")?)?
            .restrict(Accounts::load(&file)?, 60)?
            .regions(Regions {
                edge: 1,
                radius: 0,
                retain: 1,
                position: |w, e| w.get::<Position>(e).map(|p| p.0),
            })?;
        let mut player = connect(&mut service, identity("client")?).await?;
        let mut viewer = connect(&mut service, identity("observer")?).await?;
        let id = NetId(41);
        assert_eq!(player.id(), Some(id));
        assert_eq!(viewer.id(), Some(NetId(52)));
        assert_eq!(viewer.state().unwrap().get(id), Some(&Position::default()));
        assert!(viewer.state().unwrap().get(NetId(52)).is_none());
        assert!(connect(&mut service, identity("client")?).await.is_err());
        let tick = service.tick() + 6;
        viewer.submit(tick, &[0, 1])?;
        player.submit(tick, &[-1, 0])?;
        player.submit(tick + 1, &[-1, 0])?;
        pump(&mut service, &mut [&mut player, &mut viewer], 14).await?;
        assert_eq!(viewer.rejection(), Some((tick, "read-only account".into())));
        assert_eq!(player.state().unwrap().get(id), Some(&Position([-2, 0])));
        assert_eq!(viewer.state().unwrap().get(id), None);
        player.submit(service.tick() + 15, &[-1, 0])?;
        drop(player);
        pump(&mut service, &mut [&mut viewer], 20).await?;
        let mut back = connect(&mut service, identity("client")?).await?;
        assert_eq!(back.id(), Some(id));
        assert_eq!(back.state().unwrap().get(id), Some(&Position([-2, 0])));
        let tick = service.tick() + 5;
        back.submit(tick, &[1, 0])?;
        back.submit(tick + 1, &[1, 0])?;
        pump(&mut service, &mut [&mut back, &mut viewer], 12).await?;
        assert_eq!(viewer.state().unwrap().get(id), Some(&Position::default()));
        back.submit(service.tick() + 4, &[1, 0])?;
        pump(&mut service, &mut [&mut back, &mut viewer], 8).await?;
        drop(back);
        pump(&mut service, &mut [&mut viewer], 70).await?;
        assert_eq!(viewer.state().unwrap().get(id), None);
        let fresh = connect(&mut service, identity("client")?).await?;
        assert_eq!(fresh.state().unwrap().get(id), Some(&Position::default()));

        // Two independently bound authorities, identical certificate table.
        // Even before a competing client gets a baseline, it must own the lease.
        let store = dir.join("players");
        let room = || motion_room("127.0.0.1:0".parse().unwrap(), 8, Duration::from_millis(20));
        assert!(room().await?.handoff::<Position>(&store).is_err());
        let configure = |r: MotionRoom| {
            r.require_tls(identity("server")?)?
                .restrict(Accounts::load(&file)?, 600)?
                .handoff::<Position>(&store)
        };
        let mut west = configure(room().await?)?;
        let mut east = configure(room().await?)?;
        let mut owner = connect(&mut west, identity("client")?).await?;
        let tick = west.tick() + 4;
        owner.submit(tick, &[1, -1])?;
        owner.submit(tick + 30, &[1, 1])?;
        pump(&mut west, &mut [&mut owner], 10).await?;
        assert_eq!(owner.state().unwrap().get(id), Some(&Position([1, -1])));
        assert!(connect(&mut east, identity("client")?).await.is_err());
        let mut watcher = connect(&mut east, identity("observer")?).await?;
        assert_eq!(watcher.state().unwrap().get(id), None);
        assert!(!store.join("52.json").exists());
        drop(owner);
        pump(&mut west, &mut [], 5).await?;
        let mut migrated = connect(&mut east, identity("client")?).await?;
        pump(&mut east, &mut [&mut migrated, &mut watcher], 40).await?;
        assert_eq!(migrated.state().unwrap().get(id), Some(&Position([1, -1])));
        assert_eq!(watcher.state().unwrap().get(id), Some(&Position([1, -1])));
        let tick = east.tick() + 4;
        migrated.submit(tick, &[0, 1])?;
        pump(&mut east, &mut [&mut migrated], 9).await?;
        drop(east);
        let restored = connect(&mut west, identity("client")?).await?;
        assert_eq!(restored.state().unwrap().get(id), Some(&Position([1, 0])));
        drop(west);
        // Distinct room service credentials. Neither node accesses the
        // coordinator's state files. A player certificate has no room role.
        let policy = dir.join("rooms.json");
        std::fs::write(
            &policy,
            r#"[{"id":1,"role":"room","certificate":"east/cert.pem"},{"id":2,"role":"room","certificate":"west/cert.pem"},{"id":41,"role":"player","certificate":"client/cert.pem"}]"#,
        )?;
        let mut coordinator = xrack_game::network::room::Coordinator::<Position>::bind(
            "127.0.0.1:0".parse().unwrap(),
            4,
            &dir.join("central"),
            identity("server")?,
            Accounts::load(&policy)?,
        )
        .await?;
        let endpoint = coordinator.address()?;
        let server_task = tokio::spawn(async move {
            loop {
                coordinator.poll().unwrap();
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });
        let node = |r: MotionRoom| -> io::Result<MotionRoom> {
            r.require_tls(identity("server")?)?
                .restrict(Accounts::load(&file)?, 0)
        };
        assert!(
            node(room().await?)?
                .remote_handoff::<Position>(endpoint, identity("client")?, None)
                .await
                .is_err()
        );
        let mut a = node(room().await?)?
            .remote_handoff::<Position>(endpoint, identity("east")?, None)
            .await?;
        let mut b = node(room().await?)?
            .remote_handoff::<Position>(endpoint, identity("west")?, None)
            .await?;
        let mut c = connect(&mut a, identity("client")?).await?;
        c.submit(a.tick() + 4, &[-1, 1])?;
        pump(&mut a, &mut [&mut c], 9).await?;
        assert_eq!(c.state().unwrap().get(id), Some(&Position([-1, 1])));
        assert!(connect(&mut b, identity("client")?).await.is_err());
        drop(a);
        tokio::time::sleep(Duration::from_millis(24)).await;
        let joined = connect(&mut b, identity("client")?).await?;
        assert_eq!(joined.state().unwrap().get(id), Some(&Position([-1, 1])));
        server_task.abort();
        let _ = server_task.await;
        assert!(step_motion(&mut b).is_err());
        assert!(step_motion(&mut b).is_err());
        let file41 = store.join("41.json");
        std::fs::write(&file41, b"broken")?;
        let mut restart = configure(room().await?)?;
        assert!(connect(&mut restart, identity("client")?).await.is_err());
        assert_eq!(std::fs::read(&file41)?, b"broken");
        assert!(connect(&mut restart, identity("observer")?).await.is_ok());

        use xrack_game::{
            collaboration::{Collaborator, DocumentServer, Update},
            map::{MapFile, WorldMap},
        };
        std::fs::write(
            &file,
            r#"[{"id":41,"role":"editor","certificate":"client/cert.pem"},{"id":52,"role":"viewer","certificate":"observer/cert.pem"}]"#,
        )?;
        let path = dir.join("shared.tmj");
        let mut scene = WorldMap::new([10, 10], [10, 10])?;
        let key = scene.place("mark", [1, 1])?;
        MapFile::new(&path).save(&scene)?;
        let reg = Default::default();
        let mut authority = DocumentServer::open("127.0.0.1:0".parse().unwrap(), 8, &path, &reg)
            .await?
            .require_tls(identity("server")?)?
            .restrict(Accounts::load(&file)?)?;
        let addr = authority.address()?;
        let join = |id| tokio::spawn(Collaborator::connect_tls(addr, id, None));
        let writer = join(identity("client")?);
        let reader = join(identity("observer")?);
        for _ in 0..250 {
            authority.poll(&reg, |_| Ok(()))?;
            if writer.is_finished() && reader.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        let mut writer = writer.await??;
        let mut reader = reader.await??;
        let mut local = scene.clone();
        local.get_mut(key).unwrap().at = [17, 19];
        for _ in 0..60 {
            reader.sync(&local, &reg)?;
            authority.poll(&reg, |_| Ok(()))?;
            if reader.conflicted() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        assert!(reader.conflicted());
        assert_eq!(authority.revision(), 1);
        assert_eq!(reader.accept_remote()?, scene);
        for _ in 0..60 {
            writer.sync(&local, &reg)?;
            authority.poll(&reg, |_| Ok(()))?;
            if let Update::Replace(shared) = reader.sync(&scene, &reg)? {
                assert_eq!(*shared, local);
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        assert_eq!(reader.document(), &local);
        assert_eq!(authority.revision(), 2);
        verify_asset_edits(dir, &file, &scene).await
    };
    rt.block_on(checks)?;
    Ok(())
}

async fn verify_asset_edits(
    dir: &Path,
    file: &Path,
    scene: &xrack_game::map::WorldMap,
) -> io::Result<()> {
    use xrack_game::{
        collaboration::{Collaborator, DocumentServer},
        map::MapFile,
        transport::Accounts,
    };
    let identity = |name: &str| Identity::load(&dir.join(name));
    let reg = Default::default();
    let name = "assets/prism.bin";
    let base = vec![7; 262144 + 20];
    let mut next = base.clone();
    next[262145] = 9;
    let catalog = xrack_game::scenes::SceneCatalog::default();
    MapFile::new(dir.join(catalog.file(catalog.entry())?)).save(scene)?;
    let service = DocumentServer::project(
        std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        4,
        dir,
        &catalog,
        std::collections::BTreeMap::from([(name.to_owned(), base.clone())]),
        &reg,
    )
    .await?
    .require_tls(identity("server")?)?
    .restrict(Accounts::load(file)?)?;
    let mut service = service.allow_uploads(|change| {
        if change.replacement()[0] != 7 {
            return Err(io::Error::other("invalid candidate"));
        }
        Ok(Box::new(|| Ok(())))
    })?;
    let addr = service.address()?;
    let editor = tokio::spawn(Collaborator::connect_tls(addr, identity("client")?, None));
    let viewer = tokio::spawn(Collaborator::connect_tls(addr, identity("observer")?, None));
    let wait = || tokio::time::sleep(Duration::from_millis(3));
    for _ in 0..300 {
        service.poll(&reg, |_| Ok(()))?;
        if editor.is_finished() && viewer.is_finished() {
            break;
        }
        wait().await;
    }
    let mut editor = editor.await??;
    let mut viewer = viewer.await??;
    async fn submit(host: &mut DocumentServer, peer: &mut Collaborator) -> io::Result<u64> {
        let reg = &Default::default();
        let local = peer.document().clone();
        for _ in 0..200 {
            host.poll(reg, |_| Ok(()))?;
            peer.sync(&local, reg)?;
            if let Some(result) = peer.take_asset_result() {
                return result;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        Err(io::ErrorKind::TimedOut.into())
    }
    viewer.reserve_asset(name, true)?;
    assert!(submit(&mut service, &mut viewer).await.is_err());
    editor.reserve_asset(name, true)?;
    assert_eq!(submit(&mut service, &mut editor).await?, 1);
    editor.reserve_asset(name, false)?;
    assert_eq!(submit(&mut service, &mut editor).await?, 1);
    assert!(editor.push_asset(name, b"old", &next).is_err());
    assert!(editor.push_asset("assets.json", &base, &next).is_err());
    viewer.push_asset(name, &base, &next)?;
    assert_eq!(
        submit(&mut service, &mut viewer)
            .await
            .err()
            .map(|e| e.kind()),
        Some(io::ErrorKind::InvalidData)
    );
    editor.push_asset(name, &base, b"invalid")?;
    assert_eq!(
        submit(&mut service, &mut editor)
            .await
            .err()
            .map(|e| e.kind()),
        Some(io::ErrorKind::InvalidData)
    );
    assert_eq!(service.asset_generation(), 1);
    assert_eq!(editor.push_asset(name, &base, &next)?, 72);
    assert!(editor.push_asset(name, &base, &next).is_err());
    assert_eq!(submit(&mut service, &mut editor).await?, 2);
    for _ in 0..100 {
        service.poll(&reg, |_| Ok(()))?;
        viewer.sync(scene, &reg)?;
        editor.sync(scene, &reg)?;
        if viewer.asset_generation() == 2 && editor.asset_generation() == 2 {
            break;
        }
        wait().await;
    }
    assert_eq!(&*viewer.asset_files()[name], &next);
    assert_eq!(viewer.asset_delta_bytes(), 20);
    assert_eq!(editor.asset_generation(), 2);
    // Supersede the base while the request is in flight.
    editor.push_asset(name, &next, &base)?;
    service.publish(std::collections::BTreeMap::from([(
        name.to_owned(),
        vec![8; 20],
    )]))?;
    assert_eq!(
        submit(&mut service, &mut editor)
            .await
            .err()
            .map(|e| e.kind()),
        Some(io::ErrorKind::InvalidData)
    );
    assert_eq!(service.asset_generation(), 3);
    Ok(())
}

#[test]
fn replicated_rooms_fail_over_repair_and_stop_without_a_majority()
-> Result<(), Box<dyn std::error::Error>> {
    use std::net::SocketAddr;
    use xrack_game::network::room::{FailoverClient, MotionRoom, Replica, RoomUpdate};
    use xrack_game::transport::Accounts;
    let traffic = xrack_game::transport::Traffic::snapshot();
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    generate(root)?;
    let players = root.join("players.json");
    let rooms = root.join("rooms.json");
    std::fs::write(
        &players,
        r#"[{"id":41,"role":"player","certificate":"client/cert.pem"}]"#,
    )?;
    std::fs::write(
        &rooms,
        r#"[{"id":1,"role":"room","certificate":"east/cert.pem"},{"id":2,"role":"room","certificate":"west/cert.pem"}]"#,
    )?;
    let identity = |key: &str| Identity::load(&root.join(key));
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?
        .block_on(async {
            let any = "127.0.0.1:0".parse::<SocketAddr>().unwrap();
            async fn serve(
                addr: SocketAddr,
                root: &Path,
                ordinal: u8,
            ) -> io::Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
                let mut server = Replica::<Position>::bind(
                    addr,
                    8,
                    &root.join(format!("node-{ordinal}")),
                    Identity::load(&root.join("server"))?,
                    Accounts::load(&root.join("rooms.json"))?,
                    72,
                    ordinal,
                )
                .await?;
                let endpoint = server.address()?;
                Ok((
                    endpoint,
                    tokio::spawn(async move {
                        loop {
                            server.poll().unwrap();
                            tokio::time::sleep(Duration::from_millis(1)).await;
                        }
                    }),
                ))
            }
            let (x, one) = serve(any, root, 1).await?;
            // Directory ownership and replica identity are independent
            // failures. A busy directory must never pass the identity test.
            let duplicate = Replica::<Position>::bind(
                any,
                4,
                &root.join("node-1"),
                identity("server")?,
                Accounts::load(&rooms)?,
                72,
                1,
            )
            .await;
            assert!(matches!(duplicate,Err(ref e) if e.kind()==io::ErrorKind::WouldBlock));
            let (y, two) = serve(any, root, 2).await?;
            let (z, three) = serve(any, root, 3).await?;
            let endpoints = [x, y, z];
            let local = |room: MotionRoom| -> io::Result<MotionRoom> {
                room.require_tls(identity("server")?)?
                    .restrict(Accounts::load(&players)?, 0)
            };
            let host = || motion_room(any, 8, Duration::from_millis(20));
            assert!(
                local(host().await?)?
                    .replicated_handoff::<Position>(72, [x, x, z], identity("east")?, None)
                    .await
                    .is_err()
            );
            assert!(
                local(host().await?)?
                    .replicated_handoff::<Position>(71, endpoints, identity("west")?, None)
                    .await
                    .is_err()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
            let mut a = local(host().await?)?
                .replicated_handoff::<Position>(72, endpoints, identity("east")?, None)
                .await?;
            let mut b = local(host().await?)?
                .replicated_handoff::<Position>(72, endpoints, identity("west")?, None)
                .await?;
            let addresses = [a.address()?, b.address()?];
            let client = identity("client")?;
            let join = tokio::spawn(async move {
                FailoverClient::<Position>::connect_tls(
                    &addresses,
                    client,
                    None,
                    Duration::from_secs(2),
                )
                .await
            });
            for _ in 0..100 {
                step_motion(&mut a)?;
                tokio::time::sleep(Duration::from_millis(3)).await;
                if join.is_finished() {
                    break;
                }
            }
            let mut client = join
                .await?
                .map_err(|e| io::Error::other(format!("initial room: {e}")))?;
            let id = client.id();
            assert_eq!(client.address(), Some(addresses[0]));
            let stream = client.state().unwrap().stream();
            one.abort();
            let _ = one.await;
            client.submit(a.tick() + 5, &[1, -1])?;
            for _ in 0..12 {
                step_motion(&mut a)?;
                step_motion(&mut b)?;
                client.poll().await?;
            }
            assert_eq!(client.state().unwrap().get(id), Some(&Position([1, -1])));
            let wrong = Replica::<Position>::bind(
                x,
                4,
                &root.join("node-1"),
                identity("server")?,
                Accounts::load(&rooms)?,
                72,
                2,
            )
            .await;
            assert!(matches!(wrong,Err(ref e) if e.kind()==io::ErrorKind::InvalidData));
            let (_, one) = serve(x, root, 1).await?;
            let copy = |n: u8| std::fs::read(root.join(format!("node-{n}/41.json")));
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while std::time::Instant::now() < deadline {
                step_motion(&mut a)?;
                step_motion(&mut b)?;
                client.poll().await?;
                // Each replica also maintains its own file-open epoch.
                // Compare the actual player state, not the outer envelope.
                if a.replica_status()
                    .is_some_and(|s| s.ready == [true; 3] && s.repairs > 0)
                    && b.replica_status()
                        .is_some_and(|s| s.ready == [true; 3] && s.repairs > 0)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
            assert_eq!(a.replica_status().unwrap().ready, [true; 3]);
            assert_eq!(b.replica_status().unwrap().ready, [true; 3]);
            assert!(String::from_utf8_lossy(&copy(1)?).contains("[1,-1]"));
            for _ in 0..8 {
                step_motion(&mut a)?;
                step_motion(&mut b)?;
            }
            // A planned boundary crossing must restore a fresh baseline in
            // both directions, without waiting for an actual process crash.
            use xrack_game::network::room::{RoomRegion, RoomRoutes};
            let west = RoomRegion {
                low: [1, -32],
                high: [32, 32],
                address: addresses[1],
            };
            let east = RoomRegion {
                low: [-32, -32],
                high: [1, 32],
                address: addresses[0],
            };
            assert!(RoomRoutes::new(vec![east, east], 0).is_err());
            let margin = RoomRoutes::new(vec![east, west], 1)?;
            assert!(client.route(&margin, |pos| pos.0).await?.is_none());
            assert!(client.migrate(x).await.is_err());
            assert_eq!(client.address(), Some(addresses[0]));
            for dest in [addresses[1], addresses[0]] {
                let routes_for_task = RoomRoutes::new(vec![east, west], 0)?;
                let handoff = tokio::spawn(async move {
                    let event = if dest == addresses[1] {
                        client
                            .route(&routes_for_task, |pos| pos.0)
                            .await?
                            .ok_or_else(|| io::Error::other("expected crossing"))?
                    } else {
                        client.migrate(dest).await?
                    };
                    assert!(matches!(event,RoomUpdate::Reconnected{current,..} if current==dest));
                    Ok::<_, io::Error>(client)
                });
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                while !handoff.is_finished() && std::time::Instant::now() < deadline {
                    step_motion(&mut a)?;
                    step_motion(&mut b)?;
                    tokio::time::sleep(Duration::from_millis(3)).await;
                }
                client = handoff.await??;
                assert_eq!(client.address(), Some(dest));
                assert_eq!(client.id(), id);
                assert_eq!(client.state().unwrap().get(id), Some(&Position([1, -1])));
            }
            client.submit(a.tick() + 90, &[1, 1])?;
            two.abort();
            let _ = two.await;
            step_motion(&mut a)?;
            drop(a);
            tokio::time::sleep(Duration::from_millis(25)).await;
            let switch = tokio::spawn(async move {
                loop {
                    if let RoomUpdate::Reconnected { previous, current } = client.poll().await? {
                        assert_eq!([previous, current], addresses);
                        return Ok::<_, io::Error>(client);
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            });
            let until = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < until {
                step_motion(&mut b)?;
                tokio::time::sleep(Duration::from_millis(3)).await;
                if switch.is_finished() {
                    break;
                }
            }
            let mut client = switch
                .await?
                .map_err(|e| io::Error::other(format!("failover ({} peers): {e}", b.peers())))?;
            assert_ne!(client.state().unwrap().stream(), stream);
            assert_eq!(client.id(), id);
            assert_eq!(client.state().unwrap().get(id), Some(&Position([1, -1])));
            client.submit(b.tick() + 4, &[0, 1])?;
            for _ in 0..10 {
                step_motion(&mut b)?;
                client.poll().await?;
            }
            assert_eq!(client.state().unwrap().get(id), Some(&Position([1, 0])));
            three.abort();
            let _ = three.await;
            assert!(step_motion(&mut b).is_err());
            assert!(b.replica_status().unwrap().failed);
            let stopped = b.tick();
            assert!(step_motion(&mut b).is_err());
            assert_eq!(b.tick(), stopped);
            let totals = xrack_game::transport::Traffic::snapshot().since(traffic);
            assert!(
                totals.read_bytes > 0
                    && totals.written_bytes > 0
                    && totals.received_packets > 0
                    && totals.enqueued_packets > 0
            );
            one.abort();
            Ok::<_, io::Error>(())
        })?;
    Ok(())
}

/// This fixture owns only processes it started. Drop also handles failed assertions.
struct ServerProcess(std::process::Child, std::net::SocketAddr);
impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl ServerProcess {
    fn launch(root: &Path, args: &[&str]) -> io::Result<Self> {
        use std::io::BufRead;
        let bin = std::env::var_os("XRACK_ROOM_SERVER")
            .ok_or_else(|| io::Error::other("Missing server runfile"))?;
        let child = Command::new(Path::new(&bin).canonicalize()?)
            .current_dir(root)
            .args([
                "--listen",
                "127.0.0.1:0",
                "--tls-dir",
                "server",
                "--players",
                "4",
                "--cluster-id",
                "72",
                "--hz",
                "30",
            ])
            .args(args)
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let mut service = Self(child, ([127, 0, 0, 1], 0).into());
        let out = service
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Missing server output"))?;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = tx.send(
                std::io::BufReader::new(out)
                    .read_line(&mut line)
                    .map(|_| line),
            );
        });
        let ready = rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(io::Error::other)??;
        service.1 = ready
            .split_whitespace()
            .last()
            .ok_or_else(|| io::Error::other("Server exited before readiness"))?
            .parse()
            .map_err(io::Error::other)?;
        if !service.1.ip().is_loopback() || service.1.port() == 0 {
            return Err(io::Error::other("Expected a bound loopback endpoint"));
        }
        Ok(service)
    }
}

#[test]
fn standalone_servers_resume_after_region_crossing_and_process_loss() -> io::Result<()> {
    use xrack_game::network::room::{
        FailoverClient, PredictiveClient, RoomRegion, RoomRoutes, RoomUpdate,
    };
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    generate(root)?;
    std::fs::write(
        root.join("players.json"),
        r#"[{"id":41,"role":"player","certificate":"client/cert.pem"},{"id":42,"role":"player","certificate":"observer/cert.pem"}]"#,
    )?;
    std::fs::write(
        root.join("rooms.json"),
        r#"[{"id":1,"role":"room","certificate":"east/cert.pem"},{"id":2,"role":"room","certificate":"west/cert.pem"}]"#,
    )?;
    let replica = |number: &str| {
        ServerProcess::launch(
            root,
            &[
                "--coordinator",
                "--accounts",
                "rooms.json",
                "--replica-id",
                number,
                "--handoff-dir",
                &format!("replica-{number}"),
            ],
        )
    };
    let first = replica("1")?;
    let second = replica("2")?;
    let third = replica("3")?;
    let nodes = [first.1, second.1, third.1].map(|a| a.to_string());
    let room = |name: &str| {
        ServerProcess::launch(
            root,
            &[
                "--accounts",
                "players.json",
                "--room-identity",
                name,
                "--upstream",
                &nodes[0],
                "--upstream",
                &nodes[1],
                "--upstream",
                &nodes[2],
            ],
        )
    };
    let a = room("east")?;
    let b = room("west")?;
    let endpoints = [a.1, b.1];
    let ids = root.join("players");
    std::fs::create_dir_all(ids.join("0"))?;
    std::fs::create_dir_all(ids.join("1"))?;
    for file in ["ca.pem", "cert.pem", "key.pem"] {
        std::fs::copy(root.join("observer").join(file), ids.join("0").join(file))?;
        std::fs::copy(root.join("client").join(file), ids.join("1").join(file))?;
    }
    let report = root.join("migrations.csv");
    let bench = std::env::var_os("XRACK_ROOM_BENCH")
        .ok_or_else(|| io::Error::other("Missing room benchmark"))?;
    let run = Command::new(bench)
        .args([
            "--connect",
            &a.1.to_string(),
            "--handoff-to",
            &b.1.to_string(),
            "--clients",
            "2",
            "--round-trips",
            "3",
            "--latency-ms",
            "8",
            "--jitter-ms",
            "4",
            "--ticks",
            "8",
            "--identities",
        ])
        .arg(&ids)
        .arg("--csv")
        .arg(&report)
        .output()?;
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("returned_to_origin=true"));
    let report = std::fs::read_to_string(report)?;
    assert_eq!(report.lines().count(), 13);
    for (idx, row) in report.lines().skip(1).enumerate() {
        let columns = row.split(',').collect::<Vec<_>>();
        assert_eq!(columns.len(), 9);
        assert_eq!(columns[0].parse::<usize>().unwrap(), idx / 6);
        assert_eq!(columns[1].parse::<usize>().unwrap(), (idx % 6) / 2);
        assert_eq!(columns[7], if idx % 2 == 0 { "4" } else { "0" });
    }
    println!("{}", String::from_utf8_lossy(&run.stdout));
    println!("{report}");
    let routes = RoomRoutes::new(
        vec![
            RoomRegion {
                low: [-10, -10],
                high: [1, 10],
                address: a.1,
            },
            RoomRegion {
                low: [1, -10],
                high: [10, 10],
                address: b.1,
            },
        ],
        0,
    )?;
    let client = Identity::load(&root.join("client"))?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async move {
            type Client = PredictiveClient<
                Position,
                [i16; 2],
                fn(&Position, Option<&[i16; 2]>, u64) -> Position,
            >;
            fn simulate(p: &Position, input: Option<&[i16; 2]>, _: u64) -> Position {
                let [x, z] = input.copied().unwrap_or_default();
                Position([p.0[0] + i64::from(x), p.0[1] + i64::from(z)])
            }
            async fn move_one(
                c: &mut Client,
                to: Position,
                check: Option<&RoomRoutes>,
            ) -> io::Result<()> {
                let tick = c.submit([1, 0])?;
                assert_eq!(c.state(), Some(&to));
                assert_eq!(c.stats().pending, 1);
                if let Some(routes) = check {
                    assert!(c.route(routes, |p| p.0).await?.is_none());
                }
                tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        c.poll().await?;
                        if let Some((_, reason)) = c.rejection() {
                            return Err(io::Error::other(reason));
                        }
                        if let Some(state) = c.authoritative().filter(|s| s.tick() >= tick) {
                            assert_eq!(state.get(c.id().unwrap()), Some(&to));
                            assert_eq!(c.stats().pending, 0);
                            assert_eq!(c.state(), Some(&to));
                            return Ok(());
                        }
                        tokio::time::sleep(Duration::from_millis(3)).await;
                    }
                })
                .await?
            }
            let link = FailoverClient::<Position>::connect_tls(
                &endpoints,
                client,
                None,
                Duration::from_secs(2),
            )
            .await?;
            let mut c = Client::routed(link, 6, simulate)?;
            let id = c.id().unwrap();
            let stream = c.authoritative().unwrap().stream();
            assert_eq!(c.routed_address(), Some(endpoints[0]));
            move_one(&mut c, Position([1, 0]), Some(&routes)).await?;
            c.submit([0, 0])?;
            let crossed = std::time::Instant::now();
            let changed = c.route(&routes, |p| p.0).await?;
            assert!(
                matches!(changed,Some(RoomUpdate::Reconnected{current,..}) if current==endpoints[1])
            );
            let migration = crossed.elapsed();
            assert_eq!(c.authoritative().unwrap().get(id), Some(&Position([1, 0])));
            assert_ne!(c.authoritative().unwrap().stream(), stream);
            assert_eq!(c.state(), Some(&Position([1, 0])));
            assert_eq!(c.stats().previous_stream_dropped, 1);
            assert_eq!(c.stats().pending, 0);
            assert_eq!(c.routed_address(), Some(endpoints[1]));
            drop(first);
            move_one(&mut c, Position([2, 0]), None).await?;
            let stopped = std::time::Instant::now();
            drop(b);
            tokio::time::timeout(Duration::from_secs(8), async {
                loop {
                    if let RoomUpdate::Reconnected { previous, current } = c.poll().await? {
                        assert_eq!([current, previous], endpoints);
                        return Ok::<_, io::Error>(());
                    }
                    tokio::time::sleep(Duration::from_millis(4)).await;
                }
            })
            .await??;
            let recovery = stopped.elapsed();
            assert_eq!(c.id(), Some(id));
            assert_eq!(c.routed_address(), Some(endpoints[0]));
            assert_eq!(c.authoritative().unwrap().get(id), Some(&Position([2, 0])));
            assert_eq!(c.state(), Some(&Position([2, 0])));
            assert_eq!(c.stats().baselines, 3);
            move_one(&mut c, Position([3, 0]), None).await?;
            assert_eq!(c.stats().submitted, 4);
            println!(
                "processes=5 crossing_ms={} recovery_ms={} confirmed_position=3",
                migration.as_millis(),
                recovery.as_millis()
            );
            drop((a, second, third));
            Ok(())
        })
}
