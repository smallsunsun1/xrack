//! Two peers advance an identical world. Only bounded player input crosses
//! the socket. Local pointers and ECS identities are never part of the wire.
use crate::{
    battle::{Battle, Kind, Pos, Unit},
    link::{self, Event},
    maps::Scenario,
    realm::House,
    skirmish::{Arena, Bot, Side},
};
use std::{
    collections::BTreeSet,
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, mpsc},
    time::Duration,
};
use xrack_ecs::Entity;

/// Optional host integration after both armies have submitted their inputs.
/// A native battle has no script VM or project dependency.
pub(crate) trait TurnHook {
    fn before_step(&mut self, battle: &mut Battle) -> io::Result<()>;
}

pub(crate) const LIMIT: usize = 48;
const MAGIC: &[u8; 4] = b"ID03";
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}

#[derive(Default, Clone)]
pub(crate) struct Seat {
    pan: Pos,
    zoom: f64,
    picked: Vec<Entity>,
    inspected: Option<Entity>,
    roster_page: usize,
    groups: [Vec<Entity>; 10],
    last_group: Option<(usize, u32)>,
    marker: Option<(Pos, u32)>,
    focus: Option<Kind>,
    pending: Option<Kind>,
    idle: Option<Entity>,
    hint: String,
    page: crate::commands::Page,
    intent: crate::commands::Intent,
    training: crate::quartermaster::Training,
    next_site: usize,
    next_camp: usize,
    active: usize,
    blast: bool,
    assault: bool,
    journal: bool,
    sites: [(bool, Option<Side>); 8],
    camps: [(bool, bool); 8],
    known: BTreeSet<u32>,
}
fn flip(s: Side) -> Side {
    if s == Side::West {
        Side::East
    } else {
        Side::West
    }
}
fn opposite(k: Kind) -> Kind {
    k.side().map_or(k, |s| flip(s).unit(k))
}
fn result(s: &'static str) -> &'static str {
    match s {
        "Duskridge victory" => "Keep fallen",
        "Keep fallen" => "Duskridge victory",
        "Mission complete" => "Opponent finished the campaign",
        "Opponent finished the campaign" => "Mission complete",
        _ => s,
    }
}
impl Seat {
    pub(crate) fn fork(&self, ids: &std::collections::BTreeMap<Entity, Entity>) -> Self {
        let mut seat = self.clone();
        let remap = |id: Entity| ids.get(&id).copied().unwrap_or(id);
        for id in seat
            .picked
            .iter_mut()
            .chain(seat.groups.iter_mut().flatten())
        {
            *id = remap(*id);
        }
        seat.inspected = seat.inspected.map(remap);
        seat.idle = seat.idle.map(remap);
        seat
    }

    pub(crate) fn assistant(game: &Battle, side: Side) -> Self {
        Self {
            pan: side.position(game.pan),
            zoom: game.zoom,
            picked: game
                .units()
                .filter_map(|(id, u)| (u.kind == side.unit(Kind::Champion)).then_some(id))
                .collect(),
            hint: "Joint command · Allies share resources and troops".into(),
            ..Self::default()
        }
    }
    pub(crate) fn controls(&mut self, b: &mut Battle) {
        use std::mem::swap;
        macro_rules! fields{($($field:ident),*)=>{$(swap(&mut self.$field,&mut b.$field);)*}}
        fields!(
            pan,
            zoom,
            picked,
            inspected,
            roster_page,
            groups,
            last_group,
            marker,
            focus,
            pending,
            idle,
            hint,
            page,
            intent,
            training,
            next_site,
            active,
            blast,
            assault,
            journal
        );
        swap(&mut self.next_camp, &mut b.wilds.next);
    }

    // Input and HUD code address the controlled army as friendly. Swap its
    // tags and private controls only at a command or draw boundary. Positions
    // stay in absolute coordinates. Simulation always runs in west order.
    pub(crate) fn exchange(&mut self, b: &mut Battle) {
        use std::mem::swap;
        self.controls(b);
        b.local = flip(b.local);
        b.result = result(b.result);
        swap(&mut b.blue, &mut b.red);
        for (_, u) in b.world.query_mut::<Unit>() {
            u.kind = opposite(u.kind);
            u.last_hit = u.last_hit.map(flip);
            for (kind, _) in &mut u.queue {
                *kind = opposite(*kind)
            }
        }
        for impact in &mut b.impacts {
            impact.credit = impact.credit.map(flip);
        }
        for hit in &mut b.bolts {
            hit.credit = hit.credit.map(flip);
            if hit.credit.is_some() {
                hit.enemy = !hit.enemy;
            }
        }
        for fall in &mut b.fallen {
            fall.kind = opposite(fall.kind);
        }
        for (site, (known, owner)) in b.sites.iter_mut().zip(&mut self.sites) {
            site.control.owner = site.control.owner.map(flip);
            site.control.capturing = site.control.capturing.map(flip);
            swap(known, &mut site.known);
            swap(owner, &mut site.last_seen);
        }
        for (camp, (known, cleared)) in b.wilds.camps.iter_mut().zip(&mut self.camps) {
            swap(known, &mut camp.known);
            swap(cleared, &mut camp.seen_cleared);
        }
        let mut before = BTreeSet::new();
        for drop in &mut b.wilds.drops {
            if drop.known {
                before.insert(drop.id);
            }
            drop.known = self.known.contains(&drop.id);
        }
        self.known = before;
    }
    pub(crate) fn observe(&mut self, game: &Battle) {
        let view = &game.red.vision;
        for (i, c) in game.wilds.camps.iter().enumerate() {
            if view.sees(c.pos) {
                self.camps[i] = (true, c.alive == 0);
            }
        }
        for (i, s) in game.sites.iter().enumerate() {
            if view.sees(s.pos) || s.controlled_by(Side::East) {
                self.sites[i] = (true, s.control.owner.map(flip));
            }
        }
        self.known
            .retain(|id| game.wilds.drops.iter().any(|d| d.id == *id));
        for d in &game.wilds.drops {
            if view.sees(d.pos) {
                self.known.insert(d.id);
            }
        }
        self.prune(game, Side::East);
    }
    pub(crate) fn prune(&mut self, game: &Battle, side: Side) {
        let view = &game.faction(side).vision;
        self.picked.retain(|&id| game.world.contains(id));
        self.inspected = self
            .inspected
            .filter(|&id| game.world.get::<Pos>(id).is_some_and(|&p| view.sees(p)));
        for group in &mut self.groups {
            group.retain(|&id| game.world.contains(id));
        }
    }
}

#[derive(Debug)]
struct Frame {
    tick: u32,
    digest: u64,
    inputs: Vec<Event>,
}
fn receive<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut v = [0; N];
    r.read_exact(&mut v)?;
    Ok(v)
}
impl Frame {
    fn write(&self, w: &mut impl Write) -> io::Result<()> {
        if self.inputs.len() > LIMIT || !self.inputs.iter().copied().all(Event::duel_input) {
            return Err(invalid("invalid duel commands"));
        }
        let mut data = Vec::with_capacity(13 + self.inputs.len() * 33);
        data.extend(self.tick.to_le_bytes());
        data.extend(self.digest.to_le_bytes());
        data.push(self.inputs.len() as u8);
        for &event in &self.inputs {
            event.write(&mut data)?;
        }
        w.write_all(&data)
    }
    fn read(r: &mut impl Read) -> io::Result<Self> {
        let tick = u32::from_le_bytes(receive(r)?);
        let digest = u64::from_le_bytes(receive(r)?);
        let [count] = receive(r)?;
        if count as usize > LIMIT {
            return Err(invalid("duel input limit"));
        }
        let mut inputs = vec![];
        for _ in 0..count {
            let event = Event::read(r)?;
            if !event.duel_input() {
                return Err(invalid("reserved command in duel"));
            }
            inputs.push(event);
        }
        Ok(Self {
            tick,
            digest,
            inputs,
        })
    }
}

