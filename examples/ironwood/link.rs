//! Optional, one-way local spectator. Both processes start at tick zero and
//! consume exactly the same ordered input and fixed-step events. No host
//! handles, executable code or arbitrary-length payloads cross the socket.
use crate::{
    battle::{Battle, Pos},
    maps::Scenario,
    skirmish::{Arena, Bot},
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
    time::Duration,
};
use xrack_game::map::{MAX_MAP_BYTES, WorldMap};

const COMMANDS: &[&str] = &[
    "select",
    "extend",
    "order",
    "map",
    "1",
    "2",
    "a",
    "b",
    "t",
    "q",
    "w",
    "m",
    "s",
    "z",
    "p",
    " ",
    "r",
    "i",
    "f3",
    "escape",
    "arrowleft",
    "arrowright",
    "arrowup",
    "arrowdown",
    "[",
    "]",
    "0",
    "e",
    "d",
    "f",
    "f1",
    "h",
    "u",
    "x",
    "append",
    "map-order",
    "map-append",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "save3",
    "save4",
    "save5",
    "save6",
    "save7",
    "save8",
    "save9",
    "n",
    "home",
    "wheel",
    "pan",
    "c",
    "g",
    "use",
    "drop",
    "v",
    "k",
    "l",
    "j",
    "y",
    "subgroup",
    "restart",
    "configure",
    "options",
    "match",
    "begin",
    "enter",
    "close-setup",
    "tab",
    "f2",
    "buy-red",
    "buy-blue",
    "buy-lens",
    "buy-fang",
    "combine",
    "sell",
    "take",
    "backspace",
    "f4",
    "idle-worker",
    "buy-drum",
    "buy-return",
    "save1",
    "save2",
    "save0",
    "all-army",
    "all-workers",
    "houses",
    "house-west",
    "house-east",
    "buy-veil",
    "buy-bell",
    "same",
    "extend-same",
    "member",
    "remove-member",
    "isolate-kind",
    "locate-member",
    "roster-next",
    "cancel-slot",
    "swap-slot",
    "give-slot",
    "f5",
    "add0",
    "add1",
    "add2",
    "add3",
    "add4",
    "add5",
    "add6",
    "add7",
    "add8",
    "add9",
    "hire",
];
const HELLO: &[u8; 4] = b"IW07";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Event {
    Step,
    Input(u8, Pos, Pos),
}
impl Event {
    pub fn duel_input(self) -> bool {
        let Self::Input(code, a, p) = self else {
            return false;
        };
        let Some(&key) = COMMANDS.get(usize::from(code)) else {
            return false;
        };
        !matches!(
            key,
            "restart"
                | "match"
                | "configure"
                | "options"
                | "houses"
                | "house-west"
                | "house-east"
                | "begin"
                | "enter"
                | "close-setup"
                | " "
                | "i"
                | "["
                | "]"
        ) && [a.0, a.1, p.0, p.1]
            .into_iter()
            .all(|n| n.is_finite() && n.abs() <= 16384.)
    }
    pub fn input(code: &str, a: Pos, p: Pos) -> Option<Self> {
        let i = COMMANDS
            .iter()
            .position(|key| key.eq_ignore_ascii_case(code))?;
        Some(Self::Input(i as u8, a, p))
    }
    pub fn apply(self, game: &mut Battle) {
        match self {
            Self::Step => game.step(),
            Self::Input(code, a, p) => game.input(COMMANDS[usize::from(code)], a, p),
        }
    }
    pub fn write(self, w: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Step => w.write_all(&[0]),
            Self::Input(code, a, p) => {
                let mut data = [0u8; 33];
                data[0] = code + 1;
                for (chunk, v) in data[1..]
                    .as_chunks_mut::<8>()
                    .0
                    .iter_mut()
                    .zip([a.0, a.1, p.0, p.1])
                {
                    chunk.copy_from_slice(&v.to_le_bytes());
                }
                w.write_all(&data)
            }
        }
    }
    pub(crate) fn read(r: &mut impl Read) -> io::Result<Self> {
        let mut tag = [0u8];
        r.read_exact(&mut tag)?;
        if tag[0] == 0 {
            return Ok(Self::Step);
        }
        if usize::from(tag[0]) > COMMANDS.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown command",
            ));
        }
        let mut xy = [0.; 4];
        for v in &mut xy {
            let mut data = [0u8; 8];
            r.read_exact(&mut data)?;
            *v = f64::from_le_bytes(data);
            if !v.is_finite() || v.abs() > 16384. {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid coordinate",
                ));
            }
        }
        Ok(Self::Input(
            tag[0] - 1,
            Pos(xy[0], xy[1]),
            Pos(xy[2], xy[3]),
        ))
    }
}

