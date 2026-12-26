use std::{io, time::Duration};
use xrack_ecs::{EntityRef, Inspection};
use xrack_game::{map::WorldMap, replication::NetId};
use xrack_game_editor::{
    GameProfile, StateClient, StateServer,
    play::{
        Appearance,
        sync::{Audience, FieldRequest, NetworkSync, SyncedField},
    },
};

async fn advance(
    server: &mut StateServer,
    clients: &mut [&mut StateClient],
    count: usize,
) -> io::Result<()> {
    for _ in 0..count {
        server.step()?;
        tokio::time::sleep(Duration::from_millis(3)).await;
        for client in &mut *clients {
            client.poll()?;
        }
    }
    Ok(())
}

fn request(actor: u32, expected: &str, next: &str) -> FieldRequest {
    FieldRequest {
        actor,
        component: "Appearance".into(),
        path: "yaw".into(),
        expected: expected.into(),
        value: next.into(),
    }
}

#[test]
fn projected_state_keeps_authority_and_hierarchy_across_connections()
-> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut map = WorldMap::new([20, 20], [100, 100])?;
            let a = map.place("first", [100, 100])?;
            let b = map.place("second", [300, 300])?;
            let gate = map.place("gate", [500, 500])?;
            let sensor = map.place("private", [525, 500])?;
            map.reparent(sensor, Some(gate))?;
            // A public child still belongs to the private subtree. The second
            // client cannot read or write it, even as its declared owner.
            let public = map.place("indicator", [540, 500])?;
            map.reparent(public, Some(sensor))?;
            for (actor, owner, audience) in [
                (gate, a, Audience::Everyone),
                (sensor, a, Audience::Owner),
                (public, b, Audience::Everyone),
                (b, b, Audience::Owner),
            ] {
                let sync = NetworkSync {
                    owner: EntityRef::new(owner),
                    audience,
                    position: true,
                    spawn: true,
                    fields: vec![SyncedField {
                        component: "Appearance".into(),
                        path: "yaw".into(),
                        owner_write: true,
                    }],
                    ..Default::default()
                };
                map.set_components(
                    actor,
                    [
                        (
                            "Appearance".into(),
                            Inspection::collect(&Appearance::default()).stored,
                        ),
                        ("NetworkSync".into(), Inspection::collect(&sync).stored),
                    ]
                    .into(),
                )?;
            }
            let profile = GameProfile::new()?;
            let session = profile.start(&map, Default::default())?;
            let mut server = StateServer::bind("127.0.0.1:0".parse()?, session).await?;
            let mut first = StateClient::connect(server.address()?).await?;
            advance(&mut server, &mut [&mut first], 5).await?;
            assert_eq!(first.owner(), Some(a));
            let copy = server.session_mut().spawn_tree_at(gate, [700, 700])?;
            first.submit(vec![request(gate, "0", "15")])?;
            advance(&mut server, &mut [&mut first], 5).await?;
            let mut other = StateClient::connect(server.address()?).await?;
            advance(&mut server, &mut [&mut first, &mut other], 5).await?;
            let id = |key: u32| NetId(u64::from(key));
            assert_eq!(other.owner(), Some(b));
            assert!(first.state().unwrap().get(id(b)).is_none());
            assert_eq!(first.poses().interval()[1], first.state().unwrap().tick());
            assert!(first.poses().sample(id(b), 0.5, 100., 10).is_none());
            for (key, _, row) in first.state().unwrap().iter() {
                assert_eq!(first.poses().sample(key, 1., 100., 10), row.position);
            }
            assert!(first.state().unwrap().get(id(sensor)).is_some());
            assert!(
                first
                    .state()
                    .unwrap()
                    .iter()
                    .any(|(_, parent, _)| parent == Some(id(copy)))
            );
            let remote = other.state().unwrap();
            assert!(remote.get(id(sensor)).is_none());
            assert!(remote.get(id(public)).is_none());
            assert!(first.state().unwrap().get(id(public)).is_some());
            assert_eq!(remote.iter().len(), 3);
            assert_eq!(remote.get(id(copy)).unwrap().prototype, Some(gate));
            assert_eq!(
                remote.get(id(gate)).unwrap().fields["Appearance"]["yaw"],
                "15"
            );
            assert_eq!(remote.get(id(gate)).unwrap().fields["Appearance"].len(), 1);
            assert!(
                server
                    .session_mut()
                    .apply_peer_fields(b, &[request(public, "0", "25")])
                    .is_err()
            );
            other.submit(vec![request(gate, "15", "45")])?;
            first.submit(vec![request(gate, "15", "90"), request(sensor, "12", "90")])?;
            advance(&mut server, &mut [&mut first, &mut other], 6).await?;
            assert!(other.rejection().is_some());
            assert!(first.rejection().is_some());
            assert_eq!(
                first.state().unwrap().get(id(gate)).unwrap().fields["Appearance"]["yaw"],
                "15"
            );
            drop(first);
            advance(&mut server, &mut [&mut other], 5).await?;
            let mut rejoined = StateClient::connect(server.address()?).await?;
            advance(&mut server, &mut [&mut rejoined, &mut other], 5).await?;
            assert_eq!(rejoined.owner(), Some(a));
            assert!(rejoined.state().unwrap().get(id(sensor)).is_some());
            server.session_mut().retire(copy)?;
            advance(&mut server, &mut [&mut rejoined, &mut other], 5).await?;
            assert!(rejoined.state().unwrap().get(id(copy)).is_none());
            assert!(
                !rejoined
                    .state()
                    .unwrap()
                    .iter()
                    .any(|(_, parent, _)| parent == Some(id(copy)))
            );
            Ok(())
        })
}

