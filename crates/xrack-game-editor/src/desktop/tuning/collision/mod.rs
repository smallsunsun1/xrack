//! Author solids, triggers and casts on the same entity. Edits go through
//! the document's scene transaction and the normal runtime validation.
pub(in crate::desktop) mod preview;
pub(in crate::desktop) mod volumes;
use super::{Editor, PluginEvent, Studio, history, invalid};
use crate::{
    play,
    studio_ui::{CollisionForm, LayerBit},
};
use std::io;
use xrack_ecs::{ComponentData, Inspection, Reflect};
use xrack_game::{
    map::WorldMap,
    physics::{
        Area2D, Collider2D, CollisionLayers, Footprint, RayCast2D, RayCast3D, RayFilter, Shape2D,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Solid,
    Area,
    Probe,
    Layers,
}
impl Tab {
    fn key(self) -> &'static str {
        match self {
            Self::Solid => "Collider2D",
            Self::Area => "Area2D",
            Self::Probe => "RayCast2D",
            Self::Layers => "CollisionLayers",
        }
    }
    fn select(index: i64) -> io::Result<Self> {
        match index {
            0 => Ok(Self::Solid),
            1 => Ok(Self::Area),
            2 => Ok(Self::Probe),
            3 => Ok(Self::Layers),
            _ => Err(invalid("Unknown collision tool")),
        }
    }
}

pub(super) struct Sheet {
    spatial: bool,
    orbit: volumes::Orbit,
    actor: u32,
    exception: Option<u32>,
    tab: Tab,
    zoom: Option<usize>,
    preview: preview::Scene,
}
fn read<T: Reflect + Default>(map: &WorldMap, actor: u32, tab: Tab) -> io::Result<T> {
    if !map
        .scene
        .components(actor)
        .is_some_and(|d| d.contains_key(tab.key()))
    {
        return Ok(T::default());
    }
    play::read::<T>(map, actor, tab.key()).ok_or_else(|| invalid("Invalid collision settings"))
}
fn bad() -> io::Error {
    invalid("Invalid collision edit")
}
fn edit_exclusions(
    map: &WorldMap,
    actor: u32,
    filter: &mut RayFilter,
    verb: &str,
    k: i64,
) -> io::Result<()> {
    match verb {
        "ignore-parent" => filter.exclude_parent = !filter.exclude_parent,
        "ignore-reset" => filter.exceptions.clear(),
        "ignore-object" => {
            let id = u32::try_from(k).map_err(|_| bad())?;
            if id == actor || !map.objects.iter().any(|p| p.id == id) {
                return Err(invalid("Choose another scene object"));
            }
            filter
                .set_exception(id, !filter.contains(id))
                .map_err(invalid)?;
        }
        _ => return Err(bad()),
    }
    Ok(())
}
fn offset(value: i64) -> io::Result<i16> {
    value.try_into().map_err(|_| bad())
}
fn point(key: i64, value: &str) -> io::Result<[i16; 2]> {
    Ok([offset(key)?, value.parse().map_err(|_| bad())?])
}
fn update_mask(bits: &mut u32, key: i64) -> io::Result<()> {
    match key {
        -1 => *bits = u32::MAX,
        -2 => *bits = 0,
        0..32 => *bits ^= 1u32 << key,
        _ => return Err(bad()),
    }
    Ok(())
}
fn update_footprint(f: &mut Footprint, verb: &str, k: i64, value: &str) -> io::Result<()> {
    match verb {
        "kind" => {
            f.shape = match k {
                0 => Shape2D::Circle,
                1 => Shape2D::Rectangle,
                2 => Shape2D::Capsule,
                _ => return Err(bad()),
            }
        }
        "place" => [f.x, f.z] = point(k, value)?,
        "center" => [f.x, f.z] = [0; 2],
        "width" => f.width = k.try_into().map_err(|_| bad())?,
        "depth" => f.depth = k.try_into().map_err(|_| bad())?,
        "yaw" => f.yaw = offset(k)?,
        "x" => f.x = offset(k)?,
        "z" => f.z = offset(k)?,
        _ => return Err(bad()),
    }
    if !f.valid() {
        return Err(invalid("Invalid footprint dimensions or yaw"));
    }
    Ok(())
}

impl Sheet {
    pub(super) fn open(editor: &Editor, actor: u32, ui: &mut Studio) -> io::Result<Self> {
        let map = editor.doc.current();
        let spatial = map.scene.components(actor).is_some_and(|data| {
            ["Area3D", "RayCast3D", "CharacterMotor", "Collider"]
                .iter()
                .any(|k| data.contains_key(*k))
                && !["Area2D", "Collider2D", "RayCast2D"]
                    .iter()
                    .any(|k| data.contains_key(*k))
        });
        let tab = [Tab::Area, Tab::Solid, Tab::Probe, Tab::Layers]
            .into_iter()
            .find(|t| {
                map.scene.components(actor).is_some_and(|data| {
                    data.contains_key(if spatial { volumes::key(*t) } else { t.key() })
                })
            })
            .unwrap_or(Tab::Solid);
        let result = Self {
            spatial,
            orbit: Default::default(),
            actor,
            exception: None,
            tab,
            zoom: None,
            preview: preview::Scene::load(editor)?,
        };
        result.publish(map, ui)?;
        ui.set_collision_open(true);
        Ok(result)
    }

