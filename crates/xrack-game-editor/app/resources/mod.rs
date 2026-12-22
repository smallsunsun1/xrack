//! Independently generated window components share the reflected document.
pub(super) mod audio;
mod graph;
use audio::publish as mixer;
mod timeline;
use particles_ui::{FxBurst, FxLayer};
use std::{cell::RefCell, io, path::Path, rc::Rc};
use xrack_ecs::{FieldKind, Inspection, Reflect};
use xrack_game::{
    animation::Animator,
    effects::{Emitter, ParticleEffect},
    graph::MaterialGraph,
};
use xrack_game_editor::{
    GameProfile,
    resources::{AssetDocument, Kind},
};
use xrack_runtime::{Color, MeshAsset3D, Point3D, SceneScope, Vector3D};

struct State {
    doc: AssetDocument,
    profile: GameProfile,
    preview: usize,
    graph: graph::Cursor,
    timeline: timeline::Cursor,
    audio: audio::Inputs,
    model: Option<MeshAsset3D>,
}
impl State {
    fn command(&mut self, verb: &str) -> io::Result<()> {
        match verb {
            "refresh" if self.doc.kind == Kind::Audio => {}
            "mix-duck" if self.doc.kind == Kind::Audio => {
                let mut preset = xrack_game::audio::AudioMix::from_fields(self.doc.fields())
                    .map_err(io::Error::other)?;
                let music = &mut preset.buses[0];
                music.detector = 2;
                music.threshold = 10;
                music.ratio = 6;
                music.attack = 12;
                music.release = 240;
                self.doc.replace(Inspection::collect(&preset).stored)?;
                self.preview = 0;
            }
            "clip" => {
                self.preview = (self.preview + 1) % 5;
                self.timeline = Default::default();
            }
            "preset" | "layer-next" | "layer-add" | "layer-duplicate" | "layer-remove"
                if self.doc.kind == Kind::Particles =>
            {
                let mut effect =
                    ParticleEffect::from_fields(self.doc.fields()).map_err(io::Error::other)?;
                let count = effect.layers.len();
                let active = self.preview.min(count.saturating_sub(1));
                let mut next = active;
                match verb {
                    "layer-next" => {
                        self.preview = (active + 1) % count.max(1);
                        return Ok(());
                    }
                    "layer-remove" if count > 1 => {
                        effect.layers.remove(active);
                        next = active.min(count - 2);
                    }
                    "layer-add" | "layer-duplicate" => {
                        next = count;
                        let layer = if verb == "layer-add" {
                            Emitter::mist()
                        } else {
                            effect
                                .layers
                                .get(active)
                                .cloned()
                                .ok_or_else(|| io::Error::other("No emitter selected"))?
                        };
                        effect.layers.push(layer);
                    }
                    "preset" if count > 0 => {
                        let emitter = &mut effect.layers[active];
                        *emitter = if *emitter == Emitter::comet() {
                            Emitter::pulse()
                        } else if *emitter == Emitter::pulse() {
                            Emitter::mist()
                        } else {
                            Emitter::comet()
                        };
                    }
                    _ => return Err(io::Error::other("Keep at least one emitter")),
                }
                effect.validate().map_err(io::Error::other)?;
                self.doc.replace(Inspection::collect(&effect).stored)?;
                self.preview = next;
            }
            "reload" | "reset" => {
                self.doc.command(verb)?;
                self.graph = Default::default();
                self.timeline = Default::default();
                self.preview = 0;
            }
            _ => self.doc.command(verb)?,
        }
        Ok(())
    }
    fn edit(&mut self, key: &str, value: &str) -> io::Result<()> {
        self.doc.edit(&self.profile, key, value)
    }
}
fn material(ui: &mut material_ui::MaterialDesk, s: &State) -> io::Result<()> {
    let graph = graph::publish(ui, s)?;
    let program = graph.surface_program().map_err(io::Error::other)?;
    ui.set_surface(program.bind([160, 201, 235], |key| s.graph.image(&s.doc, key)));
    ui.set_summary(format!(
        "PBR    R {}    M {}    E {}    •    × {}",
        program.roughness, program.metal, program.glow, program.active_nodes
    ));
    Ok(())
}
fn animation(ui: &mut animation_ui::AnimationDesk, s: &State) -> io::Result<()> {
    let animator = Animator::from_fields(s.doc.fields()).map_err(io::Error::other)?;
    let clips = [
        animator.idle,
        animator.travel,
        animator.cast,
        animator.hurt,
        animator.fallen,
    ];
    ui.set_clip(clips[s.preview].clone());
    ui.set_fade_to(clips[(s.preview + 1) % clips.len()].clone());
    ui.set_cue(f64::from(animator.cue_tick) * 0.02);
    timeline::publish(ui, s, &clips[s.preview])?;
    ui.set_summary(format!(
        "{} / 5    •    {}",
        s.preview + 1,
        clips[s.preview]
    ));
    ui.set_has_model(s.model.is_some());
    if let Some(model) = &s.model {
        let bounds = model.bounds();
        let center = bounds.center();
        let size = bounds.size();
        let factor = 2.8 / size.x.max(size.y).max(size.z).max(0.001);
        ui.set_factor(factor);
        ui.set_origin(Point3D::new(
            -center.x * factor,
            -center.y * factor,
            -center.z * factor,
        ));
    }
    Ok(())
}
fn particles(ui: &mut particles_ui::ParticleDesk, s: &State) -> io::Result<()> {
    let effect = ParticleEffect::from_fields(s.doc.fields()).map_err(io::Error::other)?;
    let mut out = Vec::new();
    let origin = [0., -0.65, 0.];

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
    let count = effect.layers.len();
    ui.set_emitter_count(count as i64);
    ui.set_emitter((s.preview + 1).min(count) as i64);
    let (layers, particles) = effect.budget();
    ui.set_summary(format!("{layers} / 16    •    {particles} / 8192"));
    ui.set_effects(out);
    Ok(())
}

