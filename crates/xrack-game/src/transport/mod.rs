//! Bounded framed TCP on Tokio. Poll at host tick boundaries so sockets
//! never drive the simulation clock. Use a trusted network or a secure
//! tunnel for plaintext sessions. Configure Identity before accepting remote clients.
mod accounts;
pub use accounts::{Accounts, Role};
mod tls;
use crate::{
    map::MAX_MAP_BYTES,
    replication::{MAX_FRAME_BYTES, NetId},
};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    net::SocketAddr,
    pin::Pin,
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};
pub use tls::Identity;
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
};
// Ticks explicitly bound accepts, messages, reads and queued writes. A
// cooperative yield reported as Pending here would be lost (noop waker)
// and could starve the tail of the same ordered peer list on every tick.
// Exempt only a single nonblocking socket poll, never an async wait.
fn poll_socket<T>(operation: impl FnMut(&mut Context<'_>) -> Poll<T>) -> Poll<T> {
    let future = tokio::task::unconstrained(std::future::poll_fn(operation));
    std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop()))
}
trait Socket: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Socket for T {}
const MAX_MESSAGE: usize = MAX_FRAME_BYTES + 8;
const WRITE_WINDOW: usize = 2 * MAX_MESSAGE + 16;
const READ_BUDGET: usize = 256 * 1024;
const PARTIAL_TIMEOUT: Duration = Duration::from_secs(15);
pub const MAP_PACKET: usize = MAX_MAP_BYTES + 64;

/// Process-wide application framing totals, before TLS record overhead.
/// A dedicated runtime can sample deltas without inspecting packet contents.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Traffic {
    pub read_bytes: u64,
    pub written_bytes: u64,
    pub received_packets: u64,
    pub enqueued_packets: u64,
}
use std::sync::atomic::{AtomicU64, Ordering};
static READ: AtomicU64 = AtomicU64::new(0);
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static RECEIVED: AtomicU64 = AtomicU64::new(0);
static ENQUEUED: AtomicU64 = AtomicU64::new(0);
impl Traffic {
    pub fn snapshot() -> Self {
        Self {
            read_bytes: READ.load(Ordering::Relaxed),
            written_bytes: WRITTEN.load(Ordering::Relaxed),
            received_packets: RECEIVED.load(Ordering::Relaxed),
            enqueued_packets: ENQUEUED.load(Ordering::Relaxed),
        }
    }
    pub fn since(self, base: Self) -> Self {
        Self {
            read_bytes: self.read_bytes.saturating_sub(base.read_bytes),
            written_bytes: self.written_bytes.saturating_sub(base.written_bytes),
            received_packets: self.received_packets.saturating_sub(base.received_packets),
            enqueued_packets: self.enqueued_packets.saturating_sub(base.enqueued_packets),
        }
    }
}

