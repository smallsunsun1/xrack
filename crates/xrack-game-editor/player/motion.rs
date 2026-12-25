//! Binary snapshot adapter for a host-owned WebSocket or RTCDataChannel.
//! A reliable host message supplies the stream and allowed replication IDs.
use std::collections::BTreeSet;
use wasm_bindgen::prelude::*;
use xrack_game::{
    network::snapshots::{Inbox, MAX_DATAGRAM, Motion, Outbox},
    replication::NetId,
};

#[wasm_bindgen]
pub struct MotionChannel {
    allowed: BTreeSet<NetId>,
    tx: Outbox,
    rx: Inbox,
}
#[wasm_bindgen]
impl MotionChannel {
    #[wasm_bindgen(constructor)]
    pub fn new(stream: u64, ids: &[u64]) -> Result<MotionChannel, JsError> {
        if ids.len() > 65536 || ids.contains(&0) {
            return Err(JsError::new("Invalid peer roster"));
        }
        Ok(Self {
            allowed: ids.iter().copied().map(NetId).collect(),
            tx: Outbox::new(stream),
            rx: Inbox::new(stream),
        })
    }
    pub fn offer(
        &mut self,
        id: u64,
        tick: u64,
        position: &[f32],
        velocity: &[f32],
        priority: u8,
    ) -> Result<bool, JsError> {
        if !self.allowed.contains(&NetId(id)) {
            return Err(JsError::new("Unknown entity"));
        }
        let pose = Motion {
            id: NetId(id),
            tick,
            position: position.try_into()?,
            velocity: velocity.try_into()?,
        };
        Ok(self.tx.offer(pose, priority)?)
    }
    /// Check the host channel's readyState and bufferedAmount before draining.
    pub fn drain(&mut self) -> Vec<u8> {
        self.tx.drain(MAX_DATAGRAM)
    }
    pub fn receive(&mut self, bytes: &[u8], first: u64, last: u64) -> Result<usize, JsError> {
        if first > last {
            return Err(JsError::new("Invalid snapshot interval"));
        }
        Ok(self
            .rx
            .apply(bytes, first..=last, |id| self.allowed.contains(&id))?
            .accepted)
    }
    pub fn sample(&self, id: u64, tick: u64, fraction: f32, ahead: u8) -> Vec<f32> {
        self.rx
            .sample(NetId(id), tick, fraction, ahead)
            .map_or_else(Vec::new, |p| p.to_vec())
    }
}
