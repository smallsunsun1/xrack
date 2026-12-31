//! Pool small transient effects by world cell. The game commits a contact
//! once. Cameras contribute visibility only, never extra simulation input.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceTier {
    #[default]
    Desktop,
    MobileCompute,
    MobileCpu,
}
impl DeviceTier {
    pub fn parse(label: &str) -> Result<Self, String> {
        match label {
            "desktop" => Ok(Self::Desktop),
            "mobile-compute" => Ok(Self::MobileCompute),
            "mobile-cpu" => Ok(Self::MobileCpu),
            _ => Err(format!("Unknown effects tier '{label}'")),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::MobileCompute => "mobile-compute",
            Self::MobileCpu => "mobile-cpu",
        }
    }

    pub const ALL: [Self; 3] = [Self::Desktop, Self::MobileCompute, Self::MobileCpu];
    pub fn limits(self) -> Limits {
        match self {
            Self::Desktop => Limits::desktop(),
            Self::MobileCompute => Limits::mobile(true),
            Self::MobileCpu => Limits::mobile(false),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RegionPolicy {
    /// Scale presentation density without changing the incoming event stream.
    pub density: f32,
    pub listeners: u16,
    pub slots: u32,
    pub lights: u16,
    pub max_distance: f32,
}
impl Default for RegionPolicy {
    fn default() -> Self {
        Self {
            density: 1.,
            listeners: 64,
            slots: 4096,
            lights: 16,
            max_distance: 20000.,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EffectType {
    pub cell: f32,
    pub idle_ticks: u32,
    pub priority: i32,
    pub desktop: RegionPolicy,
    pub mobile_compute: RegionPolicy,
    pub mobile_cpu: RegionPolicy,
    pub critical: Option<RegionPolicy>,
}
impl Default for EffectType {
    fn default() -> Self {
        Self {
            cell: 320.,
            idle_ticks: 180,
            priority: 0,
            desktop: Default::default(),
            mobile_compute: RegionPolicy {
                density: 0.8,
                listeners: 32,
                slots: 2048,
                lights: 8,
                max_distance: 8000.,
            },
            mobile_cpu: RegionPolicy {
                density: 0.5,
                listeners: 12,
                slots: 640,
                lights: 3,
                max_distance: 2400.,
            },
            critical: None,
        }
    }
}
impl EffectType {
    pub fn decode(data: &[u8]) -> Result<Self, String> {
        check(data.len() <= 65536, "Effect type exceeds 64 KiB")?;
        let value: Self = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        value.validate()?;
        Ok(value)
    }
    pub fn validate(&self) -> Result<(), String> {
        check(
            (0.01..=1e6).contains(&self.cell) && (1..=4096).contains(&self.idle_ticks),
            "Invalid effect region size or retirement clock",
        )?;
        for v in [self.desktop, self.mobile_compute, self.mobile_cpu]
            .into_iter()
            .chain(self.critical)
        {
            check(
                (0.01..=1.).contains(&v.density)
                    && (1..=4096).contains(&v.listeners)
                    && (1..=MAX_PARTICLES).contains(&v.slots)
                    && v.lights <= 128
                    && (0.0..=1e7).contains(&v.max_distance),
                "Invalid listener budget",
            )?;
        }
        Ok(())
    }
    pub fn policy(&self, tier: DeviceTier, critical: bool) -> RegionPolicy {
        if critical && let Some(v) = self.critical {
            return v;
        }
        match tier {
            DeviceTier::Desktop => self.desktop,
            DeviceTier::MobileCompute => self.mobile_compute,
            DeviceTier::MobileCpu => self.mobile_cpu,
        }
    }
    /// Keep the source graph unchanged for recordings and dependency hashes.
    /// Only rates, pool sizes and external visual bursts are tier-specific.
    pub fn variant(&self, source: &EffectGraph, tier: DeviceTier, critical: bool) -> EffectGraph {
        let mut graph = source.clone();
        let density = self.policy(tier, critical).density;
        if density < 1. {
            let scale = |value: u32| {
                if value == 0 {
                    0
                } else {
                    ((value as f32 * density).round() as u32).max(1)
                }
            };
            for emitter in &mut graph.emitters {
                emitter.rate = scale(emitter.rate);
                emitter.capacity = scale(emitter.capacity);
            }
            for link in &mut graph.links {
                if link.source.is_none() {
                    link.count = scale(link.count);
                }
            }
        }
        graph
    }
    pub fn limits(&self, tier: DeviceTier, critical: bool) -> Limits {
        let mut limits = tier.limits();
        limits.particles = limits.particles.min(self.policy(tier, critical).slots);
        limits
    }
}
#[derive(Clone, Debug)]
pub struct Observer {
    pub name: String,
    pub eye: V3,
    pub bounds: Bounds,
}
impl Observer {
    pub fn validate(&self) -> Result<(), String> {
        check(
            !self.name.is_empty()
                && self.name.len() <= 256
                && self
                    .eye
                    .into_iter()
                    .chain(self.bounds.min)
                    .chain(self.bounds.max)
                    .all(finite)
                && (0..3).all(|i| self.bounds.min[i] <= self.bounds.max[i]),
            "Invalid effect observer",
        )
    }
    pub fn was_seen(&self, cell: RegionKey, pitch: f32, distance: f32) -> (bool, f32) {
        let min = cell.0.map(|x| x as f32 * pitch);
        let mut d = 0.;
        let mut intersects = true;
        for (i, lo) in min.into_iter().enumerate() {
            let hi = lo + pitch;
            d += (self.eye[i] - self.eye[i].clamp(lo, hi)).powi(2);
            intersects &= self.bounds.max[i] >= lo && self.bounds.min[i] < hi;
        }
        let d = d.sqrt();
        (intersects && d <= distance, d.min(1e7))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegionKey(pub [i32; 3], pub u32);
#[derive(Clone, Debug)]
pub struct RegionMessage {
    /// Unique within a game tick, independent of the number of views.
    pub sequence: u64,
    pub channel: String,
    pub message: Message,
}
#[derive(Clone, Debug)]
pub struct RegionGroup {
    pub key: RegionKey,
    pub delivered: Vec<(String, Event)>,
    pub observers: Vec<(String, f32, bool)>,
}
#[derive(Clone, Debug, Default)]
pub struct RegionBatch {
    pub groups: Vec<RegionGroup>,
    pub repeated: usize,
    pub outside: Vec<TraceDelivery>,
}
impl EffectType {
    pub fn partition(
        &self,
        p: &Compiled,
        tier: DeviceTier,
        critical: bool,
        views: &[Observer],
        records: &[RegionMessage],
    ) -> Result<RegionBatch, String> {
        self.validate()?;
        check(
            views.len() <= 64 && records.len() <= MAX_EVENTS as usize,
            "Oversized regional batch",
        )?;
        let mut cameras = BTreeSet::new();
        for view in views {
            view.validate()?;
            check(cameras.insert(&view.name), "Repeated observer name")?;
        }
        let policy = self.policy(tier, critical);
        let mut result = RegionBatch::default();
        let mut groups = BTreeMap::new();
        let mut counts = BTreeMap::new();
        let mut seen = BTreeMap::new();
        for row in records {
            let point = row.message.point;
            let e = Event::message(p, &row.channel, point, &row.message.values)?;
            if let Some(previous) = seen.insert(row.sequence, e) {
                check(
                    previous == e,
                    "A contact sequence was reused with different contents",
                )?;
                result.repeated += 1;
                continue;
            }
            let cell = point.map(|x| (x / self.cell).floor() as i32);
            // A hot cell can require more than a single inbox. Keep stable
            // partitions in input order without creating a player per hit.
            let n = counts.entry(cell).or_insert(0u32);
            let key = RegionKey(cell, *n / p.event_capacity.max(1));
            *n += 1;
            let group = groups.entry(key).or_insert_with(|| {
                let observers = views
                    .iter()
                    .map(|view| {
                        let (visible, distance) =
                            view.was_seen(key, self.cell, policy.max_distance);
                        (view.name.clone(), distance, visible)
                    })
                    .collect();
                RegionGroup {
                    key,
                    observers,
                    delivered: vec![],
                }
            });
            if !critical && !views.is_empty() && !group.observers.iter().any(|v| v.2) {
                result.outside.push(TraceDelivery {
                    channel: row.channel.clone(),
                    point,
                    receiver: None,
                    status: DeliveryStatus::OutsideBounds,
                });
            } else {
                check(
                    group.delivered.len() < p.event_capacity as usize,
                    "Regional contact queue full",
                )?;
                group.delivered.push((row.channel.clone(), e));
            }
        }
        result.groups = groups
            .into_values()
            .filter(|v| !v.delivered.is_empty())
            .collect();
        check(
            result.groups.len() <= policy.listeners as usize,
            "Region listener budget exhausted",
        )?;
        Ok(result)
    }
}
