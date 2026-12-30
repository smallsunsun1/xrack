//! Generate portable schedules by actually running the XRG pipeline.
//! The renderer never embeds a second scheduling implementation.
use std::{collections::BTreeMap, fmt::Write, path::PathBuf};
use xrack_core::forward_view::View;
use xrack_painter::renderer::graph::{Stage, SubmissionOrder, submission_order};
use xrg_plans::graph::{
    RenderGraph,
    cost::{Device, Memory},
    view::{ForwardChoice, compile_forward, visibility_order},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const GPU: Device = Device {
    memory: Memory::Discrete,
    shared: 16384,
    lanes: 256,
    wave: 0,
};

fn submissions(out: &mut String) -> Result<()> {
    let stages = submission_order();
    let mut unique = Vec::new();
    let mut selections = Vec::new();
    for mask in 0..1u16 << stages.len() {
        let mut g = RenderGraph::default();
        let mut ids = BTreeMap::new();
        for &stage in stages {
            let deps = stage.inputs().iter().map(|i| ids[i]).collect::<Vec<_>>();
            ids.insert(
                stage,
                g.weighted(&format!("frame.{stage:?}"), &deps, stage.weight(mask))?,
            );
        }
        g.output(ids[&Stage::Readback])?;
        let (plan, _) = g.compile(false)?;
        SubmissionOrder::checked(plan.order.iter().map(|i| stages[i.index()]).collect())?;
        let order = plan.order.iter().map(|id| id.index()).collect::<Vec<_>>();
        let idx = unique.iter().position(|r| r == &order).unwrap_or_else(|| {
            unique.push(order);
            unique.len() - 1
        });
        selections.push(u8::try_from(idx)?);
    }
    writeln!(
        out,
        "#[rustfmt::skip]\npub(crate) const SUBMISSION: [[u8; {}]; {}] = {unique:?};",
        stages.len(),
        unique.len()
    )?;
    bytes(out, "MASKS", &selections)?;
    Ok(())
}

fn bytes(out: &mut String, name: &str, v: &[u8]) -> Result<()> {
    writeln!(
        out,
        "#[rustfmt::skip]\npub(crate) const {name}: [u8; {}] = [",
        v.len()
    )?;
    for chunk in v.chunks(32) {
        out.push_str("    ");
        for x in chunk {
            write!(out, "{x},")?;
        }
        out.push('\n');
    }
    writeln!(out, "];")?;
    Ok(())
}

fn forward(out: &mut String) -> Result<()> {
    // The index comes from the same view declaration used by the renderer.
    let mut orders = [[0u32; 2]; 128];
    let mut visited = [0u32; 128];
    for bits in 0..128 {
        let flag = |i: u32| bits & (1 << i) != 0;
        let mut view = View {
            world: flag(0),
            geometry: flag(1),
            shadow: flag(2),
            depth: flag(3),
            evaluate: flag(4),
            soften: flag(5),
            lights: if flag(6) { 64 } else { 0 },
            ..Default::default()
        };
        if view.depth && !view.evaluate {
            continue;
        }
        for samples in 1..=32 {
            view.samples = samples;
            let overlap = samples != 1;
            let (key, shift) = view.schedule_key(overlap);
            let bit = 1 << shift;
            if visited[key] & bit != 0 {
                return Err("overlapping forward schedule keys".into());
            }
            visited[key] |= bit;
            let dev = if overlap {
                GPU
            } else {
                Device {
                    memory: Memory::Software,
                    ..GPU
                }
            };
            let (plan, _, early) = compile_forward(view, dev, false, ForwardChoice::Joint)?;
            if plan.ao_first {
                orders[key][0] |= bit;
            }
            if early {
                orders[key][1] |= bit;
            }
        }
    }
    writeln!(
        out,
        "#[rustfmt::skip]\npub(crate) const FORWARD: [[u32; 2]; {}] = [",
        orders.len()
    )?;
    for row in orders {
        writeln!(out, "    {row:?},")?;
    }
    writeln!(out, "];")?;
    Ok(())
}

fn receivers(out: &mut String) -> Result<()> {
    // Enumerate the public input domains. The accepted light ranges, tap
    // counts and single-caster policies live exclusively in SpecializeReceiver.
    let mut classes = Vec::new();
    let mut selection = Vec::new();
    for single_shadow in [false, true] {
        for lights in 0..=u8::MAX {
            let mut class = Vec::new();
            for pcf in 0..=u8::MAX {
                let view = View {
                    shadow: true,
                    lights,
                    single_shadow,
                    pcf,
                    ..Default::default()
                };
                let (plan, _, _) = compile_forward(view, GPU, false, ForwardChoice::Joint)?;
                if plan.receiver_taps != 0 {
                    if pcf != plan.receiver_taps {
                        return Err("unexpected PCF specialization".into());
                    }
                    class.push((pcf, plan.single_shadow));
                }
            }
            let id = classes.iter().position(|r| r == &class).unwrap_or_else(|| {
                classes.push(class);
                classes.len() - 1
            });
            selection.push(u8::try_from(id)?);
        }
    }
    bytes(out, "RECEIVER", &selection)?;
    writeln!(
        out,
        "#[rustfmt::skip]\npub(crate) const TAPS: &[&[(u8,bool)]] = &["
    )?;
    for row in classes {
        writeln!(out, "    &{row:?},")?;
    }
    writeln!(out, "];")?;
    Ok(())
}

fn other(out: &mut String) -> Result<()> {
    writeln!(out, "#[rustfmt::skip]\npub(crate) const HIZ: &[&[u8]] = &[")?;
    for n in 1..=32 {
        let (steps, _) = RenderGraph::depth_reductions(n, false)?;
        writeln!(out, "    &{steps:?},")?;
    }
    writeln!(out, "];")?;
    writeln!(
        out,
        "#[rustfmt::skip]\npub(crate) const VISIBILITY: [Option<[Option<usize>;2]>;8] = ["
    )?;
    for mask in 0..8 {
        let order = if mask & 3 == 0 {
            None
        } else {
            Some(visibility_order(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, false)?.0)
        };
        writeln!(out, "    {order:?},")?;
    }
    writeln!(out, "];")?;
    Ok(())
}

fn main() -> Result<()> {
    let mut output = String::from("// Generated by //mlir/xrg:runtime-schedules. Do not edit.\n");
    submissions(&mut output)?;
    forward(&mut output)?;
    receivers(&mut output)?;
    other(&mut output)?;
    output.push_str(&xrack_renderer_wgpu::rdg::export_builtin_expressions()?);
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or("expected --check or --write")?;
    let root = std::env::var_os("BUILD_WORKSPACE_DIRECTORY")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir()?);
    let folder = root.join("crates/xrack-renderer-wgpu/src/rdg");
    for (name, generated) in [
        ("tables.rs", output),
        (
            "policy.rs",
            xrg_plans::PORTABLE_POLICY.replace("\r\n", "\n"),
        ),
    ] {
        let path = folder.join(name);
        if mode == "--check" {
            if std::fs::read_to_string(&path)?.replace("\r\n", "\n") != generated {
                return Err(format!("stale {name}, regenerate with bazel run //mlir/xrg:runtime-schedules -- --write").into());
            }
        } else if mode == "--write" {
            std::fs::write(path, generated)?;
        } else {
            return Err("expected --check or --write".into());
        }
    }
    Ok(())
}
