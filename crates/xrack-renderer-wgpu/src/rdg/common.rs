//! Value numbering for immutable subgraphs shared by different render features.
//! Bind versions at registration. Mutable callbacks and writes stay outside.
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ValueId(usize, usize);

#[cfg(xrg_live)]
pub(crate) type Frozen = (Vec<u16>, Vec<u16>, Vec<u16>);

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
        for (i, node) in self.nodes.iter().enumerate() {
            if node.inputs.iter().any(|id| id.0 != self.id || id.1 >= i) {
                return Err("common graph input must precede its consumer".into());
            }
        }
        if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
            return self.declared(outputs);
        }
        // Reuse a fully matching MLIR result on every target. Registration
        // and animation of built-in effects need no new compiler session.
        if let Some(plan) = self.offline(outputs) {
            return Ok(plan);
        }
        #[cfg(xrg_live)]
        {
            self.lower(outputs)
        }
        #[cfg(not(xrg_live))]
        {
            self.declared(outputs)
        }
    }

    // Preserve distinct imports and argument order. An offline program is
    // keyed by the exact equivalence classes of the source, never a digest.
    fn key(&self, outputs: &[ValueId]) -> Option<Vec<u16>> {
        let mut key = vec![u16::try_from(self.nodes.len()).ok()?];
        for node in &self.nodes {
            key.extend([
                u16::try_from(node.kernel).ok()?,
                u16::try_from(node.descriptor).ok()?,
                u16::try_from(node.inputs.len()).ok()?,
            ]);
            for dep in &node.inputs {
                key.push(u16::try_from(dep.1).ok()?);
            }
        }
        for output in outputs {
            key.push(u16::try_from(output.1).ok()?);
        }
        Some(key)
    }

    fn offline(&self, outputs: &[ValueId]) -> Option<CommonPlan> {
        let key = self.key(outputs)?;
        let rows = super::tables::EXPRESSIONS;
        let index = rows.binary_search_by_key(&key.as_slice(), |r| r.0).ok()?;
        let (_, values, sequence) = rows[index];
        if values.len() != self.nodes.len() {
            return None;
        }
        let value = |index: u16| ValueId(self.id, usize::from(index));
        Some(CommonPlan {
            id: self.id,
            owners: values
                .iter()
                .map(|&v| v.checked_sub(1).map(value))
                .collect(),
            order: sequence.iter().copied().map(value).collect(),
            mlir: true,
        })
    }

    /// A previously unknown graph on a runtime-only target can still
    /// execute literally. No substitution or alias decision is made here.
    fn declared(&self, outputs: &[ValueId]) -> Result<CommonPlan, String> {
        let mut graph = crate::render_graph::PassGraph::default();
        for (i, node) in self.nodes.iter().enumerate() {
            graph.add(ValueId(self.id, i), &node.inputs);
        }
        let mut owners = vec![None; self.nodes.len()];
        let mut order = Vec::new();
        for id in graph.order(outputs, |_| 0)? {
            owners[id.1] = Some(id);
            if self.nodes[id.1].kernel != 0 {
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

    #[cfg(xrg_live)]
    pub(crate) fn bake(&self, outputs: &[ValueId]) -> Result<Frozen, String> {
        let key = self
            .key(outputs)
            .ok_or("expression table exceeds index capacity")?;
        let plan = self.lower(outputs)?;
        let values = plan
            .owners
            .iter()
            .map(|v| v.map_or(0, |v| (v.1 + 1) as u16))
            .collect();
        let order = plan.order.iter().map(|v| v.1 as u16).collect();
        Ok((key, values, order))
    }

    #[cfg(xrg_live)]
    fn lower(&self, outputs: &[ValueId]) -> Result<CommonPlan, String> {
        use xrg_plans::graph::{Op, RenderGraph, images::ImageDesc};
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
        let (plan, _) = g.plan_images(&images, false)?;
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
fn rdg_compiled_prefix_requires_exact_operand_and_kernel_identity() -> Result<(), String> {
    // One and two levels with the same extraction, as used by Bloom and flare.
    let mut g = CommonGraph::default();
    let hdr = g.import(0);
    let a = g.pure("extract", 1, &[hdr])?;
    let b = g.pure("extract", 1, &[hdr])?;
    let c = g.pure("reduce", 2, &[b])?;
    let catalog = g.offline(&[a, c]).ok_or("missing compiled prefix")?;
    assert!(catalog.shared(a, b));
    assert_eq!(catalog.order(), &[a, c]);
    let selected = g.compile(&[a, c])?;
    let enabled = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
    assert_eq!(selected.used_mlir(), enabled);
    assert_eq!(selected.shared(a, b), enabled);
    assert!(g.offline(&[c, a]).is_none());
    g.nodes[b.1].kernel = 3;
    assert!(g.offline(&[a, c]).is_none());
    assert!(!g.compile(&[a, c])?.shared(a, b));
    Ok(())
}

#[test]
fn rdg_common_rejects_a_read_before_its_producer() -> Result<(), String> {
    let mut graph = CommonGraph::default();
    let consumer = graph.pure("read", 1, &[])?;
    let later = graph.import(1);
    graph.nodes[consumer.1].inputs.push(later);
    assert!(graph.compile(&[consumer]).is_err());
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
    let direct = g.declared(&outputs)?;
    assert!(!direct.shared(x, y));
    assert_eq!(direct.order().len(), 7);
    assert_eq!(direct.producer(dead), None);
    assert_eq!(p.producer(dead), None);
    assert_eq!(p.shared(s, t), p.used_mlir());
    assert_eq!(p.shared(x, y), p.used_mlir());
    assert!(!p.shared(s, u) && !p.shared(s, v) && !p.shared(x, z) && !p.shared(other, other));
    assert_eq!(p.order().len(), if p.used_mlir() { 5 } else { 7 });
    #[cfg(xrg_live)]
    if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
        assert!(p.used_mlir());
    }
    Ok(())
}

#[cfg(all(test, xrg_live))]
#[test]
fn rdg_builtin_catalog_matches_the_compiler() -> Result<(), String> {
    let mut actual = crate::scene3d::builtin_expressions()?;
    actual.sort();
    actual.dedup();
    let baked = super::tables::EXPRESSIONS;
    assert_eq!(baked.len(), actual.len());
    for ((key, owners, order), &row) in actual.iter().zip(baked) {
        assert_eq!((key.as_slice(), owners.as_slice(), order.as_slice()), row);
    }
    Ok(())
}