pub struct Duel {
    pub game: Battle,
    pub side: Side,
    pub(crate) other: Seat,
}
impl Duel {
    pub(crate) fn new(mut game: Battle, side: Side) -> Self {
        game.multiplayer = true;
        game.bot = Bot::Passive;
        let mut other = Seat {
            pan: Side::East.position(game.pan),
            zoom: game.zoom,
            hint: "East ready · Take west keep".into(),
            ..Default::default()
        };
        other.picked = game
            .units()
            .filter(|(_, u)| u.kind == Kind::Marshal)
            .map(|(id, _)| id)
            .collect();
        other.observe(&game);
        Self { game, side, other }
    }
    pub fn view<T>(&mut self, show: impl FnOnce(&Battle) -> T) -> T {
        if self.side == Side::East {
            self.other.exchange(&mut self.game);
        }
        let value = show(&self.game);
        if self.side == Side::East {
            self.other.exchange(&mut self.game);
        }
        value
    }
    pub fn digest(&self) -> u64 {
        Self::battle_digest(&self.game)
    }
    pub(crate) fn battle_digest(b: &Battle) -> u64 {
        // Stable ordered samples, independent of the process-local entity IDs.
        let mut hash = 0xcbf29ce484222325u64;
        let mut add = |v: u64| {
            hash = (hash ^ v).wrapping_mul(0x100000001b3);
        };
        add(b.tick.into());
        add(b.wilds.seed);
        let bodies = b.bodies();
        for u in &bodies {
            add(u.kind as u64);
            add(u.pos.0.to_bits());
            add(u.pos.1.to_bits());
            if let Some(unit) = b.unit(u.id) {
                add(unit.hp as u64);
                add(unit.remaining.into());
                add(unit.cargo as u64);
                // Preserve the existing wire digest's absolute deadline.
                add(b
                    .world
                    .get::<xrack_game::gameplay::Lifetime>(u.id)
                    .map_or(0, |life| u64::from(b.tick) + u64::from(life.remaining())));
                add(unit.queue.len() as u64);
                for (kind, delay) in &unit.queue {
                    add(*kind as u64);
                    add((*delay).into());
                }
                match unit.rally {
                    Some(crate::battle::Order::Move(pos)) => {
                        add(1);
                        add(pos.0.to_bits());
                        add(pos.1.to_bits());
                    }
                    Some(crate::battle::Order::Follow(id) | crate::battle::Order::Harvest(id)) => {
                        add(2);
                        add(bodies
                            .iter()
                            .position(|target| target.id == id)
                            .map_or(u64::MAX, |n| n as u64));
                    }
                    _ => add(0),
                }
                add(unit.orders.len() as u64);
                add(unit.yaw.to_bits());
                add(unit.radius.to_bits());
            }
            if let Some(e) = b.world.get::<crate::battle::Status>(u.id) {
                add(e.stun.into());
                add(e.barrier as u64);
                add(e.rescue.into());
                for n in [
                    e.pressure,
                    e.rest,
                    e.chill,
                    e.root,
                    e.inspiration,
                    e.ward_time,
                    e.tactic_cd,
                ] {
                    add(n.into());
                }
                use crate::tactics::Buff::*;
                for k in [Haste, Brace, Volley, Siege] {
                    let active = e.buffs.get(k);
                    add(active.map_or(0, |v| u64::from(v.strength) << 32 | u64::from(v.remaining)));
                }
            }
        }
        for state in [&b.blue, &b.red] {
            add(state.gold as u64);
            add(state.stock as u64);
            add(state.realm.tier.into());
            add(state.hire_cd.into());
            add(state.realm.building.into());
            add(state.realm.house as u64);
            add(state.realm.cleared.into());
            add(state.realm.held.into());
            add(state.realm.deliveries.into());
            add(state.academy.forge as u64);
            for flag in [
                state.academy.runes,
                state.academy.engines,
                state.academy.plates,
                state.academy.wellspring,
            ] {
                add(flag.into());
            }
            for v in state.realm.campaign.progress() {
                add((*v).into())
            }
            for h in &state.heroes {
                add(h.mana.into());
                add(h.summon_cd.into());
                add(h.experience.into());
                add(h.revival.into());
                add(h.ultimate.into());
                for v in h.cooldowns.into_iter().chain(h.item_cd) {
                    add(v.into())
                }
                for v in h.ranks {
                    add(v.into())
                }
                for slot in h.bag {
                    add(slot.map_or(0, |v| 1 + v.relic as u64))
                }
            }
        }
        for site in b.sites {
            add(site.control.held.into());
            add(site.control.owner.map_or(0, |s| s as u64 + 1));
        }
        for c in &b.wilds.camps {
            add(c.alive as u64);
            add(c.windup.into());
            add(c.recharge.into());
        }
        for d in &b.wilds.drops {
            add(d.id.into());
            add(d.item.relic as u64);
            add(d.pos.0.to_bits());
            add(d.pos.1.to_bits());
        }
        hash
    }
    fn resolve(
        &mut self,
        local: Frame,
        remote: Frame,
        runner: Option<&mut dyn TurnHook>,
    ) -> io::Result<()> {
        if local.tick != self.game.tick
            || remote.tick != local.tick
            || local.digest != remote.digest
        {
            return Err(invalid("Match desynced, Simulation stopped"));
        }
        let (west, east) = if self.side == Side::West {
            (local, remote)
        } else {
            (remote, local)
        };
        for event in west.inputs {
            event.apply(&mut self.game);
        }
        if !east.inputs.is_empty() {
            self.other.exchange(&mut self.game);
            for event in east.inputs {
                event.apply(&mut self.game);
            }
            self.other.exchange(&mut self.game);
        }
        // Both seats have submitted their turn. Advance the shared world
        // once, after restoring the western coordinate system.
        if let Some(runtime) = runner {
            runtime.before_step(&mut self.game)?;
        }
        self.game.step();
        self.other.observe(&self.game);
        Ok(())
    }
    fn frame(&self, inputs: Vec<Event>) -> Frame {
        Frame {
            tick: self.game.tick,
            digest: self.digest(),
            inputs,
        }
    }
}

