//! A material instance draft is isolated from parent and scene until Apply.
use super::{
    BenchData, Editor, Entry, Inspection, Studio, WorldMap, invalid, materials, play, row, title,
};
use std::io;
use xrack_ecs::{AssetRef, EntityRef};
use xrack_game::graph::{
    MaterialChannel as Channel, MaterialGraph, MaterialInstance, MaterialOverride, NodeKind,
};
const NAME: &str = "MaterialInstance";

#[derive(Clone, Copy)]
enum Target {
    Surface(usize),
    Node(u32, Channel),
}
struct Parameter {
    label: String,
    channel: Target,
    value: u8,
    min: u8,
    max: u8,
    image: Option<String>,
}
impl Parameter {
    fn overridden(&self, m: &MaterialInstance) -> bool {
        match self.channel {
            Target::Surface(i) => [m.roughness, m.metal, m.glow][i] != -1,
            Target::Node(id, c) => m.overrides.iter().any(|v| v.node == id && v.channel == c),
        }
    }
    fn write(&self, m: &mut MaterialInstance, change: Option<(u8, AssetRef)>) -> io::Result<()> {
        match self.channel {
            Target::Surface(i) => {
                let v = change.map_or(-1, |(n, _)| n as i32);
                *[&mut m.roughness, &mut m.metal, &mut m.glow][i] = v;
            }
            Target::Node(id, c) => {
                m.overrides.retain(|v| v.node != id || v.channel != c);
                if let Some((value, image)) = change {
                    if m.overrides.len() >= xrack_ecs::MAX_LIST_ITEMS {
                        return Err(invalid("节点参数覆盖已达上限"));
                    }
                    m.overrides.push(MaterialOverride {
                        node: id,
                        channel: c,
                        value,
                        image,
                    });
                }
            }
        }
        Ok(())
    }
    fn caption(&self) -> String {
        self.image.clone().unwrap_or_else(|| self.value.to_string())
    }
}
fn parameters(g: &MaterialGraph) -> Vec<Parameter> {
    let mut params = vec![];
    for n in &g.graph.nodes {
        let mut add = |label: &str, channel, value, min, max, image| {
            params.push(Parameter {
                label: format!("#{}   {label}", n.id),
                channel,
                value,
                min,
                max,
                image,
            })
        };
        let target = |c| Target::Node(n.id, c);
        match &n.kind {
            NodeKind::Finish {
                roughness,
                metal,
                glow,
            } if n.id == g.graph.entry => {
                add("粗糙度", Target::Surface(0), *roughness, 0, 255, None);
                add("金属度", Target::Surface(1), *metal, 0, 255, None);
                add("发光", Target::Surface(2), *glow, 0, 255, None);
            }
            NodeKind::Color([r, g, b]) => {
                add("红", target(Channel::Red), *r, 0, 255, None);
                add("绿", target(Channel::Green), *g, 0, 255, None);
                add("蓝", target(Channel::Blue), *b, 0, 255, None);
            }
            NodeKind::Mix(k) => add("混合权重", target(Channel::Mix), *k, 0, 255, None),
            NodeKind::Stripes(k) | NodeKind::Checker(k) => {
                add("密度", target(Channel::Density), *k, 1, 255, None)
            }
            NodeKind::Texture { image, u, v, turn } => {
                add(
                    "纹理",
                    target(Channel::Texture),
                    0,
                    0,
                    1,
                    Some(image.to_string()),
                );
                add("U 平铺", target(Channel::ScaleU), *u, 1, 32, None);
                add("V 平铺", target(Channel::ScaleV), *v, 1, 32, None);
                add(
                    "旋转 × 90°",
                    target(Channel::QuarterTurns),
                    *turn,
                    0,
                    3,
                    None,
                );
            }
            NodeKind::NormalMap { image, strength } => {
                add(
                    "法线贴图",
                    target(Channel::Texture),
                    0,
                    0,
                    1,
                    Some(image.to_string()),
                );
                add(
                    "法线强度",
                    target(Channel::NormalStrength),
                    *strength,
                    0,
                    255,
                    None,
                );
            }
            _ => {}
        }
    }
    params
}

#[derive(Default, Clone)]
pub(super) struct Draft {
    pub(super) instance: MaterialInstance,
    field: usize,
    original: bool,
}
impl Draft {
    pub(super) fn new(map: &WorldMap, id: u32) -> Self {
        let instance = materials::instance(map, id).unwrap_or_else(|| {
            let mut value = MaterialInstance::default();
            if let Some(parent) = map.objects.iter().find(|p| {
                p.id != id
                    && play::read::<MaterialGraph>(map, p.id, "MaterialGraph")
                        .is_some_and(|g| g.surface_program().is_ok())
            }) {
                value.source = EntityRef::new(parent.id);
            }
            value
        });
        Self {
            instance,
            ..Default::default()
        }
    }
    fn parent(&self, map: &WorldMap) -> io::Result<MaterialGraph> {
        self.instance
            .source
            .id()
            .and_then(|k| play::read(map, k, "MaterialGraph"))
            .ok_or_else(|| invalid("请选择含表面输出的父材质"))
    }
    fn resolved(&self, map: &WorldMap) -> io::Result<MaterialGraph> {
        self.instance.resolve(self.parent(map)?).map_err(invalid)
    }
}

