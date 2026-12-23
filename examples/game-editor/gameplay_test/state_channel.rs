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
