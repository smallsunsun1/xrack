//! Loopback multiplayer lab. Control commands travel over the existing
//! authenticated-by-launch pipe. Game inputs cross real UDP sockets twice.
use super::{Input, MAX_EVENTS, invalid};
use serde::{Deserialize, Serialize};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

const LIMIT: usize = 32768;
pub const MAX_SEATS: usize = 8;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SeatInput {
    pub seat: u8,
    pub event: Input,
}
#[derive(Serialize, Deserialize)]
struct Packet {
    tick: u64,
    inputs: Vec<SeatInput>,
}
fn encode(tick: u64, inputs: Vec<SeatInput>) -> io::Result<Vec<u8>> {
    if inputs.len() > MAX_EVENTS
        || inputs
            .iter()
            .any(|v| !v.event.valid() || usize::from(v.seat) >= MAX_SEATS)
    {
        return Err(invalid("Invalid network input"));
    }
    let bytes = serde_json::to_vec(&Packet { tick, inputs })?;
    if bytes.len() > LIMIT {
        return Err(invalid("Input packet too large"));
    }
    Ok(bytes)
}
fn read(socket: &UdpSocket, tick: u64) -> io::Result<Option<(SocketAddr, Vec<SeatInput>)>> {
    let start = Instant::now();
    let mut buf = [0; LIMIT + 1];
    while start.elapsed() < Duration::from_millis(200) {
        let (n, source) = match socket.recv_from(&mut buf) {
            Ok(data) => data,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        if n > LIMIT || !source.ip().is_loopback() {
            continue;
        }
        let Ok(packet) = serde_json::from_slice::<Packet>(&buf[..n]) else {
            continue;
        };
        if packet.tick == tick
            && packet.inputs.len() <= MAX_EVENTS
            && packet
                .inputs
                .iter()
                .all(|v| v.event.valid() && usize::from(v.seat) < MAX_SEATS)
        {
            return Ok(Some((source, packet.inputs)));
        }
    }
    Ok(None)
}
fn socket() -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_read_timeout(Some(Duration::from_millis(80)))?;
    Ok(socket)
}

pub(super) struct Peer {
    socket: UdpSocket,
    seat: u8,
    pub(super) pending: Option<Vec<SeatInput>>,
}
impl Peer {
    pub(super) fn connect(port: u16, seat: u8) -> io::Result<Self> {
        if port == 0 || usize::from(seat) >= MAX_SEATS {
            return Err(invalid("Invalid room or seat"));
        }
        let socket = socket()?;
        socket.connect((Ipv4Addr::LOCALHOST, port))?;
        Ok(Self {
            socket,
            seat,
            pending: None,
        })
    }
    pub(super) fn port(&self) -> io::Result<u16> {
        Ok(self.socket.local_addr()?.port())
    }
    pub(super) fn send(&self, tick: u64, events: Vec<Input>) -> io::Result<()> {
        let inputs = events
            .into_iter()
            .map(|event| SeatInput {
                seat: self.seat,
                event,
            })
            .collect();
        self.socket.send(&encode(tick, inputs)?)?;
        Ok(())
    }
    pub(super) fn receive(&mut self, tick: u64) -> io::Result<bool> {
        if self.pending.is_none() {
            self.pending = read(&self.socket, tick)?.map(|(_, inputs)| inputs);
        }
        Ok(self.pending.is_some())
    }
}

