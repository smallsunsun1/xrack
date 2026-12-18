//! Scene and preview emitters share one conversion to SceneView3D inputs.
use super::{BenchData, Editor, Entry, Inspection, Studio, WorldMap, invalid, play, row};
use std::io;
use studio_ui::{FxBurst, FxLayer};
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
        let effect =
            play::read::<ParticleEffect>(map, p.id, NAME).ok_or_else(|| invalid("无效粒子组件"))?;
        effect.validate().map_err(invalid)?;
        let (layers, particles) = effect.budget();
        total.0 += layers;
        total.1 += particles;
    }
    if total.0 > MAX_PARTICLE_EMITTERS || total.1 > MAX_PARTICLES as usize {
        return Err(invalid("场景超过 16 个发射层或 8192 粒子的上限"));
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
    Setting("rate", "速率 / 秒", 0, 500, 5),
    Setting("burst", "首次爆发", 0, 512, 10),
    Setting("lifetime", "寿命 ms", 50, 8000, 50),
    Setting("delay", "启动延时 ms", 0, 10000, 50),
    Setting("lift", "上升 cm/s", -2000, 2000, 10),
    Setting("gravity", "重力 cm/s²", -3000, 3000, 25),
    Setting("spread", "扩散 cm/s", 0, 1500, 10),
    Setting("size", "初始尺寸 cm", 1, 300, 1),
    Setting("end_size", "结束尺寸 cm", 0, 300, 1),
    Setting("intensity", "强度 %", 0, 800, 10),
    Setting("trail", "拖尾段数", 0, 24, 1),
    Setting("seed", "随机种子", 1, 65535, 1),
    Setting("rgba[0]", "红", 0, 255, 5),
    Setting("rgba[1]", "绿", 0, 255, 5),
    Setting("rgba[2]", "蓝", 0, 255, 5),
    Setting("rgba[3]", "透明度", 0, 255, 5),
    Setting("offset[0]", "X 偏移 cm", -500, 500, 5),
    Setting("offset[1]", "Y 偏移 cm", -500, 500, 5),
    Setting("offset[2]", "Z 偏移 cm", -500, 500, 5),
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
            "{enabled} 个活动层   ·   容量 {total}   ·   {:.2} s",
            data.duration
        );
        for (i, layer) in self.effect.layers.iter().enumerate() {
            let l = layer.resolved();
            let kind = if l.trail > 0 {
                "拖尾"
            } else if l.burst > 0 {
                "爆发"
            } else if l.end_size > l.size {
                "雾团"
            } else {
                "火花"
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
            data.info = "添加一个发射层开始预览".into();
            return;
        };
        let result = layer.resolved();
        data.fx_output = format!(
            "输出    {} / 秒   ·   {} 爆发   ·   {} cm",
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
                    .ok_or_else(|| invalid("请先添加发射层"))?
                    .modules;
                let mut slot = d.module;
                match v {
                    "wb-fx-node-add" => {
                        let op = *EmitterOp::ALL
                            .get(index as usize)
                            .ok_or_else(|| invalid("无效模块"))?;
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
                            .ok_or_else(|| invalid("已到模块边界"))?;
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
                    _ => return Err(invalid("请先选择模块")),
                }
                draft.validate().map_err(invalid)?;
                d.module = slot;
                d.effect = draft;
                return Ok("从上到下执行模块，应用后写入场景");
            }
            "wb-pick" => {
                d.module = 0;
                let rows = ui.get_work_rows();
                d.active = rows
                    .get(index as usize)
                    .ok_or_else(|| invalid("发射层已变化"))?
                    .key as usize;
            }
            "wb-fx-add" => {
                if d.effect.layers.len() >= 8 {
                    return Err(invalid("最多八个发射层"));
                }
                let layer = match index {
                    0 => Emitter::default(),
                    1 => Emitter::mist(),
                    2 => Emitter::comet(),
                    3 => Emitter::pulse(),
                    _ => return Err(invalid("未知预设")),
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
                return Ok("粒子组件已写入场景，可撤销");
            }
            _ => {
                let layer = d
                    .effect
                    .layers
                    .get_mut(d.active)
                    .ok_or_else(|| invalid("请添加发射层"))?;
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
                            .ok_or_else(|| invalid("无效发射参数"))?;
                        let value = (value + index.signum() * field.4).clamp(field.2, field.3);
                        layer
                            .write_field(field.0, &value.to_string())
                            .map_err(io::Error::other)?;
                    }
                    _ => return Err(invalid("未知粒子操作")),
                }
            }
        }
        Ok("粒子预览 · 应用后写入场景")
    }
}

fn module_info(op: EmitterOp) -> (&'static str, i32, i32, &'static str) {
    use EmitterOp::*;
    match op {
        Rate => ("发射增量", 25, 5, "/s"),
        RateScale => ("发射倍率", 150, 10, "%"),
        Burst => ("首次爆发", 50, 10, ""),
        Lift => ("升力", 100, 25, "cm/s"),
        Wind => ("扩散", 100, 20, "cm/s"),
        Size => ("尺寸", 150, 10, "%"),
        Glow => ("亮度", 150, 10, "%"),
        Gravity => ("重力", -150, 25, "cm/s²"),
        Trail => ("拖尾", 8, 1, "段"),
        Delay => ("延迟", 300, 50, "ms"),
    }
}