macro_rules! editor {
    ($mount:ident,$module:ident,$component:ident,$draw:ident,$hook:path) => {
        fn $mount(state: State) -> io::Result<($module::$component, SceneScope)> {
            fn publish(ui: &mut $module::$component, state: &State) -> io::Result<()> {
                $draw(ui, state)?;
                let fields = state
                    .profile
                    .inspect_fields(state.doc.kind.component(), Some(state.doc.fields()), None)
                    .map_err(io::Error::other)?;
                let mut visible: Vec<_> = fields
                    .iter()
                    .filter(|(_, p, _)| {
                        !matches!(
                            p.kind,
                            FieldKind::Group | FieldKind::List | FieldKind::Array(_)
                        )
                    })
                    .collect();
                if state.doc.kind == Kind::Audio {
                    let prefix = format!("buses[{}].", state.preview);
                    visible.retain(|(name, _, _)| name.starts_with(&prefix));
                }
                if state.doc.kind == Kind::Particles {
                    let count = ParticleEffect::from_fields(state.doc.fields())
                        .map_err(io::Error::other)?
                        .layers
                        .len();
                    let prefix = format!("layers[{}].", state.preview.min(count.saturating_sub(1)));
                    visible.retain(|(name, _, _)| name.starts_with(&prefix));
                }
                if state.doc.kind == Kind::Material {
                    let model = state.doc.material()?;
                    let key = state.graph.selected(&model);
                    if let Some(index) = model.graph.nodes.iter().position(|n| n.id == key) {
                        let prefix = format!("graph.nodes[{index}].kind");
                        visible.retain(|(name, _, _)| name.starts_with(&prefix));
                    }
                    visible.sort_by_key(|(key, _, _)| !key.contains(".kind."));
                }
                let rows = visible
                    .into_iter()
                    .enumerate()
                    .map(|(i, (key, p, value))| $module::AssetRow {
                        index: i as i64,
                        label: if p.label.is_empty() {
                            key.to_owned()
                        } else {
                            p.label.to_string()
                        },
                        key: key.into(),
                        value: value.into(),
                        editable: !p.read_only,
                    })
                    .collect();
                ui.set_file(
                    state
                        .doc
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                );
                ui.set_dirty(state.doc.dirty());
                ui.set_rows(rows);
                Ok(())
            }
            let mut ui = $module::$component::new();
            publish(&mut ui, &state)?;
            let state = Rc::new(RefCell::new(state));
            let mut scope = SceneScope::new();
            $hook(&ui, state.clone(), &mut scope, publish);
            let stored = state.clone();
            scope.keep(
                ui.command()
                    .connect_component(ui.as_weak(), move |ui, verb| {
                        let mut s = stored.borrow_mut();
                        let outcome = s.command(verb).and_then(|()| publish(ui, &s));
                        ui.set_failure(outcome.err().map_or_else(String::new, |e| e.to_string()));
                    }),
            );
            scope.keep(
                ui.edit()
                    .connect_component(ui.as_weak(), move |ui, (key, value)| {
                        let mut s = state.borrow_mut();
                        let outcome = s.edit(key, value).and_then(|()| publish(ui, &s));
                        ui.set_failure(outcome.err().map_or_else(String::new, |e| e.to_string()));
                    }),
            );
            Ok((ui, scope))
        }
    };
}
editor!(mount_mixer, mixer_ui, MixerDesk, mixer, audio::connect);
editor!(
    mount_material,
    material_ui,
    MaterialDesk,
    material,
    graph::connect
);
editor!(
    mount_animation,
    animation_ui,
    AnimationDesk,
    animation,
    timeline::connect
);
fn no_hook(
    _: &particles_ui::ParticleDesk,
    _: Rc<RefCell<State>>,
    _: &mut SceneScope,
    _: fn(&mut particles_ui::ParticleDesk, &State) -> io::Result<()>,
) {
}
editor!(
    mount_particles,
    particles_ui,
    ParticleDesk,
    particles,
    no_hook
);