/// Routes one packet per registered address and emits one canonical frame
/// ordered by seat. Retransmitted and stale inputs never advance the clock.
pub struct Room {
    socket: UdpSocket,
    ports: Vec<u16>,
    pub datagrams: u64,
    pub dropped: u64,
    pub retries: u64,
    loss_interval: u32,
}
impl Room {
    pub fn bind(loss_interval: u32) -> io::Result<Self> {
        Ok(Self {
            socket: socket()?,
            ports: vec![],
            datagrams: 0,
            dropped: 0,
            retries: 0,
            loss_interval,
        })
    }
    pub fn port(&self) -> io::Result<u16> {
        Ok(self.socket.local_addr()?.port())
    }
    pub fn register(&mut self, port: u16) -> io::Result<()> {
        if port == 0 || self.ports.contains(&port) || self.ports.len() >= MAX_SEATS {
            return Err(invalid("Invalid or duplicate seat endpoint"));
        }
        self.ports.push(port);
        Ok(())
    }
    pub fn exchange(
        &mut self,
        tick: u64,
        mut send: impl FnMut(usize) -> io::Result<()>,
        mut receive: impl FnMut(usize) -> io::Result<bool>,
    ) -> io::Result<Vec<SeatInput>> {
        if tick == 0 || tick > 7200 {
            return Err(invalid("Invalid room tick"));
        }
        if self.ports.is_empty() {
            return Err(invalid("No connected players"));
        }
        let mut rows = vec![None; self.ports.len()];
        for attempt in 0..4 {
            let mut expected = 0;
            for (i, row) in rows.iter().enumerate() {
                if row.is_none() {
                    send(i)?;
                    expected += 1;
                    self.datagrams += 1;
                    if attempt > 0 {
                        self.retries += 1;
                    }
                }
            }
            for _ in 0..expected * 2 {
                let Some((source, values)) = read(&self.socket, tick)? else {
                    break;
                };
                let Some(i) = self.ports.iter().position(|&p| p == source.port()) else {
                    continue;
                };
                if rows[i].is_some() || values.iter().any(|event| usize::from(event.seat) != i) {
                    continue;
                }
                let ordinal = (tick - 1) * self.ports.len() as u64 + i as u64 + 1;
                if attempt == 0
                    && self.loss_interval != 0
                    && ordinal.is_multiple_of(u64::from(self.loss_interval))
                {
                    self.dropped += 1;
                } else {
                    rows[i] = Some(values);
                }
                expected -= 1;
                if expected == 0 {
                    break;
                }
            }
            if rows.iter().all(Option::is_some) {
                break;
            }
        }
        if rows.iter().any(Option::is_none) {
            return Err(invalid(format!("Missing player input for tick {tick}")));
        }
        let inputs: Vec<_> = rows.into_iter().flatten().flatten().collect();
        let bytes = encode(tick, inputs.clone())?;
        for (i, port) in self.ports.iter().enumerate() {
            for attempt in 0..4 {
                self.socket.send_to(&bytes, (Ipv4Addr::LOCALHOST, *port))?;
                self.datagrams += 1;
                if receive(i)? {
                    break;
                }
                if attempt == 3 {
                    return Err(invalid(format!("Player {i} did not receive tick {tick}")));
                }
                self.retries += 1;
            }
        }
        Ok(inputs)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_udp_clients_recover_drops_and_reject_stale_frames() -> io::Result<()> {
        let mut room = Room::bind(2)?;
        let peers = [
            Peer::connect(room.port()?, 0)?,
            Peer::connect(room.port()?, 1)?,
        ];
        for peer in &peers {
            room.register(peer.port()?)?;
        }
        peers[0].send(0, vec![])?;
        let peers = std::cell::RefCell::new(peers);
        let events = room.exchange(
            1,
            |i| {
                peers.borrow()[i].send(
                    1,
                    vec![Input::Pointer {
                        phase: 0,
                        x: i as u16,
                        y: 4,
                    }],
                )
            },
            |i| peers.borrow_mut()[i].receive(1),
        )?;
        assert_eq!(
            events.iter().map(|e| e.seat).collect::<Vec<_>>(),
            vec![0, 1]
        );
        for peer in peers.borrow().iter() {
            assert_eq!(peer.pending.as_ref(), Some(&events));
        }
        assert_eq!((room.retries, room.dropped), (1, 1));
        Ok(())
    }
}
