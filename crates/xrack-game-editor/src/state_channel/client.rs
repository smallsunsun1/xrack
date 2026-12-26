use super::{
    COMMAND, Command, DELTA, FULL, HELLO, Hello, MAX_REQUEST_BYTES, PROTOCOL, RESPONSE, Request,
    StateReply, StateStatus, StateTiming, StateTraffic, invalid,
};
use crate::play::sync::{ActorReplica, FieldRequest, PeerInput, PoseHistory, SceneFrame};
use std::{collections::VecDeque, io, net::SocketAddr};
use xrack_ecs::World;
use xrack_game::{
    replication::Replica,
    transport::{Channel, Identity},
};

pub struct StateClient {
    channel: Channel,
    hello: Option<Hello>,
    frame: Option<SceneFrame>,
    poses: PoseHistory,
    sequence: u64,
    waiting: VecDeque<(u64, u64)>,
    replies: VecDeque<StateReply>,
    rejected: Option<u64>,
    traffic: StateTraffic,
}
impl StateClient {
    pub async fn connect(addr: SocketAddr) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(invalid("Plain state preview requires a loopback address"));
        }
        Ok(Self::new(Channel::connect(addr).await?))
    }
    pub async fn connect_tls(
        addr: SocketAddr,
        identity: Identity,
        server_name: Option<&str>,
    ) -> io::Result<Self> {
        Ok(Self::new(
            Channel::connect_tls(addr, identity, server_name).await?,
        ))
    }
    fn new(channel: Channel) -> Self {
        Self {
            channel,
            hello: None,
            frame: None,
            poses: PoseHistory::default(),
            sequence: 0,
            waiting: VecDeque::new(),
            replies: VecDeque::new(),
            rejected: None,
            traffic: StateTraffic::default(),
        }
    }

    pub fn owner(&self) -> Option<u32> {
        self.hello.as_ref()?.owner
    }
    pub fn timing(&self) -> Option<StateTiming> {
        Some(self.hello.as_ref()?.timing)
    }
    pub fn state(&self) -> Option<&SceneFrame> {
        self.frame.as_ref()
    }
    pub fn poses(&self) -> &PoseHistory {
        &self.poses
    }
    pub fn rejection(&mut self) -> Option<u64> {
        self.rejected.take()
    }
    pub fn reply(&mut self) -> Option<StateReply> {
        self.replies.pop_front()
    }
    pub fn traffic(&self) -> StateTraffic {
        self.traffic
    }
    pub fn submit(&mut self, edits: Vec<FieldRequest>) -> io::Result<()> {
        self.request_edits(edits).map(drop)
    }
    pub fn request_edits(&mut self, edits: Vec<FieldRequest>) -> io::Result<u64> {
        self.request(Command::Edit(edits))
    }
    pub fn input(&mut self, sample: PeerInput) -> io::Result<u64> {
        if !sample.stick.into_iter().all(f64::is_finite) {
            return Err(invalid("Non-finite input axis"));
        }
        self.request(Command::Input(sample))
    }
    fn request(&mut self, command: Command) -> io::Result<u64> {
        let tick = self
            .frame
            .as_ref()
            .ok_or_else(|| invalid("Wait for a state baseline"))?
            .tick();
        if self.waiting.len() >= 64 {
            return Err(invalid("Too many unacknowledged state commands"));
        }
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| invalid("State request sequence exhausted"))?;
        let bytes = serde_json::to_vec(&Request {
            sequence,
            tick,
            command,
        })?;
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(invalid("State request exceeds 16 KiB"));
        }
        self.channel.send(COMMAND, &bytes)?;
        self.sequence = sequence;
        self.waiting.push_back((sequence, tick));
        Ok(sequence)
    }

    /// Update a receiving ECS without running the server's scripts or
    /// assembling a partial authoritative scene from private data.
    pub fn sync(&self, world: &mut World, replica: &mut Replica<ActorReplica>) -> io::Result<()> {
        let frame = self
            .frame
            .as_ref()
            .ok_or_else(|| invalid("Wait for a state baseline"))?;
        replica.sync(world, frame)
    }

    pub fn poll(&mut self) -> io::Result<usize> {
        self.channel.flush()?;
        let mut count = 0;
        for _ in 0..64 {
            let Some(message) = self.channel.receive()? else {
                break;
            };
            match message.kind {
                HELLO if self.hello.is_none() => {
                    let hello: Hello = serde_json::from_slice(&message.bytes)?;
                    if hello.protocol != PROTOCOL || hello.stream == 0 || hello.owner == Some(0) {
                        return Err(invalid("Invalid state protocol or seat"));
                    }
                    hello.timing.validate()?;
                    self.hello = Some(hello);
                }
                FULL => {
                    let frame = SceneFrame::from_bytes(&message.bytes)?;
                    if self
                        .hello
                        .as_ref()
                        .is_none_or(|h| h.stream != frame.stream())
                        || self
                            .frame
                            .as_ref()
                            .is_some_and(|f| f.tick() >= frame.tick())
                    {
                        return Err(invalid("Unexpected or stale state baseline"));
                    }
                    self.poses.observe(&frame);
                    self.frame = Some(frame);
                    self.traffic.full += 1;
                    self.traffic.state_bytes += message.bytes.len() as u64;
                    count += 1;
                }
                DELTA => {
                    let frame = self
                        .frame
                        .as_mut()
                        .ok_or_else(|| invalid("Missing state baseline"))?;
                    frame.apply_delta_bytes(&message.bytes)?;
                    self.poses.observe(frame);
                    self.traffic.delta += 1;
                    self.traffic.state_bytes += message.bytes.len() as u64;
                    count += 1;
                }
                RESPONSE => {
                    let reply: StateReply = serde_json::from_slice(&message.bytes)?;
                    if self.waiting.front() != Some(&(reply.sequence, reply.tick)) {
                        return Err(invalid("Unexpected state acknowledgement"));
                    }
                    self.waiting.pop_front();
                    if reply.status != StateStatus::Accepted {
                        self.rejected = Some(reply.tick);
                        self.traffic.refused += 1;
                    } else {
                        self.traffic.accepted += 1;
                    }
                    if self.replies.len() >= 128 {
                        self.replies.pop_front();
                    }
                    self.replies.push_back(reply);
                }
                _ => return Err(invalid("Invalid state packet")),
            }
        }
        Ok(count)
    }
}
