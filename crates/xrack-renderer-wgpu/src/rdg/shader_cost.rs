//! Pre-driver estimates for ranking interchangeable fragment programs. These
//! are static Naga expression counts and SSA payloads, not observed registers,
//! bandwidth or loop trip counts. GPU measurements can overturn the seed.
use super::{CommonPlan, ValueId};
use std::collections::{BTreeMap, BTreeSet};
use wgpu::naga as n;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FusionCost {
    pub expressions: u32,
    pub texture_sites: u32,
    pub saved_expressions: u32,
    pub saved_texture_sites: u32,
    pub peak_value_words: u32,
    pub targets: u32,
}

impl FusionCost {
    /// Device-independent pressure heuristic. A wide value frontier must
    /// save proportionally more work to beat a smaller set of shaders.
    pub fn prefer_fused(self, frontier_budget: u32) -> bool {
        let spill = self.peak_value_words.saturating_sub(frontier_budget);
        let saved =
            u64::from(self.saved_expressions) + u64::from(self.saved_texture_sites) * 16 + 64;
        // A long shader with a narrow live frontier and shared samples
        // should not pay the same code-size penalty as a saturated one.
        // Discount at most half of this term. Keep the full spill cost.
        let excess = u64::from(self.expressions.saturating_sub(1024)) / 8;
        let relief = if self.saved_texture_sites > 0 && frontier_budget > 0 {
            excess * u64::from(frontier_budget.saturating_sub(self.peak_value_words))
                / (2 * u64::from(frontier_budget))
        } else {
            0
        };
        let pressure = u64::from(spill).pow(2).saturating_add(excess - relief);
        saved >= pressure
    }
    pub fn budget_for(device: &wgpu::Device) -> u32 {
        let info = device.adapter_info();
        match info.device_type {
            wgpu::DeviceType::Cpu => 32,
            _ if info.transient_saves_memory == Some(true) => 48,
            wgpu::DeviceType::DiscreteGpu => 96,
            _ => 64,
        }
    }
    pub(crate) fn report(self, name: &str, before: usize, after: usize, mlir: bool) {
        super::event(|| {
            serde_json::json!({"type":"fusion","name":name,"before":before,"after":after,
            "mlir":mlir,"expressions":self.expressions,"texture_sites":self.texture_sites,
            "saved_expressions":self.saved_expressions,"saved_texture_sites":self.saved_texture_sites,
            "peak_value_words":self.peak_value_words,"targets":self.targets})
        });
    }
}

#[derive(Clone, Copy, Default)]
struct Work {
    expressions: u32,
    samples: u32,
}
impl Work {
    fn add(&mut self, other: Self) {
        self.expressions = self.expressions.saturating_add(other.expressions);
        self.samples = self.samples.saturating_add(other.samples);
    }
}

