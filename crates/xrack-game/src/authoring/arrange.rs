//! Batch placement works in integer map coordinates. Parent and descendant
//! selections share one root and one delta. All edits are validated together.
use super::{WorldMap, absolute, invalid};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementEdit {
    AlignX,
    AlignZ,
    DistributeX,
    DistributeZ,
    /// Rotate the selection's layout in the X/Z plane about the active root.
    QuarterTurn {
        clockwise: bool,
    },
    ScaleSpacing(u32),
    Snap(u32),
    Translate([i64; 2]),
    ParentToActive,
    Unparent,
}

impl WorldMap {
    fn selected_roots(&self, selected: &[u32]) -> io::Result<BTreeMap<u32, u32>> {
        let ids: BTreeSet<_> = selected.iter().copied().collect();
        if ids.is_empty() {
            return Err(invalid("empty selection"));
        }
        let mut owner = BTreeMap::new();
        for (key, _) in self.hierarchy() {
            if let Some(root) = self
                .scene
                .parent_id(key)
                .and_then(|p| owner.get(&p).copied())
            {
                owner.insert(key, root);
            } else if ids.contains(&key) {
                owner.insert(key, key);
            }
        }
        if ids.iter().any(|id| !owner.contains_key(id)) {
            return Err(invalid("unknown selection"));
        }
        Ok(owner)
    }

    pub fn arrange(&mut self, selected: &[u32], active: u32, op: PlacementEdit) -> io::Result<()> {
        use PlacementEdit::*;
        self.validate()?;
        let owner = self.selected_roots(selected)?;
        if !selected.contains(&active) {
            return Err(invalid("active object is outside selection"));
        }
        let primary = owner[&active];
        let roots: BTreeMap<_, _> = self
            .objects
            .iter()
            .filter(|p| owner.get(&p.id) == Some(&p.id))
            .map(|p| (p.id, p.at.map(i64::from)))
            .collect();
        let pivot = roots[&primary];
        let mut next = self.clone();
        if matches!(op, ParentToActive | Unparent) {
            if op == ParentToActive && (roots.len() < 2 || primary != active) {
                return Err(invalid("select an independent active parent"));
            }
            for &id in roots.keys() {
                if op == Unparent {
                    next.scene.parents.remove(&id);
                } else if id != primary {
                    next.scene.parents.insert(id, primary);
                }
            }
        } else {
            let mut delta = BTreeMap::new();
            match op {
                DistributeX | DistributeZ => {
                    let axis = usize::from(op == DistributeZ);
                    let mut order = roots
                        .iter()
                        .map(|(&id, at)| (at[axis], id))
                        .collect::<Vec<_>>();
                    if order.len() < 3 {
                        return Err(invalid("distribution needs three independent roots"));
                    }
                    order.sort_unstable();
                    let gaps = order.len() as i64 - 1;
                    let first = order[0].0;
                    let width = order[order.len() - 1].0 - first;
                    for (i, (p, id)) in order.into_iter().enumerate() {
                        let mut d = [0, 0];
                        d[axis] = first + (width * i as i64 + gaps / 2) / gaps - p;
                        delta.insert(id, d);
                    }
                }
                _ => {
                    for (&id, &[x, z]) in &roots {
                        let [dx, dz] = [x - pivot[0], z - pivot[1]];
                        let d = match op {
                            AlignX => [-dx, 0],
                            AlignZ => [0, -dz],
                            QuarterTurn { clockwise: true } => [-dz - dx, dx - dz],
                            QuarterTurn { clockwise: false } => [dz - dx, -dx - dz],
                            ScaleSpacing(k @ 1..=1000) => {
                                [dx, dz].map(|n| (n * i64::from(k) + n.signum() * 50) / 100 - n)
                            }
                            Snap(step) if step > 0 => [x, z].map(|n| {
                                let unit = i64::from(step);
                                ((n + unit / 2) / unit) * unit - n
                            }),
                            Translate(d) => d,
                            _ => return Err(invalid("invalid placement operation")),
                        };
                        delta.insert(id, d);
                    }
                }
            }
            for p in &mut next.objects {
                if let Some(root) = owner.get(&p.id) {
                    p.at = absolute(p.at, delta[root])?;
                }
            }
            for group in &mut next.scene.instances {
                let shift = |id: &u32| owner.get(id).map(|key| delta[key]);
                if let Some(d) = group.members.first().and_then(shift)
                    && group.members.iter().all(|id| shift(id) == Some(d))
                {
                    group.origin = absolute(group.origin, d)?;
                }
            }
        }
        next.validate()?;
        *self = next;
        Ok(())
    }
}