impl Editor {
    pub(super) fn instance_preview(
        &self,
        id: u32,
        data: &mut BenchData,
        rows: &mut Vec<Entry>,
        lines: &mut Vec<Entry>,
    ) -> io::Result<()> {
        let map = self.doc.current();
        let d = &self.bench.surface;
        for p in &map.objects {
            if p.id != id
                && play::read::<MaterialGraph>(map, p.id, "MaterialGraph")
                    .is_some_and(|g| g.surface_program().is_ok())
            {
                row(
                    rows,
                    p.id.into(),
                    title(map, p.id),
                    d.instance.source.id() == Some(p.id),
                );
            }
        }
        if play::read::<MaterialGraph>(map, id, "MaterialGraph").is_some() {
            return Err(invalid(
                "当前对象拥有独立材质图。请选择另一个对象作为实例。",
            ));
        }
        let parent = d.parent(map)?;
        let resolved = d.resolved(map)?;
        let mut count = 0;
        for (i, (param, base)) in parameters(&resolved)
            .iter()
            .zip(parameters(&parent))
            .enumerate()
        {
            let changed = param.overridden(&d.instance);
            count += usize::from(changed);
            row(
                lines,
                i as i64,
                format!(
                    "{} {}    {}",
                    if changed { "◆" } else { "   " },
                    param.label,
                    param.caption()
                ),
                i == d.field,
            );
            if i == d.field {
                data.info = format!(
                    "{}      父值 {}    /    当前 {}",
                    param.label,
                    base.caption(),
                    param.caption()
                );
                data.value = param.value.into();
                data.low = param.min.into();
                data.high = param.max.into();
                data.image_field = param.image.is_some();
                data.changed = changed;
            }
        }
        let graph = if d.original { &parent } else { &resolved };
        let program = graph.surface_program().map_err(invalid)?;
        xrack_resources::prepare_material_shader(&program.source)
            .map_err(|e| io::Error::other(e.to_string()))?;
        let tint = play::visual(map, id).unwrap_or_default().tint;
        data.finish = program.bind(tint, |key| self.images.get(key).cloned());
        data.comparing = d.original;
        data.stats = format!(
            "{}   ·   {count} 个覆盖   /   {} 个参数",
            if d.original {
                "父材质"
            } else {
                "材质实例"
            },
            lines.len()
        );
        Ok(())
    }
    pub(super) fn change_instance(
        &mut self,
        ui: &Studio,
        id: u32,
        action: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        let map = self.doc.current();
        if play::read::<MaterialGraph>(map, id, "MaterialGraph").is_some() {
            return Err(invalid("请先选择其他对象作为材质实例"));
        }
        let d = &mut self.bench.surface;
        match action {
            "wb-pick" => {
                let key = ui
                    .get_work_rows()
                    .get(index as usize)
                    .ok_or_else(|| invalid("请选择父材质"))?
                    .key as u32;
                if d.instance.source.id() != Some(key) {
                    d.instance = MaterialInstance {
                        source: EntityRef::new(key),
                        ..Default::default()
                    };
                    d.field = 0;
                }
            }
            "wb-mi-field" if (index as usize) < ui.get_work_lines().len() => {
                d.field = index as usize
            }
            "wb-mi-compare" => {
                d.original = !d.original;
                return Ok("已切换对比视图");
            }
            "wb-mi-clear" => {
                d.instance = MaterialInstance {
                    source: d.instance.source,
                    ..Default::default()
                }
            }
            "wb-mi-set" | "wb-mi-inherit" | "wb-mi-image" => {
                let params = parameters(&d.resolved(map)?);
                let p = params
                    .get(d.field)
                    .ok_or_else(|| invalid("材质参数已变化"))?;
                let v = match action {
                    "wb-mi-inherit" => None,
                    "wb-mi-image" if p.image.is_some() => {
                        let names = self.images.keys().collect::<Vec<_>>();
                        if names.is_empty() {
                            return Err(invalid("请先导入 PNG 纹理"));
                        }
                        let key = names
                            .iter()
                            .position(|n| Some(*n) == p.image.as_ref())
                            .map_or(0, |v| (v + 1) % names.len());
                        Some((0, AssetRef::new(names[key]).map_err(io::Error::other)?))
                    }
                    "wb-mi-set"
                        if p.image.is_none()
                            && (i64::from(p.min)..=i64::from(p.max)).contains(&index) =>
                    {
                        Some((index as u8, AssetRef::default()))
                    }
                    _ => return Err(invalid("无效的材质参数")),
                };
                p.write(&mut d.instance, v)?;
            }
            "wb-mi-apply" => {
                let program = d.resolved(map)?.surface_program().map_err(invalid)?;
                xrack_resources::prepare_material_shader(&program.source)
                    .map_err(|e| io::Error::other(e.to_string()))?;
                let mut components = map.scene.components(id).cloned().unwrap_or_default();
                components.insert(NAME.into(), Inspection::collect(&d.instance).stored);
                self.doc.edit(|m| {
                    m.set_components(id, components)?;
                    self.inspector.validate(m)
                })?;
                return Ok("实例参数已写入场景，可撤销");
            }
            _ => return Err(invalid("未知材质实例命令")),
        }
        d.original = false;
        Ok("实例预览 · 应用后写入当前对象")
    }
}
