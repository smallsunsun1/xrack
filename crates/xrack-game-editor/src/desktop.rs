//! A generic point-scene editor. Mesh paths come only from the host's asset list.
mod content;
mod details;
mod district;
mod documents;
pub use documents::inspect_project;
mod online;
mod play_lab;
pub use play_lab::remote::{
    PlayServer, check_play, check_play_recording, check_play_with_profile, join_play,
    join_play_with_profile, record_replay, record_replay_with_profile, verify_replay,
    verify_replay_with_profile,
};
mod property_tools;
mod tool_windows;
pub use property_tools::{PropertyControl, PropertyEditor};
mod layer_tools;
pub use online::{Authority, join, join_scene, join_scene_with_profile, join_with, transfer_asset};
mod imports;
mod inspector;
mod landscape;
mod levels;
mod logic;
mod materials;
mod motion_debug;
mod nodes;
mod panels;
mod play;
pub use crate::{GameModule, GameProfile};
mod plugins;
pub use plugins::packages::{
    Contribution, EXTENSION_API, Package as ExtensionPackage, Requirement as ExtensionRequirement,
    extension_catalog, inspect_extension, inspect_extension_with_profile,
};
pub use plugins::{
    EditorPlugin, PanelItem, PluginCommand, PluginEvent, PluginInput, PluginPanel, PluginParameter,
    open_project_with_plugins,
};
use xrack_ecs::{FieldEdit, Fields, ListEdit, Registry};
mod preferences;
pub use preferences::{
    configure_desktop_language, configure_language, configure_project_history, desktop_language,
    remember_desktop_language,
};
mod profiler;
mod project;
mod review;
mod sequencer;
pub use project::{
    ProjectTemplate, cook, cook_with_profile, create as create_project, install,
    install_with_profile, merge, repair_model,
};
mod viewports;
mod watch;
mod workbench;
mod workspace;
mod world;
use crate::studio_ui::Marker;
pub use crate::studio_ui::{Entry, GameAsset, Studio};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};
mod embedded;
pub use embedded::{GameViewport, ViewportEdit};

use xrack_game::view::OrbitRig;
use xrack_game::{
    map::{History, MapFile, WorldMap},
    terrain::Surface,
};
use xrack_runtime::{Color, MeshAsset3D, SceneScope};

fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s)
}
fn starter(registry: &Registry) -> io::Result<WorldMap> {
    let mut map = WorldMap::new([32, 20], [32, 32])?;
    let root = map.place("camp", [292, 270])?;
    let oak = map.place("oak", [356, 242])?;
    let gate = map.place("gate", [368, 338])?;
    map.reparent(oak, Some(root))?;
    map.reparent(gate, Some(root))?;
    for at in [
        [618, 145],
        [659, 172],
        [710, 134],
        [738, 188],
        [564, 429],
        [605, 470],
    ] {
        map.place("oak", at)?;
    }
    map.place("goal", [752, 364])?;
    let spawn = map.place("spawn", [150, 355])?;
    let mut data = xrack_ecs::ComponentData::new();
    registry
        .attach_data(&mut data, "Motion")
        .map_err(io::Error::other)?;
    let motion = registry
        .edit_fields(
            "Motion",
            data.get("Motion"),
            &[FieldEdit::Set("speed", "2")],
        )
        .map_err(io::Error::other)?;
    data.insert("Motion".into(), motion.stored);
    map.set_components(spawn, data)?;
    Ok(map)
}
struct Editor {
    links: logic::files::Links,
    bench: workbench::Bench,
    film: sequencer::Preview,
    motion_monitor: motion_debug::Monitor,
    edited_models: workbench::motion::Cache,
    resident_view: world::resident::Viewport,
    mix_grids: workbench::blend::Grids,
    foot_locks: BTreeMap<u32, workbench::motion::controls::FootLocks>,
    empty_mix: crate::studio_ui::SpaceMix,
    empty_joints: xrack_runtime::VecModel<crate::studio_ui::JointEdit>,
    surfaces: materials::Surfaces,
    images: project::Images,
    copied_material: Option<xrack_game::graph::Graph>,
    copied_parent: Option<(usize, u32)>,
    pending_import: Option<imports::Pending>,
    impact: Option<watch::Impact>,
    prefs: preferences::Preferences,
    nav: documents::Navigation,
    work: workspace::Workspace,
    packages: plugins::packages::Manager,
    plugins: Vec<Box<dyn EditorPlugin>>,
    streamed: (xrack_ecs::Revision, world::Resident),
    playtest: Option<Playtest>,
    plugin: usize,
    tools: plugins::Tools,
    tree_model: xrack_runtime::VecModel<crate::studio_ui::Branch>,
    levels: levels::Levels,
    panels: panels::Panels,
    file: MapFile,
    peer: Option<xrack_game::collaboration::Collaborator>,
    review_edits: Option<Box<online::Review>>,
    offline: bool,
    asset_cache: Option<tempfile::TempDir>,
    reload: Option<online::Reload>,
    watch: Option<watch::Watch>,
    doc: History<WorldMap>,
    assets: BTreeMap<String, MeshAsset3D>,
    sources: xrack_assets::AssetDatabase,
    palette: Vec<String>,
    marked_assets: std::collections::BTreeSet<String>,
    usage_index: std::cell::RefCell<content::UsageIndex>,
    search_index: workbench::SearchIndex,
    selected: Option<u32>,
    brush: Option<usize>,
    linking: bool,
    preview: bool,
    confirm: bool,
    session: Option<play::Session>,
    properties: bool,
    catalog: bool,
    result_page: usize,
    multiple: bool,
    selected_set: std::collections::BTreeSet<u32>,
    clipboard: Option<(String, Fields)>,
    placing: bool,
    inspector: inspector::Inspector,
    tool: u8,
    deck: viewports::Deck,
    layer_tools: layer_tools::LayerTools,
    details_window: property_tools::Details,
    lab: Option<Box<play_lab::Lab>>,
    remote: Option<play_lab::remote::PlayClient>,
    predicted: Option<(u32, [f64; 2])>,
    world_view: world::View,
    forest: world::Forest,
    projection_model: xrack_runtime::VecModel<crate::studio_ui::Projection>,
    camera: OrbitRig,
    camera_drag: Option<OrbitRig>,
    drag: Option<(u32, WorldMap)>,
    colliders: bool,
    districts: bool,
    road_start: Option<u32>,
}
fn actor_effect(
    map: &WorldMap,
    id: u32,
    session: Option<&play::Session>,
    resident: Option<xrack_ecs::Entity>,
) -> Option<xrack_game::effects::ParticleEffect> {
    if let Some(session) = session {
        let e = resident.or_else(|| session.entity(id))?;
        session
            .runtime
            .app
            .world
            .get::<xrack_game::effects::ParticleEffect>(e)
            .cloned()
    } else {
        play::read(map, id, workbench::effects::NAME)
    }
}
use crate::dimensions;
fn project(map: &WorldMap, [x, y]: [f64; 2]) -> io::Result<[u32; 2]> {
    let (w, h, scale) = dimensions(map);
    let px = ((x - 360.) / 20. * scale + w / 2.).round();
    let py = ((y - 240.) / 20. * scale + h / 2.).round();
    if !(0.0..w).contains(&px) || !(0.0..h).contains(&py) {
        return Err(invalid("Outside map"));
    }
    Ok([px as u32, py as u32])
}
fn soil_color(material: Surface) -> [f32; 3] {
    match material {
        Surface::Grass => [42., 73., 65.],
        Surface::Water => [17., 68., 104.],
        Surface::Bridge => [157., 128., 74.],
        Surface::Road => [100., 143., 137.],
        Surface::Earth => [69., 83., 87.],
        Surface::Rock => [46., 57., 68.],
    }
}
fn texture_patch(t: &xrack_game::terrain::Terrain, patch: [usize; 4]) -> Vec<u8> {
    let [x, z, u, v] = patch;
    let step = xrack_game::partition::scenery::TEXELS;
    terrain_pixels(t, patch, [(u - x) * step, (v - z) * step])
}
fn terrain_pixels(
    t: &xrack_game::terrain::Terrain,
    [x0, z0, x1, z1]: [usize; 4],
    [width, height]: [usize; 2],
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(width * height * 4);
    let noise = |x: usize, z: usize| {
        let mut seed = (x as u32).wrapping_mul(0x7feb352d) ^ (z as u32).wrapping_mul(0x846ca68b);
        seed = (seed ^ (seed >> 16)).wrapping_mul(0x85ebca6b);
        (seed >> 24) as f32 / 255. - 0.5
    };
    let coords = |i: usize, a: usize, b: usize, size: usize| {
        let q = (i * 2 + 1) * (b - a);
        (a + i * (b - a) / size, a * 8 + q * 4 / size)
    };
    for j in 0..height {
        for i in 0..width {
            let (col, x) = coords(i, x0, x1, width);
            let (row, z) = coords(j, z0, z1, height);
            let material = t.surfaces()[row * t.size()[0] + col];
            let color = t
                .paint_color(row * t.size()[0] + col, soil_color)
                .unwrap_or_else(|| soil_color(material));
            let px = x + if (z / 22).is_multiple_of(2) { 17 } else { 0 };
            let tile = if matches!(material, Surface::Earth | Surface::Rock) {
                if px % 34 == 0 || z % 22 == 0 {
                    -0.23
                } else {
                    0.19 * noise(px / 34, z / 22)
                }
            } else {
                0.13 * noise(col, row)
            };
            let light = 1. + tile + 0.11 * noise(x, z) + 0.08 * noise(x / 4, z / 4);
            bytes.extend(color.map(|v| (light * v) as u8));
            bytes.push(255);
        }
    }
    bytes
}
fn terrain_mesh(map: &WorldMap) -> io::Result<MeshAsset3D> {
    let Some(t) = map.scene.terrain.as_ref() else {
        return Ok(Default::default());
    };
    if map.scene.scenery.is_some() {
        return Ok(Default::default());
    }
    let [cols, rows] = t.size();
    let size = [cols, rows].map(|v| (v * 8).min(1024));
    let pixels = terrain_pixels(t, [0, 0, cols, rows], size);
    t.textured_mesh(size.map(|n| n as u32), pixels)
}
// Hierarchy is parent-first. An explicit child selection is only lifted
// once if its ancestor is selected as well.
fn lift_subtrees(
    inspector: &inspector::Inspector,
    map: &mut WorldMap,
    group: &[u32],
    lift: i32,
) -> io::Result<()> {
    if lift == 0 {
        return Ok(());
    }
    let mut ids: std::collections::BTreeSet<_> = group.iter().copied().collect();
    for (key, _) in map.hierarchy() {
        if map.scene.parent_id(key).is_some_and(|p| ids.contains(&p)) {
            ids.insert(key);
        }
    }
    for key in ids {
        inspector.update(map, key, "Motion", Some(FieldEdit::Adjust("height", lift)))?;
    }
    Ok(())
}

struct ViewDrag {
    tool: Option<u8>,
    camera: OrbitRig,
    gizmo: tool_windows::Gizmo,
    start: [f64; 2],
    end: [f64; 2],
}

