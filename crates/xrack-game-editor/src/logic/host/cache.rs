//! Thread-local cache of immutable interpreter programs for property-free
//! ActorLogic. Runtime instances, reflected endpoints and debug hooks always
//! belong to a session. A changed source cannot hit a previous revision.
use super::{Binding, Program, Projection, Registry, WorldMap};
use std::{cell::RefCell, collections::BTreeMap, io, rc::Rc, time::Instant};

const MAX_PROGRAMS: usize = 256;
const SOURCE_BYTES: usize = 2 << 20;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ScriptCacheStats {
    pub hits: u64,
    pub compilations: u64,
    pub evictions: u64,
    pub entries: usize,
    /// Source bytes only, not a heap or native-code size estimate.
    pub source_bytes: usize,
    pub compile_ns: u64,
}
pub(super) struct Compiled {
    pub doc: Projection,
    pub program: Program,
}
#[derive(Default)]
struct Cache {
    // Full source identity includes declarations and the signal contract.
    entries: BTreeMap<Rc<str>, (u64, Rc<Compiled>)>,
    stamp: u64,
    stats: ScriptCacheStats,
}
thread_local! {
    static PROGRAMS:RefCell<Cache>=RefCell::new(Cache::default());
}
pub fn script_cache_stats() -> ScriptCacheStats {
    PROGRAMS.with_borrow(|c| c.stats)
}
/// Drop this host thread's cache without disturbing running games.
pub fn clear_script_cache() {
    PROGRAMS.with_borrow_mut(|c| *c = Cache::default());
}
pub(super) fn program(source: &str) -> io::Result<Rc<Compiled>> {
    if let Some(entry) = PROGRAMS.with_borrow_mut(|c| {
        c.stamp = c.stamp.saturating_add(1);
        let (touch, value) = c.entries.get_mut(source)?;
        *touch = c.stamp;
        c.stats.hits = c.stats.hits.saturating_add(1);
        Some(value.clone())
    }) {
        return Ok(entry);
    }
    let started = Instant::now();
    let doc = Projection::parse(source)?;
    let program = Binding::compile(&doc, None)?;
    let entry = Rc::new(Compiled { doc, program });
    let elapsed = started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
    PROGRAMS.with_borrow_mut(|c| {
        c.stats.compilations = c.stats.compilations.saturating_add(1);
        c.stats.compile_ns = c.stats.compile_ns.saturating_add(elapsed);
        if source.len() > SOURCE_BYTES {
            return;
        }
        while c.entries.len() >= MAX_PROGRAMS || c.stats.source_bytes + source.len() > SOURCE_BYTES
        {
            let Some(key) = c
                .entries
                .iter()
                .min_by_key(|(_, (n, _))| n)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            c.entries.remove(&key);
            c.stats.source_bytes -= key.len();
            c.stats.evictions = c.stats.evictions.saturating_add(1);
        }
        c.stats.source_bytes += source.len();
        c.entries.insert(Rc::from(source), (c.stamp, entry.clone()));
        c.stats.entries = c.entries.len();
    });
    Ok(entry)
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ScriptPreparation {
    pub actors: usize,
    pub sources: usize,
    pub compiled: u64,
    pub reused: u64,
    pub compile_ns: u64,
}
/// Prepare each distinct actor source once, re-resolving native signatures
/// and checking target placements against the caller's registry every time.
pub fn prepare_scripts(map: &WorldMap, registry: &Registry) -> io::Result<ScriptPreparation> {
    Ok(super::Actors::load(map, registry)?.preparation)
}