pub(crate) fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
#[derive(Debug)]
pub struct Packet {
    pub kind: u8,
    pub bytes: Vec<u8>,
}
pub struct Channel {
    stream: Box<dyn Socket>,
    verified: Option<Vec<u8>>,
    read: Vec<u8>,
    start: usize,
    write: VecDeque<u8>,
    partial: Option<Instant>,
    blocked: Option<Instant>,
    limit: usize,
}
impl Channel {
    pub async fn connect(addr: SocketAddr) -> io::Result<Self> {
        let stream =
            tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr)).await??;
        stream.set_nodelay(true)?;
        Ok(Self::new(stream, MAX_MESSAGE))
    }
    fn new(stream: impl Socket + 'static, limit: usize) -> Self {
        Self {
            stream: Box::new(stream),
            verified: None,
            read: vec![],
            start: 0,
            write: VecDeque::new(),
            partial: None,
            blocked: None,
            limit,
        }
    }
    pub fn send(&mut self, kind: u8, data: &[u8]) -> io::Result<()> {
        if data.len() > MAX_MESSAGE || self.write.len() + 5 + data.len() > WRITE_WINDOW {
            return Err(invalid("outbound queue full"));
        }
        self.write.extend((data.len() as u32).to_le_bytes());
        self.write.push_back(kind);
        self.write.extend(data);
        ENQUEUED.fetch_add(1, Ordering::Relaxed);
        self.flush()
    }
    pub fn flush(&mut self) -> io::Result<()> {
        while !self.write.is_empty() {
            match poll_socket(|cx| {
                Pin::new(&mut *self.stream).poll_write(cx, self.write.as_slices().0)
            }) {
                Poll::Ready(Ok(0)) => return Err(io::ErrorKind::WriteZero.into()),
                Poll::Ready(Ok(n)) => {
                    WRITTEN.fetch_add(n as u64, Ordering::Relaxed);
                    self.write.drain(..n);
                    self.blocked = None;
                }
                Poll::Pending => return self.backpressure(),
                Poll::Ready(Err(e)) => return Err(e),
            }
        }
        // TLS can accept plaintext while still buffering encrypted bytes.
        match poll_socket(|cx| Pin::new(&mut *self.stream).poll_flush(cx)) {
            Poll::Ready(result) => {
                self.blocked = None;
                result
            }
            Poll::Pending => self.backpressure(),
        }
    }
    fn backpressure(&mut self) -> io::Result<()> {
        if self.blocked.get_or_insert_with(Instant::now).elapsed() > PARTIAL_TIMEOUT {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
    /// Nonblocking. The length is validated before allocating for a payload.
    pub fn receive(&mut self) -> io::Result<Option<Packet>> {
        self.flush()?;
        let mut tmp = [0u8; 8192];
        let mut read = 0;
        loop {
            let buf = &self.read[self.start..];
            if buf.len() >= 5 {
                let n = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
                if n > self.limit {
                    return Err(invalid("packet exceeds channel limit"));
                }
                if buf.len() >= 5 + n {
                    let packet = Packet {
                        kind: buf[4],
                        bytes: buf[5..5 + n].to_vec(),
                    };
                    self.start += 5 + n;
                    self.partial = None;
                    RECEIVED.fetch_add(1, Ordering::Relaxed);
                    return Ok(Some(packet));
                }
            }
            if !buf.is_empty()
                && self.partial.get_or_insert_with(Instant::now).elapsed() > PARTIAL_TIMEOUT
            {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if read >= READ_BUDGET {
                return Ok(None);
            }
            let mut buffer = ReadBuf::new(&mut tmp);
            match poll_socket(|cx| Pin::new(&mut *self.stream).poll_read(cx, &mut buffer)) {
                Poll::Ready(Ok(())) => {
                    let n = buffer.filled().len();
                    if n == 0 {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    if self.start > 0 {
                        self.read.drain(..self.start);
                        self.start = 0;
                    }
                    self.read.extend_from_slice(&tmp[..n]);
                    READ.fetch_add(n as u64, Ordering::Relaxed);
                    read += n;
                }
                Poll::Pending => return Ok(None),
                Poll::Ready(Err(e)) => return Err(e),
            }
        }
    }
}
/// Events observed by a game room during a nonblocking poll.
pub enum Event {
    Join(NetId),
    Message(NetId, Packet),
    Leave(NetId),
}
/// Framed connections for game rooms. The byte limit applies to received
/// packets. Configure authentication before polling a network listener.
pub struct Listener {
    listener: TcpListener,
    runtime: tokio::runtime::Handle,
    acceptor: Option<tokio_rustls::TlsAcceptor>,
    accounts: Option<Accounts>,
    started: bool,
    pending: tokio::task::JoinSet<io::Result<Channel>>,
    clients: BTreeMap<NetId, Channel>,
    next: u64,
    limit: usize,
    bytes: usize,
    closing: Vec<NetId>,
}
impl Listener {
    pub async fn bind(addr: SocketAddr, limit: usize, bytes: usize) -> io::Result<Self> {
        if !(1..=256).contains(&limit) || bytes > MAX_MESSAGE {
            return Err(invalid("invalid room limits"));
        }
        let listener = TcpListener::bind(addr).await?;
        Ok(Self {
            listener,
            runtime: tokio::runtime::Handle::current(),
            acceptor: None,
            accounts: None,
            started: false,
            pending: tokio::task::JoinSet::new(),
            clients: Default::default(),
            next: 1,
            limit,
            bytes,
            closing: vec![],
        })
    }
    pub fn require_tls(&mut self, identity: Identity) -> io::Result<()> {
        if self.started {
            return Err(invalid("set TLS before polling the listener"));
        }
        self.acceptor = Some(identity.server()?);
        Ok(())
    }
    fn admit(&mut self, channel: Channel, events: &mut Vec<Event>) -> io::Result<()> {
        let id = if let Some(accounts) = &self.accounts {
            let Some(id) = channel
                .verified
                .as_deref()
                .and_then(|leaf| accounts.resolve(leaf))
            else {
                return Ok(());
            };
            if self.clients.contains_key(&id) {
                return Ok(());
            }
            id
        } else {
            let id = NetId(self.next);
            self.next = self
                .next
                .checked_add(1)
                .ok_or_else(|| invalid("peer IDs exhausted"))?;
            id
        };
        self.clients.insert(id, channel);
        events.push(Event::Join(id));
        Ok(())
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
    pub(crate) fn flush_clients(&mut self) {
        self.clients.retain(|&peer, client| {
            if client.flush().is_ok() {
                return true;
            }
            self.closing.push(peer);
            false
        });
    }
    pub(crate) fn queued_bytes(&self) -> usize {
        self.clients.values().map(|c| c.write.len()).sum()
    }
    pub fn peers(&self) -> Vec<NetId> {
        self.clients.keys().copied().collect()
    }
    pub fn close(&mut self, id: NetId) {
        if self.clients.remove(&id).is_some() {
            self.closing.push(id);
        }
    }
    pub fn send(&mut self, id: NetId, kind: u8, bytes: &[u8]) {
        if let Some(channel) = self.clients.get_mut(&id)
            && channel.send(kind, bytes).is_err()
        {
            self.close(id);
        }
    }
    pub fn poll(&mut self) -> io::Result<Vec<Event>> {
        self.started = true;
        let mut events = self.closing.drain(..).map(Event::Leave).collect::<Vec<_>>();
        while let Some(done) = self.pending.try_join_next() {
            if let Ok(Ok(client)) = done {
                self.admit(client, &mut events)?;
            }
        }
        // Bound accepts and commands so a busy peer cannot starve a tick.
        for _ in 0..16 {
            let Poll::Ready(result) = poll_socket(|cx| self.listener.poll_accept(cx)) else {
                break;
            };
            let (socket, _) = result?;
            if self.clients.len() + self.pending.len() >= self.limit
                || socket.set_nodelay(true).is_err()
            {
                continue;
            }
            let limit = self.bytes;
            if let Some(acceptor) = self.acceptor.clone() {
                self.pending.spawn_on(
                    async move {
                        let stream =
                            tokio::time::timeout(Duration::from_secs(5), acceptor.accept(socket))
                                .await??;
                        let verified = stream
                            .get_ref()
                            .1
                            .peer_certificates()
                            .and_then(|chain| chain.first())
                            .ok_or_else(|| invalid("no verified client certificate"))?
                            .as_ref()
                            .to_vec();
                        let mut channel = Channel::new(stream, limit);
                        channel.verified = Some(verified);
                        Ok(channel)
                    },
                    &self.runtime,
                );
            } else {
                self.admit(Channel::new(socket, limit), &mut events)?;
            }
        }
        self.clients.retain(|&id, c| {
            let mut bytes = 0;
            for _ in 0..16 {
                match c.receive() {
                    Ok(Some(packet)) => {
                        bytes += packet.bytes.len();
                        events.push(Event::Message(id, packet));
                        if bytes >= READ_BUDGET {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {
                        events.push(Event::Leave(id));
                        return false;
                    }
                }
            }
            true
        });
        Ok(events)
    }
}