fn drag_object(
    inspector: &inspector::Inspector,
    map: &mut WorldMap,
    target: u32,
    group: &[u32],
    drag: ViewDrag,
) -> io::Result<()> {
    let ViewDrag {
        tool,
        camera,
        gizmo,
        start: a,
        end: b,
    } = drag;
    let dx = (b[0] - a[0]) * gizmo.gain();
    let dy = (b[1] - a[1]) * gizmo.gain();
    if (b[0] - a[0]).hypot(b[1] - a[1]) < 3. {
        return Ok(());
    }
    if let Some(mode @ (1 | 2)) = tool {
        let quantize = |value: i32, step: i32| {
            if gizmo.snap {
                (f64::from(value) / f64::from(step)).round() as i32 * step
            } else {
                value
            }
        };
        for &id in group {
            let current = play::appearance(map, id);
            let mut set = |field: &str,
                           old: i32,
                           delta: i32,
                           min: i32,
                           max: i32,
                           step: i32|
             -> io::Result<()> {
                if delta == 0 {
                    return Ok(());
                }
                let n = quantize(old.saturating_add(delta).clamp(min, max), step).clamp(min, max);
                if n != old {
                    inspector.update(
                        map,
                        id,
                        "Appearance",
                        Some(FieldEdit::Set(field, &n.to_string())),
                    )?;
                }
                Ok(())
            };
            if mode == 1 {
                set(
                    "pitch",
                    current.pitch,
                    (dy / 3.).round() as i32,
                    -180,
                    180,
                    gizmo.angle(),
                )?;
                set(
                    "yaw",
                    current.yaw,
                    (dx / 3.).round() as i32,
                    -360,
                    360,
                    gizmo.angle(),
                )?;
            } else {
                set(
                    "scale",
                    current.scale,
                    (dx / 2.).round() as i32,
                    25,
                    300,
                    gizmo.size(),
                )?;
            }
        }
        return Ok(());
    }
    if tool == Some(6) {
        let point = map
            .objects
            .iter()
            .find(|p| p.id == target)
            .ok_or_else(|| invalid("Object not found"))?;
        let n = camera.along_axis_at(play::position(map, point), 1, [dx, dy]);
        return lift_subtrees(inspector, map, group, n.round() as i32);
    }
    let delta = plane_translation(map, tool, camera, target, gizmo, a, b)?;
    map.move_subtrees(group, delta)
}
fn plane_translation(
    map: &WorldMap,
    tool: Option<u8>,
    camera: OrbitRig,
    target: u32,
    gizmo: tool_windows::Gizmo,
    a: [f64; 2],
    b: [f64; 2],
) -> io::Result<[i64; 2]> {
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let delta = if tool.is_some() {
        let k = dimensions(map).2;
        let point = map
            .objects
            .iter()
            .find(|p| p.id == target)
            .ok_or_else(|| invalid("Object not found"))?;
        let position = play::position(map, point);
        let ground = if let Some(axis @ 5..=7) = tool {
            let which = usize::from(axis - 5);
            let dir = gizmo.direction(map, target, which);
            let n = camera.along_direction(position, dir, [dx, dy]) * gizmo.gain() * k;
            if gizmo.local {
                let step = if gizmo.snap {
                    f64::from(gizmo.step(map.tile_size[which / 2]))
                } else {
                    1.
                };
                let units = (n / step).round() * step;
                return Ok([dir[0], dir[2]].map(|d| (d * units).round() as i64));
            }
            [dir[0] * n / k, dir[2] * n / k]
        } else {
            let at = |p| {
                camera
                    .intersect_plane(p, position[1])
                    .ok_or_else(|| invalid("View ray misses drag plane"))
            };
            let start = at(a)?;
            let end = at(b)?;
            [
                (end[0] - start[0]) * gizmo.gain(),
                (end[1] - start[1]) * gizmo.gain(),
            ]
        };
        ground.map(|v| (v * k).round() as i64)
    } else {
        let start = project(map, a)?;
        let end = project(map, b)?;
        std::array::from_fn(|i| {
            ((f64::from(end[i]) - f64::from(start[i])) * gizmo.gain()).round() as i64
        })
    };
    let delta = if gizmo.snap {
        let at = map
            .objects
            .iter()
            .find(|o| o.id == target)
            .ok_or_else(|| invalid("Object not found"))?
            .at;
        std::array::from_fn(|i| {
            if delta[i] == 0 {
                0
            } else {
                let step = i64::from(gizmo.step(map.tile_size[i]));
                let pos = i64::from(at[i]);
                ((pos + delta[i]) as f64 / step as f64).round() as i64 * step - pos
            }
        })
    } else {
        delta
    };
    Ok(delta)
}
fn route_screen(preview: bool, camera: OrbitRig, [x, y, z]: [f64; 3]) -> [f64; 2] {
    if preview {
        camera.project([x, y, z])
    } else {
        [360. + x * 20., 240. + z * 20.]
    }
}
impl Editor {
    /// Use the committed map for picking throughout a drag. Each preview
    /// is relative to the original press, avoiding accumulated rounding.
    fn edit_route(
        &mut self,
        action: &str,
        start: [f64; 2],
        end: [f64; 2],
    ) -> io::Result<Option<&'static str>> {
        let Some(id) = self.selected else {
            return Ok(None);
        };
        let map = self.doc.current();
        let Some(obj) = map.objects.iter().find(|p| p.id == id) else {
            return Ok(None);
        };
        let [x, y, z] = play::position(map, obj);
        let route = play::patrol(map, id);
        let index = if self.placing {
            if action == "drag" {
                return Ok(Some("Click ground to add waypoint"));
            }
            route.as_ref().map_or(0, |r| r.points.len())
        } else {
            let Some(route) = route else { return Ok(None) };
            let Some(i) = route.points.iter().enumerate().rev().find_map(|(i, p)| {
                let [sx, sy] = route_screen(
                    self.preview,
                    self.camera,
                    [x + f64::from(p.x), y, z + f64::from(p.z)],
                );
                ((start[0] - sx).hypot(start[1] - sy) <= 11.).then_some(i)
            }) else {
                return Ok(None);
            };
            if (end[0] - start[0]).hypot(end[1] - start[1]) < 3. {
                if action == "canvas" {
                    self.inspector.select_page(i + 1);
                }
                return Ok(Some("Waypoint selected"));
            }
            i
        };
        let [sx, sy] = route_screen(self.preview, self.camera, [x, y, z]);
        let delta = [end[0] - sx, end[1] - sy];
        let [dx, dz] = if self.preview {
            let [tx, tz] = self
                .camera
                .intersect_plane(end, y)
                .ok_or_else(|| invalid("Cannot place waypoint from this view"))?;
            [tx - x, tz - z]
        } else {
            delta.map(|v| v / 20.)
        }
        .map(f64::round);
        let (w, h, scale) = dimensions(map);
        if (x + dx).abs() > w / (2. * scale) || (z + dz).abs() > h / (2. * scale) {
            return Err(invalid("Waypoint outside map"));
        }
        let keys = [format!("points[{index}].x"), format!("points[{index}].z")];
        let values = [dx.to_string(), dz.to_string()];
        let mut edits = Vec::new();
        if self.placing {
            if index == 0 {
                edits.push(FieldEdit::Set("points.len", "0"));
            }
            edits.push(FieldEdit::List("points", ListEdit::Insert(index)));
        }
        for i in 0..2 {
            edits.push(FieldEdit::Set(&keys[i], &values[i]));
        }
        let apply = |map: &mut WorldMap| self.inspector.edit_many(map, id, "Patrol", &edits);
        if action == "drag" {
            let mut draft = map.clone();
            apply(&mut draft)?;
            self.drag = Some((id, draft));
            return Ok(Some("Release to apply waypoint. Drag outside to cancel"));
        }
        self.doc.edit(apply)?;
        self.inspector.select_page(index + 1);
        Ok(Some(if self.placing {
            "Waypoint added. Click to add another or press Esc to finish."
        } else {
            "Waypoint moved"
        }))
    }

    fn document(
        path: &Path,
        new: bool,
        registry: &Registry,
    ) -> io::Result<(MapFile, History<WorldMap>)> {
        Self::level_document(path, new, registry, false)
    }
    fn level_document(
        path: &Path,
        new: bool,
        registry: &Registry,
        streaming: bool,
    ) -> io::Result<(MapFile, History<WorldMap>)> {
        let mut file = MapFile::new(path);
        let loaded = if streaming {
            file.load_streaming(|_| Ok(()))
        } else {
            file.load(|_| Ok(()))
        };
        let doc = match loaded {
            Ok(map) => {
                map.validate_components(registry)?;
                let mut h = History::new(map, 64);
                h.mark_saved();
                h
            }
            Err(e) if new && e.kind() == io::ErrorKind::NotFound => {
                History::new(starter(registry)?, 64)
            }
            Err(e) => return Err(e),
        };
        Ok((file, doc))
    }
    fn new(path: &Path, imports: &[PathBuf], profile: GameProfile) -> io::Result<Self> {
        let (sources, assets) = project::import(imports)?;
        let (file, doc) = Self::document(path, true, &profile)?;
        Self::from_document(file, doc, sources, assets, profile)
    }
    fn from_document(
        file: MapFile,
        doc: History<WorldMap>,
        sources: xrack_assets::AssetDatabase,
        assets: BTreeMap<String, MeshAsset3D>,
        profile: GameProfile,
    ) -> io::Result<Self> {
        let mut inspector = inspector::Inspector::new(profile)?;
        inspector.assets(assets.keys().cloned());
        let images = project::images(&sources)?;
        inspector.images(images.keys().cloned());
        let mut palette: Vec<_> = assets.keys().cloned().collect();
        for class in ["spawn", "goal", "oak", "camp", "gate"]
            .into_iter()
            .chain(doc.current().objects.iter().map(|o| o.kind.as_str()))
        {
            if !palette.iter().any(|k| k == class) {
                palette.push(class.into());
            }
        }
        let selected = doc.current().objects.first().map(|o| o.id);
        Ok(Self {
            links: Default::default(),
            pending_import: None,
            impact: None,
            surfaces: Default::default(),
            images,
            copied_material: None,
            copied_parent: None,
            prefs: Default::default(),
            nav: Default::default(),
            work: Default::default(),
            packages: Default::default(),
            plugins: vec![Box::new(plugins::Align)],
            streamed: Default::default(),
            playtest: None,
            plugin: 0,
            tools: Default::default(),
            tree_model: Default::default(),
            levels: Default::default(),
            panels: Default::default(),
            bench: Default::default(),
            film: Default::default(),
            motion_monitor: Default::default(),
            edited_models: Default::default(),
            resident_view: Default::default(),
            mix_grids: Default::default(),
            foot_locks: Default::default(),
            empty_mix: Default::default(),
            empty_joints: Default::default(),
            file,
            peer: None,
            review_edits: None,
            offline: false,
            asset_cache: None,
            reload: None,
            watch: None,
            doc,
            assets,
            sources,
            palette,
            marked_assets: Default::default(),
            usage_index: Default::default(),
            search_index: Default::default(),
            selected,
            brush: None,
            linking: false,
            preview: false,
            confirm: false,
            properties: false,
            catalog: false,
            result_page: 0,
            multiple: false,
            selected_set: Default::default(),
            clipboard: None,
            placing: false,
            inspector,
            tool: 0,
            deck: Default::default(),
            layer_tools: Default::default(),
            details_window: Default::default(),
            lab: None,
            remote: None,
            predicted: None,
            world_view: Default::default(),
            forest: Default::default(),
            projection_model: Default::default(),
            camera: Default::default(),
            camera_drag: None,
            drag: None,
            colliders: false,
            road_start: None,
            districts: false,
            session: None,
        })
    }
    fn targets(&self, id: u32) -> Vec<u32> {
        if self.multiple && self.selected_set.contains(&id) {
            self.selected_set.iter().copied().collect()
        } else {
            vec![id]
        }
    }
    fn edit_field(&mut self, id: u32, edit: FieldEdit<'_>) -> io::Result<()> {
        if let Some(session) = &mut self.session {
            return crate::desktop::play::edit(session, &self.inspector, id, edit);
        }
        let ids = self.targets(id);
        self.doc.edit(|map| {
            // A mixed switch or enum should converge on one choice, whereas
            // numeric +/- buttons retain the differences between targets.
            if let FieldEdit::Adjust(key, _) = edit
                && ids.len() > 1
                && self.inspector.mixed_choice(key)
            {
                let name = self.inspector.name();
                self.inspector.update(map, id, name, Some(edit))?;
                let value = map
                    .scene
                    .components(id)
                    .and_then(|data| data.get(name))
                    .and_then(|fields| fields.get(key))
                    .cloned()
                    .ok_or_else(|| invalid("Missing component field"))?;
                for target in ids.into_iter().filter(|other| *other != id) {
                    self.inspector
                        .update(map, target, name, Some(FieldEdit::Set(key, &value)))?;
                }
                return Ok(());
            }
            for id in ids {
                self.inspector
                    .update(map, id, self.inspector.name(), Some(edit))?;
            }
            Ok::<_, io::Error>(())
        })?;
        Ok(())
    }
    fn pick_handle(&self, at: [f64; 2]) -> Option<(u32, u8)> {
        if self.tool != 0 || !self.preview || self.linking || self.work.helpers_hidden {
            return None;
        }
        let id = self.selected?;
        if self.layer_tools.hidden.contains(&id) {
            return None;
        }
        let map = self.doc.current();
        let obj = map.objects.iter().find(|p| p.id == id)?;
        if !self.region().contains(obj.at) {
            return None;
        }
        let pos = self
            .joint_handle(map)
            .map_or_else(|| play::position(map, obj), |v| v.0);
        if !(0.01..=1000.).contains(&self.camera.depth(pos)) {
            return None;
        }
        let center = self.camera.project(pos);
        (0..3).find_map(|i| {
            let tip = if self.joint_handle(map).is_some() {
                self.camera.handle_at(pos, i)
            } else {
                self.camera
                    .direction_handle(pos, self.gizmo().direction(map, id, i))
            };
            if tip == [0.; 2] {
                return None;
            }
            ((at[0] - center[0] - tip[0]).hypot(at[1] - center[1] - tip[1]) <= 9.)
                .then_some((id, 5 + i as u8))
        })
    }
    fn validate_playtest(&self) -> io::Result<()> {
        if self.pending_import.is_some() {
            return Err(invalid("Wait for import or cancel the batch"));
        }
        self.inspector.validate(self.doc.current())?;
        self.validate_plugins(self.doc.current())?;
        workbench::motion::validate(self.doc.current(), &self.assets)?;
        Ok(())
    }

    fn handle(&mut self, action: &str, a: [f64; 2], b: [f64; 2]) -> io::Result<&'static str> {
        if self.pending_import.is_some()
            && matches!(action, "save" | "save-all" | "play" | "bundle" | "export")
        {
            return Err(invalid("Wait for import or cancel the batch"));
        }
        let command = workspace::Command::decode(action, a, b)?;
        if self.bench.solo.is_some()
            && matches!(
                action,
                "show-all"
                    | "load"
                    | "recover"
                    | "cell-focus"
                    | "scene-change"
                    | "open-scene"
                    | "play"
            )
        {
            self.leave_prefab();
        }
        if let Some(peer) = self.peer.as_mut() {
            if matches!(action, "lease" | "release") {
                let key = self
                    .assets
                    .keys()
                    .nth(self.panels.asset)
                    .ok_or_else(|| invalid("Select an asset"))?;
                let record = self
                    .sources
                    .source(key)
                    .ok_or_else(|| invalid("Model not imported"))?;
                let root = self
                    .asset_cache
                    .as_ref()
                    .ok_or_else(|| invalid("Shared projects only"))?
                    .path()
                    .canonicalize()?;
                let name = record
                    .file
                    .strip_prefix(root)
                    .ok()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| invalid("Asset outside project"))?
                    .replace('\\', "/");
                peer.reserve_asset(&name, action == "lease")?;
                return Ok("Waiting for server asset lock");
            }
            if matches!(
                action,
                "watch"
                    | "load"
                    | "open-scene"
                    | "new-scene"
                    | "duplicate-scene"
                    | "scene-change"
                    | "restore-game"
                    | "save-game"
            ) {
                return Err(invalid("Only the shared map is editable"));
            }
        }
        self.drag = None;
        self.camera_drag = None;
        if !matches!(
            action,
            "select" | "canvas" | "road" | "tick" | "watch" | "drag"
        ) {
            self.road_start = None;
        }
        if self.preview
            && self.session.is_none()
            && matches!(action, "canvas" | "drag")
            && matches!(self.tool, 3 | 4)
            && !self.linking
        {
            let mut camera = self.camera;
            let delta = [b[0] - a[0], b[1] - a[1]];
            if self.tool == 3 {
                camera.orbit(delta);
            } else {
                camera.pan(delta);
            }
            if action == "drag" {
                self.camera_drag = Some(camera);
            } else {
                self.camera = camera;
            }
            return Ok("Camera updated");
        }
        if !matches!(action, "canvas" | "drag" | "waypoint" | "cancel-drag") {
            self.placing = false;
        }
        if matches!(action, "canvas" | "drag")
            && self.session.is_none()
            && !self.linking
            && self.brush.is_none()
            && self.road_start.is_none()
            && self.properties
            && self.inspector.name() == "Patrol"
            && let Some(message) = self.edit_route(action, a, b)?
        {
            return Ok(message);
        }
        if matches!(action, "drag" | "canvas")
            && self.brush.is_none()
            && self.road_start.is_none()
            && let Some(message) = self.move_anchor(action, a, b)?
        {
            return Ok(message);
        }
        if action == "drag" && self.brush.is_some() {
            return Ok("Release to place asset");
        }
        if action == "drag" && self.preview && self.session.is_none() && !self.linking {
            let (id, tool) = match self.pick_handle(a) {
                Some(v) => v,
                None => (
                    play::pick(
                        self.doc.current(),
                        self.region(),
                        &self.layer_tools.hidden,
                        a,
                        self.camera,
                    )?,
                    self.tool,
                ),
            };
            let mut draft = self.doc.current().clone();
            drag_object(
                &self.inspector,
                &mut draft,
                id,
                &self.targets(id),
                ViewDrag {
                    tool: Some(tool),
                    camera: self.camera,
                    gizmo: self.gizmo(),
                    start: a,
                    end: b,
                },
            )?;
            self.drag = Some((id, draft));
            return Ok("Release to apply transform. Drag outside to cancel");
        }
        if matches!(action, "drag" | "cancel-drag") {
            return Ok("Draft unchanged");
        }
        let confirm = std::mem::take(&mut self.confirm);
        if let Some(command) = command {
            let message = self.execute(command)?;
            self.reconcile_selection();
            return Ok(message);
        }
        let key = a[0] as u32;
        if action.starts_with("graph-") {
            return self.graph_action(action, a, b);
        }
        match action {
            "sample" | "peak" | "follow" | "render-graph" | "render-node" | "panel"
            | "close-panel" | "scene-page" | "open-scene" | "browse-asset" | "bind-asset"
            | "logic-view" | "animation-view" | "tune" | "rule" | "condition" | "task"
            | "enable-rule" | "add-rule" | "raise-rule" | "lower-rule" | "remove-rule" => {
                return self.panel_action(action, a);
            }
            "rule-page" => {
                let count = self
                    .selected
                    .and_then(|id| {
                        play::read::<xrack_game::brain::Brain>(self.doc.current(), id, "Brain")
                    })
                    .map_or(0, |b| b.rules.len());
                let pages = count.div_ceil(4).max(1);
                self.panels.rule = ((self.panels.rule / 4) as i64 + a[0] as i64)
                    .rem_euclid(pages as i64) as usize
                    * 4;
                return Ok("Rule page switched");
            }
            "scene-change" => {
                let index = self.levels.catalog.next(self.levels.index, a[0] as i32);
                self.switch_level(index)?;
                return Ok("Scene switched, Play starts at the first frame of the new scene");
            }
            "new-scene" | "duplicate-scene" if self.session.is_none() => {
                self.add_level(action == "duplicate-scene")?;
                return Ok("Scene created. Save to update project or export all scenes");
            }
            "bundle" if self.session.is_none() => {
                let dest = project::destination(self.file.path(), "desktop")?;
                project::bundle(self, &dest)?;
                return Ok("Desktop player built beside map");
            }
            "catalog" => {
                self.properties = true;
                self.catalog = !self.catalog;
                self.result_page = 0;
                return Ok("Find component or property, ◆ indicates attached");
            }
            "search" => {
                self.result_page = 0;
                return Ok("Components filtered");
            }
            "results-prev" => {
                self.result_page = self.result_page.saturating_sub(1);
                return Ok("Previous");
            }
            "results-next" => {
                self.result_page += 1;
                return Ok("Next");
            }
            "pick-component" => {
                self.inspector.choose(key as usize)?;
                self.catalog = false;
                self.properties = true;
                return Ok("Component selected");
            }
            "restore-game" => {
                let preview = self.session.as_ref().and_then(|s| s.preview_dir.clone());
                let path = preview.as_ref().map_or_else(
                    || self.file.path().with_extension("xrsave"),
                    |d| d.path().join("preview.xrsave"),
                );
                let mut restored =
                    self.inspector
                        .profile()
                        .load(self.doc.current(), &path, self.debug_plan())?;
                restored.preview_dir = preview;
                self.inspector.validate(&restored.scene)?;
                if self.selected.is_none_or(|k| restored.entity(k).is_none()) {
                    self.selected = restored.scene.objects.first().map(|p| p.id);
                }
                self.session = Some(restored);
                self.panels.mode = 0;
                self.multiple = false;
                self.selected_set.clear();
                self.brush = None;
                self.linking = false;
                return Ok("Save restored, Paused");
            }
            _ => {}
        }
        if let Some(session) = &mut self.session {
            match action {
                "ally" => {
                    let key = session
                        .hero()
                        .and_then(|e| {
                            session
                                .runtime
                                .app
                                .world
                                .get::<xrack_game::map::Placement>(e)
                        })
                        .ok_or_else(|| invalid("Missing player"))?
                        .id;
                    if session
                        .runtime
                        .app
                        .world
                        .query::<xrack_game::spawn::Spawned>()
                        .filter(|(_, s)| s.prototype == key)
                        .count()
                        >= 63
                    {
                        return Err(invalid("Formation full"));
                    }
                    let id = session.spawn(key)?;
                    self.selected = Some(id);
                    return Ok("Player copy created. Click ground to move formation");
                }
                "spawn" => {
                    let source = self.selected.ok_or_else(|| invalid("Select a prototype"))?;
                    let key = session.spawn(source)?;
                    self.selected = Some(key);
                    return Ok("Instance created, Recycled objects leave simulation");
                }
                "keep-spawn" => {
                    if self.peer.is_some() {
                        return Err(invalid("Keep spawned objects in a local draft only"));
                    }
                    let id = self
                        .selected
                        .ok_or_else(|| invalid("Select a spawned copy"))?;
                    let profile = self.inspector.profile();
                    let name = format!(
                        "Runtime {:02}",
                        self.doc.current().scene.prefabs().len() + 1
                    );
                    let (map, key) = session.keep_spawn(self.doc.current(), id, Some(name))?;
                    self.inspector.validate(&map)?;
                    profile.start(&map, Default::default())?;
                    self.doc.transaction("Keep spawned prefab", |draft| {
                        *draft = map;
                        Ok::<_, io::Error>(())
                    })?;
                    self.selected = Some(key);
                    self.session = None;
                    return Ok("Spawn saved to the draft as a prefab. Simulation stopped");
                }
                "retire" => {
                    let key = self
                        .selected
                        .ok_or_else(|| invalid("Select an object first"))?;
                    self.selected = Some(session.retire(key)?);
                    return Ok("Instance recycled");
                }
                "cast" => {
                    session.cast()?;
                    return Ok("Ability queued for next tick");
                }
                "reload-logic" => {
                    if self.doc.dirty() {
                        return Err(invalid("Save or undo draft edits first"));
                    }
                    let (file, doc) =
                        Self::document(self.file.path(), false, self.inspector.registry())?;
                    self.inspector.validate(doc.current())?;
                    session.reload_logic(self.doc.current(), doc.current())?;
                    self.file = file;
                    self.doc = doc;
                    if let Some(watch) = &mut self.watch {
                        watch.saved(self.file.path());
                    }
                    return Ok("Logic refreshed. Keep progress and active entities");
                }
                "save-game" => {
                    if let Some(d) = &session.preview_dir {
                        session.save(self.doc.current(), &d.path().join("preview.xrsave"))?;
                        return Ok("Cell preview progress saved temporarily");
                    }
                    session.save(
                        self.doc.current(),
                        &self.file.path().with_extension("xrsave"),
                    )?;
                    return Ok("Saved beside map .xrsave Progress");
                }
                "live" => {
                    session.live = !session.live;
                    self.properties = true;
                    if session.live {
                        session.runtime.app.pause(true);
                    }
                    return Ok(if session.live {
                        "Debugging live world, Draft stays unchanged"
                    } else {
                        "Live debug ended"
                    });
                }
                "adjust" if session.live => {
                    let id = self
                        .selected
                        .ok_or_else(|| invalid("Select an object first"))?;
                    let path = self.inspector.field(key as usize)?;
                    play::edit(
                        session,
                        &self.inspector,
                        id,
                        FieldEdit::Adjust(&path, if a[1] < 0. { -1 } else { 1 }),
                    )?;
                    return Ok("Live world updated");
                }
                "cancel" | "stop" => {
                    self.session = None;
                    if self
                        .selected
                        .is_some_and(|id| !self.doc.current().objects.iter().any(|p| p.id == id))
                    {
                        self.selected = self.doc.current().objects.first().map(|p| p.id);
                    }
                    return Ok("Play stopped, Draft unchanged");
                }
                "canvas" => {
                    session.direct(self.doc.current(), self.preview.then_some(self.camera), b)?;
                    return Ok("Move target set");
                }
                "restart" => {
                    let plan = session.actors.monitor.plan.clone();
                    if let Some(d) = session.preview_dir.clone() {
                        let map = project::stream_map(
                            self.doc.current(),
                            self.inspector.registry(),
                            &d.path().join("preview.tmj"),
                        )?;
                        let mut next = self.inspector.profile().start(&map, plan)?;
                        next.preview_dir = Some(d);
                        self.session = Some(next);
                        self.panels.mode = 0;
                        return Ok("Cell preview restarted");
                    }
                    self.session = Some(self.inspector.profile().start(self.doc.current(), plan)?);
                    self.panels.mode = 0;
                    return Ok("Restarted play");
                }
                "pause" => {
                    session.runtime.app.pause(!session.runtime.app.paused());
                    if !session.runtime.app.paused() {
                        session.live = false;
                    }
                    return Ok(if session.runtime.app.paused() {
                        "Paused, Inspect frame by frame"
                    } else {
                        "Resume"
                    });
                }
                "tick" | "step" => {
                    if action == "step" {
                        session.runtime.app.pause(true);
                    } else if session.runtime.app.paused() {
                        return Ok("Paused");
                    }
                    if let Err(e) = session.step() {
                        session.runtime.app.pause(true);
                        return Err(io::Error::other(e));
                    }
                    if let Some((id, node)) =
                        self.motion_monitor.collect(session, self.levels.index)
                    {
                        self.selected = Some(id);
                        self.panels.mode = 6;
                        self.panels.graph = nodes::Selection {
                            object: Some(id),
                            node,
                            ..Default::default()
                        };
                        return Ok("Animation breakpoint hit, Frame complete");
                    }
                    return Ok("");
                }
                "model" | "flat" | "select" | "properties" | "next" | "prev" | "component"
                | "field-page" | "colliders" => {}
                _ => return Err(invalid("Stop play to edit draft")),
            }
        }
        match action {
            "multi" => {
                self.multiple = !self.multiple;
                self.selected_set.clear();
                if self.multiple
                    && let Some(id) = self.selected
                {
                    self.selected_set.insert(id);
                }
                return Ok(
                    "Select several objects to edit them together. Open Arrange to preview alignment, spacing and parenting.",
                );
            }
            "watch" => {
                self.watch = if self.watch.is_some() {
                    None
                } else {
                    Some(watch::Watch::new(self.file.path(), &self.sources))
                };
                return Ok(if self.watch.is_some() {
                    "Hot reload on, Unsaved map edits are kept as drafts"
                } else {
                    "Hot reload off"
                });
            }
            "refresh-assets" => {
                let models = project::models(&self.sources)?;
                let images = project::images(&self.sources)?;
                for (_, map) in self.documents() {
                    workbench::motion::validate(map, &models)?;
                }
                self.assets = models;
                self.images = images;
                self.forest = Default::default();
                self.edited_models = Default::default();
                self.surfaces = Default::default();
                return Ok("Model and materials reimported, Draft unchanged");
            }
            "play" => {
                self.multiple = false;
                self.selected_set.clear();
                self.validate_playtest()?;
                self.session = Some(
                    self.inspector
                        .profile()
                        .start(self.doc.current(), self.debug_plan())?,
                );
                if let Some(s) = &mut self.session {
                    s.runtime
                        .set_profiling(self.panels.mode == 3 || self.panels.detached);
                }
                self.brush = None;
                self.linking = false;
                return Ok("");
            }
            "component" => self.inspector.turn(a[0] as i32),
            "field-page" => self.inspector.turn_page(a[0] as i32),
            "colliders" => {
                self.colliders = !self.colliders;
                self.preview = true;
            }
            "zoom" => {
                self.camera.zoom(if a[0] > 0. { 0.8 } else { 1.25 });
            }
            "projection" => {
                self.camera.set_perspective(!self.camera.perspective());
            }
            "camera-reset" => {
                self.camera = Default::default();
                self.tool = 0;
            }
            "camera-focus" => {
                let map = self.doc.current();
                let p = map
                    .objects
                    .iter()
                    .find(|o| Some(o.id) == self.selected)
                    .ok_or_else(|| invalid("Select an object first"))?;
                self.work.hidden.remove(&p.id);
                let at = play::position(map, p);
                self.camera.focus(at);
                self.deck.center(at);
                self.tool = 0;
            }
            "tool" => {
                self.tool = key.min(7) as u8;
                self.linking = false;
                self.brush = None;
                return Ok(match self.tool {
                    1 => "Drag horizontally to rotate. Drag vertically to pitch",
                    3 => "Drag canvas to orbit",
                    4 => "Drag canvas to pan",
                    5..=7 => "Drag on the model along the selected world axis",
                    2 => "Drag horizontally on model to scale, per 2 pixels 1%",
                    _ => "Drag model to move subtree",
                });
            }
            "filter-assets" | "filter-fields" => return Ok("Filtered"),
            "properties" => {
                self.properties = !self.properties;
                self.catalog = false;
            }
            "export" => {
                let output = self.file.path().with_extension("xrgame");
                if output.exists() {
                    return Err(invalid(
                        "Export directory already exists. Move the package or choose a new folder with --export.",
                    ));
                }
                self.export(&output)?;
                return Ok("Created a .xrgame project beside the map. Open it with --project.");
            }
            "load" => {
                if self.doc.dirty() && !confirm {
                    self.confirm = true;
                    return Ok("Click again to reload, Discard unsaved changes");
                }
                let (file, h) = Self::document(self.file.path(), false, self.inspector.registry())?;
                self.inspector.validate(h.current())?;
                for point in &h.current().objects {
                    if !self.palette.contains(&point.kind) {
                        self.palette.push(point.kind.clone())
                    }
                }
                if let Some(watch) = &mut self.watch {
                    watch.saved(file.path());
                }
                self.file = file;
                self.doc = h;
                self.selected = None;
            }
            "districts" => {
                self.districts = !self.districts;
                self.road_start = None;
                return Ok(if self.districts {
                    "Show cells and lane directions"
                } else {
                    "Hide cells and roads"
                });
            }
            "road" => {
                if self.road_start.take().is_some() {
                    return Ok("Link canceled");
                }
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select a road start first"))?;
                self.road_start = Some(id);
                self.linking = false;
                self.brush = None;
                self.multiple = false;
                self.districts = true;
                return Ok("Select the end to create a one-way lane, Esc Cancel");
            }
            "flat" | "model" => {
                self.road_start = None;
                self.preview = action == "model";
            }
            "cancel" => {}
            "content-search" => return Ok("Choose an asset to place in the viewport"),
            "content-users" => {
                self.locate_users(key as usize)?;
                return Ok("Objects using this asset selected");
            }
            "content-bind" => {
                let name = self
                    .palette
                    .get(key as usize)
                    .ok_or_else(|| invalid("Select a model"))?;
                self.panels.asset = self
                    .assets
                    .keys()
                    .position(|k| k == name)
                    .ok_or_else(|| invalid("Only model assets can be applied"))?;
                return self.panel_action("bind-asset", a);
            }
            "asset" => {
                if a[0] < 0.
                    || key as usize >= self.palette.len() + self.doc.current().scene.prefabs().len()
                {
                    return Err(invalid("Asset removed"));
                }
                self.brush = Some(key as usize);
                self.tool = 0;
                self.panels.mode = 0;
                self.linking = false;
                return Ok("Click canvas to place, Esc Cancel");
            }
            "drop" | "canvas" if action == "drop" || self.brush.is_some() => {
                let index = if action == "drop" {
                    key as usize
                } else {
                    self.brush.ok_or_else(|| invalid("Select an asset"))?
                };
                let at = self.ground_at(b)?;
                let mut id = None;
                self.doc.edit(|map| {
                    id = if let Some(name) = self.palette.get(index) {
                        Some(map.place(name, at)?)
                    } else {
                        map.instantiate(index - self.palette.len(), at)?
                            .first()
                            .copied()
                    };
                    map.validate()
                })?;
                self.selected = id;
                self.multiple = false;
                self.selected_set.clear();
            }
            "select" | "canvas" => {
                let target = if action == "select" {
                    key
                } else if self.preview {
                    if let Some((key, _)) = self.pick_handle(a) {
                        key
                    } else {
                        play::pick(
                            self.doc.current(),
                            self.region(),
                            &self.layer_tools.hidden,
                            a,
                            self.camera,
                        )?
                    }
                } else {
                    let p = project(self.doc.current(), a)?;
                    let (_, _, scale) = dimensions(self.doc.current());
                    let region = self.region();
                    let dist = |o: &xrack_game::map::Placement| {
                        f64::from(o.at[0].abs_diff(p[0])).hypot(f64::from(o.at[1].abs_diff(p[1])))
                    };
                    self.doc
                        .current()
                        .objects
                        .iter()
                        .filter(|o| {
                            region.contains(o.at)
                                && !self.layer_tools.hidden.contains(&o.id)
                                && dist(o) < scale * 0.75
                        })
                        .min_by(|a, b| dist(a).total_cmp(&dist(b)))
                        .ok_or_else(|| invalid("Select the marker center"))?
                        .id
                };
                if let Some(start) = self.road_start.take() {
                    self.doc.edit(|map| district::link(map, start, target))?;
                    self.selected = Some(target);
                    return Ok("One-way lane added, available in Junction Edit in properties");
                }
                if self.multiple && action == "select" {
                    if !self.selected_set.insert(target) {
                        self.selected_set.remove(&target);
                        self.selected = self.selected_set.last().copied();
                    } else {
                        self.selected = Some(target);
                    }
                    return Ok("Selection updated. Edit components in bulk");
                }
                if self.linking {
                    let id = self.selected.ok_or_else(|| invalid("No object selected"))?;
                    self.doc.edit(|map| map.reparent(id, Some(target)))?;
                } else {
                    if action == "canvas" && (a[0] - b[0]).hypot(a[1] - b[1]) >= 3. {
                        let tool = self
                            .preview
                            .then(|| self.pick_handle(a).map_or(self.tool, |(_, tool)| tool));
                        let group = self.targets(target);
                        let gizmo = self.gizmo();
                        if matches!(tool, Some(1 | 2 | 6)) {
                            self.doc.edit(|map| {
                                drag_object(
                                    &self.inspector,
                                    map,
                                    target,
                                    &group,
                                    ViewDrag {
                                        tool,
                                        camera: self.camera,
                                        gizmo,
                                        start: a,
                                        end: b,
                                    },
                                )
                            })?;
                        } else {
                            let delta = plane_translation(
                                self.doc.current(),
                                tool,
                                self.camera,
                                target,
                                gizmo,
                                a,
                                b,
                            )?;
                            self.doc.translate(&group, delta)?;
                        }
                    }
                    self.selected = Some(target);
                }
            }
            _ => {
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select an object first"))?;
                match action {
                    "reset-field" => {
                        let path = self.inspector.field(key as usize)?;
                        let targets = self.targets(id);
                        self.doc.transaction(
                            format!("Reset {}.{path}", self.inspector.name()),
                            |map| {
                                for &target in &targets {
                                    if map.scene.components(target).is_some_and(|data| {
                                        data.contains_key(self.inspector.name())
                                    }) {
                                        self.inspector.reset(map, target, &path)?;
                                    }
                                }
                                Ok::<_, io::Error>(())
                            },
                        )?;
                    }
                    "waypoint" if self.properties && self.inspector.name() == "Patrol" => {
                        self.placing = !self.placing;
                        self.brush = None;
                        self.linking = false;
                        return Ok(if self.placing {
                            "Click ground to add waypoint, Esc End"
                        } else {
                            "Path editing finished"
                        });
                    }
                    "drop-point" | "earlier" | "later"
                        if self.properties && self.inspector.name() == "Patrol" =>
                    {
                        let i = self
                            .inspector
                            .page()
                            .checked_sub(1)
                            .ok_or_else(|| invalid("Open Waypoints"))?;
                        let (edit, next) = match action {
                            "drop-point" => (ListEdit::Remove(i), i),
                            "earlier" if i > 0 => (ListEdit::Move { from: i, to: i - 1 }, i - 1),
                            "later" => (ListEdit::Move { from: i, to: i + 1 }, i + 1),
                            _ => return Err(invalid("Already first point")),
                        };
                        self.doc.edit(|map| {
                            self.inspector.update(
                                map,
                                id,
                                "Patrol",
                                Some(FieldEdit::List("points", edit)),
                            )
                        })?;
                        self.inspector.select_page(next + 1);
                    }
                    "adjust" => {
                        let field = self.inspector.field(key as usize)?;
                        self.edit_field(
                            id,
                            FieldEdit::Adjust(&field, if a[1] < 0. { -1 } else { 1 }),
                        )?;
                    }
                    "toggle-component" => {
                        let ids = self.targets(id);
                        let name = self.inspector.name();
                        let remove = self
                            .doc
                            .current()
                            .scene
                            .components(id)
                            .is_some_and(|d| d.contains_key(name));
                        self.doc.edit(|map| {
                            for key in ids {
                                if map
                                    .scene
                                    .components(key)
                                    .is_some_and(|d| d.contains_key(name))
                                    == remove
                                {
                                    self.inspector.toggle(map, key)?;
                                }
                            }
                            materials::validate(map)
                        })?;
                    }
                    "copy-component" => {
                        let name = self.inspector.name();
                        let data = self
                            .doc
                            .current()
                            .scene
                            .components(id)
                            .and_then(|d| d.get(name))
                            .ok_or_else(|| invalid("No component to copy"))?;
                        self.clipboard = Some((name.into(), data.clone()));
                        return Ok("Component copied. Select target to paste");
                    }
                    "paste-component" => {
                        let (name, data) = self
                            .clipboard
                            .as_ref()
                            .ok_or_else(|| invalid("Copy a component first"))?;
                        let ids = self.targets(id);
                        let registry = self.inspector.registry();
                        self.doc.edit(|map| {
                            for target in ids {
                                let mut record =
                                    map.scene.components(target).cloned().unwrap_or_default();
                                registry
                                    .attach_data(&mut record, name)
                                    .map_err(io::Error::other)?;
                                record.insert(name.clone(), data.clone());
                                map.set_components(target, record)?;
                            }
                            map.validate_references(registry)
                        })?;
                    }
                    "attach" => {
                        self.linking = true;
                        self.brush = None;
                        return Ok("Select a new parent. Keep world coordinates.");
                    }
                    "detach" => {
                        self.doc.edit(|map| map.reparent(id, None))?;
                    }
                    "delete" => {
                        self.doc.edit(|map| {
                            map.remove(id);
                            materials::validate(map)?;
                            map.validate()
                        })?;
                        self.selected = None;
                    }
                    "prefab" => {
                        self.doc.edit(|map| {
                            map.capture_hierarchy(
                                format!("Prefab {:02}", map.scene.prefabs().len() + 1),
                                id,
                                self.inspector.registry(),
                            )?;
                            map.validate()
                        })?;
                    }
                    "apply" => {
                        self.doc
                            .edit(|m| m.apply_registered(id, self.inspector.registry()))?;
                    }
                    "revert" => {
                        self.doc.edit(|m| m.reset_instance(id))?;
                    }
                    "unlink" => {
                        self.doc.edit(|m| {
                            if !m.scene.detach(id) {
                                return Err(invalid("No prefab linked to this object"));
                            }
                            m.validate()
                        })?;
                    }
                    "copy" => {
                        let mut created = None;
                        self.doc.edit(|map| {
                            let src = map
                                .get_mut(id)
                                .ok_or_else(|| invalid("Object not found"))?
                                .clone();
                            let delta = map.tile_size[0];
                            let x = if src.at[0] >= delta {
                                src.at[0] - delta
                            } else {
                                src.at[0].saturating_add(delta)
                            };
                            let copy = map.place(&src.kind, [x, src.at[1]])?;
                            map.reparent(copy, map.scene.parent_id(id))?;
                            if let Some(data) = map.scene.components(id).cloned() {
                                map.set_components(copy, data)?;
                            }
                            created = Some(copy);
                            map.validate()
                        })?;
                        self.selected = created;
                    }
                    _ => return Err(invalid("Unknown action")),
                }
            }
        }
        self.reconcile_selection();
        // An empty notice lets Studio display a localized hint for the active mode.
        Ok("")
    }
    fn reconcile_selection(&mut self) {
        self.brush = None;
        self.linking = false;
        let map = self
            .session
            .as_ref()
            .map_or(self.doc.current(), |s| &s.scene);
        if self
            .selected
            .is_some_and(|id| !map.objects.iter().any(|o| o.id == id))
        {
            self.selected = None;
        }
    }
    fn draw(&mut self, ui: &mut Studio, simulation_only: bool) {
        self.sync_viewport(ui);
        self.show_details_window(ui);
        self.draw_tools(ui);
        let hit = self.show_breakpoint(ui);
        let simulation_only = simulation_only && !hit;
        let source = self.source_cell();
        let temporary = self
            .session
            .as_ref()
            .and_then(|s| s.preview_dir.as_ref())
            .map(|d| d.path().join("preview.tmj"));
        let map_path = temporary.as_deref().unwrap_or(self.file.path());
        if let Some(session) = self.session.as_mut()
            && session.scene.scene.scenery.is_some()
        {
            let revision = session.runtime.app.world.revision();
            if !self.streamed.0.same_world(revision) {
                self.streamed = (revision, Default::default());
            }
            if let Err(e) = self.streamed.1.update(
                ui,
                world::ScenerySource {
                    scene: &session.scene,
                    registry: self.inspector.registry(),
                    assets: &self.assets,
                    path: map_path,
                },
                &mut session.runtime,
                source,
            ) {
                ui.set_scenery_error(e.to_string());
            }
        } else if !ui.get_terrain_tiles().is_empty()
            || !ui.get_static_ids().is_empty()
            || ui.get_distant_count() != 0
            || ui.get_deferred_cells() != 0
            || ui.get_scenery_pending() != 0
            || !ui.get_scenery_error().is_empty()
        {
            ui.set_terrain_tiles(vec![]);
            ui.set_scenery_pending(0);
            ui.set_static_ids(vec![]);
            ui.set_distant_batches(vec![]);
            ui.set_distant_count(0);
            ui.set_scenery_error(String::new());
            ui.set_high_tiles(0);
            ui.set_middle_tiles(0);
            ui.set_hlod_saved(0);
            ui.set_resident_kib(0);
            ui.set_deferred_cells(0);
            ui.set_cooked_proxies(0);
            ui.set_material_proxies(0);
        }
        self.sync_isolation(ui);
        self.draw_layers(ui);
        self.draw_paint(ui);
        self.draw_panel(ui);
        self.show_functions(ui);
        if hit {
            ui.invoke_show_xr_hit();
        }
        self.plugin_panel(ui);
        self.show_packages(ui);
        let film_time = self.film_time();
        let mut camera = self.camera_drag.unwrap_or(self.camera);
        if let Some(s) = self.session.as_ref()
            && let Some(frame) = film_time
            && let Some(pose) = s
                .scene
                .scene
                .cinematic
                .as_ref()
                .and_then(|film| film.camera_at(frame))
        {
            camera.restore(pose);
        }
        let [ex, ey, ez] = camera.eye();
        let [cx, cy, cz] = camera.center();
        ui.set_eye_x(ex);
        ui.set_eye_y(ey);
        ui.set_eye_z(ez);
        ui.set_aim_x(cx);
        ui.set_aim_y(cy);
        ui.set_aim_z(cz);
        ui.set_view_height(camera.height());
        let (w, _, scale) = dimensions(self.doc.current());
        let cell = self
            .doc
            .current()
            .scene
            .terrain
            .as_ref()
            .map_or(0.4, |t| w / scale / t.size()[0] as f64);
        ui.set_plant_pixels(camera.pixels_per_unit() / scale);
        ui.set_brush_pixels((cell * camera.pixels_per_unit()).clamp(1., 36.));
        ui.set_perspective(camera.perspective());
        ui.set_camera_fov(camera.field_of_view());
        let map = self.session.as_ref().map(|s| &s.scene).unwrap_or_else(|| {
            self.drag
                .as_ref()
                .map_or(self.doc.current(), |(_, draft)| draft)
        });
        if !simulation_only {
            self.publish_preferences(ui);
            let tabs: Vec<Entry> = self
                .levels
                .catalog
                .names()
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let dirty = if self.levels.index == i {
                        self.doc.dirty()
                    } else {
                        self.levels.parked.get(&i).is_some_and(|p| p.doc.dirty())
                    };
                    Entry {
                        slot: i as i64,
                        key: i as i64,
                        chosen: self.levels.index == i,
                        label: format!(
                            "{}{}{}",
                            if self.levels.catalog.entry() == i {
                                "★ "
                            } else {
                                ""
                            },
                            name.chars().take(12).collect::<String>(),
                            if dirty { " •" } else { "" }
                        ),
                    }
                })
                .collect();
            if ui.get_tabs() != tabs {
                ui.set_tabs(tabs);
            }
            ui.set_file_name(
                self.file
                    .path()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .take(18)
                    .collect(),
            );
            ui.set_catalog(self.catalog);
            self.script_controls(ui);
            ui.set_native_project(!self.levels.catalog.modules().is_empty());
            ui.set_watching(self.watch.is_some());
            ui.set_live(self.session.as_ref().is_some_and(|s| s.live));
            if self.catalog {
                self.inspector
                    .catalog(ui, map, self.selected, &mut self.result_page);
            }
        }
        let (w, h, scale) = dimensions(map);
        if !simulation_only {
            let rows = map.hierarchy();
            let lookup: BTreeMap<_, _> = map.objects.iter().map(|o| (o.id, o)).collect();
            self.selected_set.retain(|id| lookup.contains_key(id));
            if self.session.is_none() {
                self.work.hidden.retain(|id| lookup.contains_key(id));
            }
            ui.set_hidden_count(if self.session.is_none() {
                self.layer_tools.hidden.len() as i64
            } else {
                0
            });
            ui.set_multi(self.multiple);
            ui.set_selected_count(self.selected_set.len() as i64);
            ui.set_focus_id(self.selected.map(i64::from).unwrap_or(-1));
            let branches: Vec<_> = rows
                .iter()
                .filter(|(id, _)| self.in_scope(*id))
                .map(|&(id, _)| crate::studio_ui::Branch {
                    flavor: map.scene.components(id).map_or(0, |c| {
                        if c.contains_key("ParticleEffect") {
                            1
                        } else if c.contains_key("XRack") {
                            2
                        } else if c.contains_key("Animator") {
                            3
                        } else if c.contains_key("MaterialGraph")
                            || c.contains_key("MaterialInstance")
                        {
                            4
                        } else if c.contains_key("Collider") {
                            5
                        } else {
                            0
                        }
                    }),
                    key: i64::from(id),
                    parent: map
                        .scene
                        .parent_id(id)
                        .filter(|p| self.in_scope(*p))
                        .map(i64::from)
                        .unwrap_or(-1),
                    label: format!("#{}  {}", id, map.label(id).unwrap_or(&lookup[&id].kind)),
                    hidden: self.session.is_none() && self.layer_tools.hidden.contains(&id),
                    chosen: self.selected == Some(id) || self.selected_set.contains(&id),
                })
                .collect();
            // Selection changes invalidate just the affected rows. Preserve
            // expansion and scroll state across unrelated component edits.
            while self.tree_model.len() > branches.len() {
                self.tree_model.remove(self.tree_model.len() - 1);
            }
            for (i, row) in branches.into_iter().enumerate() {
                match self.tree_model.row(i) {
                    Some(old) if old == row => {}
                    Some(old) if old.key == row.key => {
                        self.tree_model.set_row(i, row);
                    }
                    Some(_) => {
                        self.tree_model.remove(i);
                        self.tree_model.insert(i, row);
                    }
                    None => self.tree_model.push(row),
                }
            }
            self.draw_content(ui, map);
            let asset_query = ui.get_asset_query().to_lowercase();
            ui.set_library(
                self.palette
                    .iter()
                    .chain(map.scene.prefabs().iter().map(|p| &p.name))
                    .enumerate()
                    .filter(|(_, k)| k.to_lowercase().contains(&asset_query))
                    .enumerate()
                    .map(|(slot, (index, k))| Entry {
                        key: index as i64,
                        slot: slot as i64,
                        label: format!(
                            "{}   {k}",
                            if index >= self.palette.len() {
                                "◆"
                            } else if self.assets.contains_key(k) {
                                "◈"
                            } else {
                                "◇"
                            }
                        ),
                        chosen: self.brush == Some(index),
                    })
                    .collect(),
            );
            ui.set_span_x(w / scale);
            ui.set_span_z(h / scale);
            ui.set_properties(self.properties);
            ui.set_tool(self.tool.into());
            ui.set_colliders(self.colliders);
            ui.set_districts(self.districts);
            ui.set_connecting(self.road_start.is_some());
            let (cells, roads) = if self.districts && !self.preview && self.session.is_none() {
                district::overlay(map)
            } else {
                Default::default()
            };
            ui.set_cell_lines(cells);
            ui.set_lane_lines(roads);
        }
        self.draw_transform(ui, map);
        ui.set_indirect_mode(match map.scene.indirect_light {
            xrack_game::authoring::IndirectLighting::Off => 0,
            xrack_game::authoring::IndirectLighting::Balanced => 1,
            xrack_game::authoring::IndirectLighting::High => 2,
        });
        if self.session.is_none() {
            self.foot_locks.clear();
            self.mix_grids = Default::default();
        }
        ui.set_playing(self.session.is_some());
        ui.set_can_keep_spawn(
            self.peer.is_none()
                && self.session.as_ref().is_some_and(|s| {
                    s.preview_dir.is_none()
                        && self.selected.and_then(|id| s.prototype(id)).is_some()
                }),
        );
        ui.set_paused(
            self.session
                .as_ref()
                .is_some_and(|s| s.runtime.app.paused()),
        );
        if let Some(session) = &self.session {
            ui.set_play_tick(session.runtime.app.time().tick as i64);
            ui.set_rigid_count(session.runtime.app.host.body_count() as i64);
        } else {
            ui.set_map_w(w as i64);
            ui.set_map_h(h as i64);
            ui.set_object_total(map.objects.len() as i64);
            ui.set_model_total(self.assets.len() as i64);
            ui.set_linked_prefab(
                self.selected
                    .is_some_and(|id| map.scene.parent(id).is_some()),
            );
        }
        if self.properties {
            if !simulation_only || self.session.as_ref().is_some_and(|s| s.live) {
                let targets = self.selected.map(|id| self.targets(id)).unwrap_or_default();
                self.inspector
                    .show(ui, map, self.selected, &targets, self.session.as_ref());
            }
        } else {
            ui.set_inspector(
                self.selected
                    .and_then(|id| map.objects.iter().find(|o| o.id == id))
                    .map(|p| {
                        if let Some([x, y, z]) =
                            self.session.as_ref().and_then(|s| s.position(p.id))
                        {
                            return format!(
                                "#{}   {}\nX {x:.2}     Z {z:.2}\nY {y:.2}",
                                p.id, p.kind
                            );
                        }
                        format!(
                            "#{}   {}\nX {}    Z {}\nParent  {}",
                            p.id,
                            p.kind,
                            p.at[0],
                            p.at[1],
                            map.scene
                                .parent_id(p.id)
                                .map_or("Root".into(), |v| format!("#{v}"))
                        )
                    })
                    .unwrap_or_else(|| "No object selected".into()),
            );
        }
        if !simulation_only || self.session.is_none() {
            ui.set_placing(self.placing);
            let mut path = String::new();
            let mut knots = Vec::new();
            if self.properties
                && self.inspector.name() == "Patrol"
                && self.session.is_none()
                && let Some(obj) = self
                    .selected
                    .and_then(|id| map.objects.iter().find(|p| p.id == id))
                && let Some(patrol) = play::patrol(map, obj.id)
            {
                use std::fmt::Write;
                let [x, y, z] = play::position(map, obj);
                let project = |x, z| route_screen(self.preview, self.camera, [x, y, z]);
                let [sx, sy] = project(x, z);
                let _ = write!(path, "M{sx:.2} {sy:.2}");
                for (i, p) in patrol.points.iter().enumerate() {
                    let [px, py] = project(x + f64::from(p.x), z + f64::from(p.z));
                    let _ = write!(path, " L{px:.2} {py:.2}");
                    knots.push(crate::studio_ui::Knot {
                        x: px,
                        y: py,
                        label: (i + 1).to_string(),
                        active: self.inspector.page() == i + 1,
                    });
                }
                if patrol.closed() {
                    path.push_str(" Z");
                }
            }
            ui.set_route_path(path);
            ui.set_knots(knots);
        }
        if !simulation_only {
            ui.set_dirty(self.doc.dirty() || self.levels.imported);
        }
        if !simulation_only {
            ui.set_unsaved(if self.can_leave() {
                0
            } else {
                self.pending_changes() as i64
            });
        }
        ui.set_recoverable(self.work.recoverable);
        self.sync_label(ui);
        ui.set_linking(self.linking);
        ui.set_preview(self.preview);
        let region = self.region();
        let selected_position = self
            .selected
            .and_then(|id| map.objects.iter().find(|p| p.id == id))
            .filter(|p| region.contains(p.at))
            .map(|p| play::position(map, p));
        self.deck.publish(
            ui,
            &self.projection_model,
            selected_position.filter(|_| {
                !self
                    .selected
                    .is_some_and(|id| self.layer_tools.hidden.contains(&id))
            }),
        );
        let joint = selected_position.and_then(|_| self.joint_handle(map));
        let pivot = joint.map(|v| v.0).or(selected_position);
        ui.set_joint_path(if let (Some(start),Some((anchor,end)))=(selected_position,joint)
            && [start,anchor,end].iter().all(|p|(0.01..=1000.).contains(&camera.depth(*p))) {
            let mut start=start;
            start[1]+=self.selected.and_then(|id|play::collider(map,id)).map_or(0.,|c|c.extent());
            let [[x,y],[a,b],[u,v]]=[start,anchor,end].map(|p|camera.project(p));
            format!("M{x:.2} {y:.2} L{a:.2} {b:.2} L{u:.2} {v:.2} M{a:.2} {:.2} l6 6 l-6 6 l-6 -6 Z",b-6.)
        } else {String::new()});
        let origin = pivot
            .filter(|p| (0.01..=1000.).contains(&camera.depth(*p)))
            .map(|p| camera.project(p));
        ui.set_axes(
            (0..3)
                .map(|i| {
                    let at = pivot.unwrap_or(camera.center());
                    let [x, y] = if let Some(id) = self.selected
                        && joint.is_none()
                    {
                        camera.direction_handle(at, self.gizmo().direction(map, id, i))
                    } else {
                        camera.handle_at(at, i)
                    };
                    crate::studio_ui::AxisArrow {
                        dx: x,
                        dy: y,
                        letter: ["X", "Y", "Z"][i].into(),
                        tint: Color([0xff8975ff, 0x7cf5acff, 0x80bcffff][i]),
                        line: format!("M40 40 L{:.2} {:.2}", 40. + x, 40. + y),
                    }
                })
                .collect(),
        );
        ui.set_axis_visible(
            origin.is_some()
                && !self
                    .selected
                    .is_some_and(|id| self.layer_tools.hidden.contains(&id))
                && self.preview
                && self.session.is_none()
                && self.tool == 0,
        );
        let [ax, ay] = origin.unwrap_or_default();
        ui.set_axis_x(ax);
        ui.set_axis_y(ay);
        ui.set_snapping(self.work.snap);
        region.draw(ui, map, self.preview, camera);
        self.forest.show(
            ui,
            map,
            world::Frame {
                region,
                source,
                playing: self.session.is_some(),
                proxies: self.world_view.proxies,
                path: temporary.as_deref().unwrap_or(self.file.path()),
                assets: &self.assets,
            },
        );
        ui.set_filtering_world(matches!(
            region,
            district::Region::Only(_)
                | district::Region::Except(_)
                | district::Region::Camera(..)
                | district::Region::Group { .. }
        ));
        if ui.get_landscape() && ui.get_ground_mode() == 1 {
            let name = xrack_game::foliage::Species::ALL
                .get(ui.get_species() as usize)
                .and_then(|s| map.scene.foliage_meshes.get(s));
            ui.set_foliage_model(name.cloned().unwrap_or_else(|| "Built-in model".into()));
        }
        if ui.get_landscape() && ui.get_ground_mode() == 2 {
            self.world_view.overview(ui, map, source, region);
            self.show_bookmarks(ui, map);
        }
        ui.set_material_copied(self.copied_material.is_some());
        let parent = self
            .selected
            .and_then(|id| materials::instance(map, id))
            .and_then(|instance| instance.source.id());
        ui.set_parent_material(parent.map_or(0, i64::from));
        ui.set_can_instance(self.copied_parent.is_some_and(|(scene, id)| {
            scene == self.levels.index
                && self.selected != Some(id)
                && map
                    .scene
                    .components(id)
                    .is_some_and(|v| v.contains_key("MaterialGraph"))
        }));
        self.surfaces.refresh(ui, map, self.selected, &self.images);
        if self.panels.mode != 9 || !ui.get_graph_attached() || parent.is_some() {
            ui.set_node_solo(false);
        } else if ui.get_node_solo()
            && let Some(id) = self.selected
            && let Err(e) = materials::preview(ui, map, id, &self.images)
        {
            ui.set_node_finish(Default::default());
            ui.set_node_code(String::new());
            ui.set_node_stats(e.to_string());
        }
        ui.set_texture_count(self.images.len() as i64);
        let mut effects = Vec::new();
        let mut lamps = vec![];
        let effect_time = self.session.as_ref().map_or(0.85, |s| {
            let clock = s.runtime.app.time();
            clock.tick as f64 * clock.delta.as_secs_f64()
        });
        ui.set_effect_time(film_time.map_or(effect_time, |f| f / 30.));
        let mut markers: Vec<Marker> = {
            // Streamed rows have their own lightweight map. Budgets belong
            // to the enclosing level, even while a cell is mounted.
            let gpu_models = &map.scene.gpu_models;
            map.objects
                .iter()
                .filter(|p| self.session.is_some() || !self.layer_tools.hidden.contains(&p.id))
                .filter(|p| {
                    region.contains(p.at) || self.drag.as_ref().is_some_and(|(id, _)| *id == p.id)
                })
                .filter(|p| {
                    film_time
                        .and_then(|at| {
                            map.scene
                                .cinematic
                                .as_ref()?
                                .actors
                                .get(&p.id)?
                                .placement(at)
                        })
                        .is_none_or(|v| v.visible)
                })
                .map(|p| (map, p, None))
                .chain(
                    self.session
                        .iter()
                        .filter(|s| s.scene.scene.scenery.is_some())
                        .flat_map(|_| self.streamed.1.items())
                        .map(|(rows, p, e)| (rows, p, Some(e))),
                )
                .map(|(map, p, static_entity)| {
                    let [x, alt, z] = self
                        .session
                        .as_ref()
                        .and_then(|s| {
                            if let Some(e) = static_entity {
                                let at = s
                                    .runtime
                                    .app
                                    .world
                                    .get::<xrack_game::transform::GlobalTransform>(e)?
                                    .current
                                    .origin();
                                Some([at.x, at.y, at.z])
                            } else {
                                s.position(p.id).map(|position| {
                                    if let Some((id, [x, z])) = self.predicted
                                        && id == p.id
                                    {
                                        [x, position[1], z]
                                    } else {
                                        position
                                    }
                                })
                            }
                        })
                        .unwrap_or_else(|| play::position(map, p));
                    let track = film_time.and_then(|at| {
                        Some((map.scene.cinematic.as_ref()?.actors.get(&p.id)?, at))
                    });
                    let stage = track.and_then(|(track, at)| track.placement(at));
                    let [x, alt, z] = stage.map_or([x, alt, z], |s| s.position);
                    if let Some(effect) =
                        actor_effect(map, p.id, self.session.as_ref(), static_entity)
                    {
                        workbench::effects::append(&mut effects, &effect, [x, alt, z]);
                    }
                    let chosen = self.drag.as_ref().map(|(key, _)| *key).or(self.selected)
                        == Some(p.id)
                        || self.selected_set.contains(&p.id);
                    let actor = self
                        .session
                        .as_ref()
                        .and_then(|s| Some((&s.runtime.app.world, s.entity(p.id)?)));
                    if let Some(lamp) = actor
                        .and_then(|(world, e)| world.get::<play::SceneLight>(e).copied())
                        .or_else(|| play::read::<play::SceneLight>(map, p.id, "SceneLight"))
                        .filter(|l| l.enabled && l.energy > 0)
                    {
                        let [r, g, b] = lamp.rgb;
                        lamps.push(crate::studio_ui::SceneLamp {
                            x,
                            y: alt + f64::from(lamp.height_cm) * 0.01,
                            z,
                            rgb: Color(u32::from_be_bytes([r, g, b, 255])),
                            power: f64::from(lamp.energy) * 0.01,
                            radius: f64::from(lamp.radius_cm) * 0.01,
                        });
                    }
                    let appearance = actor
                        .and_then(|(world, e)| world.get::<play::Appearance>(e).copied())
                        .unwrap_or_else(|| play::appearance(map, p.id));
                    let appearance = self
                        .session
                        .as_ref()
                        .and_then(|s| s.actors.get(p.id))
                        .map_or(appearance, |out| out.apply(appearance));
                    let size_factor = stage.map_or(f64::from(appearance.scale) * 0.01, |s| s.scale);
                    let seconds = self.session.as_ref().map_or(0., |s| {
                        s.runtime.app.time().tick as f64 * s.runtime.app.time().delta.as_secs_f64()
                    });
                    let yaw =
                        (f64::from(appearance.yaw) + seconds * f64::from(appearance.spin)) % 360.;

                    let yaw = stage.map_or(yaw, |s| s.yaw);
                    let collider = play::collider(map, p.id);
                    let radius = collider.map_or(0., |c| c.extent());
                    let visual = actor
                        .and_then(|(world, e)| world.get::<play::Visual>(e).cloned())
                        .or_else(|| play::visual(map, p.id));
                    let surface = self.surfaces.get(p.id);
                    let tint = if let Some(mat) = surface {
                        u32::from_be_bytes([mat.swatch[0], mat.swatch[1], mat.swatch[2], 255])
                    } else if let Some(v) = &visual {
                        u32::from_be_bytes([v.tint[0], v.tint[1], v.tint[2], 255])
                    } else if chosen {
                        0xffce74ff
                    } else {
                        match p.kind.as_str() {
                            "oak" | "wood" => 0x58cf9bff,
                            "spawn" => 0x63beffff,
                            "goal" => 0xfe876eff,
                            _ => 0xb59defff,
                        }
                    };
                    let model_key = visual
                        .as_ref()
                        .and_then(|v| v.model.key())
                        .unwrap_or(&p.kind);
                    let model = self
                        .assets
                        .get(model_key)
                        .map(|base| {
                            self.edited_models
                                .model(map, p.id, model_key, base, &self.assets)
                        })
                        .unwrap_or_default();
                    let actor = self
                        .session
                        .as_ref()
                        .and_then(|s| Some((&s.runtime.app.world, s.entity(p.id)?)));
                    let vitals = actor.and_then(|(w, e)| w.get::<xrack_game::combat::Vitals>(e));
                    let attrs = actor.and_then(|(w, e)| w.get::<xrack_game::combat::Attributes>(e));
                    let health = vitals.zip(attrs).map_or(-1., |(v, a)| {
                        f64::from(v.health) / f64::from(a.health.max(1))
                    });
                    let section = track.and_then(|(track, at)| track.animation(at));
                    let mix = actor.filter(|_| section.is_none()).and_then(|(w, e)| {
                        let clock = self.session.as_ref()?.runtime.app.time();
                        workbench::blend::playback(
                            &mut self.mix_grids,
                            p.id,
                            &model,
                            w,
                            e,
                            clock,
                            seconds,
                        )
                    });
                    let sample = section.or_else(|| {
                        actor.and_then(|(w, e)| {
                            let player = w.get::<xrack_game::animation::Player>(e)?;
                            let config = w.get::<xrack_game::animation::Animator>(e)?;
                            Some(player.sample_graph(
                                config,
                                w.get::<xrack_game::graph::MotionGraph>(e),
                                std::time::Duration::from_millis(20),
                            ))
                        })
                    });
                    let tint = if vitals.is_some_and(|v| v.hurt > 4) {
                        0xff483dff
                    } else {
                        tint
                    };
                    let bounds = model.bounds();
                    let size = bounds.size();
                    let factor = size_factor
                        * if bounds.valid() {
                            1.5 / size.x.max(size.y).max(size.z).max(0.001)
                        } else {
                            0.8
                        };
                    let [px, py] = camera.project([x, alt, z]);
                    let [hx, hy] = camera.project([x, alt + size_factor * 2.08, z]);
                    let [bx, by] = camera.project([x, alt + radius, z]);
                    let extent = |i: usize| {
                        if collider.is_some_and(|c| c.shape == play::Geometry::Sphere) {
                            camera.scale_at([x, alt + radius, z]) * radius
                        } else {
                            (0..3)
                                .map(|axis| {
                                    camera.axis_at([x, alt + radius, z], axis)[i].abs() * radius
                                })
                                .sum()
                        }
                    };
                    let rotation = xrack_runtime::Quaternion3D::from_euler(
                        xrack_runtime::scene3d::Vector3D::new(
                            appearance.pitch.into(),
                            yaw,
                            appearance.roll.into(),
                        ),
                    );
                    let offset = rotation.rotate(xrack_runtime::scene3d::Vector3D::new(
                        -bounds.center().x * factor,
                        0.,
                        -bounds.center().z * factor,
                    ));
                    let (overrides, body_lift) = actor
                        .and_then(|(world, e)| {
                            let controls = world
                                .get::<xrack_game::motion::ControlRig>(e)
                                .filter(|r| r.live)?;
                            let space = workbench::motion::controls::Space {
                                map,
                                origin: [
                                    x + offset.x,
                                    alt + offset.y - bounds.min().y * factor,
                                    z + offset.z,
                                ],
                                rotation,
                                scale: factor,
                            };
                            let contact = world
                                .get::<xrack_game::motion::MotionMatching>(e)
                                .filter(|lib| !lib.feet.is_empty())
                                .map(|lib| {
                                    (
                                        self.foot_locks.entry(p.id).or_default(),
                                        lib,
                                        self.session
                                            .as_ref()
                                            .map_or(0, |s| s.runtime.app.time().tick),
                                    )
                                });
                            workbench::motion::controls::live(
                                controls,
                                &model,
                                sample.as_ref()?,
                                mix.as_ref(),
                                space,
                                contact,
                            )
                            .ok()
                        })
                        .unwrap_or_default();
                    Marker {
                        actor_key: p.id.into(),
                        gpu_asset: if surface.is_none()
                            && model.is_loaded()
                            && gpu_models.contains_key(model_key)
                            && self.assets.get(model_key) == Some(&model)
                        {
                            model_key.to_owned()
                        } else {
                            String::new()
                        },
                        gpu_active: false,
                        // VecModel equality tracks identity. Keep unrigged
                        // instances stable across non-destructive previews.
                        overrides: if overrides.is_empty() {
                            self.empty_joints.clone()
                        } else {
                            overrides.into()
                        },
                        screen_x: px,
                        screen_y: py,
                        hx,
                        hy,
                        bx,
                        by,
                        bw: extent(0),
                        bh: extent(1),
                        pitch: appearance.pitch.into(),
                        roll: appearance.roll.into(),
                        health,
                        guard: vitals.map_or(0, |v| i64::from(v.shield.amount)),
                        clip: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or("", |p| p.source).to_owned(),
                            |m| m.center.clone(),
                        ),
                        clip_time: if let Some(m) = &mix {
                            m.base_time
                        } else {
                            sample.as_ref().map_or(0., |p| p.source_time)
                        },
                        looping: mix.is_some() || sample.as_ref().is_some_and(|p| p.source_loop),
                        target_clip: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or("", |p| p.target).to_owned(),
                            |m| m.side.clone(),
                        ),
                        target_time: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or(0., |p| p.target_time),
                            |m| m.side_time,
                        ),
                        target_loop: mix.is_some()
                            || sample.as_ref().is_some_and(|p| p.target_loop),
                        blend: mix.as_ref().map_or_else(
                            || sample.as_ref().map_or(0., |p| p.blend),
                            |m| m.side_weight,
                        ),
                        mix: mix.map_or_else(
                            || self.empty_mix.clone(),
                            |mut value| {
                                if value.layers.is_empty() {
                                    value.layers = self.empty_mix.layers.clone();
                                }
                                value
                            },
                        ),
                        class_id: match p.kind.as_str() {
                            _ if model.is_loaded() => 0,
                            "oak" | "wood" => 1,
                            "spawn" => 2,
                            "goal" => 3,
                            "camp" => 4,
                            _ => 0,
                        },
                        label: if chosen || map.objects.len() < 35 {
                            p.kind.clone()
                        } else {
                            String::new()
                        },
                        x,
                        z,
                        chosen,
                        tint: Color(tint),
                        file: model.is_loaded(),
                        surface: surface.map(|s| s.material.clone()).unwrap_or_default(),
                        custom_tint: visual.is_some(),
                        scale: factor,
                        yaw,
                        base_y: alt,
                        size_factor,
                        collider_size: 2. * radius,
                        collider_y: alt + radius,
                        round_body: collider.is_some_and(|c| c.shape == play::Geometry::Sphere),
                        ox: offset.x,
                        oz: offset.z,
                        oy: alt
                            + body_lift
                            + offset.y
                            + if bounds.valid() {
                                -bounds.min().y * factor
                            } else {
                                factor / 2.
                            },
                        model,
                    }
                })
                .collect()
        };
        let time = self.session.as_ref().map_or(
            xrack_game::FixedTime {
                tick: 0,
                delta: std::time::Duration::from_millis(20),
            },
            |session| session.runtime.app.time(),
        );
        if lamps.len() > 127 {
            let eye = camera.center();
            let near = |l: &crate::studio_ui::SceneLamp| {
                (l.x - eye[0]).powi(2) + (l.y - eye[1]).powi(2) + (l.z - eye[2]).powi(2)
            };
            lamps.sort_by(|a, b| near(a).total_cmp(&near(b)));
            lamps.truncate(127);
        }
        self.resident_view
            .sync(ui, map, &mut markers, time, &lamps, camera.center());
        if ui.get_scene_lamps() != lamps {
            ui.set_scene_lamps(lamps);
        }
        ui.set_points(markers);
        if !effects.is_empty() || !ui.get_effects().is_empty() {
            ui.set_effects(effects);
        }
    }
    fn set_terrain(&mut self, ui: &mut Studio) -> io::Result<()> {
        let map = self.doc.current();
        let (w, h, scale) = dimensions(map);
        let mesh = terrain_mesh(map)?;
        if let Some(t) = &map.scene.terrain {
            let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
            ui.set_ground_x(w / scale / nx);
            ui.set_ground_z(h / scale / nz);
        }
        ui.set_has_terrain(map.scene.terrain.is_some());
        self.forest.invalidate();
        ui.set_terrain(mesh);
        Ok(())
    }
}

