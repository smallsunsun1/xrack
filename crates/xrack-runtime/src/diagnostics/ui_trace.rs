//! Bounded structured diagnostics shared by the inspector and development tools.
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

pub const TARGET: &str = "xrack::diagnostics";
const MAX_EVENTS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Number(u64),
    Text(String),
}

pub type Fields = BTreeMap<&'static str, Field>;

pub fn reload_committed(generation: u64) {
    tracing::debug!(target: TARGET, event = "reload_committed", generation);
}

#[doc(hidden)]
pub fn frame_presented(host_micros: u64, input_to_present_micros: Option<u64>) {
    tracing::debug!(target: TARGET, event = "frame_presented", host_micros, input_to_present_micros);
}

#[doc(hidden)]
pub fn frame_presented_with_extent(
    host_micros: u64,
    input_to_present_micros: Option<u64>,
    [drawable_width, drawable_height]: [u32; 2],
) {
    tracing::debug!(
        target: TARGET, event = "frame_presented", host_micros, input_to_present_micros,
        drawable_width, drawable_height,
    );
}

#[doc(hidden)]
pub fn native_presentation_adapter(adapter: &str) {
    tracing::debug!(target: TARGET, event = "native_presentation_adapter", adapter);
}

#[doc(hidden)]
pub fn timer_delivered_for_presentation(sequence: u64) {
    tracing::debug!(target: TARGET, event = "timer_delivered_for_presentation", sequence);
}

#[doc(hidden)]
pub fn timer_frame_presented(sequence: u64, started_host_micros: u64, host_micros: u64) {
    tracing::debug!(target: TARGET, event = "timer_frame_presented", sequence, started_host_micros, host_micros);
}

#[derive(Clone, Default)]
pub struct Buffer(Arc<Mutex<VecDeque<Fields>>>);

impl Buffer {
    pub fn push(&self, fields: Fields) {
        if let Ok(mut events) = self.0.lock() {
            if events.len() == MAX_EVENTS {
                events.pop_front();
            }
            events.push_back(fields);
        }
    }

    pub fn snapshot(&self) -> Vec<Fields> {
        self.0
            .lock()
            .map_or_else(|_| Vec::new(), |events| events.iter().cloned().collect())
    }

    pub fn take(&self) -> Vec<Fields> {
        self.0
            .lock()
            .map_or_else(|_| Vec::new(), |mut events| events.drain(..).collect())
    }
}
