//! Value numbering for immutable subgraphs shared by different render features.
//! Bind versions at registration. Mutable callbacks and writes stay outside.
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ValueId(usize, usize);

struct Node {
    kernel: usize,
    descriptor: usize,
    inputs: Vec<ValueId>,
}

/// K identifies a pure operation including its parameters and sampling mode.
/// D describes the complete result, including extent, format and sample count.
/// The graph compares keys by equality, never by a truncated hash.
pub struct CommonGraph<K, D> {
    id: usize,
    kernels: BTreeMap<K, usize>,
    descriptors: BTreeMap<D, usize>,
    nodes: Vec<Node>,
}

impl<K, D> Default for CommonGraph<K, D> {
    fn default() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            kernels: BTreeMap::new(),
            descriptors: BTreeMap::new(),
            nodes: Vec::new(),
        }
    }
}
fn intern<T: Ord>(table: &mut BTreeMap<T, usize>, value: T) -> usize {
    // Keep identities at host width. Only MLIR's wire format needs u32.
    let next = table.len() + 1;
    *table.entry(value).or_insert(next)
}

pub struct CommonPlan {
    owners: Vec<Option<ValueId>>,
    order: Vec<ValueId>,
    id: usize,
    mlir: bool,
}
impl CommonPlan {
    pub fn producer(&self, id: ValueId) -> Option<ValueId> {
        if id.0 != self.id {
            return None;
        }
        self.owners.get(id.1).copied().flatten()
    }
    pub fn shared(&self, a: ValueId, b: ValueId) -> bool {
        self.producer(a)
            .is_some_and(|owner| Some(owner) == self.producer(b))
    }
    /// Live unique operations, excluding imports. Inputs precede consumers.
    pub fn order(&self) -> &[ValueId] {
        &self.order
    }
    pub fn used_mlir(&self) -> bool {
        self.mlir
    }
}