pub fn open(path: &Path, imports: &[PathBuf]) -> io::Result<(Studio, SceneScope)> {
    open_with_profile(path, imports, GameProfile::new()?, None)
}

/// Extend the built-in catalog with Rust component types chosen by the host.
pub fn open_with(
    path: &Path,
    imports: &[PathBuf],
    register: impl FnOnce(&mut Registry) -> Result<(), xrack_ecs::EditError>,
) -> io::Result<(Studio, SceneScope)> {
    open_with_playtest(path, imports, register, None)
}

/// Only the embedding application supplies executable code. A playtest
/// sees the current immutable draft, including unsaved inspector edits.
pub type LaunchPlayer = Box<dyn Fn(&WorldMap) -> io::Result<()>>;
pub struct Playtest {
    pub validate: fn(&WorldMap) -> io::Result<()>,
    pub launch: LaunchPlayer,
    pub palette: &'static [&'static str],
    pub mirror_layout: bool,
    pub viewport: Option<Box<dyn GameViewport>>,
}

pub fn open_with_playtest(
    path: &Path,
    imports: &[PathBuf],
    register: impl FnOnce(&mut Registry) -> Result<(), xrack_ecs::EditError>,
    playtest: Option<Playtest>,
) -> io::Result<(Studio, SceneScope)> {
    let mut profile = GameProfile::new()?;
    register(profile.registry_mut()).map_err(io::Error::other)?;
    open_with_profile(path, imports, profile, playtest)
}
pub fn open_with_profile(
    path: &Path,
    imports: &[PathBuf],
    profile: GameProfile,
    playtest: Option<Playtest>,
) -> io::Result<(Studio, SceneScope)> {
    mount_game(Editor::new(path, imports, profile)?, playtest)
}