#[test]
fn stale_requests_and_a_server_restart_cannot_reuse_the_old_replica()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::World;
    use xrack_game::replication::Replica;
    use xrack_game_editor::{StateConfig, StateStatus, StateTiming};
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut map = WorldMap::new([16; 2], [32; 2])?;
            let id = map.place("actor", [30; 2])?;
            let sync = NetworkSync {
                owner: EntityRef::new(id),
                fields: vec![SyncedField {
                    component: "Appearance".into(),
                    path: "yaw".into(),
                    owner_write: true,
                }],
                ..Default::default()
            };
            map.set_components(
                id,
                [
                    ("NetworkSync".into(), Inspection::collect(&sync).stored),
                    (
                        "Appearance".into(),
                        Inspection::collect(&Appearance::default()).stored,
                    ),
                ]
                .into(),
            )?;
            let profile = GameProfile::new()?;
            let start = || profile.start(&map, Default::default());
            let addr = "127.0.0.1:0".parse().unwrap();
            for timing in [
                StateTiming {
                    delta_ticks: 0,
                    ..Default::default()
                },
                StateTiming {
                    delta_ticks: 65,
                    ..Default::default()
                },
                StateTiming {
                    delta_ticks: 6,
                    full_ticks: 5,
                    ..Default::default()
                },
                StateTiming {
                    input_timeout: 0,
                    ..Default::default()
                },
            ] {
                assert!(
                    StateServer::bind_with(
                        addr,
                        start()?,
                        StateConfig {
                            timing,
                            access: None
                        }
                    )
                    .await
                    .is_err()
                );
            }
            let mut server = StateServer::bind(addr, start()?).await?;
            let mut client = StateClient::connect(server.address()?).await?;
            assert!(client.request_edits(vec![request(id, "0", "5")]).is_err());
            advance(&mut server, &mut [&mut client], 4).await?;
            let old_stream = client.state().unwrap().stream();
            let old_tick = client.state().unwrap().tick();
            for _ in 0..66 {
                server.step()?;
            }
            let command = client.request_edits(vec![request(id, "0", "12")])?;
            advance(&mut server, &mut [&mut client], 4).await?;
            let reply = client.reply().unwrap();
            assert_eq!(
                (reply.sequence, reply.tick, reply.status),
                (command, old_tick, StateStatus::Stale)
            );
            assert!(reply.boundary - old_tick > 64);
            let key = NetId(id.into());
            assert_eq!(
                client.state().unwrap().get(key).unwrap().fields["Appearance"]["yaw"],
                "0"
            );
            client.request_edits(vec![request(id, "0", "13")])?;
            client.request_edits(vec![request(id, "13", "14")])?;
            advance(&mut server, &mut [&mut client], 4).await?;
            assert_eq!(client.reply().unwrap().status, StateStatus::Accepted);
            assert_eq!(client.reply().unwrap().status, StateStatus::Stale);
            assert_eq!(
                client.state().unwrap().get(key).unwrap().fields["Appearance"]["yaw"],
                "13"
            );
            let mut world = World::new();
            let local = world.spawn(());
            let mut mirror = Replica::default();
            client.sync(&mut world, &mut mirror)?;
            let old = mirror.entity(key).unwrap();
            drop((client, server));
            let mut next = StateServer::bind(addr, start()?).await?;
            let mut client = StateClient::connect(next.address()?).await?;
            advance(&mut next, &mut [&mut client], 4).await?;
            assert_ne!(client.state().unwrap().stream(), old_stream);
            client.sync(&mut world, &mut mirror)?;
            assert_ne!(mirror.entity(key).unwrap(), old);
            assert!(!world.contains(old));
            assert!(world.contains(local));
            assert_eq!(
                client.state().unwrap().get(key).unwrap().fields["Appearance"]["yaw"],
                "0"
            );
            Ok::<_, io::Error>(())
        })?;
    Ok(())
}
