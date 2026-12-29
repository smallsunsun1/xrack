//! Project typed engine and XRG task IDs into the common scheduling IR.
//! A token records a control dependency, never a fictitious texture.
use super::*;
use std::fmt::Debug;

pub(crate) struct Region<K> {
    edges: BTreeMap<K, Vec<K>>,
}
impl<K> Default for Region<K> {
    fn default() -> Self {
        Self {
            edges: BTreeMap::new(),
        }
    }
}
impl<K: Copy + Ord + Debug> Region<K> {
    pub fn add(&mut self, k: K, inputs: &[K]) {
        self.edges.insert(k, inputs.to_vec());
    }
    pub fn compile(&self, root: K, phase: impl Fn(K) -> bool) -> Result<(Vec<K>, Plan), String> {
        let mut topo = crate::render_graph::PassGraph::default();
        for (&k, inputs) in &self.edges {
            topo.add(k, inputs);
        }
        let order = topo.order(&[root], |k| u8::from(phase(k)))?;
        self.lower(&order, root, |k| format!("{k:?}"), phase)
    }
    pub fn lower(
        &self,
        order: &[K],
        root: K,
        label: impl Fn(K) -> String,
        phase: impl Fn(K) -> bool,
    ) -> Result<(Vec<K>, Plan), String> {
        let mut graph = FrameGraph::default();
        let mut ids = BTreeMap::new();
        for &k in order {
            let mut inputs = Vec::new();
            for &dep in self.edges.get(&k).ok_or("unknown region pass")? {
                if phase(dep) && !phase(k) {
                    return Err("backwards phase edge".into());
                }
                let id: Resource = *ids.get(&dep).ok_or("region dependency not ready")?;
                inputs.push(id.all(Access::Read));
            }
            let name = label(k);
            let out = graph.resource(&name, Kind::Token, false);
            if ids.insert(k, out).is_some() {
                return Err("duplicate region pass".into());
            }
            inputs.push(out.all(Access::Write));
            graph.pass(
                name,
                if phase(k) {
                    Pipe::Graphics
                } else {
                    Pipe::Compute
                },
                inputs,
                false,
            );
        }
        graph.export(*ids.get(&root).ok_or("missing region output")?)?;
        let plan = graph.compile(false)?;
        if plan.passes.len() != order.len() {
            return Err("inconsistent region liveness".into());
        }
        Ok((plan.passes.iter().map(|p| order[p.index]).collect(), plan))
    }
}
#[test]
fn rdg_region_rejects_invalid_compiler_output() {
    let mut r = Region::default();
    r.add(0, &[]);
    r.add(1, &[0]);
    r.add(2, &[]);
    assert!(r.lower(&[1, 0], 1, |i| format!("{i}"), |_| false).is_err());
    assert!(
        r.lower(&[0, 2, 1], 1, |i| format!("{i}"), |_| false)
            .is_err()
    );
    let (order, plan) = r.compile(1, |i| i == 1).unwrap();
    assert_eq!(order, [0, 1]);
    assert_eq!(plan.passes[1].dependencies, [0]);
}
