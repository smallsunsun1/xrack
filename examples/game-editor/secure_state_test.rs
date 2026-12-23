//! Real TLS sockets. Only the server holds the account-to-placement policy.
use std::{io, path::Path, time::Duration};
use xrack_ecs::{EntityRef, Inspection, World};
use xrack_game::{
    activity::InputActions,
    map::WorldMap,
    replication::{NetId, Replica},
    transport::Identity,
};
use xrack_game_editor::{
    GameProfile, StateAccess, StateClient, StateConfig, StateServer, StateStatus, StateTiming,
    play::{
        Appearance, Session,
        sync::{Audience, FieldRequest, NetworkSync, PeerInput, SyncedField},
    },
};

type Test = Result<(), Box<dyn std::error::Error>>;
fn game() -> io::Result<Session> {
    let mut map = WorldMap::new([16; 2], [32; 2])?;
    for x in [40, 200] {
        let actor = map.place("player", [x, 100])?;
        let policy = NetworkSync {
            owner: EntityRef::new(actor),
            audience: Audience::Owner,
            position: true,
            fields: vec![SyncedField {
                component: "Appearance".into(),
                path: "yaw".into(),
                owner_write: true,
            }],
            owner_actions: vec!["right".into(), "interact".into()],
            ..Default::default()
        };
        map.set_components(
            actor,
            [
                (
                    "Appearance".into(),
                    Inspection::collect(&Appearance::default()).stored,
                ),
                (
                    "InputActions".into(),
                    Inspection::collect(&InputActions::default()).stored,
                ),
                ("NetworkSync".into(), Inspection::collect(&policy).stored),
            ]
            .into(),
        )?;
    }
    let public = map.place("public", [210, 300])?;
    map.set_components(
        public,
        [(
            "NetworkSync".into(),
            Inspection::collect(&NetworkSync {
                position: true,
                ..Default::default()
            })
            .stored,
        )]
        .into(),
    )?;
    GameProfile::new()?.start(&map, Default::default())
}

async fn advance(
    server: &mut StateServer,
    mut clients: Vec<&mut StateClient>,
    frames: u32,
) -> io::Result<()> {
    for _ in 0..frames {
        server.step()?;
        tokio::time::sleep(Duration::from_millis(2)).await;
        for client in &mut clients {
            client.poll()?;
        }
    }
    Ok(())
}

