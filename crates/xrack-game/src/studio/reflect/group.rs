//! Atomic reflected selections and world-local history for a paused simulation.
use super::*;
use crate::studio::scene::{Live, MAX_SELECTION, Timeline};

type Saved = Vec<(Target, Receiver)>;
enum Entry {
    Components(Saved),
    Parents(Vec<(Entity, Option<Entity>)>),
}
#[derive(Default)]
pub(super) struct Journal {
    cursor: u64,
    world: Revision,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

impl Server {
    pub fn world(&self) -> u64 {
        self.world
    }
    pub fn catalog_revision(&self) -> u64 {
        self.catalog
    }
    pub fn documents(&self) -> impl Iterator<Item = (u32, &Object)> {
        self.rows.values().filter_map(|(obj, src)| match src {
            Source::Document(id, ..) => Some((*id, obj)),
            _ => None,
        })
    }
    pub fn live_nodes(&self, w: &World) -> Vec<Live> {
        self.rows
            .values()
            .filter_map(|(obj, src)| {
                let Source::Live(id) = src else { return None };
                Some(Live {
                    object: obj.clone(),
                    parent: w.parent(*id).and_then(|p| self.live.get(&p).copied()),
                })
            })
            .collect()
    }
    pub fn handle(&self, id: Entity) -> Option<u64> {
        self.live.get(&id).copied()
    }
    pub fn enable_history(&mut self) {
        self.journal = Some(Journal::default());
    }
    pub fn invalidate_history(&mut self) {
        if let Some(j) = &mut self.journal {
            if !j.undo.is_empty() || !j.redo.is_empty() {
                j.cursor += 1;
            }
            j.undo.clear();
            j.redo.clear();
        }
    }
    pub(super) fn timeline(&mut self, w: &World) -> Option<Timeline> {
        if self.journal.as_ref()?.world != w.revision() {
            self.invalidate_history();
        }
        let j = self.journal.as_ref()?;
        Some(Timeline {
            revision: j.cursor,
            undo: !j.undo.is_empty(),
            redo: !j.redo.is_empty(),
        })
    }
    fn capture<'a>(
        &self,
        w: &World,
        targets: impl Iterator<Item = &'a Target>,
    ) -> io::Result<Saved> {
        targets
            .map(|t| {
                let Source::Live(id) = self.source(t)? else {
                    return Err(invalid("Expected live target"));
                };
                Ok((
                    t.clone(),
                    self.registry
                        .receiver(w, *id, &t.component)
                        .map_err(io::Error::other)?,
                ))
            })
            .collect()
    }
    fn record(&mut self, w: &World, entry: Entry) {
        if let Some(j) = &mut self.journal {
            j.undo.push(entry);
            if j.undo.len() > 32 {
                j.undo.remove(0);
            }
            j.redo.clear();
            j.cursor += 1;
            j.world = w.revision();
        }
    }
    pub(super) fn publish_live(&mut self, w: &mut World, changes: Saved) -> io::Result<()> {
        let previous = if self.timeline(w).is_some() {
            Some(self.capture(w, changes.iter().map(|(t, _)| t))?)
        } else {
            None
        };
        let mut commands = Commands::default();
        for (_, r) in changes {
            r.stage(&mut commands);
        }
        commands.apply(w);
        if let Some(saved) = previous {
            self.record(w, Entry::Components(saved));
        }
        Ok(())
    }
    /// Edit only exposed live edges. A child of a private parent cannot
    /// silently discard that relationship through the inspector.
    pub fn relink(
        &mut self,
        w: &mut World,
        world: u64,
        catalog: u64,
        ids: &[u64],
        parent: Option<u64>,
    ) -> io::Result<bool> {
        if !self.writable
            || world != self.world
            || catalog != self.catalog
            || w.structure_changed(self.synced)
            || ids.is_empty()
            || ids.len() > MAX_SELECTION
        {
            return Err(invalid("Stale hierarchy or invalid selection"));
        }
        let resolve = |id: &u64| match self.rows.get(id) {
            Some((_, Source::Live(entity))) if w.contains(*entity) => Ok(*entity),
            _ => Err(invalid("Unknown live node")),
        };
        let parent = parent.as_ref().map(resolve).transpose()?;
        let mut before = Vec::new();
        for id in ids {
            let child = resolve(id)?;
            let old = w.parent(child);
            if old.is_some_and(|v| !self.live.contains_key(&v)) {
                return Err(invalid("Private parent link"));
            }
            before.push((child, old));
        }
        let _ = self.timeline(w);
        let cursor = w.revision();
        w.set_parents(before.iter().map(|(child, _)| (*child, parent)))
            .map_err(|e| invalid(format!("Invalid parent link: {e:?}")))?;
        if cursor == w.revision() {
            return Ok(false);
        }
        self.record(w, Entry::Parents(before));
        self.unsubscribe();
        Ok(true)
    }
    pub fn travel(
        &mut self,
        w: &mut World,
        world: u64,
        revision: u64,
        redo: bool,
    ) -> io::Result<()> {
        let j = self
            .journal
            .as_ref()
            .filter(|j| {
                self.writable
                    && world == self.world
                    && j.cursor == revision
                    && j.world == w.revision()
            })
            .ok_or_else(|| invalid("Live history expired"))?;
        let saved = if redo { j.redo.last() } else { j.undo.last() }
            .ok_or_else(|| invalid("No live edit at this cursor"))?;
        let swap = match saved {
            Entry::Components(values) => {
                Entry::Components(self.capture(w, values.iter().map(|(t, _)| t))?)
            }
            Entry::Parents(edges) => {
                let reverse = edges.iter().map(|(id, _)| (*id, w.parent(*id))).collect();
                w.set_parents(edges.iter().copied())
                    .map_err(|e| invalid(format!("Cannot restore hierarchy: {e:?}")))?;
                Entry::Parents(reverse)
            }
        };
        let j = self
            .journal
            .as_mut()
            .ok_or_else(|| invalid("History disabled"))?;
        let (from, to) = if redo {
            (&mut j.redo, &mut j.undo)
        } else {
            (&mut j.undo, &mut j.redo)
        };
        if let Some(Entry::Components(values)) = from.pop() {
            let mut commands = Commands::default();
            for (_, r) in values {
                r.restore(&mut commands);
            }
            commands.apply(w);
        }
        to.push(swap);
        j.cursor += 1;
        j.world = w.revision();
        self.unsubscribe();
        Ok(())
    }
    /// The primary page is retained separately so a change on a secondary
    /// entity cannot hide behind an already mixed display value.
    pub(super) fn combine(primary: &Inspector, others: &[Inspector]) -> io::Result<Inspector> {
        let mut out = primary.clone();
        if others.is_empty() {
            return Ok(out);
        }
        out.calls.clear();
        out.fields.retain(|f| {
            others.iter().all(|i| {
                i.fields.iter().any(|v| {
                    v.path == f.path && v.kind == f.kind && v.ty == f.ty && v.choices == f.choices
                })
            })
        });
        for f in &mut out.fields {
            f.read_only |= others
                .iter()
                .any(|s| s.fields.iter().any(|v| v.path == f.path && v.read_only));
            if others
                .iter()
                .any(|s| s.values.get(&f.path) != primary.values.get(&f.path))
            {
                out.mixed.push(f.path.clone());
            }
        }
        out.values
            .retain(|path, _| out.fields.iter().any(|f| &f.path == path));
        bounded(&out)?;
        Ok(out)
    }
    pub fn inspect_many(
        &mut self,
        w: &World,
        targets: &[Target],
        offset: u32,
    ) -> io::Result<Inspector> {
        if !(2..=MAX_SELECTION).contains(&targets.len()) {
            return Err(invalid("Invalid selection size"));
        }
        let head = &targets[0];
        let live = matches!(self.source(head)?, Source::Live(_));
        let mut seen = BTreeSet::new();
        let mut pages = Vec::new();
        for t in targets {
            if !seen.insert(t.object)
                || t.component != head.component
                || t.version != head.version
                || matches!(self.source(t)?, Source::Live(_)) != live
            {
                return Err(invalid("Duplicate target or incompatible selection"));
            }
            pages.push(self.snapshot(w, t.clone(), offset, self.serial + 1)?);
        }
        let first = pages.remove(0);
        let reply = Self::combine(&first, &pages)?;
        self.unsubscribe();
        self.serial += 1;
        self.active = Some(first);
        self.group = pages;
        Ok(reply)
    }
    pub(super) fn watched_delta(&mut self, w: &World) -> Option<Change> {
        let old = self.active.as_ref()?;
        let target = old.target.clone();
        if self.source(&target).is_err()
            || self.group.iter().any(|p| self.source(&p.target).is_err())
        {
            self.unsubscribe();
            return Some(Change::Removed { target });
        }
        if matches!(self.source(&target), Ok(Source::Document(..))) {
            return None;
        }
        let current = std::iter::once(old)
            .chain(&self.group)
            .map(|s| self.snapshot(w, s.target.clone(), s.offset, s.revision))
            .collect::<io::Result<Vec<_>>>();
        let Ok(mut current) = current else {
            self.unsubscribe();
            return Some(Change::Refresh { target });
        };
        let mut next = current.remove(0);
        if next == *old && current == self.group {
            return None;
        }
        let (Ok(before), Ok(after)) = (
            Self::combine(old, &self.group),
            Self::combine(&next, &current),
        ) else {
            self.unsubscribe();
            return Some(Change::Refresh { target });
        };
        if before.fields != after.fields || before.total != after.total {
            self.unsubscribe();
            return Some(Change::Refresh { target });
        }
        self.serial += 1;
        let base = old.revision;
        next.revision = self.serial;
        for page in &mut current {
            page.revision = self.serial;
        }
        let changed = after
            .values
            .into_iter()
            .filter(|(k, v)| before.values.get(k) != Some(v))
            .collect();
        self.group = current;
        self.active = Some(next);
        Some(Change::Values {
            target,
            base,
            revision: self.serial,
            changed,
            mixed: after.mixed,
        })
    }
}
