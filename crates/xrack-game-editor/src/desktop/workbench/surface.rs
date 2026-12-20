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
                        return Err(invalid("Node override limit reached"));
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
                add("Roughness", Target::Surface(0), *roughness, 0, 255, None);
                add("Metallic", Target::Surface(1), *metal, 0, 255, None);
                add("Glow", Target::Surface(2), *glow, 0, 255, None);
            }
            NodeKind::Color([r, g, b]) => {
                add("Red", target(Channel::Red), *r, 0, 255, None);
                add("Green", target(Channel::Green), *g, 0, 255, None);
                add("Blue", target(Channel::Blue), *b, 0, 255, None);
            }
            NodeKind::Mix(k) => add("Blend weight", target(Channel::Mix), *k, 0, 255, None),
            NodeKind::Stripes(k) | NodeKind::Checker(k) => {
                add("Density", target(Channel::Density), *k, 1, 255, None)
            }
            NodeKind::Texture { image, u, v, turn } => {
                add(
                    "Textures",
                    target(Channel::Texture),
                    0,
                    0,
                    1,
                    Some(image.to_string()),
                );
                add("U tiling", target(Channel::ScaleU), *u, 1, 32, None);
                add("V tiling", target(Channel::ScaleV), *v, 1, 32, None);
                add(
                    "Rotation × 90°",
                    target(Channel::QuarterTurns),
                    *turn,
                    0,
                    3,
                    None,
                );
            }
            NodeKind::NormalMap { image, strength } => {
                add(
                    "Normal map",
                    target(Channel::Texture),
                    0,
                    0,
                    1,
                    Some(image.to_string()),
                );
                add(
                    "Normal strength",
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
            .ok_or_else(|| invalid("Select a parent material with surface output"))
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
                "Object has an independent material graph. Select a different instance object.",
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
                    "{}      Parent value {}    /    Current {}",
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
            "{}   ·   {count} overrides   /   {} parameters",
            if d.original {
                "Parent material"
            } else {
                "Material instance"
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
            return Err(invalid("Choose another object as material instance"));
        }
        let d = &mut self.bench.surface;
        match action {
            "wb-pick" => {
                let key = ui
                    .get_work_rows()
                    .get(index as usize)
                    .ok_or_else(|| invalid("Select a parent material"))?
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
                return Ok("Comparison view toggled");
            }
            "wb-mi-export" => {
                d.resolved(map)?.surface_program().map_err(invalid)?;
                crate::materials::save_preset(
                    std::path::Path::new(&ui.get_work_text()),
                    &d.instance,
                )?;
                return Ok("Material parameters exported");
            }
            "wb-mi-import" => {
                let parent = d
                    .instance
                    .source
                    .id()
                    .ok_or_else(|| invalid("Choose a parent material"))?;
                let next = crate::materials::load_preset(
                    std::path::Path::new(&ui.get_work_text()),
                    map,
                    parent,
                )?;
                if next
                    .overrides
                    .iter()
                    .filter_map(|v| v.image.key())
                    .any(|name| !self.images.contains_key(name))
                {
                    return Err(invalid("Import the textures used by this preset first"));
                }
                d.instance = next;
                d.field = 0;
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
                    .ok_or_else(|| invalid("Material parameters changed"))?;
                let v = match action {
                    "wb-mi-inherit" => None,
                    "wb-mi-image" if p.image.is_some() => {
                        let names = self.images.keys().collect::<Vec<_>>();
                        if names.is_empty() {
                            return Err(invalid("Import first PNG Textures"));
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
                    _ => return Err(invalid("Invalid material parameter")),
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
                return Ok("Instance parameters saved to scene, Undoable");
            }
            _ => return Err(invalid("Unknown instance command")),
        }
        d.original = false;
        Ok("Instance preview · Apply to current object")
    }
}