impl<K: Ord, D: Ord> CommonGraph<K, D> {
    /// Create a distinct immutable version even when two descriptors match.
    /// Use a fresh import after any mutation of the underlying resource.
    pub fn import(&mut self, descriptor: D) -> ValueId {
        let id = ValueId(self.id, self.nodes.len());
        self.nodes.push(Node {
            kernel: 0,
            descriptor: intern(&mut self.descriptors, descriptor),
            inputs: Vec::new(),
        });
        id
    }
    pub fn pure(
        &mut self,
        kernel: K,
        descriptor: D,
        inputs: &[ValueId],
    ) -> Result<ValueId, String> {
        for input in inputs {
            self.check(*input)?;
        }
        let id = ValueId(self.id, self.nodes.len());
        self.nodes.push(Node {
            kernel: intern(&mut self.kernels, kernel),
            descriptor: intern(&mut self.descriptors, descriptor),
            inputs: inputs.to_vec(),
        });
        Ok(id)
    }
    fn check(&self, id: ValueId) -> Result<(), String> {
        if id.0 != self.id || id.1 >= self.nodes.len() {
            return Err("foreign expression or missing producer".into());
        }
        Ok(())
    }
    pub fn compile(&self, outputs: &[ValueId]) -> Result<CommonPlan, String> {
        if outputs.is_empty() {
            return Err("missing common graph outputs".into());
        }
        for &id in outputs {
            self.check(id)?;
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
            match self.lower(outputs) {
                Ok(plan) => return Ok(plan),
                Err(error) => tracing::debug!(%error,"falling back to native value numbering"),
            }
        }
        self.native(outputs)
    }
    fn native(&self, outputs: &[ValueId]) -> Result<CommonPlan, String> {
        let mut live = vec![false; self.nodes.len()];
        let mut pending = outputs.to_vec();
        while let Some(id) = pending.pop() {
            if !std::mem::replace(&mut live[id.1], true) {
                pending.extend_from_slice(&self.nodes[id.1].inputs);
            }
        }
        let mut owners = vec![None; live.len()];
        let mut unique = BTreeMap::new();
        let mut order = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if !live[i] {
                continue;
            }
            let id = ValueId(self.id, i);
            let owner = if n.kernel == 0 {
                id
            } else {
                let deps = n
                    .inputs
                    .iter()
                    .map(|v| owners[v.1])
                    .collect::<Option<Vec<_>>>()
                    .ok_or("common graph input must precede its consumer")?;
                *unique.entry((n.kernel, n.descriptor, deps)).or_insert(id)
            };
            owners[i] = Some(owner);
            if n.kernel != 0 && owner == id {
                order.push(id);
            }
        }
        Ok(CommonPlan {
            owners,
            order,
            id: self.id,
            mlir: false,
        })
    }
    #[cfg(all(xrg_experiment, xrg_live))]
    fn lower(&self, outputs: &[ValueId]) -> Result<CommonPlan, String> {
        use xrg_plans::graph::{Backend, Op, RenderGraph, images::ImageDesc};
        let mut g = RenderGraph::default();
        let mut ids = Vec::new();
        let mut images = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let deps: Vec<_> = n.inputs.iter().map(|v| ids[v.1]).collect();
            ids.push(g.add(format!("expr{i}"), Op::Raster, &deps)?);
            images.push(ImageDesc {
                kernel: u32::try_from(n.kernel).map_err(|_| "too many kernel identities")?,
                storage: u32::try_from(n.descriptor)
                    .map_err(|_| "too many descriptor identities")?,
            });
        }
        for &id in outputs {
            g.output(ids[id.1])?;
        }
        let (plan, _) = g.plan_images(&images, Backend::Mlir, false)?;
        let owners = plan
            .bindings
            .iter()
            .map(|b| b.map(|v| ValueId(self.id, v.producer.index())))
            .collect();
        let order = plan
            .order
            .into_iter()
            .filter(|id| self.nodes[id.index()].kernel != 0)
            .map(|id| ValueId(self.id, id.index()))
            .collect();
        Ok(CommonPlan {
            owners,
            order,
            id: self.id,
            mlir: true,
        })
    }
}

#[test]
fn native_plan_rejects_a_read_before_its_producer() -> Result<(), String> {
    let mut graph = CommonGraph::default();
    let consumer = graph.pure("read", 1, &[])?;
    let later = graph.import(1);
    graph.nodes[consumer.1].inputs.push(later);
    assert!(graph.native(&[consumer]).is_err());
    Ok(())
}

#[test]
fn rdg_common_graph_is_versioned_ordered_and_transitive() -> Result<(), String> {
    let mut g = CommonGraph::default();
    let a = g.import(1);
    let b = g.import(1);
    let dead = g.pure("unused", 2, &[b])?;
    let x = g.pure("depth", 2, &[a])?;
    let y = g.pure("depth", 2, &[a])?;
    let z = g.pure("depth", 2, &[b])?;
    let s = g.pure("light", 3, &[x, z])?;
    let t = g.pure("light", 3, &[y, z])?;
    let u = g.pure("light", 3, &[z, y])?;
    let v = g.pure("light", 4, &[x, z])?;
    let other = CommonGraph::<&str, i32>::default().import(1);
    assert!(g.pure("foreign", 2, &[other]).is_err());
    assert!(g.compile(&[other]).is_err());
    let outputs = [s, t, u, v];
    let p = g.compile(&outputs)?;
    assert_eq!(p.owners, g.native(&outputs)?.owners);
    assert_eq!(p.producer(dead), None);
    assert!(p.shared(s, t) && p.shared(x, y));
    assert!(!p.shared(s, u) && !p.shared(s, v) && !p.shared(x, z) && !p.shared(other, other));
    assert_eq!(p.order().len(), 5);
    #[cfg(all(xrg_experiment, xrg_live))]
    if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
        assert!(p.used_mlir());
    }
    Ok(())
}