pub struct Socket {
    stream: TcpStream,
}
impl Socket {
    fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(12)))?;
        stream.set_write_timeout(Some(Duration::from_secs(12)))?;
        Ok(Self { stream })
    }
    pub fn host(
        addr: SocketAddr,
        seed: u64,
        arena: Arena,
        scenario: Option<Arc<Scenario>>,
        house: House,
    ) -> io::Result<(Duel, Self)> {
        let listener = TcpListener::bind(addr)?;
        eprintln!("Waiting for a second player on {}", listener.local_addr()?);
        Self::accept(listener, seed, arena, scenario, house)
    }
    fn accept(
        listener: TcpListener,
        seed: u64,
        arena: Arena,
        scenario: Option<Arc<Scenario>>,
        house: House,
    ) -> io::Result<(Duel, Self)> {
        Self::serve_stream(listener.accept()?.0, seed, arena, scenario, house)
    }
    pub(crate) fn serve_stream(
        stream: TcpStream,
        seed: u64,
        arena: Arena,
        scenario: Option<Arc<Scenario>>,
        house: House,
    ) -> io::Result<(Duel, Self)> {
        let mut socket = Self::new(stream)?;
        let s = &mut socket.stream;
        if &receive::<4>(s)? != MAGIC {
            return Err(invalid("incompatible duel version"));
        }
        let [choice] = receive(s)?;
        let other = House::from_index(f64::from(choice)).ok_or_else(|| invalid("invalid house"))?;
        s.write_all(MAGIC)?;
        s.write_all(&[house as u8, arena as u8])?;
        link::match_header(s, seed, scenario.as_deref())?;
        let mut game = Battle::from_layout(seed, arena, Bot::Passive, scenario);
        game.set_houses([house, other]);
        Ok((Duel::new(game, Side::West), socket))
    }
    pub fn join(addr: SocketAddr, house: House) -> io::Result<(Duel, Self)> {
        let mut socket = Self::new(TcpStream::connect_timeout(&addr, Duration::from_secs(8))?)?;
        let s = &mut socket.stream;
        s.write_all(MAGIC)?;
        s.write_all(&[house as u8])?;
        if &receive::<4>(s)? != MAGIC {
            return Err(invalid("incompatible duel version"));
        }
        let [choice, map] = receive(s)?;
        let other = House::from_index(f64::from(choice)).ok_or_else(|| invalid("invalid house"))?;
        let initial = link::read_header(s)?;
        let arena = match map {
            0 => Arena::Ford,
            1 => Arena::Forest,
            2 if initial.scenario.is_some() => Arena::Custom,
            _ => return Err(invalid("invalid battlefield")),
        };
        if !initial.expedition || initial.scenario.is_some() != (arena == Arena::Custom) {
            return Err(invalid("incompatible duel layout"));
        }
        let mut game =
            Battle::from_layout(initial.wilds.seed, arena, Bot::Passive, initial.scenario);
        game.set_houses([other, house]);
        Ok((Duel::new(game, Side::East), socket))
    }
    fn exchange(&mut self, local: &Frame) -> io::Result<Frame> {
        local.write(&mut self.stream)?;
        Frame::read(&mut self.stream)
    }
    #[allow(
        dead_code,
        reason = "the headless binary drives turns synchronously, desktop uses worker()"
    )]
    pub fn step(
        &mut self,
        duel: &mut Duel,
        events: Vec<Event>,
        runner: Option<&mut dyn TurnHook>,
    ) -> io::Result<()> {
        let local = duel.frame(events);
        let remote = self.exchange(&local)?;
        duel.resolve(local, remote, runner)
    }
    pub fn worker(mut self) -> io::Result<Worker> {
        let (out, inputs) = mpsc::sync_channel::<Frame>(1);
        let (results, rx) = mpsc::sync_channel(1);
        let closer = self.stream.try_clone()?;
        std::thread::Builder::new()
            .name("ironwood-lockstep".into())
            .spawn(move || {
                while let Ok(local) = inputs.recv() {
                    let response = self.exchange(&local).map(|remote| (local, remote));
                    let failed = response.is_err();
                    if results.send(response).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(Worker {
            out,
            rx,
            closer,
            pending: false,
            events: vec![],
        })
    }
}

pub struct Worker {
    out: mpsc::SyncSender<Frame>,
    rx: mpsc::Receiver<io::Result<(Frame, Frame)>>,
    closer: TcpStream,
    pending: bool,
    events: Vec<Event>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.closer.shutdown(Shutdown::Both);
    }
}
impl Worker {
    pub fn enqueue(&mut self, event: Event) -> bool {
        if !event.duel_input() || self.events.len() >= LIMIT {
            return false;
        }
        self.events.push(event);
        true
    }
    pub fn advance(
        &mut self,
        duel: &mut Duel,
        runner: Option<&mut dyn TurnHook>,
    ) -> io::Result<bool> {
        let mut changed = false;
        if self.pending {
            match self.rx.try_recv() {
                Ok(response) => {
                    let (local, remote) = response?;
                    duel.resolve(local, remote, runner)?;
                    self.pending = false;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "Disconnected",
                    ));
                }
            }
        }
        if duel.game.result.is_empty() {
            self.out
                .try_send(duel.frame(std::mem::take(&mut self.events)))
                .map_err(|_| io::Error::other("Send failed"))?;
            self.pending = true;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(k: &str) -> Event {
        Event::input(k, Pos::default(), Pos::default()).unwrap()
    }
    #[test]
    fn east_and_west_keep_independent_inspection_and_rally_state() -> io::Result<()> {
        let mut duel = Duel::new(Battle::skirmish(3, Arena::Ford, Bot::Passive), Side::East);
        let mine = Pos(-20.35, 0.);
        let west = duel.frame(vec![
            input("home"),
            Event::input("map-order", Pos::default(), mine).unwrap(),
            input("w"),
        ]);
        let at = duel.view(|b| b.screen(Side::East.position(mine)));
        let east = duel.frame(vec![Event::input("select", at, at).unwrap()]);
        duel.resolve(east, west, None)?;
        let digest = duel.digest();
        duel.view(|b| {
            assert_eq!(b.inspected_unit().unwrap().1.kind, Kind::Mine);
            assert_eq!(b.blue.gold, 185);
            assert!(b.picked.is_empty());
        });
        assert_eq!(duel.digest(), digest);
        assert!(duel.game.inspected.is_none());
        let keep = duel.game.picked[0];
        let original = duel.game.unit(keep).unwrap().rally;
        assert!(matches!(original, Some(crate::battle::Order::Harvest(_))));
        duel.game.edit(keep).unwrap().rally = None;
        assert_ne!(duel.digest(), digest);
        duel.game.edit(keep).unwrap().rally = original;
        let east = duel.frame(vec![
            input("home"),
            input("w"),
            Event::input(
                "cancel-slot",
                Pos(0., Kind::Worker as i64 as f64),
                Pos::default(),
            )
            .unwrap(),
        ]);
        let west = duel.frame(vec![]);
        duel.resolve(east, west, None)?;
        assert_eq!(duel.game.red.gold, 185);
        assert_eq!(duel.game.blue.gold, 160);
        assert_eq!(duel.game.unit(keep).unwrap().queue.len(), 1);
        Ok(())
    }

    #[test]
    fn only_matching_turns_invoke_the_host_before_the_step() -> io::Result<()> {
        #[derive(Default)]
        struct Observer(Vec<u32>);
        impl TurnHook for Observer {
            fn before_step(&mut self, battle: &mut Battle) -> io::Result<()> {
                self.0.push(battle.tick);
                Ok(())
            }
        }
        let mut duel = Duel::new(Battle::skirmish(23, Arena::Ford, Bot::Passive), Side::East);
        let mut host = Observer::default();
        let mut stale = duel.frame(vec![]);
        stale.tick += 1;
        let tick = duel.game.tick;
        assert!(
            duel.resolve(duel.frame(vec![]), stale, Some(&mut host))
                .is_err()
        );
        assert!(host.0.is_empty());
        assert_eq!(duel.game.tick, tick);
        duel.resolve(duel.frame(vec![]), duel.frame(vec![]), Some(&mut host))?;
        assert_eq!(host.0, [tick]);
        assert_eq!(duel.game.tick, tick + 1);
        duel.resolve(duel.frame(vec![]), duel.frame(vec![]), None)?;
        assert_eq!(host.0, [tick]);
        assert_eq!(duel.game.tick, tick + 2);
        Ok(())
    }

    #[test]
    fn invalid_packets_and_drift_stop_before_advancing() {
        let mut g = Duel::new(Battle::skirmish(23, Arena::Ford, Bot::Passive), Side::West);
        let local = g.frame(vec![]);
        let mut remote = g.frame(vec![]);
        remote.digest ^= 1;
        assert!(g.resolve(local, remote, None).is_err());
        assert_eq!(g.game.tick, 0);
        for k in ["i", "configure", "restart", " ", "houses", "["] {
            assert!(g.frame(vec![input(k)]).write(&mut vec![]).is_err());
        }
        let mut packet = vec![0; 13];
        packet[12] = 1;
        input("restart").write(&mut packet).unwrap();
        assert!(Frame::read(&mut packet.as_slice()).is_err());
        packet[12] = 255;
        assert!(Frame::read(&mut packet.as_slice()).is_err());
    }
    #[test]
    fn peers_control_distinct_armies_and_use_separate_selection_and_fog() -> io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let run = |mut duel: Duel, mut net: Socket| -> io::Result<_> {
            let west = duel.side == Side::West;
            for tick in 0..340 {
                let commands = match tick {
                    0 if west => vec![input("home"), input("u")],
                    0 => vec![input("home"), input("w")],
                    1 if west => vec![input("f1"), input("save1")],
                    1 => vec![input("2"), input("save1")],
                    2 => vec![
                        Event::input(
                            "map-order",
                            Pos::default(),
                            duel.side.position(Pos(-8., 0.)),
                        )
                        .unwrap(),
                    ],
                    _ => vec![],
                };
                net.step(&mut duel, commands, None)?;
                let digest = duel.digest();
                duel.view(|b| {
                    assert_eq!(b.local, duel_side(west));
                    if tick == 0 {
                        assert_eq!(b.blue.gold, if west { 90 } else { 160 });
                        assert!(!b.blue.vision.sees(flip(b.local).home()));
                    } else if tick == 1 {
                        assert_eq!(b.picked.len(), if west { 1 } else { 2 });
                        assert!(
                            b.picked
                                .iter()
                                .all(|id| b.unit(*id).unwrap().kind.friendly())
                        );
                    }
                });
                assert_eq!(digest, duel.digest());
            }
            assert_eq!(duel.game.blue.realm.tier, 2);
            assert_eq!(duel.game.red.realm.tier, 1);
            assert_eq!(
                duel.game
                    .units()
                    .filter(|(_, u)| u.kind == Kind::Forager)
                    .count(),
                3
            );
            Ok(duel.digest())
        };
        fn duel_side(west: bool) -> Side {
            if west { Side::West } else { Side::East }
        }
        let host = std::thread::spawn(move || {
            let (duel, s) = Socket::accept(listener, 31, Arena::Forest, None, House::Grove)?;
            run(duel, s)
        });
        let (duel, s) = Socket::join(addr, House::Gale)?;
        let joined = run(duel, s)?;
        assert_eq!(host.join().unwrap()?, joined);
        Ok(())
    }
}