/// Mount the full host map while sharing its asset and script workspace.
pub fn open_game_document(
    document: &crate::ProjectDocument,
    profile: GameProfile,
    playtest: Playtest,
) -> io::Result<(Studio, SceneScope)> {
    let Some(root) = document.workspace.as_deref() else {
        return open_with_profile(&document.path, &[], profile, Some(playtest));
    };
    let (db, meshes) = project::read_assets(root)?;
    let (file, history) = Editor::document(&document.path, false, &profile)?;
    let mut editor = Editor::from_document(file, history, db, meshes, profile)?;
    editor.link_project(Some(root), true)?;
    if editor.doc.current() != &WorldMap::from_tiled(&document.bytes)? {
        return Err(invalid("Game document changed while opening"));
    }
    mount_game(editor, Some(playtest))
}

fn mount_game(mut editor: Editor, playtest: Option<Playtest>) -> io::Result<(Studio, SceneScope)> {
    if let Some(host) = &playtest
        && !host.palette.is_empty()
    {
        editor.palette = host.palette.iter().map(|s| (*s).to_owned()).collect();
    }
    editor.playtest = playtest;
    mount(editor, false)
}
pub fn export(path: &Path, imports: &[PathBuf], output: &Path) -> io::Result<()> {
    Editor::new(path, imports, GameProfile::new()?)?.export(output)
}
pub fn bundle_map(path: &Path, imports: &[PathBuf], output: &Path) -> io::Result<()> {
    project::bundle(&Editor::new(path, imports, GameProfile::new()?)?, output)
}
pub fn build_project(path: &Path, output: &Path, bundle: bool) -> io::Result<()> {
    build_project_with_profile(path, output, bundle, GameProfile::new()?)
}
pub fn build_project_with_profile(
    path: &Path,
    output: &Path,
    bundle: bool,
    profile: GameProfile,
) -> io::Result<()> {
    let editor = Editor::project_levels(path, profile, false)?;
    if bundle {
        project::bundle(&editor, output)
    } else {
        editor.export(output)
    }
}
/// Regenerate advisory LSP metadata after a native module changes.
pub fn index_project(directory: &Path, profile: GameProfile) -> io::Result<()> {
    Editor::project_levels(directory, profile, false)?.index_sources(directory)
}
pub fn check_project(directory: &Path, steps: u32) -> io::Result<u64> {
    check_project_with_profile(directory, steps, GameProfile::new()?)
}
pub fn check_project_with_profile(
    directory: &Path,
    steps: u32,
    profile: GameProfile,
) -> io::Result<u64> {
    let editor = Editor::project_levels(directory, profile, false)?;
    for (_, map) in editor.documents() {
        editor.inspector.validate(map)?;
        workbench::motion::validate(map, &editor.assets)?;
        let mut session = editor.inspector.profile().start(map, Default::default())?;
        for _ in 0..steps {
            session.step().map_err(io::Error::other)?;
        }
    }
    Ok(u64::from(steps))
}