pub(super) fn open(
    path: &Path,
    create: bool,
    model: Option<&Path>,
    edits: &[String],
    check: bool,
    profile: GameProfile,
) -> Result<(), String> {
    let model = model
        .map(xrack_game_editor::preview_asset_mesh)
        .transpose()
        .map_err(|e| e.to_string())?;
    let mut doc = AssetDocument::open(path, create).map_err(|e| e.to_string())?;
    for input in edits {
        let (key, value) = input.split_once('=').ok_or("Use --set FIELD=VALUE")?;
        doc.edit(&profile, key, value).map_err(|e| e.to_string())?;
    }
    if doc.dirty() {
        doc.save().map_err(|e| e.to_string())?;
    }
    if check {
        println!(
            "{}",
            serde_json::to_string_pretty(doc.fields()).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let state = State {
        doc,
        profile,
        model,
        preview: 0,
        graph: Default::default(),
        timeline: Default::default(),
        audio: Default::default(),
    };
    macro_rules! open_window {
        ($mount:ident) => {{
            let (ui, _scope) = $mount(state).map_err(|e| e.to_string())?;
            xrack_platform_winit::run(ui)
        }};
    }
    match state.doc.kind {
        Kind::Audio => open_window!(mount_mixer),
        Kind::Material => open_window!(mount_material),
        Kind::Animation => open_window!(mount_animation),
        Kind::Particles => open_window!(mount_particles),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asset_previews_render_in_independent_windows() -> Result<(), Box<dyn std::error::Error>> {
        use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
        let temp = tempfile::tempdir()?;
        let model = xrack_game_editor::preview_asset_mesh(Path::new(&std::env::var(
            "STUDIO_ASSET_MODEL",
        )?))?;
        let mut renderer = pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        macro_rules! preview {
            ($file:expr,$mount:ident,$name:expr,$setup:expr) => {{
                let state = State {
                    doc: AssetDocument::open(&temp.path().join($file), true)?,
                    profile: GameProfile::new()?,
                    preview: 0,
                    graph: Default::default(),
                    timeline: Default::default(),
                    audio: Default::default(),
                    model: Some(model.clone()),
                };
                let (mut ui, _scope) = $mount(state)?;
                assert!(!ui.get_rows().is_empty());
                ui.set_seconds(1.35);
                ($setup)(&mut ui);
                let mut scene = PreviewScene::new(Box::new(ui));
                let png = scene.render_scaled(&mut renderer, 2.)?.to_vec();
                assert!(png.len() > 12000);
                if let Some(dir) = std::env::var_os("IRONWOOD_CAPTURE") {
                    let out = std::path::PathBuf::from(dir);
                    std::fs::write(out.join($name), &png)?;
                    std::fs::copy(temp.path().join($file), out.join($file))?;
                }
                png
            }};
        }
        let a = preview!(
            "Mineral.xrmaterial",
            mount_material,
            "asset-material.png",
            |ui: &mut material_ui::MaterialDesk| {
                ui.emit_canvas("add".into(), 1, 0, 0., 0.);
                ui.emit_canvas("add".into(), 0, 0, 0., 0.);
                for (id, x, y) in [
                    (1, 440., 130.),
                    (2, 24., 65.),
                    (3, 225., 170.),
                    (4, 24., 276.),
                ] {
                    let cards = ui.get_cards();
                    let card = cards.iter().find(|c| c.key == id).unwrap();
                    ui.emit_canvas("move".into(), id, 0, x - card.x, y - card.y);
                }
                for (target, port, source) in [(3, 0, 2.), (3, 1, 4.), (1, 0, 3.)] {
                    ui.emit_canvas("wire".into(), target, port, source, 0.);
                    assert_eq!(ui.get_failure(), "");
                }
                let wires = ui.get_wires();
                ui.emit_canvas("wire".into(), 3, 0, 3., 0.);
                assert!(!ui.get_failure().is_empty());
                assert_eq!(wires, ui.get_wires());
                ui.emit_command("undo".into());
                assert_ne!(wires, ui.get_wires());
                ui.emit_command("redo".into());
                assert_eq!(wires, ui.get_wires());
                ui.emit_command("save".into());
                assert_eq!(ui.get_failure(), "");
                assert!(!ui.get_dirty());
            }
        );
        let graph =
            AssetDocument::open(&temp.path().join("Mineral.xrmaterial"), false)?.material()?;
        assert_eq!(graph.graph.nodes.len(), 4);
        assert_eq!(graph.graph.wires.len(), 3);
        if let Some(capture) = std::env::var_os("IRONWOOD_CAPTURE") {
            let file = temp.path().join("Blend.xrmaterial");
            AssetDocument::open(&temp.path().join("Mineral.xrmaterial"), false)?
                .export_function(3, &file)?;
            std::fs::copy(
                file,
                std::path::PathBuf::from(capture).join("Blend.xrmaterial"),
            )?;
        }
        let png = temp.path().join("Paint.png");
        std::fs::write(&png, &a)?;
        let asset = temp.path().join("Texture.xrmaterial");
        let mut doc = AssetDocument::open(&asset, true)?;
        assert!(doc.sibling_image("../Paint.png.xrtex").is_err());
        let normal = doc.add_image(&png, true)?;
        let color = doc.add_image(&png, false)?;
        use xrack_game_editor::resources::material::GraphEdit;
        for (port, source) in [(0, color), (1, normal)] {
            doc.graph_edit(GraphEdit::SetInput {
                target: 1,
                port,
                source: Some(source),
            })?;
        }
        doc.save()?;
        let reopened = AssetDocument::open(&asset, false)?;
        let program = reopened
            .material()?
            .surface_program()
            .map_err(io::Error::other)?;
        assert_eq!(program.textures, ["Paint.png.xrtex"]);
        assert_eq!(program.normal, Some(("Paint.png.xrtex".into(), 255)));
        let cursor = graph::Cursor::default();
        assert!(cursor.image(&reopened, "Paint.png.xrtex").is_some());
        let b = preview!(
            "Scout.xranim",
            mount_animation,
            "asset-animation.png",
            |ui: &mut animation_ui::AnimationDesk| {
                let count = ui.get_keys().len();
                assert_eq!(ui.get_channel(), 1);
                assert!(count > 1);
                ui.emit_timeline("axis".into(), 1, 0., 0.);
                ui.set_seconds(0.27);
                ui.emit_timeline("insert".into(), 0, 0., 0.);
                assert_eq!(ui.get_failure(), "");
                assert_eq!(ui.get_keys().len(), count + 1);
                ui.set_key_time("0".into());
                ui.emit_timeline("apply".into(), 0, 0., 0.);
                assert!(!ui.get_failure().is_empty());
                ui.set_key_time("0.27".into());
                ui.set_value_y("0.45".into());
                ui.emit_timeline("apply".into(), 0, 0., 0.);
                assert_eq!(ui.get_failure(), "");
                ui.emit_timeline("smooth".into(), 0, 0., 0.);
                assert_eq!(ui.get_failure(), "");
                assert_eq!(ui.get_mode_label(), "smooth");
                ui.emit_command("undo".into());
                assert_ne!(ui.get_mode_label(), "smooth");
                ui.emit_command("redo".into());
                assert!(ui.get_tangents());
                ui.set_incoming("1.2".into());
                ui.set_outgoing("-0.6".into());
                ui.emit_timeline("tangent".into(), 0, 0., 0.);
                assert_eq!(ui.get_failure(), "");
                ui.emit_command("save".into());
                assert_eq!(ui.get_failure(), "");
                assert!(!ui.get_dirty());
            }
        );
        let doc = AssetDocument::open(&temp.path().join("Scout.xranim"), false)?;
        let track =
            xrack_game_editor::resources::timeline::track_view(&doc.baked(&model)?, "Idle", 0)?;
        assert!((track.sample(0.27)?[1] - 0.45).abs() < 0.001);
        let slot = track.track.times.iter().position(|t| *t == 0.27).unwrap();
        assert_eq!(track.tangent(slot, 1), Some([1.2, -0.6]));
        assert!(doc.clip_overrides("Actor")?.is_some());
        let c = preview!(
            "Mist.xreffect",
            mount_particles,
            "asset-particles.png",
            |ui: &mut particles_ui::ParticleDesk| {
                for op in [
                    "layer-add",
                    "preset",
                    "layer-duplicate",
                    "layer-remove",
                    "save",
                ] {
                    ui.emit_command(op.into());
                    assert_eq!(ui.get_failure(), "");
                }
                assert_eq!(ui.get_emitter_count(), 2);
                assert_eq!(ui.get_emitter(), 2);
            }
        );
        assert_ne!(a, b);
        assert_ne!(b, c);
        Ok(())
    }
    #[test]
    fn resource_windows_commit_undo_and_reopen() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        macro_rules! check {
            ($file:expr,$mount:ident,$path:expr,$value:expr) => {
                let path = temp.path().join($file);
                let state = State {
                    doc: AssetDocument::open(&path, true)?,
                    profile: GameProfile::new()?,
                    model: None,
                    preview: 0,
                    graph: Default::default(),
                    timeline: Default::default(),
                    audio: Default::default(),
                };
                let (mut ui, _scope) = $mount(state)?;
                ui.emit_edit($path.into(), $value.into());
                assert!(ui.get_dirty(), "{}", ui.get_failure());
                ui.emit_command("undo".into());
                assert!(!ui.get_dirty());
                ui.emit_command("redo".into());
                ui.emit_command("save".into());
                assert_eq!(AssetDocument::open(&path, false)?.fields()[$path], $value);
            };
        }
        check!("rock.xrmaterial", mount_material, "graph.nodes[0].x", "125");
        check!("actor.xranim", mount_animation, "idle", "Stand");
        check!("stage.xrmix", mount_mixer, "buses[1].gain", "85");
        check!("fire.xreffect", mount_particles, "layers[0].rate", "77");
        Ok(())
    }
}
