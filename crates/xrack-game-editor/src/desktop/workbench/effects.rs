//! Scene and preview emitters share one conversion to SceneView3D inputs.
use super::{BenchData, Editor, Entry, Inspection, Studio, WorldMap, invalid, play, row};
use crate::studio_ui::{FxBurst, FxLayer};
use std::io;
use xrack_ecs::Reflect;
use xrack_game::effects::{Emitter, EmitterModule, EmitterOp, ParticleEffect};
use xrack_runtime::{
    Color, Point3D, Vector3D,
    scene3d::{MAX_PARTICLE_EMITTERS, MAX_PARTICLES},
};

pub(crate) const NAME: &str = "ParticleEffect";

pub(crate) fn validate(map: &WorldMap) -> io::Result<()> {
    let mut total = (0, 0);
    for p in &map.objects {
        if !map
            .scene
            .components(p.id)
            .is_some_and(|c| c.contains_key(NAME))
        {
            continue;
        }
        let effect = play::read::<ParticleEffect>(map, p.id, NAME)
            .ok_or_else(|| invalid("Invalid particle component"))?;
        effect.validate().map_err(invalid)?;
        let (layers, particles) = effect.budget();
        total.0 += layers;
        total.1 += particles;
    }
    if total.0 > MAX_PARTICLE_EMITTERS || total.1 > MAX_PARTICLES as usize {
        return Err(invalid("Scene exceeds 16 emitters or 8192 particle limit"));
    }
    Ok(())
}
pub(crate) fn append(out: &mut Vec<FxLayer>, effect: &ParticleEffect, origin: [f64; 3]) {
    for layer in effect.layers.iter().filter(|l| l.enabled) {
        let l = layer.resolved();
        let [x, y, z] = std::array::from_fn(|i| origin[i] + f64::from(l.offset[i]) * 0.01);
        let spread = f64::from(l.spread) * 0.01;
        let lifetime = f64::from(l.lifetime) * 0.001;
        let bursts = if l.burst > 0 {
            vec![FxBurst {
                time: 0.,
                count: l.burst.into(),
            }]
        } else {
            vec![]
        };
        out.push(FxLayer {
            position: Point3D::new(x, y, z),
            color: Color(u32::from_be_bytes(l.rgba)),
            velocity: Vector3D::new(0., l.lift as f64 * 0.01, 0.),
            velocity_spread: Vector3D::new(spread, spread * 0.65, spread),
            gravity: Vector3D::new(0., l.gravity as f64 * 0.01, 0.),
            rate: l.rate.into(),
            bursts: bursts.into(),
            start_time: l.delay as f64 * 0.001,
            seed: l.seed.into(),
            size: l.size as f64 * 0.01,
            end_size: l.end_size as f64 * 0.01,
            lifetime,
            fade_out: lifetime * 0.45,
            intensity: l.intensity as f64 * 0.01,
            trail_segments: l.trail.into(),
            trail_duration: lifetime * 0.45,
            trail_end_scale: 0.,
            max_particles: l.capacity() as i64,
            layers: 1,
            enabled: true,
        });
    }
}

