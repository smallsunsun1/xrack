//! Check an XRG certificate without choosing an order, an alias or a slot.
//! A longer valid lifetime and an equivalent independent reordering are legal.
use super::{
    Id, RenderGraph,
    images::{FUSION_BATCH, ImageDesc, ImagePlan},
};

impl ImagePlan {
    /// The device pool grows in first-use order. Preserve the compiler's
    /// alias classes and give each verified slot its dense pool index once.
    pub(super) fn number_for_binding(&mut self) {
        let mut remap = vec![None; self.slots];
        let mut next = 0;
        for id in &self.order {
            if let Some(slot) = self.bindings[id.index()].and_then(|b| b.slot)
                && remap[slot].is_none()
            {
                remap[slot] = Some(next);
                next += 1;
            }
        }
        for binding in self.bindings.iter_mut().flatten() {
            if let Some(slot) = binding.slot {
                binding.slot = remap[slot];
            }
        }
    }
}

impl RenderGraph {
    pub(super) fn verify_images(
        &self,
        descs: &[ImageDesc],
        fusible: &[bool],
        values: &[Option<Id>],
        plan: &ImagePlan,
    ) -> Result<(), String> {
        let n = self.nodes.len();
        if [
            descs.len(),
            fusible.len(),
            values.len(),
            plan.bindings.len(),
            plan.previous.len(),
        ]
        .iter()
        .any(|&len| len != n)
            || plan.tasks != plan.order.len()
            || plan.tasks > n
            || plan.slots > plan.tasks
        {
            return Err("invalid XRG image record count".into());
        }
        let mut uses = vec![0usize; n];
        let mut barrier = vec![0usize; n];
        let mut epoch = 0;
        for (i, node) in self.nodes.iter().enumerate() {
            let Some(root) = values[i] else {
                if descs[i].storage == 0 || plan.bindings[i].is_some() || plan.previous[i].is_some()
                {
                    return Err("dropped external write or spurious dead binding".into());
                }
                continue;
            };
            let owner = root.index();
            if owner > i || values[owner] != Some(root) {
                return Err("unknown canonical image".into());
            }
            for input in &node.inputs {
                let Some(arg) = values[input.index()] else {
                    return Err("unresolved canonical input".into());
                };
                if i == owner {
                    uses[arg.index()] += 1;
                }
            }
            if owner != i {
                let same_inputs = self.nodes[owner]
                    .inputs
                    .iter()
                    .map(|x| values[x.index()])
                    .eq(node.inputs.iter().map(|x| values[x.index()]));
                if descs[i].storage == 0
                    || descs[i].kernel == 0
                    || descs[i] != descs[owner]
                    || fusible[i] != fusible[owner]
                    || !same_inputs
                    || plan.bindings[i] != plan.bindings[owner]
                    || plan.previous[i].is_some()
                {
                    return Err("unproven image alias".into());
                }
                continue;
            }
            barrier[i] = epoch;
            if !fusible[i] || descs[i].storage == 0 || descs[i].kernel == 0 {
                epoch += 1;
            }
            if let Some(binding) = plan.bindings[i]
                && binding.producer != root
            {
                return Err("incorrect canonical binding".into());
            }
        }
        for &id in &self.outputs {
            let i = id.index();
            let owner = values[i].ok_or("missing image export")?;
            uses[owner.index()] += 1;
            if plan.bindings[i].is_none_or(|b| b.last_read != n) {
                return Err("exported image is not pinned".into());
            }
        }
        let mut covered = vec![false; n];
        let mut slots = vec![None; plan.slots];
        let mut fence = 0;
        let mut high = 0;
        for (rank, &id) in plan.order.iter().enumerate() {
            let i = id.index();
            if i >= n || values[i] != Some(id) || i < fence {
                return Err("illegal image order".into());
            }
            let binding = plan.bindings[i].ok_or("missing physical producer")?;
            if binding.last_read < rank || binding.last_read > n {
                return Err("invalid image lifetime".into());
            }
            let class = descs[i].storage;
            if class == 0 || descs[i].kernel == 0 {
                if i < high {
                    return Err("reordered opaque image".into());
                }
                fence = i + 1;
            }
            high = high.max(i);
            match (binding.slot, class) {
                (None, 0) => {}
                (None, _) | (Some(_), 0) => return Err("image ownership mismatch".into()),
                (Some(slot), _) => {
                    let state = slots.get_mut(slot).ok_or("invalid image slot")?;
                    if state.is_some_and(|(storage, end)| storage != class || end >= rank) {
                        return Err("overlapping or incompatible image slots".into());
                    }
                    *state = Some((class, binding.last_read));
                }
            }
            let mut head = i;
            let mut count = 1;
            if std::mem::replace(&mut covered[i], true) {
                return Err("duplicate image execution".into());
            }
            while let Some(prev) = plan.previous[head] {
                let j = prev.index();
                let [arg] = self.nodes[head].inputs.as_slice() else {
                    return Err("multi-input stage cannot be inlined".into());
                };
                if j >= head
                    || values[arg.index()] != Some(prev)
                    || values[j] != Some(prev)
                    || covered[j]
                    || plan.bindings[j].is_some()
                    || uses[j] != 1
                    || self.nodes[j].inputs.len() > 1
                    || count >= FUSION_BATCH
                    || !fusible[head]
                    || !fusible[j]
                    || barrier[j] != barrier[head]
                    || descs[j].storage != class
                    || class == 0
                    || descs[j].kernel == 0
                    || descs[head].kernel == 0
                {
                    return Err("unsafe fused image edge".into());
                }
                covered[j] = true;
                head = j;
                count += 1;
            }
            for &input in &self.nodes[head].inputs {
                let producer = plan.bindings[input.index()].ok_or("missing input binding")?;
                if !covered[producer.producer.index()] || producer.last_read < rank {
                    return Err("read before production or after retirement".into());
                }
            }
        }
        if slots.contains(&None)
            || values
                .iter()
                .enumerate()
                .any(|(i, v)| v.is_some_and(|id| id.index() == i) && !covered[i])
        {
            return Err("incomplete image plan".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Op, images::Binding};

    #[test]
    fn equivalent_orders_and_alternate_slot_numbers_are_legal() -> Result<(), String> {
        let mut g = RenderGraph::default();
        let a = g.add("left", Op::Raster, &[])?;
        let b = g.add("right", Op::Raster, &[])?;
        let out = g.add("blend", Op::Raster, &[a, b])?;
        g.output(out)?;
        let mut descs = [ImageDesc {
            kernel: 7,
            storage: 1,
        }; 3];
        descs[1].kernel = 8;
        let binding = |producer, last_read, slot| {
            Some(Binding {
                producer,
                last_read,
                slot: Some(slot),
            })
        };
        let valid = ImagePlan {
            order: vec![b, a, out],
            slots: 3,
            tasks: 3,
            previous: vec![None; 3],
            bindings: vec![binding(a, 2, 2), binding(b, 2, 1), binding(out, 3, 0)],
        };
        let check =
            |p: &ImagePlan| g.verify_images(&descs, &[true; 3], &[Some(a), Some(b), Some(out)], p);
        check(&valid)?;
        let mut alt = valid.clone();
        alt.order.swap(0, 1);
        check(&alt)?;
        alt.number_for_binding();
        check(&alt)?;
        assert_eq!(
            alt.bindings
                .iter()
                .flatten()
                .filter_map(|b| b.slot)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        for order in [vec![a, a, out], vec![a, out, b], vec![Id(5), b, out]] {
            let mut bad = valid.clone();
            bad.order = order;
            assert!(check(&bad).is_err());
        }
        for (i, replace) in [
            (0, binding(a, 1, 2)),
            (0, binding(a, 2, 1)),
            (1, binding(b, 2, 0)),
            (1, binding(b, 2, 3)),
            (2, binding(out, 2, 0)),
            (0, None),
        ] {
            let mut bad = valid.clone();
            bad.bindings[i] = replace;
            assert!(check(&bad).is_err());
        }
        assert!(
            g.verify_images(&descs, &[true; 3], &[Some(a), Some(a), Some(out)], &valid)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn aliases_require_equal_operands_and_fusion_must_preserve_every_read() -> Result<(), String> {
        let mut g = RenderGraph::default();
        let a = g.add("a", Op::Raster, &[])?;
        let b = g.add("b", Op::Raster, &[])?;
        let c = g.add("c", Op::Raster, &[b])?;
        g.output(c)?;
        let mut descs = [ImageDesc {
            kernel: 1,
            storage: 1,
        }; 3];
        let owners = [Some(a), Some(a), Some(c)];
        let plan = ImagePlan {
            order: vec![c],
            slots: 1,
            tasks: 1,
            previous: vec![None, None, Some(a)],
            bindings: vec![
                None,
                None,
                Some(Binding {
                    producer: c,
                    last_read: 3,
                    slot: Some(0),
                }),
            ],
        };
        g.verify_images(&descs, &[true; 3], &owners, &plan)?;
        for flags in [
            [false, false, true],
            [true, false, true],
            [true, true, false],
        ] {
            assert!(g.verify_images(&descs, &flags, &owners, &plan).is_err());
        }
        descs[1].kernel = 2;
        assert!(g.verify_images(&descs, &[true; 3], &owners, &plan).is_err());
        descs[1].kernel = 1;
        descs[2].storage = 2;
        assert!(g.verify_images(&descs, &[true; 3], &owners, &plan).is_err());
        descs[2].storage = 1;
        g.output(a)?;
        assert!(g.verify_images(&descs, &[true; 3], &owners, &plan).is_err());
        Ok(())
    }
}
