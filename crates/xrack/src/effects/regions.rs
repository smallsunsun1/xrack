//! Local effect systems with one shared simulation per signed world cell.
//! The pool owns an explicit source range. Retired cells release their
//! registrations and subscriptions before an ID is reused.
use super::{Assets, Director, Player, fx};
use fx::{RegionKey, Source};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

struct Listener {
    id: Source,
    player: Player,
    created: u64,
    last: u64,
}
pub struct RegionPool {
    graph: fx::EffectGraph,
    assets: Assets,
    class: fx::EffectType,
    source: Source,
    resource: String,
    program: Arc<fx::Compiled>,
    critical: bool,
    tier: fx::DeviceTier,
    live: BTreeMap<RegionKey, Listener>,
    tick: Option<u64>,
}
#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub struct RegionStats {
    pub active: usize,
    pub created: usize,
    pub retired: usize,
    pub delivered: usize,
    pub repeated: usize,
    pub outside: usize,
}
impl RegionPool {
    pub fn new(
        source: Source,
        resource: &str,
        graph: fx::EffectGraph,
        assets: Assets,
        class: fx::EffectType,
        tier: fx::DeviceTier,
        critical: bool,
    ) -> Result<Self, String> {
        class.validate()?;
        let policy = class.policy(tier, critical);
        if resource.is_empty()
            || resource.len() > 1024
            || source.0.checked_add(u64::from(policy.listeners)).is_none()
        {
            return Err("Invalid pool resource or source interval".into());
        }
        let limits = class.limits(tier, critical);
        let graph = class.variant(&graph, tier, critical);
        let program = graph.compile(limits)?;
        Player::new(graph.clone(), assets.clone(), limits)?;
        Ok(Self {
            graph,
            assets,
            class,
            source,
            resource: resource.to_owned(),
            program,
            tier,
            critical,
            live: Default::default(),
            tick: None,
        })
    }
    pub fn players(&self) -> impl Iterator<Item = (Source, &Player)> {
        self.live.values().map(|r| (r.id, &r.player))
    }
    pub fn clear(&mut self, director: &mut Director, bus: &mut fx::Bus) {
        for (_, l) in std::mem::take(&mut self.live) {
            director.detach(l.id, bus);
        }
        self.tick = None;
    }
    /// Supply the complete set of events and cameras once per fixed step.
    /// Validate capacity, source ranges and payloads before touching a clock.
    pub fn step(
        &mut self,
        tick: u64,
        records: &[fx::RegionMessage],
        views: &[fx::Observer],
        director: &mut Director,
        bus: &mut fx::Bus,
    ) -> Result<RegionStats, String> {
        if self.tick.is_some_and(|last| last >= tick) || tick >= u64::from(u32::MAX) {
            return Err("Supply increasing effect ticks".into());
        }
        let batch =
            self.class
                .partition(&self.program, self.tier, self.critical, views, records)?;
        let mut stats = RegionStats {
            repeated: batch.repeated,
            outside: batch.outside.len(),
            ..Default::default()
        };
        let policy = self.class.policy(self.tier, self.critical);
        let active = batch.groups.iter().map(|g| g.key).collect::<BTreeSet<_>>();
        let mut expired = BTreeSet::new();
        let mut occupied = BTreeSet::new();
        for (&key, row) in &self.live {
            if !director
                .players()
                .any(|(id, p)| row.id == id && p.shares_clock(&row.player))
            {
                return Err("Region pool lost its scene registration".into());
            }
            if tick - row.last >= u64::from(self.class.idle_ticks) {
                expired.insert(row.id);
            } else {
                if tick - row.created + 1 > row.player.simulated() + 4096
                    && row.player.backend() != Some(super::Backend::Hidden)
                {
                    return Err(
                        "Commit a region viewport before advancing its replay window".into(),
                    );
                }
                occupied.insert(key);
            }
        }
        let new = active.difference(&occupied).copied().collect::<Vec<_>>();
        let count = occupied.len() + new.len();
        if count > policy.listeners as usize
            || director.players().count() - expired.len() + new.len() > 4096
        {
            return Err("Live region capacity exhausted".into());
        }
        let mut ids = (0..policy.listeners)
            .map(|i| Source(self.source.0 + u64::from(i)))
            .filter(|&id| {
                expired.contains(&id) || (!director.contains(id) && bus.program(id).is_none())
            });
        let mut planned = vec![];
        for cell in new {
            let id = ids.next().ok_or("Effect region ID collision")?;
            let player = Player::new(
                self.graph.clone(),
                self.assets.clone(),
                self.program.capacities,
            )?;
            player.region(self.critical, policy.lights);
            planned.push((
                cell,
                Listener {
                    id,
                    player,
                    created: tick,
                    last: tick,
                },
            ));
        }
        for id in &expired {
            director.detach(*id, bus);
        }
        self.live.retain(|_, row| !expired.contains(&row.id));
        stats.retired = expired.len();
        stats.created = planned.len();
        for (key, l) in planned {
            director.attach(
                l.id,
                &format!("{} {:?}/{}", self.resource, key.0, key.1),
                l.player.clone(),
                None,
            )?;
            director.resource(l.id, &self.resource)?;
            self.live.insert(key, l);
        }
        for item in batch.outside {
            director.trace(item);
        }
        for g in batch.groups {
            let listener = self
                .live
                .get_mut(&g.key)
                .ok_or("Missing regional listener")?;
            listener.last = tick;
            listener.player.seek(tick - listener.created)?;
            for (channel, e) in g.delivered {
                listener.player.send(e)?;
                stats.delivered += 1;
                director.trace(fx::TraceDelivery {
                    channel,
                    point: e.particle.position(),
                    receiver: Some(listener.id),
                    status: fx::DeliveryStatus::Delivered,
                });
            }
        }
        for (&cell, row) in &self.live {
            let cameras = views
                .iter()
                .map(|view| {
                    let (inside, distance) =
                        view.was_seen(cell, self.class.cell, policy.max_distance);
                    (
                        view.name.as_str(),
                        if inside { 1. } else { 0. },
                        distance,
                        inside,
                    )
                })
                .collect::<Vec<_>>();
            if cameras.is_empty() {
                director.visibility(row.id, self.class.priority, 1., 0., true)?;
            } else {
                director.views(row.id, self.class.priority, &cameras)?;
            }
            row.player.seek(tick - row.created + 1)?;
            row.player.compact();
        }
        stats.active = self.live.len();
        self.tick = Some(tick);
        Ok(stats)
    }
}