pub fn open_project_with(
    directory: &Path,
    play: bool,
    register: impl FnOnce(&mut Registry) -> Result<(), xrack_ecs::EditError>,
) -> io::Result<(Studio, SceneScope)> {
    let mut profile = GameProfile::new()?;
    register(profile.registry_mut()).map_err(io::Error::other)?;
    open_project_with_profile(directory, play, profile)
}
pub fn open_project_with_profile(
    directory: &Path,
    play: bool,
    profile: GameProfile,
) -> io::Result<(Studio, SceneScope)> {
    mount(Editor::project_levels(directory, profile, play)?, play)
}
pub fn open_project(directory: &Path, play: bool) -> io::Result<(Studio, SceneScope)> {
    open_project_with_profile(directory, play, GameProfile::new()?)
}
fn mount(editor: Editor, play: bool) -> io::Result<(Studio, SceneScope)> {
    let (ui, scope, _) = mount_session(editor, play)?;
    Ok((ui, scope))
}

/// An isolated single-level project for an independently built player. The
/// host has already separated its private component records from this map.
pub struct LinkedStudio(std::rc::Rc<std::cell::RefCell<Editor>>);

/// Local revision identity for already validated imports. Watchers and
/// explicit reimports update the source database revision even on coarse
/// timestamp filesystems.
#[derive(PartialEq)]
pub struct StudioInputs {
    sources: xrack_assets::AssetDatabase,
    files: std::collections::BTreeMap<PathBuf, (u64, std::time::SystemTime)>,
}
pub struct LiveScene {
    pub scene: Vec<u8>,
    pub selected: Option<u32>,
    pub marks: Vec<u8>,
}
impl LinkedStudio {
    fn marks(root: &Path) -> io::Result<logic::SceneMarks> {
        let path = root.join("debug.json");
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Default::default()),
            Ok(meta) if meta.is_file() && meta.len() <= 256 * 1024 => {
                Ok(serde_json::from_slice(&std::fs::read(path)?)?)
            }
            _ => Err(invalid("Invalid Studio debug metadata")),
        }
    }
    /// Export just the project and graph marks. Local extension settings,
    /// recovery files and machine-specific window preferences stay private.
    pub fn copy_project(source: &Path, dest: &Path, scene: &[u8]) -> io::Result<()> {
        let marks = Self::marks(source)?;
        let mut project = Editor::project_snapshots(source, GameProfile::new()?, false)?;
        if project.levels.catalog != xrack_game::scenes::SceneCatalog::default() {
            return Err(invalid("Expected one workspace scene"));
        }
        // Layout edits may have landed in the player after the last asset
        // change. Always combine the latest host projection with the assets.
        let map = WorldMap::from_tiled(scene)?;
        if serde_json::from_slice::<serde_json::Value>(scene)?
            != serde_json::from_slice::<serde_json::Value>(&map.to_tiled()?)?
        {
            return Err(invalid("Unsupported workspace scene fields"));
        }
        project.doc = History::new(map, 1);
        project.export(dest)?;
        if !marks.is_empty() {
            std::fs::write(dest.join("debug.json"), serde_json::to_vec(&marks)?)?;
        }
        Ok(())
    }
    pub fn open(
        scene: &[u8],
        base: Option<&Path>,
        work: &Path,
        selection: Option<u32>,
        palette: Vec<String>,
    ) -> io::Result<(Studio, SceneScope, Self)> {
        let map = WorldMap::from_tiled(scene)?;
        if serde_json::from_slice::<serde_json::Value>(scene)?
            != serde_json::from_slice::<serde_json::Value>(&map.to_tiled()?)?
        {
            return Err(invalid("Unsupported workspace scene fields"));
        }
        if let Some(source) = base {
            Self::copy_project(source, work, scene)?;
        } else {
            std::fs::create_dir(work)?;
            std::fs::write(
                work.join("assets.json"),
                xrack_assets::AssetDatabase::default().manifest()?,
            )?;
            std::fs::write(
                work.join("scenes.json"),
                xrack_game::scenes::SceneCatalog::default().encode()?,
            )?;
        }
        std::fs::write(work.join("scene.tmj"), scene)?;
        let mut editor = Editor::project_levels(work, GameProfile::new()?, false)?;
        let mut marks = Self::marks(work)?;
        marks.retain(|id, _| map.objects.iter().any(|p| p.id == *id));
        if !marks.is_empty() {
            let mut prefs = preferences::Preferences::default();
            prefs.blueprints.insert("scene".into(), marks);
            editor.persist(prefs)?;
        }
        editor.validate_playtest()?;
        if !palette.is_empty() {
            editor.palette = editor.assets.keys().cloned().collect();
            for kind in palette {
                if !editor.palette.contains(&kind) {
                    editor.palette.push(kind);
                }
            }
        }
        if let Some(id) = selection.filter(|id| map.objects.iter().any(|p| p.id == *id)) {
            editor.selected = Some(id);
        }
        mount_session(editor, false)
    }
    /// Keep external references anchored to the user-selected project, never
    /// to a disposable checkout or an undo snapshot.
    pub fn bind_sources(
        &self,
        ui: &mut Studio,
        root: Option<&Path>,
        pinned: bool,
    ) -> io::Result<()> {
        let mut e = self
            .0
            .try_borrow_mut()
            .map_err(|_| invalid("Workspace is busy"))?;
        e.link_project(root, false)?;
        if pinned {
            e.guard_pinned_sources();
        }
        e.script_controls(ui);
        Ok(())
    }
    pub fn refresh_sources(&self, ui: &mut Studio) -> io::Result<()> {
        let mut e = self
            .0
            .try_borrow_mut()
            .map_err(|_| invalid("Workspace is busy"))?;
        if e.refresh_scripts(ui.get_panel() == 10 && ui.get_xr_buffer() != ui.get_xr_source())? {
            e.draw(ui, false);
        }
        Ok(())
    }
    /// Publish one explicitly selected runtime change into the local undo
    /// stack. Refuse a stale trial if the document has moved independently.
    pub fn keep(
        &self,
        ui: &mut Studio,
        baseline: &[u8],
        id: u32,
        position: Option<[u32; 2]>,
        pose: Option<(Option<[i32; 3]>, Option<i32>)>,
    ) -> io::Result<()> {
        let mut e = self
            .0
            .try_borrow_mut()
            .map_err(|_| invalid("Workspace is busy"))?;
        if e.session.is_some()
            || e.levels.index != 0
            || e.doc.current() != &WorldMap::from_tiled(baseline)?
            || e.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer()
        {
            return Err(invalid("Update the trial before keeping runtime values"));
        }
        let mut next = e.doc.current().clone();
        match (position, pose) {
            (Some(at), None) => {
                let start = next.get_mut(id).ok_or_else(|| invalid("Missing actor"))?.at;
                next.move_subtree(
                    id,
                    std::array::from_fn(|i| i64::from(at[i]) - i64::from(start[i])),
                )?;
            }
            (None, Some((angles, scale))) => {
                let mut appearance = play::appearance(&next, id);
                if let Some([pitch, yaw, roll]) = angles {
                    appearance.pitch = pitch;
                    appearance.yaw = yaw;
                    appearance.roll = roll;
                    appearance.spin = 0;
                }
                if let Some(scale) = scale {
                    appearance.scale = scale;
                }
                let mut data = next.scene.components(id).cloned().unwrap_or_default();
                data.insert(
                    "Appearance".into(),
                    xrack_ecs::Inspection::collect(&appearance).stored,
                );
                next.set_components(id, data)?;
            }
            _ => return Err(invalid("Choose one runtime property group")),
        }
        e.inspector.validate(&next)?;
        e.validate_plugins(&next)?;
        e.doc.transaction("Keep trial value", |map| {
            *map = next;
            Ok::<(), io::Error>(())
        })?;
        e.selected = Some(id);
        e.sync_documents(ui, "viewport")?;
        e.draw(ui, false);
        Ok(())
    }
    pub fn inputs(&self) -> io::Result<StudioInputs> {
        let e = self
            .0
            .try_borrow()
            .map_err(|_| invalid("Workspace is busy"))?;
        let mut files = std::collections::BTreeMap::new();
        for (_, entry) in e.sources.iter() {
            for path in &entry.inputs {
                if !files.contains_key(path) {
                    let info = std::fs::metadata(path)?;
                    files.insert(path.clone(), (info.len(), info.modified()?));
                }
            }
        }
        Ok(StudioInputs {
            sources: e.sources.clone(),
            files,
        })
    }
    fn checked(&self, ui: &Studio) -> io::Result<std::cell::Ref<'_, Editor>> {
        let editor = self
            .0
            .try_borrow()
            .map_err(|_| invalid("Workspace is busy"))?;
        if editor.session.is_some() {
            return Err(invalid("Stop the workspace simulation before applying"));
        }
        if editor.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer() {
            return Err(invalid("Apply or revert the .xr source draft first"));
        }
        if editor.levels.catalog != xrack_game::scenes::SceneCatalog::default() {
            return Err(invalid("The linked workspace accepts a single scene"));
        }
        editor.validate_playtest()?;
        Ok(editor)
    }
    /// Reuse imported resources during an in-place trial edit. The host
    /// validates the candidate before publication. Do not run tick zero here.
    pub fn live_scene(&self, ui: &Studio) -> io::Result<LiveScene> {
        let editor = self.checked(ui)?;
        let marks = editor
            .scene_marks(0)
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        Ok(LiveScene {
            scene: editor.doc.current().to_tiled()?,
            selected: editor.selected,
            marks,
        })
    }
    pub fn snapshot(&self, ui: &Studio, dest: &Path) -> io::Result<(Vec<u8>, Option<u32>)> {
        let editor = self.checked(ui)?;
        editor.export(dest)?;
        if let Some(marks) = editor.scene_marks(0) {
            std::fs::write(dest.join("debug.json"), serde_json::to_vec(marks)?)?;
        }
        let bytes = std::fs::read(dest.join("scene.tmj"))?;
        Ok((bytes, editor.selected))
    }
}
fn mount_session(mut editor: Editor, play: bool) -> io::Result<(Studio, SceneScope, LinkedStudio)> {
    editor.plugin_event(PluginEvent::Opened);
    if play && editor.session.is_none() {
        editor.preview = true;
        editor.handle("play", [0.; 2], [0.; 2])?;
    }
    let path = editor.file.path();
    let mut ui = Studio::new();
    ui.set_project_examples(
        editor
            .inspector
            .profile()
            .templates
            .iter()
            .enumerate()
            .map(|(slot, template)| crate::studio_ui::Entry {
                slot: slot as i64,
                label: template.id.into(),
                key: slot as i64,
                chosen: false,
            })
            .collect(),
    );
    configure_language(&mut ui, None);
    ui.set_mirror_layout(
        editor
            .playtest
            .as_ref()
            .is_some_and(|host| host.mirror_layout),
    );
    editor.inspector.bind(&mut ui);
    ui.bind_model_tree(editor.tree_model.clone());
    ui.bind_model_projections(editor.projection_model.clone());
    let mut scope = SceneScope::new();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    ui.set_file_name(if name.chars().count() > 17 {
        format!("{}…", name.chars().take(16).collect::<String>())
    } else {
        name.into_owned()
    });
    if !play && editor.peer.is_none() {
        editor.read_layout(&mut ui);
    }
    editor.open_workspace();
    editor.set_terrain(&mut ui)?;
    editor.draw(&mut ui, false);
    let editor = std::rc::Rc::new(std::cell::RefCell::new(editor));
    let link = LinkedStudio(editor.clone());
    Editor::bind_documents(&editor, &mut ui, &mut scope);
    let palette_state = editor.clone();
    scope.keep(
        ui.graph_tint()
            .connect_component(ui.as_weak(), move |ui, (id, value)| {
                let mut state = palette_state.borrow_mut();
                let [r, g, b, _] = value.0.to_be_bytes();
                let result = state.graph_action(
                    "graph-rgb",
                    [*id as f64, f64::from(r)],
                    [f64::from(g), f64::from(b)],
                );
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let dock_state = editor.clone();
    scope.keep(
        ui.dock_tab()
            .connect_component(ui.as_weak(), move |ui, (key, side, at, split)| {
                let mut state = dock_state.borrow_mut();
                let result = state.dock_panel(ui, *key, *side, *at, split);
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let preferences = editor.clone();
    scope.keep(ui.preference().connect_component(
        ui.as_weak(),
        move |ui, (request, index, split)| {
            let mut state = preferences.borrow_mut();
            let result = state.preference(ui, request, *index, split);
            state.draw(ui, false);
            ui.set_failed(result.is_err());
            ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
        },
    ));
    let timeline = editor.clone();
    scope.keep(
        ui.track()
            .connect_component(ui.as_weak(), move |ui, (verb, frame)| {
                let mut state = timeline.borrow_mut();
                let result = state.camera_track(ui, verb, *frame);
                if result.is_err() {
                    ui.set_track_running(false);
                }
                state.draw(ui, true);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let navigation = editor.clone();
    scope.keep(ui.navigate_view().connect_component(
        ui.as_weak(),
        move |ui, (verb, slot, ax, ay, bx, by)| {
            if ui.get_player() || ui.get_hub() {
                return;
            }
            let mut state = navigation.borrow_mut();
            let result = state.navigate_view(verb, *slot, [*ax, *ay], [*bx, *by]);
            state.draw(ui, !matches!(verb.as_str(), "plane-pick" | "quad"));
            ui.set_failed(result.is_err());
            ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
        },
    ));
    let transform = editor.clone();
    scope.keep(ui.commit_transform().connect_component(
        ui.as_weak(),
        move |ui, (id, field, value)| {
            if ui.get_player() {
                return;
            }
            let mut state = transform.borrow_mut();
            let previous = state.doc.cursor();
            let result = state.set_transform(*id, field, value);
            state
                .doc
                .label_last_edit(previous, format!("Transform #{} · {}", id, field));
            state.draw(ui, false);
            ui.set_failed(result.is_err());
            ui.set_notice(
                result
                    .map(|_| "Transform updated".to_string())
                    .unwrap_or_else(|e| e.to_string()),
            );
        },
    ));
    let placement = editor.clone();
    scope.keep(
        ui.place_content()
            .connect_component(ui.as_weak(), move |ui, (source, x, y)| {
                let mut state = placement.borrow_mut();
                if ui.get_player() || state.session.is_some() {
                    return;
                }
                let result = source
                    .parse::<u32>()
                    .map_err(|_| invalid("Invalid asset ID"))
                    .and_then(|key| state.handle("drop", [f64::from(key), 0.], [*x, *y]));
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let importer = editor.clone();
    scope.keep(
        ui.import_models()
            .connect_component(ui.as_weak(), move |ui, paths| {
                importer.borrow_mut().request_import(
                    ui,
                    paths.iter().map(PathBuf::from).collect(),
                    imports::Kind::Models,
                );
            }),
    );
    let importer = editor.clone();
    scope.keep(
        ui.import_directory()
            .connect_component(ui.as_weak(), move |ui, path| {
                importer.borrow_mut().request_import(
                    ui,
                    vec![PathBuf::from(path)],
                    imports::Kind::Directory,
                );
            }),
    );
    let textures = editor.clone();
    scope.keep(
        ui.import_textures()
            .connect_component(ui.as_weak(), move |ui, paths| {
                textures.borrow_mut().request_import(
                    ui,
                    paths.iter().map(PathBuf::from).collect(),
                    imports::Kind::Textures,
                );
            }),
    );
    let hierarchy = editor.clone();
    scope.keep(
        ui.reparent()
            .connect_component(ui.as_weak(), move |ui, (source, target)| {
                if ui.get_player() {
                    return;
                }
                let mut state = hierarchy.borrow_mut();
                let result = (|| {
                    let child = source
                        .parse::<u32>()
                        .map_err(|_| invalid("Invalid object ID"))?;
                    let parent = u32::try_from(*target).map_err(|_| invalid("Invalid parent"))?;
                    if !state.doc.current().objects.iter().any(|o| o.id == child) {
                        return Err(invalid("Object removed"));
                    }
                    state.execute(workspace::Command::Reparent { child, parent })
                })();
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_string).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let editing = editor.clone();
    scope.keep(ui.commit_field().connect_component(
        ui.as_weak(),
        move |ui, (object, component, key, text)| {
            let mut state = editing.borrow_mut();
            let id = *object as u32;
            if ui.get_player()
                || state.session.as_ref().is_some_and(|s| !s.live)
                || state.selected != Some(id)
                || state.inspector.name() != component
            {
                return;
            }
            let previous = state.doc.cursor();
            let result = state.edit_field(id, FieldEdit::Set(key, text));
            state
                .doc
                .label_last_edit(previous, format!("Edit property · {key}"));
            state.draw(ui, false);
            ui.set_failed(result.is_err());
            ui.set_notice(
                result
                    .map(|_| "Property updated".to_string())
                    .unwrap_or_else(|e| e.to_string()),
            );
        },
    ));
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (action, a, b, c, d)| {
                if ui.get_player()
                    && !matches!(
                        action.as_str(),
                        "tick"
                            | "world-poll"
                            | "remote-export"
                            | "remote-tape"
                            | "remote-sync"
                            | "remote-rollback"
                            | "remote-predict"
                            | "pause"
                            | "restart"
                            | "canvas"
                            | "save-game"
                            | "restore-game"
                            | "scene-change"
                            | "ally"
                            | "cast"
                    )
                {
                    return;
                }
                let mut editor = editor.borrow_mut();
                if let Some(mut remote) = editor.remote.take() {
                    let result = remote.event(&mut editor, ui, action, [*c, *d]);
                    editor.remote = Some(remote);
                    if let Err(error) = result {
                        ui.set_failed(true);
                        ui.set_notice(error.to_string());
                    } else if matches!(
                        action.as_str(),
                        "canvas"
                            | "cast"
                            | "remote-export"
                            | "remote-tape"
                            | "remote-sync"
                            | "remote-rollback"
                            | "remote-predict"
                    ) {
                        ui.set_failed(false);
                    }
                    return;
                }
                // Playback never edits the document or changes selection.
                // Avoid evaluating draft, panel and import controls for every pose.
                if matches!(action.as_str(), "pie-tick" | "pie-present") {
                    editor.viewport_input(ui, action, [*a, *b, *c, *d], false);
                    return;
                }
                if action.starts_with("lab-") {
                    let result = editor.lab_action(ui, action, *a as i64);
                    ui.set_lab_failed(result.is_err());
                    if result.is_err() || !matches!(action.as_str(), "lab-clock" | "lab-poll") {
                        ui.set_lab_message(
                            result
                                .map(|msg| {
                                    if action == "lab-export" {
                                        format!("{msg} · {}", ui.get_lab_capture())
                                    } else {
                                        String::from(msg)
                                    }
                                })
                                .unwrap_or_else(|e| e.to_string()),
                        );
                    }
                    return;
                }
                if matches!(action.as_str(), "play" | "world-preview") && editor.lab.is_some() {
                    let _ = editor.lab_action(ui, "lab-close", 0);
                }
                editor.work.helpers_hidden = ui.get_clean_view();
                if action == "peer-follow" {
                    editor.next_peer(ui);
                    return;
                }
                if action.starts_with("resolve-") {
                    let outcome = editor.conflict_action(ui, action);
                    ui.set_failed(outcome.is_err());
                    ui.set_notice(outcome.unwrap_or_else(|e| e.to_string()));
                    if action == "resolve-apply" {
                        editor.draw(ui, false);
                    }
                    return;
                }
                if action == "sync-tick" || action == "accept-remote" {
                    if action == "sync-tick"
                        && let Err(e) = editor.cursor([*a, *b], *c > 0.)
                    {
                        editor.offline = true;
                        editor.sync_label(ui);
                        ui.set_failed(true);
                        ui.set_notice(e.to_string());
                        return;
                    }
                    let event = editor.sync_tick(ui, action == "accept-remote");
                    let focused = editor.follow_peer(ui);
                    editor.show_peers(ui);
                    if focused && matches!(event, Ok(None)) {
                        editor.draw(ui, false);
                    }
                    match event {
                        Ok(None) => return,
                        Ok(Some(message)) => {
                            editor.draw(ui, false);
                            ui.set_notice(message);
                            ui.set_failed(false);
                        }
                        Err(e) => {
                            editor.sync_label(ui);
                            ui.set_failed(true);
                            ui.set_notice(e.to_string());
                        }
                    }
                    return;
                }
                if action == "xr-file-tick" || action == "play" && ui.get_xr_watch_files() {
                    let pending =
                        editor.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer();
                    match editor.refresh_scripts(pending) {
                        Ok(true) => {
                            editor.draw(ui, false);
                            ui.set_failed(false);
                            ui.set_notice("External .xr changes applied".into());
                        }
                        Ok(false) => (),
                        Err(error) => {
                            ui.set_failed(true);
                            ui.set_notice(error.to_string());
                            return;
                        }
                    }
                    if action == "xr-file-tick" {
                        return;
                    }
                }
                if action == "watch-tick" {
                    match editor.changed_files() {
                        Ok(None) => return,
                        Ok(Some(message)) => {
                            editor.draw(ui, false);
                            let outcome = editor.set_terrain(ui);
                            ui.set_failed(outcome.is_err());
                            ui.set_notice(
                                outcome
                                    .map(|_| message.to_string())
                                    .unwrap_or_else(|e| e.to_string()),
                            );
                        }
                        Err(e) => {
                            ui.set_failed(true);
                            ui.set_notice(format!("Hot reload failed · {e}"));
                        }
                    }
                    return;
                }
                if action == "picker" {
                    let result = editor
                        .selected
                        .ok_or_else(|| invalid("No object selected"))
                        .and_then(|id| {
                            let map = editor
                                .session
                                .as_ref()
                                .map_or(editor.doc.current(), |s| &s.scene);
                            editor.inspector.candidates(ui, map, id, *a as usize)
                        });
                    if let Err(e) = result {
                        ui.set_candidates(vec![]);
                        ui.set_notice(e.to_string());
                    }
                    return;
                }
                if matches!(action.as_str(), "import-poll" | "cancel-import") {
                    editor.finish_import(ui, action == "cancel-import");
                    return;
                }
                if matches!(
                    action.as_str(),
                    "world-begin" | "world-trace" | "world-cancel"
                ) {
                    if ui.get_landscape() && ui.get_ground_mode() != 2 {
                        if action == "world-cancel" {
                            editor.world_view.cancel_trace(ui)
                        } else {
                            editor
                                .world_view
                                .trace(ui, [*a, *b], action == "world-begin");
                        }
                    }
                    return;
                }
                if action == "world-poll" {
                    if ui.get_world_pending() > 0
                        || ui.get_scenery_pending() > 0
                        || ui.get_mesh_pending()
                        || ui.get_mesh_instances() > 0
                    {
                        editor.draw(ui, true);
                    }
                    return;
                }
                if action.starts_with("world-") || action == "paint-foliage" {
                    let result = editor.world_action(ui, action, [*a, *b], [*c, *d]);
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(String::from).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if action.starts_with("paint-layer-") {
                    let result = editor.paint_action(ui, action, *a as i64);
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if action == "paint-ground" {
                    let result = editor.stroke_landscape(ui, [*a, *b], [*c, *d]);
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if action == "checkpoint" {
                    if let Err(e) = editor.execute(workspace::Command::Checkpoint) {
                        ui.set_failed(true);
                        ui.set_notice(e.to_string());
                    }
                    return;
                }
                if matches!(
                    action.as_str(),
                    "step"
                        | "pause"
                        | "stop"
                        | "play"
                        | "restart"
                        | "restore-game"
                        | "reload-logic"
                ) {
                    editor.panels.xr.clear_trace();
                }
                let pending_xr =
                    editor.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer();
                if ui.get_film_open()
                    && matches!(
                        action.as_str(),
                        "play"
                            | "open-scene"
                            | "scene-change"
                            | "new-scene"
                            | "duplicate-scene"
                            | "flat"
                            | "panel"
                            | "xr-open"
                            | "wb-open"
                            | "plugin"
                            | "load"
                            | "recover"
                    )
                {
                    editor.leave_film(ui);
                }
                if matches!(
                    action.as_str(),
                    "play"
                        | "stop"
                        | "restart"
                        | "restore-game"
                        | "select"
                        | "open-scene"
                        | "scene-change"
                ) {
                    editor.motion_monitor.cursor = None;
                }
                if editor.viewport_input(ui, action, [*a, *b, *c, *d], pending_xr) {
                    return;
                }
                let previous = editor.doc.cursor();
                let result = match action.as_str() {
                    verb if verb.starts_with("details-") => editor.detail_command(ui, verb, *a),
                    verb if verb.starts_with("layer-") => editor.layer_action(ui, verb, *a as i64),
                    verb if verb.starts_with("ext-") => {
                        editor.extension_action(ui, verb, *a as i64)
                    }
                    verb if verb.starts_with("mf-") => editor.function_action(ui, verb, *a as i64),
                    verb if verb.starts_with("history-")
                        || verb.starts_with("gizmo-")
                        || verb == "tools-open" =>
                    {
                        editor.tool_window_action(ui, verb, *a as i64)
                    }
                    name if name.starts_with("plugin-") && name != "plugin-run" => {
                        editor.tool_action(action, *a as i64)
                    }
                    name if name.starts_with("motion-") => editor.debug_motion(name),
                    name if name.starts_with("profile-") => editor.profile_action(name, *a as i64),
                    name if name.starts_with("film-") => editor.film_action(ui, name, [*a, *b, *c]),
                    "play"
                    | "save"
                    | "save-all"
                    | "undo"
                    | "redo"
                    | "panel"
                    | "load"
                    | "close-panel"
                    | "review-native"
                    | "review-native-toggle"
                    | "review-commit"
                        if pending_xr =>
                    {
                        Err(invalid(
                            "Apply or revert the .xr draft before leaving, saving or playing.",
                        ))
                    }
                    name if name.starts_with("package-") => {
                        editor.package_action(ui, name, *a as usize)
                    }
                    name if name.starts_with("wb-") => {
                        if pending_xr {
                            Err(invalid("Apply or revert blueprint source"))
                        } else {
                            editor.work_action(ui, name, *a as i64, [*b, *c])
                        }
                    }
                    name if name.starts_with("xr-") => {
                        editor.xr_action(ui, name, [*a, *b], [*c, *d])
                    }
                    name if name.starts_with("review-") => {
                        editor.review_action(ui, name, *a as usize)
                    }
                    "source-dependents" => editor.source_dependents(ui, *a as usize),
                    "open-dependent" => editor.open_dependent(ui, *a as usize),
                    verb if verb.starts_with("batch-") => editor.batch_content(ui, verb, *a as i64),
                    "material-log" => {
                        Ok("Click WGSL Use the node number above to find the expression")
                    }
                    "references" => editor.show_references(ui),
                    "jump-reference" if a.is_finite() && *a >= 0. && a.fract() == 0. => {
                        editor.jump_reference(ui, *a as usize)
                    }
                    _ => editor.handle(action, [*a, *b], [*c, *d]),
                }
                .and_then(|message| {
                    if !action.starts_with("details-")
                        && !action.starts_with("mf-")
                        && !matches!(
                            action.as_str(),
                            "undo"
                                | "redo"
                                | "wb-undo"
                                | "wb-redo"
                                | "history-jump"
                                | "history-group"
                        )
                    {
                        editor
                            .doc
                            .label_last_edit(previous, tool_windows::edit_name(action));
                    }
                    if let Some(event) = match action.as_str() {
                        "select" | "canvas" => Some(PluginEvent::Selection),
                        "open-scene" | "scene-change" | "new-scene" | "duplicate-scene" => {
                            Some(PluginEvent::SceneChanged)
                        }
                        "history-jump" if previous != editor.doc.cursor() => {
                            Some(if previous > editor.doc.cursor() {
                                PluginEvent::Undo
                            } else {
                                PluginEvent::Redo
                            })
                        }
                        "undo" | "wb-undo" => Some(PluginEvent::Undo),
                        "redo" | "wb-redo" => Some(PluginEvent::Redo),
                        "plugin-run" => Some(PluginEvent::CommandApplied),
                        "save" | "save-all" if editor.session.is_none() => Some(PluginEvent::Saved),
                        "play" | "restart" => Some(PluginEvent::PlayStarted),
                        "stop" => Some(PluginEvent::PlayStopped),
                        _ => None,
                    } {
                        editor.plugin_event(event);
                    }
                    if matches!(
                        action.as_str(),
                        "play" | "restart" | "restore-game" | "open-scene" | "scene-change"
                    ) {
                        editor.panels.capture = Default::default();
                        editor.panels.last_view = None;
                    }
                    editor.sync_documents(ui, action)?;
                    if ui.get_film_open()
                        && matches!(action.as_str(), "undo" | "redo" | "delete" | "history-jump")
                    {
                        editor.show_film(ui);
                    }
                    if !matches!(
                        action.as_str(),
                        "tick" | "drag" | "wb-rig-preview" | "wb-space-pad"
                    ) {
                        editor.refresh_pins(ui);
                    }
                    if matches!(
                        action.as_str(),
                        "load"
                            | "recover"
                            | "plugin-run"
                            | "history-jump"
                            | "undo"
                            | "redo"
                            | "open-scene"
                            | "jump-reference"
                            | "scene-change"
                            | "new-scene"
                            | "duplicate-scene"
                    ) {
                        editor.set_terrain(ui)?;
                    }
                    Ok(message)
                });
                editor.draw(
                    ui,
                    matches!(
                        action.as_str(),
                        "tick" | "step" | "drag" | "cancel-drag" | "film-step" | "film-seek"
                    ),
                );
                if action != "tick" || result.is_err() || !ui.get_failed() {
                    ui.set_failed(result.is_err());
                    if result.is_ok()
                        && matches!(action.as_str(), "tick" | "step" | "play" | "restart")
                        && ui.get_paused()
                        && ui.get_xr_hit()
                        && editor.panels.mode == 10
                    {
                        ui.set_notice(format!(
                            "Paused at end of simulation step    ·    {}    ·    {}",
                            ui.get_xr_sample_name(),
                            ui.get_xr_selection()
                        ));
                    } else {
                        ui.set_notice(result.map(String::from).unwrap_or_else(|e| e.to_string()));
                    }
                }
            }),
    );
    Ok((ui, scope, link))
}
