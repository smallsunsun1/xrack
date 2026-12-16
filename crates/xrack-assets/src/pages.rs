//! Fixed-size virtual texture pages. Asset versions are distinct so a late
//! tile cannot satisfy a new material. Hosts supply feedback in priority
//! order, then upload only the returned replacements to the physical atlas.
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, Ord, PartialOrd, Eq, PartialEq)]
pub struct Tile {
    pub asset: u64,
    pub version: u64,
    pub mip: u8,
    pub x: u32,
    pub y: u32,
}
impl Tile {
    pub fn parent(self) -> Option<Self> {
        (self.mip < 32).then(|| Self {
            mip: self.mip + 1,
            x: self.x / 2,
            y: self.y / 2,
            ..self
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub tile: Tile,
    pub slot: usize,
    pub evicted: Option<Tile>,
}
#[derive(Default, Debug)]
pub struct UploadReport {
    pub changed: Vec<Replacement>,
    pub pending: usize,
    pub bytes: usize,
}
pub struct PageTable {
    slots: Vec<Option<Tile>>,
    pages: BTreeMap<Tile, (usize, u64)>,
    bytes: usize,
    frame: u64,
}
impl PageTable {
    pub fn new(slots: usize, page_bytes: usize) -> Option<Self> {
        if !(1..=1_048_576).contains(&slots) || page_bytes == 0 {
            return None;
        }
        slots.checked_mul(page_bytes)?;
        Some(Self {
            slots: vec![None; slots],
            pages: BTreeMap::new(),
            bytes: page_bytes,
            frame: 0,
        })
    }
    pub fn resident_bytes(&self) -> usize {
        self.pages.len() * self.bytes
    }
    pub fn lookup(&self, mut tile: Tile) -> Option<(Tile, usize)> {
        loop {
            if let Some(&(slot, _)) = self.pages.get(&tile) {
                return Some((tile, slot));
            }
            tile = tile.parent()?;
        }
    }
    /// A callback returning false must leave the old slot intact. Misses
    /// never evict fallback pages still in use unless replacing that fallback.
    pub fn update(
        &mut self,
        feedback: &[Tile],
        max_bytes: usize,
        mut upload: impl FnMut(Replacement) -> bool,
    ) -> UploadReport {
        self.frame = self.frame.saturating_add(1);
        let mut seen = BTreeSet::new();
        let mut pins = BTreeMap::<usize, usize>::new();
        let mut overflow = 0;
        let mut missing = Vec::new();
        for &t in feedback {
            if !seen.insert(t) {
                continue;
            }
            if seen.len() > self.slots.len() {
                overflow += 1;
                continue;
            }
            let mut fallback = None;
            if let Some((tile, slot)) = self.lookup(t) {
                if let Some(v) = self.pages.get_mut(&tile) {
                    v.1 = self.frame;
                }
                *pins.entry(slot).or_default() += 1;
                if tile == t {
                    continue;
                }
                fallback = Some(slot);
            }
            missing.push((t, fallback));
        }
        let mut report = UploadReport {
            pending: missing.len() + overflow,
            ..Default::default()
        };
        if missing.is_empty() || max_bytes < self.bytes {
            return report;
        }
        let mut candidates = self
            .slots
            .iter()
            .enumerate()
            .filter(|(slot, _)| !pins.contains_key(slot))
            .map(|(slot, t)| (t.map(|k| self.pages[&k].1), slot))
            .collect::<Vec<_>>();
        candidates.sort_unstable_by(|a, b| b.cmp(a));
        for (t, fallback) in missing {
            if max_bytes - report.bytes < self.bytes {
                break;
            }
            let spare = candidates.pop();
            let slot = if let Some((_, slot)) = spare {
                slot
            } else if let Some(slot) = fallback.filter(|slot| pins.get(slot) == Some(&1)) {
                slot
            } else {
                continue;
            };
            let change = Replacement {
                slot,
                tile: t,
                evicted: self.slots[slot],
            };
            if !upload(change) {
                if let Some(candidate) = spare {
                    candidates.push(candidate);
                }
                continue;
            }
            if let Some(count) = fallback.and_then(|slot| pins.get_mut(&slot)) {
                *count -= 1;
            }
            if let Some(k) = change.evicted {
                self.pages.remove(&k);
            }
            self.slots[slot] = Some(t);
            self.pages.insert(t, (slot, self.frame));
            report.pending -= 1;
            report.bytes += self.bytes;
            report.changed.push(change);
        }
        report
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mip_fallback_failed_upload_and_revision() {
        let t = Tile {
            asset: 2,
            version: 1,
            mip: 0,
            x: 7,
            y: 2,
        };
        let p = t.parent().unwrap();
        let mut one = PageTable::new(1, 128).unwrap();
        one.update(&[p], 128, |_| true);
        assert_eq!(one.update(&[t], 128, |_| false).pending, 1);
        assert_eq!(one.lookup(t), Some((p, 0)));
        assert_eq!(one.update(&[t], 128, |_| true).pending, 0);
        assert_eq!(one.lookup(t), Some((t, 0)));
        let newer = Tile { version: 3, ..t };
        assert_eq!(one.update(&[newer, t], 128, |_| true).pending, 1);
        assert_eq!(one.lookup(newer), Some((newer, 0)));
        let mut pages = PageTable::new(2, 128).unwrap();
        pages.update(&[p], 128, |_| true);
        assert_eq!(pages.lookup(t), Some((p, 0)));
        assert_eq!(pages.update(&[t, t], 128, |_| false).pending, 1);
        assert_eq!(pages.update(&[t, t], 128, |_| true).bytes, 128);
        let other = Tile { version: 2, ..t };
        assert!(pages.lookup(other).is_none());
        let r = pages.update(&[other, t], 128, |_| true);
        assert_eq!(r.changed[0].evicted, Some(p));
        assert_eq!(pages.resident_bytes(), 256);
        assert_eq!(pages.update(&[p], 127, |_| true).pending, 1);
    }
}