struct Setting(&'static str, &'static str, i64, i64, i64);
const FIELDS: &[Setting] = &[
    Setting("rate", "Rate / s", 0, 500, 5),
    Setting("burst", "Initial burst", 0, 512, 10),
    Setting("lifetime", "Lifetime ms", 50, 8000, 50),
    Setting("delay", "Start delay ms", 0, 10000, 50),
    Setting("lift", "Raise cm/s", -2000, 2000, 10),
    Setting("gravity", "Gravity cm/s²", -3000, 3000, 25),
    Setting("spread", "Spread cm/s", 0, 1500, 10),
    Setting("size", "Initial size cm", 1, 300, 1),
    Setting("end_size", "End size cm", 0, 300, 1),
    Setting("intensity", "Intensity %", 0, 800, 10),
    Setting("trail", "Trail segments", 0, 24, 1),
    Setting("seed", "Random seed", 1, 65535, 1),
    Setting("rgba[0]", "Red", 0, 255, 5),
    Setting("rgba[1]", "Green", 0, 255, 5),
    Setting("rgba[2]", "Blue", 0, 255, 5),
    Setting("rgba[3]", "Opacity", 0, 255, 5),
    Setting("offset[0]", "X Offset cm", -500, 500, 5),
    Setting("offset[1]", "Y Offset cm", -500, 500, 5),
    Setting("offset[2]", "Z Offset cm", -500, 500, 5),
];
#[derive(Default, Clone)]
pub(super) struct Draft {
    pub effect: ParticleEffect,
    active: usize,
    field: usize,
    module: usize,
}
impl Draft {
    pub(super) fn new(map: &WorldMap, id: u32) -> Self {
        let effect = play::read(map, id, NAME).unwrap_or_else(|| ParticleEffect {
            layers: vec![Emitter::default()],
        });
        Self {
            effect,
            ..Default::default()
        }
    }
    pub(super) fn publish(
        &self,
        data: &mut BenchData,
        rows: &mut Vec<Entry>,
        lines: &mut Vec<Entry>,
    ) {
        let mut emitters = vec![];
        append(&mut emitters, &self.effect, [0., -0.8, 0.]);
        data.emitters = emitters.into();
        data.duration = self
            .effect
            .layers
            .iter()
            .map(|item| {
                let l = item.resolved();
                (l.delay + l.lifetime) as f64 * 0.001
            })
            .fold(4., f64::max);
        let (enabled, total) = self.effect.budget();
        data.stats = format!(
            "{enabled} active layers   ·   Capacity {total}   ·   {:.2} s",
            data.duration
        );
        for (i, layer) in self.effect.layers.iter().enumerate() {
            let l = layer.resolved();
            let kind = if l.trail > 0 {
                "Trail"
            } else if l.burst > 0 {
                "Burst"
            } else if l.end_size > l.size {
                "Fog"
            } else {
                "Sparks"
            };
            row(
                rows,
                i as i64,
                format!(
                    "{}  {:02}   {kind}    ·    {}/s",
                    if l.enabled { "●" } else { "○" },
                    i + 1,
                    l.rate
                ),
                i == self.active,
            );
        }
        let Some(layer) = self.effect.layers.get(self.active) else {
            data.info = "Add an emitter to preview".into();
            return;
        };
        let result = layer.resolved();
        data.fx_output = format!(
            "Output    {} / s   ·   {} Burst   ·   {} cm",
            result.rate, result.burst, result.size
        );
        data.fx_nodes = layer
            .modules
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let (name, _, step, unit) = module_info(m.op);
                let selected = self.module == i;
                if selected {
                    data.module_on = m.enabled;
                    data.module_step = step.into();
                }
                Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: format!(
                        "{}   {}    {}{}",
                        if m.enabled { "●" } else { "○" },
                        name,
                        m.amount,
                        unit
                    ),
                    chosen: selected,
                }
            })
            .collect::<Vec<_>>()
            .into();
        data.layer_enabled = layer.enabled;
        data.swatch = Color(u32::from_be_bytes(layer.rgba));
        for (i, setting) in FIELDS.iter().enumerate() {
            let value = layer.read_field(setting.0).unwrap_or_default();
            row(
                lines,
                i as i64,
                format!("{}     {}", setting.1, value),
                self.field == i,
            );
            if self.field == i {
                data.info = format!("{}    {value}", setting.1);
                data.step = setting.4;
            }
        }
    }
}
impl Editor {
    pub(super) fn change_effect(
        &mut self,
        ui: &mut Studio,
        id: u32,
        verb: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        let d = &mut self.bench.effect;
        match verb {
            v if v.starts_with("wb-fx-node-") => {
                let mut draft = d.effect.clone();
                let nodes = &mut draft
                    .layers
                    .get_mut(d.active)
                    .ok_or_else(|| invalid("Add an emitter first"))?
                    .modules;
                let mut slot = d.module;
                match v {
                    "wb-fx-node-add" => {
                        let op = *EmitterOp::ALL
                            .get(index as usize)
                            .ok_or_else(|| invalid("Invalid module"))?;
                        nodes.push(EmitterModule {
                            enabled: true,
                            op,
                            amount: module_info(op).1,
                        });
                        slot = nodes.len() - 1;
                    }
                    "wb-fx-node-pick" if (index as usize) < nodes.len() => slot = index as usize,
                    "wb-fx-node-shift" => {
                        let dest = slot
                            .checked_add_signed(index.signum() as isize)
                            .filter(|&to| to < nodes.len() && slot < nodes.len())
                            .ok_or_else(|| invalid("Module boundary reached"))?;
                        nodes.swap(slot, dest);
                        slot = dest;
                    }
                    "wb-fx-node-remove" if slot < nodes.len() => {
                        nodes.remove(slot);
                        slot = slot.saturating_sub(1);
                    }
                    "wb-fx-node-toggle" if slot < nodes.len() => {
                        nodes[slot].enabled = !nodes[slot].enabled;
                    }
                    "wb-fx-node-adjust" if slot < nodes.len() => {
                        let n = &mut nodes[slot];
                        let min = match n.op {
                            EmitterOp::RateScale
                            | EmitterOp::Size
                            | EmitterOp::Glow
                            | EmitterOp::Trail => 0,
                            _ => -1000,
                        };
                        n.amount = (n.amount + module_info(n.op).2 * index.signum() as i32)
                            .clamp(min, if n.op == EmitterOp::Trail { 24 } else { 1000 });
                    }
                    _ => return Err(invalid("Select a module first")),
                }
                draft.validate().map_err(invalid)?;
                d.module = slot;
                d.effect = draft;
                return Ok("Modules run top to bottom, Applied changes update the scene");
            }
            "wb-pick" => {
                d.module = 0;
                let rows = ui.get_work_rows();
                d.active = rows
                    .get(index as usize)
                    .ok_or_else(|| invalid("Emitter changed"))?
                    .key as usize;
            }
            "wb-fx-add" => {
                if d.effect.layers.len() >= 8 {
                    return Err(invalid("Up to eight emitters"));
                }
                let layer = match index {
                    0 => Emitter::default(),
                    1 => Emitter::mist(),
                    2 => Emitter::comet(),
                    3 => Emitter::pulse(),
                    _ => return Err(invalid("Unknown preset")),
                };
                d.module = 0;
                d.active = d.effect.layers.len();
                d.effect.layers.push(layer);
                ui.set_work_query(String::new());
                ui.set_work_seconds(if index == 3 { 0.43 } else { 0.83 });
            }
            "wb-fx-field" if (index as usize) < FIELDS.len() => d.field = index as usize,
            "wb-fx-apply" => {
                let mut components = self
                    .doc
                    .current()
                    .scene
                    .components(id)
                    .cloned()
                    .unwrap_or_default();
                if d.effect.layers.is_empty() {
                    components.remove(NAME);
                } else {
                    components.insert(NAME.into(), Inspection::collect(&d.effect).stored);
                }
                self.doc.edit(|map| {
                    map.set_components(id, components)?;
                    self.inspector.validate(map)
                })?;
                return Ok("Particle component saved, Undoable");
            }
            _ => {
                let layer = d
                    .effect
                    .layers
                    .get_mut(d.active)
                    .ok_or_else(|| invalid("Add an emitter"))?;
                match verb {
                    "wb-fx-toggle" => layer.enabled = !layer.enabled,
                    "wb-fx-delete" => {
                        d.module = 0;
                        d.effect.layers.remove(d.active);
                        d.active = d.active.saturating_sub(1);
                    }
                    "wb-fx-adjust" => {
                        let field = &FIELDS[d.field];
                        let value = layer
                            .read_field(field.0)
                            .and_then(|s| s.parse::<i64>().ok())
                            .ok_or_else(|| invalid("Invalid emitter settings"))?;
                        let value = (value + index.signum() * field.4).clamp(field.2, field.3);
                        layer
                            .write_field(field.0, &value.to_string())
                            .map_err(io::Error::other)?;
                    }
                    _ => return Err(invalid("Unknown particle action")),
                }
            }
        }
        Ok("Particle preview · Applied changes update the scene")
    }
}

fn module_info(op: EmitterOp) -> (&'static str, i32, i32, &'static str) {
    use EmitterOp::*;
    match op {
        Rate => ("Emission delta", 25, 5, "/s"),
        RateScale => ("Emission scale", 150, 10, "%"),
        Burst => ("Initial burst", 50, 10, ""),
        Lift => ("Lift", 100, 25, "cm/s"),
        Wind => ("Spread", 100, 20, "cm/s"),
        Size => ("Size", 150, 10, "%"),
        Glow => ("Brightness", 150, 10, "%"),
        Gravity => ("Gravity", -150, 25, "cm/s²"),
        Trail => ("Trail", 8, 1, "segments"),
        Delay => ("Delay", 300, 50, "ms"),
    }
}