const CUSTOM: &[u8; 4] = b"IW08";
// Older players understand point layers but would silently ignore terrain.
// Give extended layouts a distinct protocol version.
const SCENE: &[u8; 4] = b"IW09";
fn format_for(map: &WorldMap) -> &'static [u8; 4] {
    if !map.scene.missions.is_empty()
        || map.scene.terrain.is_some()
        || !map.scene.prefabs().is_empty()
        || !map.scene.abilities.is_empty()
    {
        SCENE
    } else {
        CUSTOM
    }
}
fn header(w: &mut impl Write, seed: u64, scenario: Option<&Scenario>) -> io::Result<()> {
    w.write_all(scenario.map_or(HELLO, |s| format_for(s.map())))?;
    w.write_all(&seed.to_le_bytes())?;
    if let Some(map) = scenario {
        let bytes = map.map().to_tiled()?;
        w.write_all(&(bytes.len() as u32).to_le_bytes())?;
        w.write_all(&bytes)?;
    }
    Ok(())
}

const RULES: &[u8; 4] = b"IW10";
const REALMS: &[u8; 4] = b"IW11";
const EXPEDITION: &[u8; 4] = b"IW13";
const FIELD_ORDERS: &[u8; 4] = b"IW12";
pub(crate) fn match_header(
    w: &mut impl Write,
    seed: u64,
    scenario: Option<&Scenario>,
) -> io::Result<()> {
    w.write_all(EXPEDITION)?;
    header(w, seed, scenario)
}

pub(crate) fn read_header(r: &mut impl Read) -> io::Result<Battle> {
    let mut hello = [0u8; 4];
    r.read_exact(&mut hello)?;
    let expedition = &hello == EXPEDITION;
    let field_orders = expedition || &hello == FIELD_ORDERS;
    let expanded = field_orders || &hello == REALMS;
    let classic = &hello != RULES && !expanded;
    if !classic {
        r.read_exact(&mut hello)?;
    }
    read_layout(r, hello).map(|mut game| {
        game.expanded = expanded;
        game.field_orders = field_orders;
        game.expedition = expedition;
        game.legacy(classic)
    })
}
fn read_layout(r: &mut impl Read, hello: [u8; 4]) -> io::Result<Battle> {
    if &hello != HELLO && &hello != CUSTOM && &hello != SCENE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incompatible Ironwood stream",
        ));
    }
    let mut seed = [0; 8];
    r.read_exact(&mut seed)?;
    let seed = u64::from_le_bytes(seed);
    if &hello == HELLO {
        return Ok(Battle::seeded(seed));
    }
    let mut length = [0; 4];
    r.read_exact(&mut length)?;
    let len = u32::from_le_bytes(length) as usize;
    if len == 0 || len > MAX_MAP_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid map length",
        ));
    }
    let mut bytes = vec![0; len];
    r.read_exact(&mut bytes)?;
    let map = WorldMap::from_tiled(&bytes)?;
    if &hello != format_for(&map) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "layout and replay version disagree",
        ));
    }
    let scenario = Scenario::new(map)?;
    Ok(Battle::from_layout(
        seed,
        Arena::Custom,
        Bot::Normal,
        Some(scenario),
    ))
}

/// Use the spectator wire representation for both streaming playback and
/// restoring at the end of a recording. A partial input is an error, even at EOF.
pub(crate) struct Tape {
    input: BufReader<File>,
    pub assets: std::rc::Rc<xrack_game_editor::assets::Assets>,
}
// This local recording envelope never changes the network handshake.
const PROJECT: &[u8; 4] = b"IW14";
impl Tape {
    pub fn create(
        path: &Path,
        seed: u64,
        scenario: Option<&Scenario>,
        snapshot: Option<File>,
    ) -> io::Result<File> {
        let mut file = File::create_new(path)?;
        if let Some(mut input) = snapshot {
            file.write_all(PROJECT)?;
            io::copy(&mut input, &mut file)?;
        }
        match_header(&mut file, seed, scenario)?;
        Ok(file)
    }
    pub fn open(path: &Path) -> io::Result<(Battle, Self)> {
        let mut input = BufReader::new(File::open(path)?);
        let mut magic = [0; 4];
        input.read_exact(&mut magic)?;
        let assets = if &magic == PROJECT {
            xrack_game_editor::ipc::pack::read_snapshot(&mut input)?
        } else {
            input.rewind()?;
            Default::default()
        };
        let game = read_header(&mut input)?;
        Ok((
            game,
            Self {
                input,
                assets: std::rc::Rc::new(assets),
            },
        ))
    }
    pub fn next_event(&mut self) -> io::Result<Option<Event>> {
        if self.input.fill_buf()?.is_empty() {
            return Ok(None);
        }
        Event::read(&mut self.input).map(Some)
    }
}

