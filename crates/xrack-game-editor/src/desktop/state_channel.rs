//! A local, server-authoritative play test for field policies. A socket gets
//! a server-assigned seat, never a selectable identity or the project source.
use super::{Editor, GameProfile, invalid};
use crate::play::{
    Session,
    sync::{FieldRequest, SceneFrame},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, net::SocketAddr, path::Path};
use xrack_game::{
    replication::NetId,
    transport::{Channel, Event, Listener},
};

const HELLO: u8 = 0x50;
const FULL: u8 = 0x51;
const DELTA: u8 = 0x52;
const COMMAND: u8 = 0x53;
const REFUSED: u8 = 0x54;
const PROTOCOL: u32 = 1;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    protocol: u32,
    owner: Option<u32>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    tick: u64,
    edits: Vec<FieldRequest>,
}
struct Peer {
    owner: Option<u32>,
    previous: Option<SceneFrame>,
    last_request: Option<u64>,
}
pub struct StateServer {
    channel: Listener,
    session: Session,
    peers: BTreeMap<NetId, Peer>,
}
impl StateServer {
    pub async fn open(root: &Path, addr: SocketAddr, profile: GameProfile) -> io::Result<Self> {
        let editor = Editor::project_levels(root, profile, false)?;
        let session = editor.inspector.profile().start_level(
            editor.level_name(),
            editor.doc.current(),
            Default::default(),
        )?;
        Self::bind(addr, session).await
    }
    pub async fn bind(addr: SocketAddr, session: Session) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(invalid("State preview accepts loopback connections only"));
        }
        Ok(Self {
            channel: Listener::bind(addr, 16, 16 * 1024).await?,
            session,
            peers: BTreeMap::new(),
        })
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.channel.address()
    }
    pub fn session(&self) -> &Session {
        &self.session
    }
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }
    pub fn step(&mut self) -> io::Result<()> {
        for event in self.channel.poll()? {
            match event {
                Event::Join(net) => {
                    let owner = self
                        .session
                        .network_owners()
                        .into_iter()
                        .find(|id| !self.peers.values().any(|p| p.owner == Some(*id)));
                    let hello = Hello {
                        protocol: PROTOCOL,
                        owner,
                    };
                    self.channel.send(net, HELLO, &serde_json::to_vec(&hello)?);
                    self.peers.insert(
                        net,
                        Peer {
                            owner,
                            previous: None,
                            last_request: None,
                        },
                    );
                }
                Event::Leave(net) => {
                    self.peers.remove(&net);
                }
                Event::Message(net, packet) => {
                    let Some(peer) = self.peers.get_mut(&net) else {
                        continue;
                    };
                    let Ok(edit) = serde_json::from_slice::<Edit>(&packet.bytes) else {
                        self.channel.close(net);
                        self.peers.remove(&net);
                        continue;
                    };
                    let allowed = packet.kind == COMMAND
                        && peer
                            .previous
                            .as_ref()
                            .is_some_and(|f| f.tick() >= edit.tick && f.tick() - edit.tick <= 64)
                        && peer.last_request.is_none_or(|last| edit.tick > last);
                    let accepted = allowed
                        && peer.owner.is_some_and(|owner| {
                            peer.last_request = Some(edit.tick);
                            self.session.apply_peer_fields(owner, &edit.edits).is_ok()
                        });
                    if !accepted {
                        self.channel.send(net, REFUSED, &edit.tick.to_le_bytes());
                    }
                }
            }
        }
        self.session.step().map_err(io::Error::other)?;
        for (&peer, seat) in &mut self.peers {
            let next = self.session.project_state(peer.0, seat.owner)?;
            let mut bytes = vec![];
            next.write_to(&mut bytes, seat.previous.as_ref())?;
            self.channel.send(
                peer,
                if seat.previous.is_none() { FULL } else { DELTA },
                &bytes,
            );
            seat.previous = Some(next);
        }
        Ok(())
    }
}
pub struct StateClient {
    channel: Channel,
    hello: Option<Hello>,
    frame: Option<SceneFrame>,
    rejected: Option<u64>,
}
impl StateClient {
    pub async fn connect(addr: SocketAddr) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(invalid("Local state preview requires a loopback address"));
        }
        Ok(Self {
            channel: Channel::connect(addr).await?,
            hello: None,
            frame: None,
            rejected: None,
        })
    }
    pub fn owner(&self) -> Option<u32> {
        self.hello.as_ref()?.owner
    }
    pub fn state(&self) -> Option<&SceneFrame> {
        self.frame.as_ref()
    }
    pub fn rejection(&mut self) -> Option<u64> {
        self.rejected.take()
    }
    pub fn submit(&mut self, edits: Vec<FieldRequest>) -> io::Result<()> {
        let tick = self
            .frame
            .as_ref()
            .ok_or_else(|| invalid("Wait for a state baseline"))?
            .tick();
        let bytes = serde_json::to_vec(&Edit { tick, edits })?;
        if bytes.len() > 16 * 1024 {
            return Err(invalid("State request exceeds 16 KiB"));
        }
        self.channel.send(COMMAND, &bytes)
    }
    pub fn poll(&mut self) -> io::Result<usize> {
        self.channel.flush()?;
        let mut count = 0;
        while let Some(message) = self.channel.receive()? {
            match message.kind {
                HELLO if self.hello.is_none() => {
                    let hello: Hello = serde_json::from_slice(&message.bytes)?;
                    if hello.protocol != PROTOCOL {
                        return Err(invalid("State preview protocol mismatch"));
                    }
                    self.hello = Some(hello);
                }
                FULL if self.hello.is_some() && self.frame.is_none() => {
                    self.frame = Some(SceneFrame::from_bytes(&message.bytes)?);
                    count += 1;
                }
                DELTA => {
                    self.frame
                        .as_mut()
                        .ok_or_else(|| invalid("Missing baseline"))?
                        .apply_delta_bytes(&message.bytes)?;
                    count += 1;
                }
                REFUSED if message.bytes.len() == 8 => {
                    self.rejected = Some(u64::from_le_bytes(
                        message
                            .bytes
                            .as_slice()
                            .try_into()
                            .map_err(|_| invalid("Invalid request tick"))?,
                    ));
                }
                _ => return Err(invalid("Invalid state preview packet")),
            }
        }
        Ok(count)
    }
}
