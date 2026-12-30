//! Project the same Rust declarations used by Work::compile onto XRG.
//! There are no native handles or draw callbacks in this representation.
use super::{LightProgram, Plan, Work, WorldPass, WorldPass::*};
use std::{collections::BTreeMap, time::Instant};
use xrg_plans::graph::{Id, Op, RenderGraph};

#[derive(Default)]
struct Builder {
    graph: RenderGraph,
    region: crate::rdg::Region<Id>,
    output: Option<Id>,
    keys: Vec<WorldPass>,
    current: BTreeMap<WorldPass, Id>,
}
impl Builder {
    fn add(&mut self, pass: WorldPass, inputs: &[Id]) -> Result<Id, String> {
        let op = match pass {
            ProbeGrid(i) => Op::Grid(i),
            Inject => Op::Inject,
            Bounce(i) => Op::Bounce(i),
            Accumulate => Op::Accumulate,
            _ if pass.raster() => Op::Raster,
            _ => Op::Task,
        };
        let id = self.graph.add(format!("{pass:?}"), op, inputs)?;
        self.region.add(id, inputs);
        self.keys.push(pass);
        self.current.insert(pass, id);
        Ok(id)
    }
    fn producers(&self, deps: &[WorldPass]) -> Result<Vec<Id>, String> {
        deps.iter()
            .map(|p| {
                self.current
                    .get(p)
                    .copied()
                    .ok_or_else(|| format!("undeclared producer {p:?}"))
            })
            .collect()
    }
    fn build(work: Work) -> Result<Self, String> {
        let mut g = Self::default();
        let mut declarations = Vec::new();
        let output = work.describe(|name, deps| declarations.push((name, deps.to_vec())));
        let mut region = Vec::new();
        for (pass, inputs) in declarations {
            match pass {
                Inject | Bounce(_) | Accumulate => {
                    region.push((pass, inputs));
                    if pass != Accumulate {
                        continue;
                    }
                    // Expand the declared region before compilation. Each
                    // level uses its own node IDs, even for the same kernel.
                    let mut deps = g.producers(&region[0].1)?;
                    for i in 0..4 {
                        if work.levels & (1 << i) == 0 {
                            continue;
                        }
                        let grid = g.add(ProbeGrid(i), &deps)?;
                        for (stage, reads) in &region {
                            if *stage == Inject {
                                g.add(*stage, &[grid])?;
                            } else {
                                g.add(*stage, &g.producers(reads)?)?;
                            }
                        }
                        deps = g.producers(&[Accumulate])?;
                    }
                    region.clear();
                }
                _ => {
                    g.add(pass, &g.producers(&inputs)?)?;
                }
            }
        }
        let root = g.producers(&[output])?[0];
        g.graph.output(root)?;
        g.output = Some(root);
        Ok(g)
    }
}

pub(super) fn compile(work: Work) -> Result<Plan, String> {
    let start = Instant::now();
    let builder = Builder::build(work)?;
    let build_ns = start.elapsed().as_nanos();
    let dump = std::env::var_os("XRACK_XRG_DUMP").is_some();
    let (mut compiled, stats) = builder.graph.compile(dump)?;
    let (schedule, region) = builder.region.lower(
        &compiled.order,
        builder.output.ok_or("missing world root")?,
        |id| format!("{:?}", builder.keys[id.index()]),
        |id| builder.keys[id.index()].raster(),
    )?;
    let mut commands = schedule
        .iter()
        .map(|id| builder.keys[id.index()])
        .collect::<Vec<_>>();
    let raster = commands.split_off(commands.partition_point(|p| !p.raster()));
    let xrg = (!compiled.commands.is_empty()).then(|| LightProgram {
        commands: std::mem::take(&mut compiled.commands),
        slots: Some(compiled.slots),
    });
    if std::env::var_os("XRACK_XRG_TRACE").is_some() {
        eprintln!(
            "xrg-compile,Mlir,{},{},{build_ns},{},{},{},{},{},{},{}",
            builder.graph.count(),
            compiled.order.len(),
            stats.setup_ns,
            stats.build_ops_ns,
            stats.verify_ns,
            stats.optimize_ns,
            stats.export_ns,
            stats.decode_ns,
            stats.total_ns
        );
    }
    if dump {
        eprintln!("{}// Result {:?} {:?}", stats.dump, commands, raster);
    }
    Ok(Plan {
        region: region.into(),
        commands,
        raster,
        xrg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_preserves_declared_dependencies_and_offline_lighting() {
        for bits in 0..2048u32 {
            let mask = (bits % 16) as u8;
            let work = Work {
                levels: mask,
                bounces: if mask == 0 { 0 } else { 1 + bits % 12 },
                light_grid: bits & 4 != 0,
                classify: bits & 16 != 0,
                pose: bits & 48 != 0,
                rig: bits & 64 != 0,
                meshlets: bits & 128 != 0,
                hiz: bits & 256 != 0,
                voxels: bits & 512 != 0,
                view: bits & 64 != 0,
                feedback: bits & 1024 != 0,
                simulate: bits & 128 != 0,
                particles: bits & 128 != 0,
            };
            let expected = work.declared().unwrap();
            let actual = compile(work).unwrap();
            assert_eq!(actual.commands, expected.commands, "{work:?}");
            assert_eq!(actual.raster, expected.raster);
            if let Some(light) = actual.xrg {
                let shape = xrg_plans::Shape::new(work.levels, work.bounces).unwrap();
                assert_eq!(
                    light.commands,
                    shape.mlir(xrg_plans::Pipeline::Fused).unwrap()
                );
            } else {
                assert_eq!(work.levels, 0);
            }
        }
    }
}