pub(crate) fn serve(
    port: u16,
    seed: u64,
    scenario: Option<&Scenario>,
) -> io::Result<SyncSender<Event>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    eprintln!(
        "Waiting for an Ironwood spectator on {}",
        listener.local_addr()?
    );
    let (mut stream, _) = listener.accept()?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    match_header(&mut stream, seed, scenario)?;
    let (tx, rx) = mpsc::sync_channel::<Event>(256);
    std::thread::Builder::new()
        .name("ironwood-feed".into())
        .spawn(move || {
            for event in rx {
                if event.write(&mut stream).is_err() {
                    break;
                }
            }
        })?;
    Ok(tx)
}
pub(crate) fn watch(port: u16) -> io::Result<(Battle, Receiver<Event>)> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let game = read_header(&mut stream)?;
    stream.set_read_timeout(None)?;
    let (tx, rx) = mpsc::sync_channel(256);
    std::thread::Builder::new()
        .name("ironwood-watch".into())
        .spawn(move || {
            while let Ok(event) = Event::read(&mut stream) {
                if tx.send(event).is_err() {
                    break;
                }
            }
        })?;
    Ok((game, rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pre_field_order_streams_keep_position_only_rallies_after_restart() -> io::Result<()> {
        for (version, smart) in [(REALMS, false), (FIELD_ORDERS, true)] {
            let mut bytes = version.to_vec();
            header(&mut bytes, 5, None)?;
            let mut b = read_header(&mut bytes.as_slice())?;
            b.input("restart", Pos::default(), Pos::default());
            let p = b
                .bodies()
                .into_iter()
                .find(|u| u.kind == crate::battle::Kind::Mine)
                .unwrap()
                .pos;
            b.input("home", p, p);
            b.input("map-order", p, p);
            assert_eq!(
                matches!(
                    b.unit(b.picked[0]).unwrap().rally,
                    Some(crate::battle::Order::Harvest(_))
                ),
                smart
            );
        }
        Ok(())
    }

    #[test]
    fn command_files_round_trip_refuse_overwrite_and_reject_truncated_inputs() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "ironwood-{}-{}.iw",
            std::process::id(),
            Battle::new().wilds.seed
        ));
        let mut file = Tape::create(&path, 73, None, None)?;
        let input = Event::input("map-order", Pos::default(), Pos(-6., -1.)).unwrap();
        input.write(&mut file)?;
        Event::Step.write(&mut file)?;
        assert_eq!(
            Tape::create(&path, 88, None, None).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let (state, mut t) = Tape::open(&path)?;
        assert_eq!(state.wilds.seed, 73);
        assert_eq!(t.next_event()?, Some(input));
        assert_eq!(t.next_event()?, Some(Event::Step));
        assert_eq!(t.next_event()?, None);
        file.write_all(&[1, 0, 0])?;
        assert_eq!(
            t.next_event().unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        drop(t);
        drop(file);
        std::fs::remove_file(path)?;
        assert!(read_header(&mut &b"IW06"[..]).is_err());
        Ok(())
    }

    #[test]
    fn extended_terrain_header_rejects_legacy_decoders() -> io::Result<()> {
        let mut map = crate::maps::template(Arena::Ford)?;
        map.scene.terrain = Some(crate::terrain::initial()?);
        let scenario = Scenario::new(map)?;
        let mut bytes = Vec::new();
        header(&mut bytes, 42, Some(&scenario))?;
        assert_eq!(&bytes[..4], SCENE);
        let mut loaded = read_header(&mut bytes.as_slice())?;
        assert_eq!(loaded.scenario.as_ref().unwrap().map(), scenario.map());
        loaded.input("restart", Pos::default(), Pos::default());
        assert!(loaded.surface.0.is_some());
        bytes[..4].copy_from_slice(CUSTOM);
        assert!(read_header(&mut bytes.as_slice()).is_err());
        Ok(())
    }

    #[test]
    fn custom_map_header_is_self_contained_and_bounded() -> io::Result<()> {
        let mut map = crate::maps::template(Arena::Forest)?;
        map.place("chest", crate::maps::pixel(Pos(-4., 0.)))?;
        let scenario = Scenario::new(map)?;
        let mut bytes = vec![];
        header(&mut bytes, 42, Some(&scenario))?;
        assert_eq!(&bytes[..4], CUSTOM);
        let mut b = read_header(&mut bytes.as_slice())?;
        assert_eq!(b.wilds.drops.len(), 2);
        b.input("match", Pos(2., 3.), Pos::default());
        assert_eq!(b.bot, Bot::Hard);
        b.input("restart", Pos::default(), Pos::default());
        assert_eq!(b.scenario.as_ref().unwrap().map(), scenario.map());
        assert_eq!(b.wilds.drops.len(), 2);
        let last = bytes.len() - 1;
        assert!(read_header(&mut &bytes[..last]).is_err());
        bytes[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_header(&mut bytes.as_slice()).is_err());
        Ok(())
    }

    #[test]
    fn spectator_reads_the_custom_map_before_the_first_input() -> io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let mut map = crate::maps::template(Arena::Ford)?;
        map.place("chest", crate::maps::pixel(Pos(-6., 0.)))?;
        let scenario = Scenario::new(map.clone())?;
        let host = std::thread::spawn(move || -> io::Result<()> {
            let (mut stream, _) = listener.accept()?;
            header(&mut stream, 213, Some(&scenario))?;
            Event::input("match", Pos(2., 1.), Pos::default())
                .unwrap()
                .write(&mut stream)?;
            Event::Step.write(&mut stream)
        });
        let (mut game, rx) = watch(port)?;
        assert_eq!(game.scenario.as_ref().unwrap().map(), &map);
        for _ in 0..2 {
            rx.recv_timeout(Duration::from_secs(3))
                .unwrap()
                .apply(&mut game)
        }
        assert_eq!(game.tick, 1);
        assert_eq!(game.bot, Bot::Easy);
        assert_eq!(game.wilds.drops.len(), 2);
        host.join().unwrap()
    }

    #[test]
    fn spectator_replays_the_same_march_over_loopback() -> io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let seed = 514u64;
        let mut events = vec![Event::input("order", Pos::default(), Pos(607., 325.)).unwrap()];
        events.extend([Event::Step; 38]);
        // Restart and hunt so the wire test crosses a seed change, rolls
        // a real drop, then issues a hero inventory command.
        for code in ["restart", "c", "a"] {
            events.push(Event::input(code, Pos::default(), Pos::default()).unwrap());
        }
        events.push(Event::input("map-order", Pos::default(), Pos(-14., -8.9)).unwrap());
        events.extend([Event::Step; 320]);
        events.push(Event::input("g", Pos::default(), Pos::default()).unwrap());
        events.extend([Event::Step; 60]);
        let mut host = Battle::seeded(seed);
        for &event in &events {
            event.apply(&mut host);
        }
        let count = events.len();
        let server = std::thread::spawn(move || -> io::Result<()> {
            let (mut stream, _) = listener.accept()?;
            stream.write_all(EXPEDITION)?;
            stream.write_all(HELLO)?;
            stream.write_all(&seed.to_le_bytes())?;
            for event in events {
                event.write(&mut stream)?;
            }
            Ok(())
        });
        let (mut client, rx) = watch(port)?;
        assert_eq!(seed, client.wilds.seed);
        for _ in 0..count {
            rx.recv_timeout(Duration::from_secs(3))
                .unwrap()
                .apply(&mut client);
        }
        server.join().unwrap()?;
        assert_eq!(client.tick, 380);
        assert!(host.blue.heroes[0].bag[0].is_some());
        assert_eq!(client.blue.heroes[0].bag, host.blue.heroes[0].bag);
        assert_eq!(client.wilds.drops, host.wilds.drops);
        assert_eq!(client.wilds.seed, host.wilds.seed);
        let state = |game: &Battle| {
            game.world.snapshot(|id, key| {
                use crate::battle::{Order, Status};
                let unit = game.unit(id).unwrap();
                let target = match unit.order {
                    Order::Focus(t) | Order::Build(t) | Order::Harvest(t) | Order::Follow(t) => {
                        key(t)
                    }
                    _ => None,
                };
                let effects = game.world.get::<Status>(id).map(|s| {
                    (
                        s.stun,
                        s.chill,
                        s.barrier,
                        s.inspiration,
                        s.flash,
                        s.ward_time,
                    )
                });
                (
                    unit.kind,
                    *game.world.get::<Pos>(id).unwrap(),
                    unit.hp,
                    unit.remaining,
                    unit.yaw,
                    target,
                    effects,
                    game.world.get::<xrack_game::AnimationState>(id).copied(),
                )
            })
        };
        assert_ne!(host.world.entities().next(), client.world.entities().next());
        assert_eq!(state(&host), state(&client));
        assert_eq!(host.blue.heroes, client.blue.heroes);
        assert_eq!(host.red.heroes, client.red.heroes);
        assert_eq!(
            (
                host.blue.gold,
                host.blue.stock,
                host.red.gold,
                host.red.stock
            ),
            (
                client.blue.gold,
                client.blue.stock,
                client.red.gold,
                client.red.stock
            )
        );
        assert!(Event::read(&mut &[255][..]).is_err());
        assert!(Event::read(&mut &[1, 2][..]).is_err());
        Ok(())
    }
}