pub(super) fn measure(
    module: &n::Module,
    plan: &CommonPlan,
    calls: &BTreeMap<ValueId, (String, Vec<ValueId>)>,
    predicates: &BTreeSet<ValueId>,
    terminals: &[(ValueId, ValueId)],
    targets: usize,
) -> Result<FusionCost, String> {
    let mut layout = n::proc::Layouter::default();
    layout.update(module.to_ctx()).map_err(|e| e.to_string())?;
    // Naga validates a topological order of nonrecursive function handles.
    let mut work = Vec::new();
    let mut names = BTreeMap::new();
    for (id, f) in module.functions.iter() {
        let mut w = Work {
            expressions: u32::try_from(f.expressions.len()).unwrap_or(u32::MAX),
            samples: 0,
        };
        for (_, e) in f.expressions.iter() {
            match e {
                n::Expression::ImageLoad { .. } | n::Expression::ImageSample { .. } => {
                    w.samples = w.samples.saturating_add(1)
                }
                n::Expression::CallResult(callee) => w.add(
                    *work
                        .get(callee.index())
                        .ok_or("invalid shader call order")?,
                ),
                _ => {}
            }
        }
        if let (Some(name), Some(result)) = (&f.name, &f.result) {
            names.insert(
                name.as_str(),
                (id.index(), layout[result.ty].size.div_ceil(4)),
            );
        }
        work.push(w);
    }
    let mut raw = Work::default();
    let mut folded = Work::default();
    let mut words = BTreeMap::new();
    for (&id, (name, _)) in calls {
        let Some(owner) = plan.producer(id) else {
            continue;
        };
        let &(i, width) = names
            .get(name.as_str())
            .ok_or("missing shader return type")?;
        raw.add(work[i]);
        if owner == id {
            folded.add(work[i]);
            words.insert(id, width);
        }
    }
    let mut order = plan.order().to_vec();
    let mut ends = BTreeMap::new();
    for &(g, out) in terminals {
        ends.insert(
            plan.producer(out).ok_or("missing terminal")?,
            plan.producer(g).ok_or("missing guard")?,
        );
    }
    // Match code emission order. Keep guards alive through their branches,
    // and all terminal outputs through construction of the result struct.
    order.sort_by_key(|id| {
        if ends.contains_key(id) {
            2
        } else if predicates.contains(id) {
            0
        } else {
            1
        }
    });
    let mut last = BTreeMap::new();
    for (t, &id) in order.iter().enumerate() {
        for &operand in &calls[&id].1 {
            let parent = plan.producer(operand).ok_or("missing fusion operand")?;
            last.insert(parent, t);
        }
        if let Some(&guard) = ends.get(&id) {
            last.insert(guard, t);
            last.insert(id, order.len());
        }
    }
    let mut releases = vec![0u64; order.len() + 1];
    let (mut current, mut peak) = (0u64, 0u64);
    for (t, &id) in order.iter().enumerate() {
        let w = u64::from(words[&id]);
        current += w;
        peak = peak.max(current);
        let end = last.get(&id).copied().unwrap_or(t);
        releases[end] += w;
        current = current
            .checked_sub(releases[t])
            .ok_or("invalid fusion lifetime")?;
    }
    Ok(FusionCost {
        expressions: folded.expressions,
        texture_sites: folded.samples,
        saved_expressions: raw.expressions.saturating_sub(folded.expressions),
        saved_texture_sites: raw.samples.saturating_sub(folded.samples),
        peak_value_words: u32::try_from(peak).unwrap_or(u32::MAX),
        targets: targets as u32,
    })
}

#[test]
fn rdg_shader_seed_keeps_narrow_shared_traces_and_rejects_pressure() {
    let cost = FusionCost {
        expressions: 3043,
        texture_sites: 13,
        saved_expressions: 149,
        saved_texture_sites: 2,
        peak_value_words: 24,
        targets: 4,
    };
    assert!(cost.prefer_fused(96));
    assert!(!cost.prefer_fused(16));
    assert!(
        !FusionCost {
            peak_value_words: 96,
            ..cost
        }
        .prefer_fused(96)
    );
    assert!(
        !FusionCost {
            saved_texture_sites: 0,
            ..cost
        }
        .prefer_fused(96)
    );
    assert!(
        !FusionCost {
            peak_value_words: u32::MAX,
            expressions: u32::MAX,
            ..cost
        }
        .prefer_fused(0)
    );
}

#[test]
fn rdg_shader_pressure_counts_only_live_shared_sites() -> Result<(), String> {
    let source = r#"
        @group(0) @binding(0) var image:texture_2d<f32>;
        fn valid()->bool{return true;}
        fn load(p:vec4f)->vec4f{return textureLoad(image,vec2i(p.xy),0);}
        fn red(v:vec4f)->vec4f{return vec4f(v.x);}
        fn blue(v:vec4f)->vec4f{return vec4f(v.z);}
    "#;
    let mut g = super::FragmentGraph::default();
    let active = g.call("valid", &[])?;
    for f in ["red", "blue"] {
        let x = g.call("load", &[g.position()])?;
        let y = g.call(f, &[x])?;
        g.output(active, y)?;
    }
    let _unused = g.call("unknown", &[])?;
    let cost = g.compile(source, "pair", 2)?.cost;
    assert_eq!((cost.texture_sites, cost.saved_texture_sites), (1, 1));
    assert!(cost.peak_value_words >= 8 && cost.prefer_fused(32));
    assert!(
        !FusionCost {
            peak_value_words: 200,
            ..cost
        }
        .prefer_fused(16)
    );
    Ok(())
}
