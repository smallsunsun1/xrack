//! Studio document sessions and public application entry points.
use crate::scenery::{terrain_mesh, texture_patch};
use bindings::mount_session;
mod atlas;
mod audit;
mod bindings;
mod command;
mod content;
mod derived;
mod details;
mod devtools;
mod sounds;
pub use derived::{CacheReport, prepare_assets};
mod district;
mod groups;
mod prefab_files;
mod presentation;
mod replay;
pub use audit::{audit_scenes, inspect_cells};
pub use replay::{record_input_replay, record_input_replay_with_mode};
mod distribution;
mod documents;
pub use distribution::{
    AssemblyReport, PlayerKit, assemble_macos_app, assemble_player, export_player_kit,
    installed_content_path,
};
pub use documents::inspect_project;
mod online;
mod play_lab;
mod state_channel;
pub use play_lab::remote::{
    PlayServer, check_play, check_play_recording, check_play_with_profile, join_play,
    join_play_with_profile, record_replay, record_replay_with_profile, verify_replay,
    verify_replay_with_profile,
};
mod property_tools;
mod tool_windows;
mod tuning;
pub use property_tools::{PropertyControl, PropertyEditor};
mod layer_tools;
pub use online::{Authority, join, join_scene, join_scene_with_profile, join_with, transfer_asset};
mod gameplay;
mod play_settings;
pub use gameplay::open_installed_project;
mod conversion;
pub use conversion::ModelConverter;
mod imports;
mod inspector;
mod landscape;
mod levels;
mod logic;
mod materials;
mod motion_debug;
mod motion_regions;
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
    ProcessPlugin, open_project_with_extensions, open_project_with_plugins,
};
use xrack_ecs::{FieldEdit, Fields, ListEdit, Registry};
mod preferences;
pub use preferences::{
    configure_desktop_language, configure_language, configure_project_history, desktop_language,
    remember_desktop_language, settings_directory,
};
mod balance;
pub use balance::{apply_balance_sheet, balance_sheet};
mod preflight;
mod profiler;
mod render_inspector;
pub use preflight::{
    Preflight, PreflightReport, ReleasePreset, ReleaseTools, TrialBatch, preflight_project,
    preflight_with_frames, preflight_with_preset, preflight_with_tools,
};
mod actor_trace;
mod asset_pack;
mod kits;
pub use actor_trace::{ActorTrace, TraceReport, trace_actor, trace_actor_with_extension};
pub use kits::{
    KitInstall, UpgradePlacement, UpgradePreview, install_kit, preview_kit, unbind_kit,
    uninstall_kit,
};
mod picking;
mod project;
pub use asset_pack::{PackReport, export_asset_pack, import_asset_pack, reimport_asset_pack};
mod fingerprints;
mod relocate;
pub use fingerprints::{ReimportReport, index_asset_inputs, reimport_changed};
mod scene_files;
pub use relocate::{
    AssetChanges, AssetImpact, AssetMove, relocate_assets, relocate_assets_with_usage,
};
pub use scene_files::{SceneFiles, ScenePlan, organize_scenes};
mod review;
mod sequencer;
mod spatial;
pub use project::{
    ProjectStarter, ProjectTemplate, cook, cook_with_profile, create as create_project, install,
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

use xrack_game::map::{History, MapFile, WorldMap};
use xrack_game::view::OrbitRig;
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
    devtools: Option<devtools::Review>,
    links: logic::files::Links,
    bench: workbench::Bench,
    film: sequencer::Preview,
    motion_monitor: motion_debug::Monitor,
    replays: replay::Replays,
    edited_models: workbench::motion::Cache,
    resident_view: world::resident::Viewport,
    mix_grids: workbench::blend::Grids,
    foot_locks: crate::motion::compose::RigCache,
    empty_mix: crate::studio_ui::SpaceMix,
    empty_joints: xrack_runtime::VecModel<crate::studio_ui::JointEdit>,
    surfaces: materials::Surfaces,
    images: project::Images,
    sounds: project::Sounds,
    tick_audio: play::AudioMode,
    audition: Option<xrack_media::StereoPreview>,
    sound_wave: std::cell::RefCell<sounds::Waveform>,
    board: crate::board::Board,
    pattern_draft: Option<atlas::PatternDraft>,
    sprite_preview: Option<xrack_game::atlas::Flipbook>,
    #[cfg(not(feature = "studio_live"))]
    stamps: xrack_game::presentation::SceneRows<crate::studio_ui::ActorStamp, (usize, u32)>,
    copied_material: Option<xrack_game::graph::Graph>,
    copied_parent: Option<(usize, u32)>,
    pending_import: Option<imports::Pending>,
    converted_sources: Vec<std::sync::Arc<tempfile::TempDir>>,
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
    gameplay: crate::interface::GameSurface,
    panels: panels::Panels,
    file: MapFile,
    peer: Option<xrack_game::collaboration::Collaborator>,
    review_edits: Option<Box<online::Review>>,
    offline: bool,
    asset_cache: Option<tempfile::TempDir>,
    reload: Option<online::Reload>,
    prefab_sync: prefab_files::SyncState,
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
    groups: groups::GroupBrowser,
    details_window: property_tools::Details,
    lab: Option<Box<play_lab::Lab>>,
    remote: Option<play_lab::remote::PlayClient>,
    predicted: Option<(u32, [f64; 2])>,
    world_view: world::View,
    forest: world::Forest,
    projection_model: xrack_runtime::VecModel<crate::studio_ui::Projection>,
    camera: OrbitRig,
    pick_meshes: BTreeMap<u32, picking::Mesh>,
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
    vertex_delta: Option<[f64; 3]>,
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
        ..
    } = drag;
    let dx = (b[0] - a[0]) * gizmo.gain();
    let dy = (b[1] - a[1]) * gizmo.gain();
    if (b[0] - a[0]).hypot(b[1] - a[1]) < 3. {
        return Ok(());
    }
    if map.transform3d(target)?.is_some() && tool.is_some() {
        return spatial::drag(map, target, group, drag);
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
                map.validate_components(registry).map_err(|e| {
                    let file = path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy();
                    io::Error::new(e.kind(), format!("{file}: {e}"))
                })?;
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
        let sounds = project::sounds(&sources)?;
        inspector.sounds(&sounds)?;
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
        let preview = file.is_scene() && doc.current().scene.has_spatial_objects();
        let mut camera = OrbitRig::default();
        if preview && let Some(id) = selected {
            let at = doc.current().world_pose(id)?.origin();
            camera.focus([at.x, at.y, at.z]);
        }
        Ok(Self {
            links: Default::default(),
            devtools: None,
            pending_import: None,
            converted_sources: Vec::new(),
            impact: None,
            surfaces: Default::default(),
            images,
            sounds,
            tick_audio: play::AudioMode::Device,
            audition: None,
            sound_wave: Default::default(),
            board: Default::default(),
            pattern_draft: None,
            sprite_preview: None,
            #[cfg(not(feature = "studio_live"))]
            stamps: Default::default(),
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
            gameplay: Default::default(),
            panels: Default::default(),
            bench: Default::default(),
            film: Default::default(),
            motion_monitor: Default::default(),
            replays: Default::default(),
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
            prefab_sync: Default::default(),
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
            preview,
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
            groups: Default::default(),
            details_window: Default::default(),
            lab: None,
            remote: None,
            predicted: None,
            world_view: Default::default(),
            forest: Default::default(),
            projection_model: Default::default(),
            camera,
            pick_meshes: Default::default(),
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
        if self.tool > 1 || !self.preview || self.linking || self.work.helpers_hidden {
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
        if self.tool == 1 {
            map.transform3d(id).ok().flatten()?;
            let gizmo = self.gizmo();
            let at3 = spatial::pivot(map, id, &self.targets(id), gizmo).ok()?;
            return picking::hit_ring(map, id, gizmo, self.camera, at3, at)
                .map(|axis| (id, 8 + axis as u8));
        }
        if self.gizmo().vertices && self.pick_meshes.contains_key(&id) {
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
        crate::board::validate(self.doc.current(), &self.images)?;
        crate::play::validate_audio(self.doc.current(), &self.sounds)?;
        self.validate_plugins(self.doc.current())?;
        workbench::motion::validate(self.doc.current(), &self.assets)?;
        Ok(())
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
    fn set_terrain(&mut self, ui: &mut Studio) -> io::Result<()> {
        let map = self.doc.current();
        let mesh = terrain_mesh(map)?;
        let [sx, sz] = crate::scenery::ground_scale(map);
        ui.set_ground_x(sx);
        ui.set_ground_z(sz);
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
/// Open a bounded native scene checkout. Saving appends page changes to
/// the original scene. The complete scene is never used as an editor draft.
pub fn open_cells(
    path: &Path,
    cells: &[xrack_game::partition::Cell],
    profile: GameProfile,
) -> io::Result<(Studio, SceneScope)> {
    open_cells_bounded(path, cells, profile, usize::MAX)
}
pub fn open_cells_bounded(
    path: &Path,
    cells: &[xrack_game::partition::Cell],
    profile: GameProfile,
    max_page_bytes: usize,
) -> io::Result<(Studio, SceneScope)> {
    let path = path.canonicalize()?;
    let root = path
        .parent()
        .ok_or_else(|| invalid("Missing scene directory"))?;
    let (file, map) = MapFile::open_cells_bounded(&path, cells, max_page_bytes)?;
    let (sources, assets) = if root.join("assets.json").is_file() {
        project::read_assets(root)?
    } else {
        project::import(&[])?
    };
    map.validate_components(&profile)?;
    let mut history = History::new(map, 64);
    history.mark_saved();
    let mut editor = Editor::from_document(file, history, sources, assets, profile)?;
    editor.preview = true;
    if editor.selected.is_none()
        && let Some(&[x, z]) = cells.first()
    {
        let unit = xrack_game::partition::CELL_METERS;
        editor
            .camera
            .focus([(x as f64 + 0.5) * unit, 0., (z as f64 + 0.5) * unit]);
    }
    mount_game(editor, None)
}
pub fn preview_asset_mesh(path: &Path) -> io::Result<MeshAsset3D> {
    let (_, assets) = project::import(&[path.to_owned()])?;
    assets
        .into_values()
        .next()
        .ok_or_else(|| invalid("Expected a model asset"))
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
    for (index, (_, map)) in editor.documents().enumerate() {
        editor.inspector.validate(map)?;
        crate::board::validate(map, &editor.images)?;
        crate::play::validate_audio(map, &editor.sounds)?;
        workbench::motion::validate(map, &editor.assets)?;
        let mut session = editor.inspector.profile().start_level(
            &editor.levels.catalog.names()[index],
            map,
            Default::default(),
        )?;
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
/// A read-only view of the world used by an offline Studio capture.
pub struct StudioCapture {
    editor: LinkedStudio,
    catalog: xrack_game::scenes::SceneCatalog,
}
impl StudioCapture {
    pub fn catalog(&self) -> &xrack_game::scenes::SceneCatalog {
        &self.catalog
    }
    pub fn with_play<T>(
        &self,
        read: impl FnOnce(&play::Session) -> io::Result<T>,
    ) -> io::Result<T> {
        let editor = self
            .editor
            .0
            .try_borrow()
            .map_err(|_| invalid("Studio is busy"))?;
        let session = editor
            .session
            .as_ref()
            .ok_or_else(|| invalid("Start a Play session first"))?;
        read(session)
    }
    /// Install the same decoded recording used to select the scene. The
    /// file may change on disk while Studio is preparing the GPU viewport.
    pub fn replay(&self, ui: &mut Studio, tape: play::ActionReplay) -> io::Result<()> {
        let mut editor = self
            .editor
            .0
            .try_borrow_mut()
            .map_err(|_| invalid("Studio is busy"))?;
        let name = self
            .catalog
            .names()
            .get(editor.levels.index)
            .ok_or_else(|| invalid("Unknown scene"))?;
        let session = editor
            .session
            .as_mut()
            .ok_or_else(|| invalid("Start a Play session first"))?;
        session.replay_actions(name, std::sync::Arc::new(tape))?;
        editor.draw(ui, false);
        Ok(())
    }
}
/// Mount Studio without opening an audio device while advancing fixed steps.
pub fn open_project_for_capture(
    directory: &Path,
    profile: GameProfile,
    audio: bool,
) -> io::Result<(Studio, SceneScope, StudioCapture)> {
    let mut editor = Editor::project_levels(directory, profile, false)?;
    editor.tick_audio = if audio {
        play::AudioMode::Capture
    } else {
        play::AudioMode::Silent
    };
    let catalog = editor.levels.catalog.clone();
    let (ui, scope, editor) = mount_session(editor, false)?;
    Ok((ui, scope, StudioCapture { editor, catalog }))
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
        std::fs::write(work.join("scene.xrscene"), map.to_scene()?)?;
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
        // The independent host owns the Tiled wire document. Its Studio
        // workspace uses the same native scene format as any other project.
        let bytes = editor.doc.current().to_tiled()?;
        Ok((bytes, editor.selected))
    }
}
