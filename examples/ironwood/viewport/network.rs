use super::{Arena, Event, Pos, WorldMap, invalid, maps};
use std::{io, time::Instant};

/// Run only in a standalone player process. Keep the listener bound while
/// starting the partner, so no other process can race to claim the port.
pub fn duel(
    draft: Option<WorldMap>,
    join: Option<u16>,
    check: bool,
    root: Option<&std::path::Path>,
) -> io::Result<()> {
    use crate::duel::Socket;
    use std::{
        net::{Ipv4Addr, SocketAddr, TcpListener},
        process::Command,
        time::Duration,
    };
    let mut child = None;
    let (mut game, mut socket) = if let Some(port) = join {
        Socket::join(
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            Default::default(),
        )?
    } else {
        let scenario =
            maps::Scenario::new(draft.ok_or_else(|| invalid("Missing local multiplayer draft"))?)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let mut peer = Command::new(std::env::current_exe()?);
        peer.arg("--playtest")
            .arg("--local-join")
            .arg(listener.local_addr()?.port().to_string());
        if let Some(root) = root {
            peer.arg("--asset-root").arg(root);
        }
        if check {
            peer.arg("--check");
        }
        let mut peer = peer.spawn()?;
        let deadline = Instant::now() + Duration::from_secs(12);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline || peer.try_wait()?.is_some() {
                        let _ = peer.kill();
                        let _ = peer.wait();
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "Second seat did not connect",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(e) => return Err(e),
            }
        };
        stream.set_nonblocking(false)?;
        child = Some(peer);
        Socket::serve_stream(stream, 1, Arena::Custom, Some(scenario), Default::default())?
    };
    let assets = std::rc::Rc::new(
        root.map(xrack_game_editor::assets::Assets::load)
            .transpose()?
            .unwrap_or_default(),
    );
    if check {
        let mut runner = crate::authored::Runner::new(&mut game.game, assets)?;
        for n in 0..120 {
            let events = match n {
                0 => ["f1", "k", "q"]
                    .into_iter()
                    .filter_map(|key| Event::input(key, Pos::default(), Pos::default()))
                    .collect(),
                1 => Event::input(
                    "map-order",
                    Pos::default(),
                    game.side.position(Pos(-12., 1.)),
                )
                .into_iter()
                .collect(),
                _ => vec![],
            };
            socket.step(&mut game, events, crate::authored::turn_hook(&mut runner))?;
        }
        if let Some(r) = runner {
            println!(
                "seat={:?} actors={} authored_tick={}",
                game.side,
                r.runtime.poses().len(),
                r.runtime.tick()
            );
        }
        println!(
            "seat={:?} tick={} digest={:016x}",
            game.side,
            game.game.tick,
            game.digest()
        );
        if let Some(mut peer) = child
            && !peer.wait()?.success()
        {
            return Err(invalid("Local seat failed"));
        }
        return Ok(());
    }
    if let Some(mut peer) = child {
        std::thread::spawn(move || {
            let _ = peer.wait();
        });
    }
    let (ui, _scope) = crate::mount_duel(false, game, socket, assets)?;
    xrack_platform_winit::run_game_window(ui, Default::default(), Default::default())
        .map_err(io::Error::other)
}
