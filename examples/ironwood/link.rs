//! Optional, one-way local spectator. Both processes start at tick zero and
//! consume exactly the same ordered input and fixed-step events. No host
//! handles, executable code or arbitrary-length payloads cross the socket.
use crate::battle::{Battle, Pos};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
    time::Duration,
};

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
];
const HELLO: &[u8; 4] = b"IW06";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Event {
    Step,
    Input(u8, Pos, Pos),
}
impl Event {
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
    fn read(r: &mut impl Read) -> io::Result<Self> {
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

fn header(w: &mut impl Write, seed: u64) -> io::Result<()> {
    w.write_all(HELLO)?;
    w.write_all(&seed.to_le_bytes())
}

fn read_header(r: &mut impl Read) -> io::Result<u64> {
    let mut hello = [0; 4];
    r.read_exact(&mut hello)?;
    if &hello != HELLO {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incompatible Ironwood stream",
        ));
    }
    let mut seed = [0; 8];
    r.read_exact(&mut seed)?;
    Ok(u64::from_le_bytes(seed))
}

/// Use the spectator wire representation for both streaming playback and
/// restoring at the end of a recording. A partial input is an error, even at EOF.
pub(crate) struct Tape(BufReader<File>);
impl Tape {
    pub fn create(path: &Path, seed: u64) -> io::Result<File> {
        let mut file = File::create_new(path)?;
        header(&mut file, seed)?;
        Ok(file)
    }
    pub fn open(path: &Path) -> io::Result<(Battle, Self)> {
        let mut file = BufReader::new(File::open(path)?);
        let seed = read_header(&mut file)?;
        Ok((Battle::seeded(seed), Self(file)))
    }
    pub fn next_event(&mut self) -> io::Result<Option<Event>> {
        if self.0.fill_buf()?.is_empty() {
            return Ok(None);
        }
        Event::read(&mut self.0).map(Some)
    }
}

pub(crate) fn serve(port: u16, seed: u64) -> io::Result<SyncSender<Event>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    eprintln!(
        "Waiting for an Ironwood spectator on {}",
        listener.local_addr()?
    );
    let (mut stream, _) = listener.accept()?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    header(&mut stream, seed)?;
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
pub(crate) fn watch(port: u16) -> io::Result<(u64, Receiver<Event>)> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let seed = read_header(&mut stream)?;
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
    Ok((seed, rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_files_round_trip_refuse_overwrite_and_reject_truncated_inputs() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "ironwood-{}-{}.iw",
            std::process::id(),
            Battle::new().wilds.seed
        ));
        let mut file = Tape::create(&path, 73)?;
        let input = Event::input("map-order", Pos::default(), Pos(-6., -1.)).unwrap();
        input.write(&mut file)?;
        Event::Step.write(&mut file)?;
        assert_eq!(
            Tape::create(&path, 88).unwrap_err().kind(),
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
        assert!(read_header(&mut &b"IW05"[..]).is_err());
        Ok(())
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
            stream.write_all(HELLO)?;
            stream.write_all(&seed.to_le_bytes())?;
            for event in events {
                event.write(&mut stream)?;
            }
            Ok(())
        });
        let (received, rx) = watch(port)?;
        assert_eq!(seed, received);
        let mut client = Battle::seeded(received);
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
        let positions = |g: &Battle| g.bodies().iter().map(|b| b.pos).collect::<Vec<_>>();
        assert_eq!(positions(&host), positions(&client));
        assert!(Event::read(&mut &[255][..]).is_err());
        assert!(Event::read(&mut &[1, 2][..]).is_err());
        Ok(())
    }
}
