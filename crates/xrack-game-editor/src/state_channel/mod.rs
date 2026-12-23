//! Server-authoritative play. Plain connections are limited to loopback.
//! Authenticated sessions bind a verified account to an authored placement.
//! Clients never choose a role, owner, script or component schema.
use super::invalid;
use crate::play::sync::{FieldRequest, PeerInput};
use serde::{Deserialize, Serialize};
use std::io;

mod access;
mod client;
mod server;
pub use access::StateAccess;
pub use client::StateClient;
pub use server::StateServer;

const HELLO: u8 = 0x50;
const FULL: u8 = 0x51;
const DELTA: u8 = 0x52;
const COMMAND: u8 = 0x53;
const RESPONSE: u8 = 0x54;
const PROTOCOL: u32 = 2;
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const MAX_AGE: u64 = 64;

/// Transmission periods in simulation steps. Replication never alters the
/// simulation rate. An expired input lease releases only the network source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateTiming {
    pub delta_ticks: u64,
    pub full_ticks: u64,
    pub input_timeout: u64,
}

impl Default for StateTiming {
    fn default() -> Self {
        Self {
            delta_ticks: 1,
            full_ticks: 250,
            input_timeout: 50,
        }
    }
}
impl StateTiming {
    fn validate(self) -> io::Result<()> {
        if !(1..=MAX_AGE).contains(&self.delta_ticks)
            || !(self.delta_ticks..=60_000).contains(&self.full_ticks)
            || !(1..=3_000).contains(&self.input_timeout)
        {
            return Err(invalid("Invalid delta, baseline or remote input interval"));
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct StateConfig {
    pub access: Option<StateAccess>,
    pub timing: StateTiming,
}

#[derive(Debug, Default, Serialize, Clone, Copy, PartialEq, Eq)]
pub struct StateTraffic {
    pub full: u64,
    pub delta: u64,
    pub state_bytes: u64,
    pub accepted: u64,
    pub refused: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    protocol: u32,
    stream: u64,
    owner: Option<u32>,
    timing: StateTiming,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    sequence: u64,
    tick: u64,
    command: Command,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Edit(Vec<FieldRequest>),
    Input(PeerInput),
}

/// An acknowledgement refers to receipt at a simulation boundary. The
/// subsequent projected frame contains the authoritative, simulated result.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StateReply {
    pub sequence: u64,
    /// Last frame observed by the client when it sent the command.
    pub tick: u64,
    /// The first frame after this server boundary includes the result.
    pub boundary: u64,
    pub status: StateStatus,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StateStatus {
    Accepted,
    ReadOnly,
    Stale,
    Rejected,
}