    fn exception_target(&self, map: &WorldMap, step: i64) -> Option<u32> {
        let n = map.objects.len().checked_sub(1)?;
        if n == 0 {
            return None;
        }
        let targets = || map.objects.iter().filter(|o| o.id != self.actor);
        let selected = targets()
            .position(|p| Some(p.id) == self.exception)
            .unwrap_or_default();
        let i = (selected as i64 + step.signum()).rem_euclid(n as i64) as usize;
        targets().nth(i).map(|o| o.id)
    }
    fn find_exception(&self, map: &WorldMap, text: &str) -> io::Result<u32> {
        let text = text.trim();
        let number = text.strip_prefix('#').unwrap_or(text).parse::<u32>().ok();
        let name = text.to_lowercase();
        let mut matches = map.objects.iter().filter(|o| {
            o.id != self.actor
                && match number {
                    Some(id) => o.id == id,
                    None => {
                        !name.is_empty()
                            && map.label(o.id).unwrap_or(&o.kind).to_lowercase() == name
                    }
                }
        });
        let id = matches
            .next()
            .ok_or_else(|| invalid("No matching object in this scene"))?
            .id;
        if matches.next().is_some() {
            return Err(invalid(
                "Several objects have this name. Enter an object ID",
            ));
        }
        Ok(id)
    }
    fn publish(&self, map: &WorldMap, ui: &mut Studio) -> io::Result<()> {
        let o = map
            .objects
            .iter()
            .find(|p| p.id == self.actor)
            .ok_or_else(|| invalid("Missing collision actor"))?;
        let has = |t: Tab| {
            map.scene
                .components(self.actor)
                .is_some_and(|data| data.contains_key(t.key()))
        };
        let solid = read::<Collider2D>(map, self.actor, Tab::Solid)?;
        let area = read::<Area2D>(map, self.actor, Tab::Area)?;
        let ray = read::<RayCast2D>(map, self.actor, Tab::Probe)?;
        let layers = read::<CollisionLayers>(map, self.actor, Tab::Layers)?;
        let shape = if self.tab == Tab::Area {
            area.footprint
        } else {
            solid.footprint
        };
        let (enabled, bodies, areas, x, z) = match self.tab {
            Tab::Probe => (ray.enabled, ray.bodies, ray.areas, ray.x, ray.z),
            Tab::Area => (area.monitoring, area.bodies, area.areas, shape.x, shape.z),
            _ => (solid.enabled, false, false, shape.x, shape.z),
        };
        let bits = if self.tab == Tab::Layers {
            (0..32)
                .map(|index| LayerBit {
                    index,
                    member: layers.layer & (1u32 << index) != 0,
                    watched: layers.mask & (1u32 << index) != 0,
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut form = CollisionForm {
            actor: self.actor.into(),
            label: map.label(self.actor).unwrap_or(&o.kind).into(),
            multiple: map.objects.len() > 1,
            tab: self.tab as i64,
            attached: has(self.tab),
            solid: has(Tab::Solid),
            zone: has(Tab::Area),
            probe: has(Tab::Probe),
            filtering: has(Tab::Layers),
            bits: bits.into(),
            enabled,
            bodies,
            areas,
            monitorable: area.monitorable,
            dx: x.into(),
            dz: z.into(),
            radius: ray.radius.into(),
            kind: match shape.shape {
                Shape2D::Circle => 0,
                Shape2D::Rectangle => 1,
                Shape2D::Capsule => 2,
            },
            span: shape.width.into(),
            depth: shape.depth.into(),
            angle: shape.yaw.into(),
            ..Default::default()
        };
        if self.spatial {
            volumes::publish(map, self.actor, self.tab, &self.orbit, &mut form);
        } else {
            self.preview.draw(self.actor, self.zoom, &mut form)?;
        }
        if self.tab == Tab::Probe && form.attached {
            let filter = if self.spatial {
                play::read::<RayCast3D>(map, self.actor, "RayCast3D")
                    .ok_or_else(bad)?
                    .filter
            } else {
                ray.filter
            };
            form.ignore_parent = filter.exclude_parent;
            form.ignore_count = filter.exceptions.len() as i64;
            if let Some(id) = self.exception_target(map, 0)
                && let Some(target) = map.objects.iter().find(|o| o.id == id)
            {
                form.ignore_id = id.into();
                form.ignore_name = map.label(id).unwrap_or(&target.kind).to_owned();
                form.ignored = filter.contains(id);
            }
        }
        ui.set_collision_form(form);
        Ok(())
    }

    fn edit(&self, map: &WorldMap, verb: &str, k: i64, value: &str) -> io::Result<ComponentData> {
        let mut data = map
            .scene
            .components(self.actor)
            .cloned()
            .unwrap_or_default();
        let key = self.tab.key();
        if verb == "attach" {
            if data.remove(key).is_none() {
                let fields = match self.tab {
                    Tab::Solid => Inspection::collect(&Collider2D::default()),
                    Tab::Area => Inspection::collect(&Area2D::default()),
                    Tab::Probe => Inspection::collect(&RayCast2D::default()),
                    Tab::Layers => Inspection::collect(&CollisionLayers::default()),
                };
                data.insert(key.into(), fields.stored);
            }
            return Ok(data);
        }
        if !data.contains_key(key) {
            return Err(invalid("Add the collision component first"));
        }
        let changed = match self.tab {
            Tab::Solid => {
                let mut c = read::<Collider2D>(map, self.actor, self.tab)?;
                if verb == "enabled" {
                    c.enabled = !c.enabled;
                } else {
                    update_footprint(&mut c.footprint, verb, k, value)?;
                }
                Inspection::collect(&c)
            }
            Tab::Area => {
                let mut a = read::<Area2D>(map, self.actor, self.tab)?;
                match verb {
                    "enabled" => a.monitoring = !a.monitoring,
                    "monitorable" => a.monitorable = !a.monitorable,
                    "bodies" => a.bodies = !a.bodies,
                    "areas" => a.areas = !a.areas,
                    _ => update_footprint(&mut a.footprint, verb, k, value)?,
                }
                Inspection::collect(&a)
            }
            Tab::Probe => {
                let mut r = read::<RayCast2D>(map, self.actor, self.tab)?;
                match verb {
                    "enabled" => r.enabled = !r.enabled,
                    "bodies" => r.bodies = !r.bodies,
                    "areas" => r.areas = !r.areas,
                    "x" => r.x = offset(k)?,
                    "z" => r.z = offset(k)?,
                    "place" => [r.x, r.z] = point(k, value)?,
                    "radius" if (0..=10000).contains(&k) => r.radius = k as u16,
                    _ => edit_exclusions(map, self.actor, &mut r.filter, verb, k)?,
                }
                Inspection::collect(&r)
            }
            Tab::Layers => {
                let mut layers = read::<CollisionLayers>(map, self.actor, self.tab)?;
                match verb {
                    "layer" => update_mask(&mut layers.layer, k)?,
                    "mask" => update_mask(&mut layers.mask, k)?,
                    _ => return Err(bad()),
                }
                Inspection::collect(&layers)
            }
        };
        data.insert(key.into(), changed.stored);
        Ok(data)
    }

    pub(super) fn action(
        &mut self,
        editor: &mut Editor,
        ui: &mut Studio,
        verb: &str,
        k: i64,
        value: &str,
    ) -> io::Result<()> {
        match verb {
            "ignore-find" if self.tab == Tab::Probe => {
                self.exception = Some(self.find_exception(editor.doc.current(), value)?);
            }
            "ignore-select" if self.tab == Tab::Probe => {
                self.exception = Some(
                    self.exception_target(editor.doc.current(), k)
                        .ok_or_else(bad)?,
                );
            }
            "actor" => {
                let objects = &editor.doc.current().objects;
                let i = objects
                    .iter()
                    .position(|p| p.id == self.actor)
                    .ok_or_else(bad)?;
                self.actor =
                    objects[(i as i64 + k.signum()).rem_euclid(objects.len() as i64) as usize].id;
                self.zoom = None;
            }
            "tab" => {
                self.tab = Tab::select(k)?;
                self.orbit.rotating = false;
            }
            "switch" => {
                self.spatial = !self.spatial;
                self.orbit = Default::default();
            }
            "orbit" if self.spatial => {
                self.orbit.angle = (self.orbit.angle + k.signum() as i32).rem_euclid(12)
            }
            "rotate" if self.spatial && self.tab == Tab::Area => {
                self.orbit.rotating = !self.orbit.rotating
            }
            "zoom" if self.spatial => {
                self.orbit.zoom = if k == 0 {
                    0
                } else {
                    (self.orbit.zoom + k.signum() as i32).clamp(-5, 6)
                }
            }
            "zoom" => self.zoom = preview::zoom(ui.get_collision_form().grid, k),
            "undo" | "redo" => {
                history(editor, ui, verb)?;
                self.preview = preview::Scene::load(editor)?;
                if !editor
                    .doc
                    .current()
                    .objects
                    .iter()
                    .any(|p| p.id == self.actor)
                {
                    self.actor = editor.doc.current().objects.first().ok_or_else(bad)?.id;
                }
            }
            _ => {
                let profile = editor.inspector.profile();
                let data = if self.spatial && self.tab != Tab::Layers {
                    volumes::edit(profile, editor.doc.current(), self.actor, self.tab, verb, k)?
                } else {
                    self.edit(editor.doc.current(), verb, k, value)?
                };
                let changed = editor.doc.transaction("Edit collision settings", |map| {
                    map.set_components(self.actor, data)?;
                    map.validate_components(profile)?;
                    profile.start(map, Default::default())?;
                    Ok::<_, io::Error>(())
                })?;
                if changed {
                    editor.plugin_event(PluginEvent::SceneChanged);
                    editor.draw(ui, false);
                    self.preview = preview::Scene::load(editor)?;
                }
            }
        }
        self.publish(editor.doc.current(), ui)
    }
}
