//! Typed impact streams. Publish a batch once, then fan out to the
//! interested simulation instances without spawning an entity per contact.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: V3,
    pub max: V3,
}
impl Bounds {
    pub fn contains(&self, p: V3) -> bool {
        (0..3).all(|i| (self.min[i]..=self.max[i]).contains(&p[i]))
    }
}
#[derive(Clone, Debug)]
pub struct Message {
    pub point: V3,
    pub values: Payload,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub batches: u32,
    pub messages: u32,
    pub delivered: u32,
    pub skipped: u32,
    pub cells: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryStatus {
    Delivered,
    OutsideBounds,
    NoListener,
    Unavailable,
    Capacity,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TraceDelivery {
    pub channel: String,
    pub point: V3,
    pub receiver: Option<Source>,
    pub status: DeliveryStatus,
}
struct Stream {
    schema: Channel,
    pitch: f32,
    zones: BTreeMap<Source, Bounds>,
    cells: BTreeMap<[i32; 3], BTreeSet<Source>>,
    rows: Vec<Message>,
}
impl Stream {
    fn cell(&self, point: V3) -> [i32; 3] {
        point.map(|v| (v / self.pitch).floor() as i32)
    }
    fn index(&self, b: Bounds) -> Result<Vec<[i32; 3]>, String> {
        check(
            b.min.into_iter().chain(b.max).all(finite) && (0..3).all(|i| b.min[i] <= b.max[i]),
            "Invalid subscription bounds",
        )?;
        let [x, y, z] = self.cell(b.min);
        let [u, v, w] = self.cell(b.max);
        let count = [(x, u), (y, v), (z, w)]
            .into_iter()
            .fold(1i64, |n, (a, b)| {
                n.saturating_mul(i64::from(b) - i64::from(a) + 1)
            });
        check(
            count <= 32768,
            "Subscription too broad for this channel grid",
        )?;
        let mut cells = vec![];
        for a in x..=u {
            for b in y..=v {
                for c in z..=w {
                    cells.push([a, b, c]);
                }
            }
        }
        Ok(cells)
    }
    fn forget(&mut self, source: Source) {
        if let Some(bounds) = self.zones.remove(&source)
            && let Ok(keys) = self.index(bounds)
        {
            for k in keys {
                if let Some(s) = self.cells.get_mut(&k) {
                    s.remove(&source);
                    if s.is_empty() {
                        self.cells.remove(&k);
                    }
                }
            }
        }
    }
}
#[derive(Default)]
pub struct Spatial {
    channels: BTreeMap<String, Stream>,
    pending: usize,
    batches: u32,
    /// The last explicit dispatch or automatic delivery of a non-empty batch.
    pub last: Delivery,
    pub trace: Vec<TraceDelivery>,
    pub omitted: u32,
}
impl Spatial {
    pub fn pending(&self) -> usize {
        self.pending
    }
    pub fn declare(&mut self, name: &str, schema: Channel, pitch: f32) -> Result<(), String> {
        check(
            name.len() <= 80
                && !name.is_empty()
                && !self.channels.contains_key(name)
                && self.channels.len() < 256
                && schema.len() <= CUSTOM
                && schema.keys().all(|k| !k.is_empty() && k.len() <= 80)
                && (0.001..=1e7).contains(&pitch),
            "Invalid spatial stream or duplicate declaration",
        )?;
        self.channels.insert(
            name.to_owned(),
            Stream {
                schema,
                pitch,
                zones: Default::default(),
                cells: Default::default(),
                rows: vec![],
            },
        );
        Ok(())
    }
    pub fn forget(&mut self, id: Source) {
        for stream in self.channels.values_mut() {
            stream.forget(id);
        }
    }
    /// Reject the entire incoming batch if any message has an invalid field.
    pub fn publish(&mut self, name: &str, rows: Vec<Message>) -> Result<(), String> {
        let stream = self
            .channels
            .get_mut(name)
            .ok_or("No such spatial stream")?;
        check(
            rows.len() <= MAX_EVENTS as usize - self.pending,
            "Spatial stream is full",
        )?;
        for row in &rows {
            check(
                row.point.into_iter().all(finite) && row.values.len() == stream.schema.len(),
                "Invalid spatial event",
            )?;
            for (field, kind) in &stream.schema {
                let value = row.values.get(field).ok_or("Missing spatial field")?;
                check(
                    *value == kind.read(value.values())?,
                    "Spatial field type mismatch",
                )?;
            }
        }
        if !rows.is_empty() {
            self.batches += 1;
        }
        self.pending += rows.len();
        stream.rows.extend(rows);
        Ok(())
    }
}
impl Bus {
    pub fn subscribe(&mut self, id: Source, name: &str, bounds: Bounds) -> Result<(), String> {
        let stream = self
            .spatial
            .channels
            .get(name)
            .ok_or("No such spatial stream")?;
        check(
            self.program(id).and_then(|p| p.payloads.get(name)) == Some(&stream.schema),
            "Receiver has no matching typed channel",
        )?;
        let keys = stream.index(bounds)?;
        let v = self
            .spatial
            .channels
            .get_mut(name)
            .ok_or("Unknown spatial stream")?;
        v.forget(id);
        v.zones.insert(id, bounds);
        for k in keys {
            v.cells.entry(k).or_default().insert(id);
        }
        Ok(())
    }
    pub fn dispatch(&mut self) -> Delivery {
        let mut hub = std::mem::take(&mut self.spatial);
        let mut stats = Delivery {
            batches: hub.batches,
            messages: hub.pending as u32,
            ..Default::default()
        };
        hub.trace.clear();
        hub.omitted = 0;
        for (name, stream) in &mut hub.channels {
            let mut touched = BTreeSet::new();
            for row in std::mem::take(&mut stream.rows) {
                let cell = stream.cell(row.point);
                touched.insert(cell);
                let mut matched = false;
                let mut trace = |target: Option<Source>, status| {
                    if hub.trace.len() < 2048 {
                        hub.trace.push(TraceDelivery {
                            channel: name.clone(),
                            point: row.point,
                            receiver: target,
                            status,
                        });
                    } else {
                        hub.omitted = hub.omitted.saturating_add(1);
                    }
                };
                if let Some(targets) = stream.cells.get(&cell) {
                    for &target in targets {
                        if !stream.zones[&target].contains(row.point) {
                            continue;
                        }
                        matched = true;
                        let e = self
                            .program(target)
                            .and_then(|p| Event::message(p, name, row.point, &row.values).ok());
                        if stats.delivered < MAX_EVENTS
                            && e.is_some_and(|event| self.send(EffectInput { target, event }))
                        {
                            stats.delivered += 1;
                            trace(Some(target), DeliveryStatus::Delivered);
                        } else {
                            stats.skipped = stats.skipped.saturating_add(1);
                            trace(
                                Some(target),
                                if e.is_some() {
                                    DeliveryStatus::Capacity
                                } else {
                                    DeliveryStatus::Unavailable
                                },
                            );
                        }
                    }
                }
                if !matched {
                    trace(
                        None,
                        if stream.zones.is_empty() {
                            DeliveryStatus::NoListener
                        } else {
                            DeliveryStatus::OutsideBounds
                        },
                    );
                }
            }
            stats.cells += touched.len() as u32;
        }
        hub.last = stats;
        hub.pending = 0;
        hub.batches = 0;
        self.spatial = hub;
        stats
    }
}