async fn connect(
    server: &mut StateServer,
    dir: &Path,
    identity: &str,
    name: &'static str,
) -> io::Result<StateClient> {
    let addr = server.address()?;
    let credentials = Identity::load(&dir.join(identity))?;
    let task = tokio::spawn(async move {
        let mut c = StateClient::connect_tls(addr, credentials, Some(name)).await?;
        loop {
            c.poll()?;
            if c.state().is_some() {
                return Ok::<_, io::Error>(c);
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    });
    for _ in 0..500 {
        if task.is_finished() {
            return task.await?;
        }
        server.step()?;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    task.abort();
    Err(io::ErrorKind::TimedOut.into())
}
fn sample(actor: u32, name: &str) -> PeerInput {
    PeerInput {
        actor,
        held: vec![name.into()],
        stick: [0.; 2],
    }
}
fn down(server: &StateServer, actor: u32, name: &str) -> io::Result<bool> {
    let s = server.session();
    let input = s
        .entity(actor)
        .and_then(|id| s.runtime.app.world.get::<InputActions>(id))
        .ok_or_else(|| io::Error::other("Missing remote action table"))?;
    Ok(input.held(name))
}

#[test]
fn verified_roles_control_only_assigned_actors_and_recover_the_same_seat() -> Test {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    xrack_tls_fixture::generate(root)?;
    std::fs::write(
        root.join("accounts.json"),
        r#"[
        {"id":12,"certificate":"client/cert.pem","role":"player"},
        {"id":81,"certificate":"east/cert.pem","role":"player"},
        {"id":91,"certificate":"observer/cert.pem","role":"viewer"},
        {"id":15,"certificate":"west/cert.pem","role":"editor"}
    ]"#,
    )?;
    let config = |seats: &str| -> io::Result<StateConfig> {
        std::fs::write(root.join("seats.json"), seats)?;
        let access = StateAccess::load(
            &root.join("server"),
            &root.join("accounts.json"),
            &root.join("seats.json"),
        )?;
        Ok(StateConfig {
            access: Some(access),
            timing: StateTiming {
                delta_ticks: 3,
                full_ticks: 10,
                input_timeout: 10,
            },
        })
    };
    for bad in [
        r#"[{"account":12,"owner":1}]"#,
        r#"[{"account":12,"owner":1},{"account":81,"owner":1}]"#,
        r#"[{"account":12,"owner":1},{"account":81,"owner":2},{"account":91,"owner":3}]"#,
        r#"[{"account":12,"owner":1},{"account":81,"owner":2},{"account":12,"owner":3}]"#,
    ] {
        assert!(config(bad).is_err());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let local = "127.0.0.1:0".parse().unwrap();
            assert!(
                StateServer::bind("0.0.0.0:0".parse().unwrap(), game()?)
                    .await
                    .is_err()
            );
            assert!(
                StateServer::bind_with(
                    local,
                    game()?,
                    config(r#"[{"account":12,"owner":1},{"account":81,"owner":3}]"#)?
                )
                .await
                .is_err()
            );
            let mut server = StateServer::bind_with(
                local,
                game()?,
                config(r#"[{"account":12,"owner":1},{"account":81,"owner":2}]"#)?,
            )
            .await?;
            assert!(server.authenticated());
            for (id, name) in [
                ("client", "wrong.test"),
                ("stranger", "localhost"),
                ("west", "localhost"),
            ] {
                let err = connect(&mut server, root, id, name).await.err().unwrap();
                assert_ne!(err.kind(), io::ErrorKind::TimedOut);
            }
            assert_eq!(server.traffic().full, 0);
            let mut viewer = connect(&mut server, root, "observer", "localhost").await?;
            assert_eq!(viewer.owner(), None);
            assert_eq!(viewer.state().unwrap().iter().len(), 1);
            viewer.input(sample(1, "right"))?;
            advance(&mut server, vec![&mut viewer], 3).await?;
            assert_eq!(viewer.reply().unwrap().status, StateStatus::ReadOnly);
            let mut second = connect(&mut server, root, "east", "localhost").await?;
            assert_eq!(second.owner(), Some(2));
            assert_eq!(second.timing().unwrap().delta_ticks, 3);
            assert!(second.state().unwrap().get(NetId(1)).is_none());
            let stream = second.state().unwrap().stream();
            let error = connect(&mut server, root, "east", "localhost")
                .await
                .err()
                .unwrap();
            assert_ne!(error.kind(), io::ErrorKind::TimedOut);
            let mut first = connect(&mut server, root, "client", "localhost").await?;
            advance(&mut server, vec![&mut first, &mut second], 12).await?;
            assert_eq!(first.owner(), Some(1));
            assert!(second.traffic().full >= 2 && second.traffic().delta >= 3);
            let seq = second.request_edits(vec![FieldRequest {
                actor: 2,
                component: "Appearance".into(),
                path: "yaw".into(),
                expected: "0".into(),
                value: "55".into(),
            }])?;
            second.input(sample(1, "interact"))?;
            second.input(sample(2, "left"))?;
            second.input(sample(2, "right"))?;
            advance(&mut server, vec![&mut first, &mut second], 5).await?;
            let ack = second.reply().unwrap();
            assert_eq!((ack.sequence, ack.status), (seq, StateStatus::Accepted));
            assert_eq!(second.reply().unwrap().status, StateStatus::Rejected);
            assert_eq!(second.reply().unwrap().status, StateStatus::Rejected);
            assert_eq!(second.reply().unwrap().status, StateStatus::Accepted);
            assert!(down(&server, 2, "right")?);
            assert!(!down(&server, 1, "interact")?);
            assert_eq!(
                second.state().unwrap().get(NetId(2)).unwrap().fields["Appearance"]["yaw"],
                "55"
            );
            let mut mirror = World::new();
            let local = mirror.spawn(());
            let mut replica = Replica::default();
            second.sync(&mut mirror, &mut replica)?;
            let old = replica.entity(NetId(2)).unwrap();
            advance(&mut server, vec![&mut second], 9).await?;
            assert!(!down(&server, 2, "right")?);
            second.input(sample(2, "right"))?;
            advance(&mut server, vec![&mut second], 3).await?;
            assert!(down(&server, 2, "right")?);
            drop(second);
            advance(&mut server, vec![&mut first], 3).await?;
            assert!(!down(&server, 2, "right")?);
            let back = connect(&mut server, root, "east", "localhost").await?;
            assert_eq!(back.owner(), Some(2));
            assert_ne!(back.state().unwrap().stream(), stream);
            back.sync(&mut mirror, &mut replica)?;
            assert!(!mirror.contains(old) && mirror.contains(local));
            assert!(replica.entity(NetId(2)).is_some());
            assert!(replica.entity(NetId(1)).is_none());
            Ok::<_, io::Error>(())
        })?;
    Ok(())
}
