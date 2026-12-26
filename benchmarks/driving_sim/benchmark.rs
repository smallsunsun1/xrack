//! Replay the Pilot scene, keeping GPU completion and image encoding separate.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use clap::{Parser, ValueEnum};
use driving_sim_ui::DrivingSimulator;
use replay_scene::{
    MatchedCityReplay, city_step_millis, configure_common_lighting, initialize_presentation_trace,
    scene_viewport, viewport_mut,
};
use serde_json::{Value as Json, json};
use xrack_layout::Interaction;
use xrack_renderer_wgpu::{HeadlessRendererStartup, Renderer};
use xrack_runtime::{
    ItemKind, Length, Node, Point3D, Value,
    scene3d::{Mesh3D, SceneCamera},
};

const VIEW_SIZE: [u32; 2] = [1174, 550];
const PARK_VIEW_SIZE: [u32; 2] = [587, 550];
const WINDOW_SIZE: [u32; 2] = [1240, 736];
const OBJECTS: [&str; 7] = [
    "road", "ego", "lead", "left", "right", "passing", "corridor",
];

#[derive(Clone, Copy, ValueEnum)]
enum Backend {
    Aot,
    Interpreter,
}

#[derive(Clone, Copy, ValueEnum)]
enum Workload {
    Orbit,
    Traffic,
    Intersection,
    CityReview,
    Parking,
    #[value(name = "dense-48")]
    Dense48,
    #[value(name = "dense-96")]
    Dense96,
    #[value(name = "dense-192")]
    Dense192,
    Telemetry,
    Exposure,
}

impl Workload {
    fn scenario(self) -> i64 {
        match self {
            Self::Intersection
            | Self::CityReview
            | Self::Dense48
            | Self::Dense96
            | Self::Dense192 => 1,
            Self::Parking => 2,
            _ => 0,
        }
    }

    fn density(self) -> i64 {
        match self {
            Self::Dense48 => 48,
            Self::Dense96 => 96,
            Self::Dense192 => 192,
            _ => 0,
        }
    }

    fn running(self) -> bool {
        self.scenario() != 0 || matches!(self, Self::Traffic)
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Profile {
    Viewport,
    Cockpit,
}

#[derive(Parser)]
struct Args {
    #[arg(long, default_value = "examples/driving_sim/driving_sim.xr")]
    source: PathBuf,
    #[arg(long)]
    output: PathBuf,
    #[arg(long, value_enum, default_value = "aot")]
    backend: Backend,
    #[arg(long, value_enum, default_value = "orbit")]
    workload: Workload,
    /// Play the complete city-review cockpit in a native window.
    #[arg(long)]
    present: bool,
    /// Use shared lighting and record both views and instruments of the parking cockpit.
    #[arg(long)]
    matched_parking: bool,
    #[arg(long, value_enum, default_value = "viewport")]
    profile: Profile,
    /// Keep the city viewport and its clip at the cockpit's original dimensions.
    #[arg(long)]
    isolate_viewport: bool,
    #[arg(long, default_value_t = 144)]
    frames: u32,
    /// Advance the city timer one step per frame to export a native replay.
    #[arg(long)]
    sequential_city: bool,
    /// Render this many device pixels per logical pixel along each axis.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    pixel_ratio: u32,
    /// Render a UHD-capable interpreter fixture at 3840 x 2160.
    #[arg(long, conflicts_with = "present")]
    uhd: bool,
    /// Stream unpadded RGBA8 to stdout. Do not use capture runs for timing.
    #[arg(long, conflicts_with_all=["present","warm_replay","diagnose"])]
    rgba_stream: bool,
    /// Measure completed UHD frames with one to three frames in flight.
    #[arg(long, requires="uhd", value_parser=clap::value_parser!(u8).range(1..=3),
          conflicts_with_all=["present","rgba_stream","warm_replay","diagnose","copy_target","reuse_viewport_texture"])]
    queue_depth: Option<u8>,
    /// Override the viewport cache for an A/B run.
    #[arg(long)]
    cache: Option<bool>,
    /// Sample viewport GPU pass timings in a separate diagnostic run.
    #[arg(long)]
    diagnose: bool,
    /// Read back and hash every frame in a separate correctness replay.
    #[arg(long)]
    verify_pixels: bool,
    /// Warm the same moving workload once before measuring steady state.
    #[arg(long)]
    warm_replay: bool,
    /// Allow GPU copies into the caller-owned RGBA8 target, as with snapshots.
    #[arg(long)]
    copy_target: bool,
    /// Return the viewport texture directly when it is the entire frame.
    #[arg(long)]
    reuse_viewport_texture: bool,
}

enum Simulation {
    Aot(DrivingSimulator),
    Interpreter(xrack_interpreter::Instance),
}

impl Simulation {
    fn load(args: &Args) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(match args.backend {
            Backend::Aot => Self::Aot(DrivingSimulator::new()),
            Backend::Interpreter => {
                let filename = args.source.to_str().ok_or("source path is not UTF-8")?;
                let preview = xrack_compiler::prepare_preview(
                    &fs::read_to_string(&args.source)?,
                    filename,
                    Default::default(),
                )?;
                let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
                    &preview.module,
                    filename,
                    None,
                )?;
                let app = program.create("DrivingSimulator")?;
                if args.uhd {
                    app.set("uhd", Value::Bool(true))?;
                }
                Self::Interpreter(app)
            }
        })
    }

    fn reset(&mut self, workload: Workload, matched: bool) -> Result<(), xrack_interpreter::Error> {
        match self {
            Self::Aot(app) => {
                app.invoke_set_scenario(workload.scenario());
                if workload.density() != 0 {
                    app.invoke_set_density(workload.density());
                }
                if matched && !matches!(workload, Workload::CityReview) {
                    app.set_selected(String::new());
                }
                if workload.running() {
                    app.invoke_toggle_replay();
                }
                if matches!(workload, Workload::Orbit) {
                    app.set_view_mode(2);
                }
            }
            Self::Interpreter(app) => {
                app.invoke("set-scenario", &[Value::Int(workload.scenario())])?;
                if workload.density() != 0 {
                    app.invoke("set-density", &[Value::Int(workload.density())])?;
                }
                if matched && !matches!(workload, Workload::CityReview) {
                    app.set("selected", Value::from(String::new()))?;
                }
                if workload.running() {
                    app.invoke("toggle-replay", &[])?;
                }
                if matches!(workload, Workload::Orbit) {
                    app.set("view-mode", Value::Int(2))?;
                }
            }
        }
        Ok(())
    }

    fn step(&mut self, args: &Args, index: u32) -> Result<(), xrack_interpreter::Error> {
        if args.sequential_city {
            match self {
                Self::Aot(app) => app.invoke_advance(),
                Self::Interpreter(app) => {
                    app.invoke("advance", &[])?;
                }
            }
            return Ok(());
        }
        let workload = args.workload;
        // Seek forward across the hidden interval, rewind, and play
        // through the same merge again without advancing by wall time.
        let tick = match i64::from(index % 144) {
            i @ 0..=39 => i * 2,
            i @ 40..=63 => i + 64,
            i @ 64..=95 => i + 10,
            i @ 96..=127 => i + 14,
            i => i + 36,
        };
        let orbit = -0.36 + f64::from(index) * 0.009;
        match self {
            Self::Aot(app) => match workload {
                Workload::Orbit => app.set_orbit_azimuth(orbit),
                Workload::CityReview => app.invoke_seek_city(tick),
                Workload::Traffic => {
                    if index == 48 {
                        app.set_target_lane(-1);
                    }
                    app.invoke_advance();
                }
                Workload::Intersection
                | Workload::Parking
                | Workload::Dense48
                | Workload::Dense96
                | Workload::Dense192 => app.invoke_advance(),
                Workload::Telemetry => app.set_reported_speed(80 + i64::from(index % 31)),
                Workload::Exposure => {}
            },
            Self::Interpreter(app) => match workload {
                Workload::Orbit => app.set("orbit-azimuth", Value::Float(orbit))?,
                Workload::CityReview => {
                    app.invoke("seek-city", &[Value::Int(tick)])?;
                }
                Workload::Traffic => {
                    if index == 48 {
                        app.set("target-lane", Value::Int(-1))?;
                    }
                    app.invoke("advance", &[])?;
                }
                Workload::Intersection
                | Workload::Parking
                | Workload::Dense48
                | Workload::Dense96
                | Workload::Dense192 => {
                    app.invoke("advance", &[])?;
                }
                Workload::Telemetry => {
                    app.set("reported-speed", Value::Int(80 + i64::from(index % 31)))?;
                }
                Workload::Exposure => {}
            },
        }
        Ok(())
    }

    fn scene(&self) -> Result<Node, xrack_interpreter::Error> {
        match self {
            Self::Aot(app) => Ok(app.render()),
            Self::Interpreter(app) => Ok(app.try_render()?.as_ref().clone()),
        }
    }

    fn replay_assets(&self) -> Result<ReplayAssets, Box<dyn std::error::Error>> {
        let model = match self {
            Self::Aot(app) => app.get_replay_assets(),
            Self::Interpreter(app) => {
                let Value::SceneObjects(model) = app.get("replay-assets")? else {
                    return Err("missing replay asset model".into());
                };
                model
            }
        };
        Ok(ReplayAssets(
            model
                .objects()
                .iter()
                .map(|object| (object.id.clone(), object.mesh.clone()))
                .collect(),
        ))
    }

    fn review_events(&self) -> Result<Json, Box<dyn std::error::Error>> {
        let events: Vec<Json> = match self {
            Self::Aot(app) => app
                .get_city_events()
                .iter()
                .map(|marker| json!({"tick": marker.tick, "label": marker.label}))
                .collect(),
            Self::Interpreter(app) => {
                let Value::RecordList(markers) = app.get("city-events")? else {
                    return Err("missing city event table".into());
                };
                markers
                    .model()
                    .snapshot()
                    .iter()
                    .map(|marker| {
                        let (Some(Value::Int(tick)), Some(Value::String(label))) =
                            (marker.field("tick"), marker.field("label"))
                        else {
                            return Err("malformed city event marker");
                        };
                        Ok(json!({"tick": tick, "label": label.as_str()}))
                    })
                    .collect::<Result<_, _>>()?
            }
        };
        Ok(json!(events))
    }

    fn review_state(&self) -> Result<Json, Box<dyn std::error::Error>> {
        Ok(match self {
            Self::Aot(app) => json!({
                "tick": app.get_ticks(), "end": app.get_replay_end(),
                "speed": app.get_speed(), "selected": app.get_selected(),
                "running": app.get_running(), "red_light": app.get_city_red_light(),
                "past_stop_line": app.get_city_past_stop_line(),
                "stop_distance": app.get_city_stop_distance(),
                "tracking_state": app.get_city_tracking_state(),
                "tracking_label": app.get_city_tracking_label(),
                "target_range": app.get_city_target_range(),
                "observed_range": app.get_city_observed_range(),
                "report_age_ticks": app.get_city_report_age_ticks(),
            }),
            Self::Interpreter(app) => {
                let mut state = serde_json::Map::new();
                for (name, property) in [
                    ("tick", "ticks"),
                    ("end", "replay-end"),
                    ("speed", "speed"),
                    ("selected", "selected"),
                    ("running", "running"),
                    ("red_light", "city-red-light"),
                    ("past_stop_line", "city-past-stop-line"),
                    ("stop_distance", "city-stop-distance"),
                    ("tracking_state", "city-tracking-state"),
                    ("tracking_label", "city-tracking-label"),
                    ("target_range", "city-target-range"),
                    ("observed_range", "city-observed-range"),
                    ("report_age_ticks", "city-report-age-ticks"),
                ] {
                    let value = match app.get(property)? {
                        Value::Int(value) => json!(value),
                        Value::Bool(value) => json!(value),
                        Value::String(value) => json!(value.as_str()),
                        _ => return Err(format!("invalid review property {property}").into()),
                    };
                    state.insert(name.into(), value);
                }
                Json::Object(state)
            }
        })
    }

    fn parking_hud(&self, scene: &Node) -> Result<Json, Box<dyn std::error::Error>> {
        let element = |id: &str| {
            scene_element(scene, id).ok_or_else(|| format!("missing parking instrument {id}"))
        };
        let text = |id: &str| {
            element(id)?
                .text("text")
                .ok_or_else(|| format!("missing parking label {id}"))
        };
        let mut meters = Vec::with_capacity(3);
        for (label, meter) in [
            ("parking-left-distance", "parking-left-meter"),
            ("parking-distance", "parking-rear-meter"),
            ("parking-right-distance", "parking-right-meter"),
        ] {
            let meter = element(meter)?;
            let width = meter.length("width").ok_or("missing meter width")?;
            let progress = meter
                .number("progress")
                .ok_or("missing clearance progress")?;
            let color = meter.color("color").ok_or("missing clearance color")?;
            meters.push(json!({
                "label": text(label)?,
                "length": width * progress as f32,
                "color": format!("#{:06x}", color.0 >> 8),
            }));
        }
        let running = match self {
            Self::Aot(app) => app.get_running(),
            Self::Interpreter(app) => match app.get("running")? {
                Value::Bool(value) => value,
                _ => return Err("invalid running state".into()),
            },
        };
        let status_color = element("parking-status")?
            .color("color")
            .ok_or("missing parking status color")?;
        Ok(json!({
            "status": text("parking-status")?,
            "status_color": format!("#{:06x}", status_color.0 >> 8),
            "running": running,
            "play": text("play-button")?,
            "meters": meters,
        }))
    }

    fn lane(&self) -> Result<[f64; 2], xrack_interpreter::Error> {
        let (target, position) = match self {
            Self::Aot(app) => (app.get_target_lane(), app.get_ego_x()),
            Self::Interpreter(app) => {
                let (Value::Int(target), Value::Float(position)) =
                    (app.get("target-lane")?, app.get("ego-x")?)
                else {
                    return Ok([0.0; 2]);
                };
                (target, position)
            }
        };
        let delta = (target as f64 * 3.56 - position) / 3.56;
        Ok([(-delta).clamp(0.0, 1.0), delta.clamp(0.0, 1.0)])
    }
}

fn scene_element<'a>(scene: &'a Node, id: &str) -> Option<&'a Node> {
    if scene.element_id() == Some(id) {
        return Some(scene);
    }
    scene
        .children
        .iter()
        .find_map(|child| scene_element(child, id))
}

fn isolate_primary_viewport(node: &mut Node) -> Option<()> {
    if node.kind == ItemKind::SceneView3D && node.element_id() == Some("viewport") {
        return Some(());
    }
    let index = node
        .children
        .iter()
        .position(|child| scene_viewport(child, "viewport").is_some())?;
    let mut branch = node.children.remove(index);
    isolate_primary_viewport(&mut branch)?;
    node.children.clear();
    node.children.push(branch);
    Some(())
}

fn measure_scene(
    mut scene: Node,
    args: &Args,
    frame: Option<u32>,
) -> Result<Node, Box<dyn std::error::Error>> {
    if matches!(args.workload, Workload::Exposure) {
        let exposure = if frame.is_some_and(|frame| frame.is_multiple_of(2)) {
            0.48
        } else {
            1.0
        };
        viewport_mut(&mut scene, "viewport")
            .ok_or("missing viewport")?
            .properties
            .insert("scene-exposure", Value::Float(exposure));
    }
    if let Some(cache) = args.cache {
        viewport_mut(&mut scene, "viewport")
            .ok_or("missing viewport")?
            .properties
            .insert("cache-rendering", Value::Bool(cache));
    }
    if matches!(args.profile, Profile::Cockpit) {
        if matches!(args.workload, Workload::CityReview) || args.matched_parking {
            configure_common_lighting(
                viewport_mut(&mut scene, "viewport").ok_or("missing review viewport")?,
            );
        }
        if args.matched_parking {
            configure_common_lighting(
                viewport_mut(&mut scene, "parking-top").ok_or("missing parking top view")?,
            );
        }
        if args.isolate_viewport {
            isolate_primary_viewport(&mut scene).ok_or("missing viewport in the cockpit")?;
        }
        return Ok(scene);
    }
    let mut root = Node::new(ItemKind::Window, None);
    let view = scene_viewport(&scene, "viewport").ok_or("missing viewport")?;
    root.children.push(matched_view(view.clone(), 0.0));
    if matches!(args.workload, Workload::Parking) {
        let view = scene_viewport(&scene, "parking-top").ok_or("missing parking top view")?;
        root.children
            .push(matched_view(view.clone(), f64::from(PARK_VIEW_SIZE[0])));
    }
    Ok(root)
}

fn matched_view(mut view: Node, x: f64) -> Node {
    use xrack_runtime::PropertyId;
    for name in [
        PropertyId::X,
        PropertyId::Y,
        PropertyId::CLIP,
        PropertyId::BACKGROUND,
    ] {
        view.properties.remove(name);
    }
    configure_common_lighting(&mut view);
    if x > 0.0 {
        view.properties.insert(PropertyId::X, Length(x).into());
    }
    view
}

fn camera_trace(view: &Node, size: [u32; 2]) -> Result<Json, &'static str> {
    let camera = SceneCamera::for_view(view, size.map(f64::from)).ok_or("missing camera")?;
    let rows = camera.clip_rows();
    let vertical = rows[1][..3].iter().map(|v| v * v).sum::<f32>().sqrt();
    let [near, far, _, _] = camera.depth_projection();
    Ok(json!({
        "position": camera.eye_position(), "axes": camera.lateral_axes(), "near": near,
        "far": far, "fov": (2.0 * vertical.recip().atan()).to_degrees(),
        "ortho_height": camera.is_orthographic().then_some(2.0 / vertical),
    }))
}

#[derive(Default)]
struct ReplayAssets(Vec<(String, Mesh3D)>);

impl ReplayAssets {
    fn name(&self, mesh: &Mesh3D) -> Option<&str> {
        let Mesh3D::Imported(actual) = mesh else {
            return None;
        };
        self.0.iter().find_map(|(name, source)| match source {
            Mesh3D::Imported(source)
                if Arc::ptr_eq(actual.vertex_streams(), source.vertex_streams()) =>
            {
                Some(name.as_str())
            }
            _ => None,
        })
    }
}

fn trace(
    scene: &Node,
    simulation: &Simulation,
    args: &Args,
    assets: &ReplayAssets,
) -> Result<Json, Box<dyn std::error::Error>> {
    let workload = args.workload;
    let view = scene_viewport(scene, "viewport").ok_or("missing viewport")?;
    let Some(Value::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing prepared scene".into());
    };
    let split = matches!(workload, Workload::Parking);
    let camera = camera_trace(
        view,
        if split {
            PARK_VIEW_SIZE
        } else if args.uhd {
            [1920, 1080]
        } else {
            VIEW_SIZE
        },
    )?;
    let mut lights = Vec::new();
    if let Some(Value::SceneLights(source)) = view.properties.get("lights") {
        for light in source.resolve(Some(model)).iter() {
            if let xrack_runtime::scene3d::SceneLightSource::Directional { toward_light } =
                light.source
            {
                lights.push(json!({"toward": toward_light, "radiance": light.radiance}));
            }
        }
    }
    if workload.scenario() != 0 {
        let mut ids = BTreeSet::new();
        let objects: Vec<_> = model
            .objects()
            .iter()
            .map(|object| {
                let id = object.instance_order().map_or_else(
                    || object.id.clone(),
                    |entry| format!("{}#{}", object.id, entry.ordinal),
                );
                if !ids.insert(id.clone()) {
                    return Err(format!("duplicate replay object {id}"));
                }
                let asset = assets
                    .name(&object.mesh)
                    .ok_or_else(|| format!("unregistered replay mesh for {id}"))?;
                Ok(
                    json!({"id": id, "asset": asset, "transform": object.transform_rows(),
                    "tint": format!("#{:06x}", object.color.0 >> 8)}),
                )
            })
            .collect::<Result<_, String>>()?;
        if workload.density() > 0
            && objects
                .iter()
                .filter(|object| object["asset"] == "vehicle")
                .count() as i64
                != workload.density()
        {
            return Err(format!("dense replay expected {} vehicles", workload.density()).into());
        }
        let secondary = scene_viewport(scene, "parking-top")
            .map(|node| camera_trace(node, PARK_VIEW_SIZE))
            .transpose()?;
        let mut frame =
            json!({"camera": camera, "secondary": secondary, "objects": objects, "lights": lights});
        if matches!(workload, Workload::CityReview) {
            let mut state = simulation.review_state()?;
            if let Some(point) =
                model.map_position("city-neighbor", "", Point3D::new(0.0, 1.9, 0.0))
                && let Some(camera) = SceneCamera::for_view(view, VIEW_SIZE.map(f64::from))
            {
                let point = camera.project(point);
                if point.inside {
                    state["target_point"] = json!([point.point.x.0, point.point.y.0]);
                }
            }
            if let Some(tag) = scene_element(scene, "city-last-seen-tag") {
                let x = tag.length("x").ok_or("missing last seen marker x")?;
                let y = tag.length("y").ok_or("missing last seen marker y")?;
                state["last_seen_tag"] = json!([x, y]);
            }
            frame["review"] = state;
        } else if args.matched_parking {
            frame["review"] = simulation.parking_hud(scene)?;
        }
        return Ok(frame);
    }
    let poses: Vec<_> = OBJECTS
        .into_iter()
        .map(|id| {
            model
                .map_position(id, "", Point3D::default())
                .map(|p| [p.x, p.y, p.z])
        })
        .collect();
    Ok(json!({
        "camera": camera,
        "poses": poses, "route": simulation.lane()?, "lights": lights,
    }))
}

fn read_pixels(
    renderer: &Renderer,
    target: &wgpu::Texture,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let bytes = target.width() * 4;
    let stride =
        bytes.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Pilot pixel comparison"),
        size: u64::from(stride) * u64::from(target.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        target.size(),
    );
    renderer.queue.submit([encoder.finish()]);
    let (send, receive) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    receive.recv_timeout(Duration::from_secs(5))??;
    let mapped = buffer.slice(..).get_mapped_range()?;
    Ok(mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..bytes as usize].iter().copied())
        .collect())
}

fn draw_frame(
    renderer: &mut Renderer,
    scene: &Node,
    target: &wgpu::Texture,
    input: &Interaction,
    args: &Args,
) -> Result<Option<xrack_renderer_wgpu::OffscreenFrame>, String> {
    let scale = args.pixel_ratio as f32;
    if args.reuse_viewport_texture {
        Ok(Some(
            renderer.draw_offscreen(scene, target, scale, input)?.1,
        ))
    } else {
        renderer.draw(scene, target, scale, input)?;
        Ok(None)
    }
}

fn present_replay(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    if !matches!(args.workload, Workload::CityReview) || !matches!(args.profile, Profile::Cockpit) {
        return Err("--present requires --workload city-review --profile cockpit".into());
    }
    let profile = initialize_presentation_trace(true)?;
    let mut simulation = Simulation::load(args)?;
    simulation.reset(Workload::CityReview, false)?;
    let period = city_step_millis(&simulation.scene()?)?;
    eprintln!("pilot_step_millis={period}");
    match simulation {
        Simulation::Aot(app) => xrack_platform_winit::run_with_frame_profile(
            MatchedCityReplay::new(app, |app| Some(app.get_ticks())),
            profile,
        ),
        Simulation::Interpreter(app) => xrack_platform_winit::run_with_frame_profile(
            MatchedCityReplay::new(app, |app| match app.get("ticks") {
                Ok(Value::Int(tick)) => Some(tick),
                _ => None,
            }),
            profile,
        ),
    }?;
    Ok(())
}

fn queued_replay(
    simulation: &mut Simulation,
    renderer: &mut Renderer,
    args: &Args,
    size: [u32; 2],
    depth: u8,
) -> Result<(), Box<dyn std::error::Error>> {
    use xrack_renderer_wgpu::OffscreenQueue;
    let input = Interaction::default();
    let mut ring = OffscreenQueue::new(renderer, size, usize::from(depth))?;
    let mut hashes = Vec::new();
    // Drain all warm-up work before timing. Include both filling and
    // draining the queue in the measured interval.
    for warmup in [true, false] {
        simulation.reset(args.workload, true)?;
        let mut completed = 0;
        let start = Instant::now();
        for i in 0..args
            .frames
            .checked_add(u32::from(depth))
            .ok_or("frame count overflow")?
        {
            let scene = if i < args.frames {
                simulation.step(args, i)?;
                Some(measure_scene(simulation.scene()?, args, Some(i))?)
            } else {
                None
            };
            if ring.is_full() || (scene.is_none() && !ring.is_empty()) {
                let (tag, hash) = ring
                    .retire(Duration::from_secs(60), |tag, frame| {
                        let hash = if args.verify_pixels && !warmup {
                            let pixels = read_pixels(renderer, frame.texture())?;
                            let mut h = DefaultHasher::new();
                            pixels.hash(&mut h);
                            Some(format!("{:016x}", h.finish()))
                        } else {
                            None
                        };
                        Ok::<_, Box<dyn std::error::Error>>((tag, hash))
                    })?
                    .ok_or("missing queued frame")??;
                if tag != completed {
                    return Err("unexpected retirement order".into());
                }
                completed += 1;
                if let Some(hash) = hash {
                    hashes.push(hash);
                }
            }
            if let Some(scene) = scene {
                ring.submit(renderer, &scene, args.pixel_ratio as f32, &input, i)?;
            }
        }
        let elapsed = start.elapsed();
        let stats = renderer.scene_draw_stats();
        if completed != args.frames
            || !ring.is_empty()
            || stats.last_raster_size != size
            || stats.last_sample_count != 4
        {
            return Err("incomplete UHD replay or unexpected raster settings".into());
        }
        if !warmup {
            let report = json!({"size":size,"frames":completed,"depth":depth,
                "completed_fps":(!args.verify_pixels).then(||f64::from(completed)/elapsed.as_secs_f64()),
                "pixel_hashes":hashes});
            fs::write(
                args.output.join("queued.json"),
                serde_json::to_vec_pretty(&report)?,
            )?;
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let entry = Instant::now();
    let args = Args::parse();
    if args.present {
        return present_replay(&args);
    }
    if args.frames == 0 {
        return Err("frames must be positive".into());
    }
    if args.sequential_city
        && (!matches!(args.workload, Workload::CityReview)
            || !matches!(args.profile, Profile::Cockpit)
            || args.isolate_viewport)
    {
        return Err("--sequential-city requires the full city-review cockpit".into());
    }
    if args.isolate_viewport
        && !(matches!(args.workload, Workload::CityReview)
            && matches!(args.profile, Profile::Cockpit))
    {
        return Err("--isolate-viewport requires --workload city-review --profile cockpit".into());
    }
    if args.matched_parking
        && !(matches!(args.workload, Workload::Parking) && matches!(args.profile, Profile::Cockpit))
    {
        return Err("--matched-parking requires --workload parking --profile cockpit".into());
    }
    fs::create_dir_all(&args.output)?;
    if args.uhd
        && !matches!(
            (args.backend, args.profile, args.workload, args.pixel_ratio),
            (
                Backend::Interpreter,
                Profile::Viewport,
                Workload::Intersection,
                2
            )
        )
    {
        return Err(
            "--uhd requires a single interpreter scenario viewport and --pixel-ratio 2".into(),
        );
    }
    let logical_size = match args.profile {
        Profile::Viewport if args.uhd => [1920, 1080],
        Profile::Viewport => VIEW_SIZE,
        Profile::Cockpit => WINDOW_SIZE,
    };
    let [Some(width), Some(height)] = logical_size.map(|side| side.checked_mul(args.pixel_ratio))
    else {
        return Err("benchmark dimensions exceed the supported integer range".into());
    };
    let size = [width, height];
    let load = Instant::now();
    // The viewport fixtures consist of 3D views with no system-font content.
    let renderer_startup = match args.profile {
        Profile::Viewport => HeadlessRendererStartup::start_bundled_only(),
        Profile::Cockpit => HeadlessRendererStartup::start(),
    };
    let mut simulation = Simulation::load(&args)?;
    simulation.reset(args.workload, matches!(args.profile, Profile::Viewport))?;
    if args.sequential_city
        && i64::from(args.frames)
            > simulation.review_state()?["end"]
                .as_i64()
                .unwrap_or_default()
    {
        return Err("sequential replay exceeds the city timeline".into());
    }
    let first_scene = measure_scene(simulation.scene()?, &args, None)?;
    let (mut renderer, device) = renderer_startup.finish(&first_scene)?;
    let adapter = device.adapter_info();
    if adapter.backend != wgpu::Backend::Metal {
        return Err(format!("expected Metal, selected {adapter:?}").into());
    }
    renderer.set_viewport_statistics_enabled(args.diagnose);
    if size
        .into_iter()
        .any(|side| side > renderer.device.limits().max_texture_dimension_2d)
    {
        return Err(format!("benchmark dimensions {size:?} exceed the GPU texture limit").into());
    }
    if let Some(depth) = args.queue_depth {
        return queued_replay(&mut simulation, &mut renderer, &args, size, depth);
    }
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Pilot comparison"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | if args.copy_target {
                wgpu::TextureUsages::COPY_DST
            } else {
                wgpu::TextureUsages::empty()
            },
        view_formats: &[],
    });
    let input = Interaction::default();
    let replay_step_millis = args
        .sequential_city
        .then(|| city_step_millis(&first_scene))
        .transpose()?;
    let review = matches!(args.workload, Workload::CityReview);
    let trace_replay = !args.rgba_stream
        && (matches!(args.profile, Profile::Viewport) || review || args.matched_parking);
    let assets = if trace_replay && args.workload.scenario() != 0 {
        simulation.replay_assets()?
    } else {
        ReplayAssets::default()
    };
    let first_trace = if trace_replay {
        Some(trace(&first_scene, &simulation, &args, &assets)?)
    } else {
        None
    };
    let setup_ms = load.elapsed().as_secs_f64() * 1000.0;
    let first = Instant::now();
    let initial = draw_frame(&mut renderer, &first_scene, &target, &input, &args)?;
    let cold_submit_ms = first.elapsed().as_secs_f64() * 1000.0;
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    let cold_ms = first.elapsed().as_secs_f64() * 1000.0;
    let entry_to_first_frame_ms = entry.elapsed().as_secs_f64() * 1000.0;
    let cold_viewport_gpu_ns = if args.diagnose {
        renderer.poll_viewport_gpu_timing();
        renderer
            .viewport_statistics()
            .and_then(|view| view.gpu.as_ref())
            .map(|frame| frame.views.iter().map(|view| view.gpu_nanos).sum::<u64>())
    } else {
        None
    };
    fs::write(
        args.output.join("initial.rgba"),
        read_pixels(
            &renderer,
            initial.as_ref().map_or(&target, |frame| frame.texture()),
        )?,
    )?;
    drop(initial);
    let mut frames = Vec::new();
    for _ in 0..12 {
        draw_frame(&mut renderer, &first_scene, &target, &input, &args)?;
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    }
    if args.warm_replay {
        for i in 0..args.frames {
            simulation.step(&args, i)?;
            let scene = measure_scene(simulation.scene()?, &args, Some(i))?;
            let output = draw_frame(&mut renderer, &scene, &target, &input, &args)?;
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            if i == args.frames / 2 {
                let texture = output.as_ref().map_or(&target, |frame| frame.texture());
                fs::write(
                    args.output.join("midpoint.rgba"),
                    read_pixels(&renderer, texture)?,
                )?;
            }
            if first_trace.is_some() {
                frames.push(trace(&scene, &simulation, &args, &assets)?);
            }
        }
        simulation.reset(args.workload, matches!(args.profile, Profile::Viewport))?;
        let reset_scene = measure_scene(simulation.scene()?, &args, None)?;
        draw_frame(&mut renderer, &reset_scene, &target, &input, &args)?;
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    }
    let baseline = renderer.scene_draw_stats();
    let layer_baseline = renderer.opacity_layer_stats();
    let mut times = Vec::new();
    let mut submits = Vec::new();
    let mut evaluations = Vec::new();
    let mut simulation_steps = Vec::new();
    let mut component_evaluations = Vec::new();
    let mut scene_preparations = Vec::new();
    let mut completion_waits = Vec::new();
    let mut pixel_hashes = Vec::new();
    let mut gpu_frames = BTreeMap::new();
    let first_viewport_frame = renderer.viewport_statistics().map(|view| view.frame + 1);
    for i in 0..args.frames {
        let prepare = Instant::now();
        simulation.step(&args, i)?;
        let step_done = Instant::now();
        let scene = simulation.scene()?;
        let component_done = Instant::now();
        let scene = measure_scene(scene, &args, Some(i))?;
        let render_start = Instant::now();
        simulation_steps.push((step_done - prepare).as_secs_f64() * 1000.0);
        component_evaluations.push((component_done - step_done).as_secs_f64() * 1000.0);
        scene_preparations.push((render_start - component_done).as_secs_f64() * 1000.0);
        evaluations.push((render_start - prepare).as_secs_f64() * 1000.0);
        let render = Instant::now();
        let output = draw_frame(&mut renderer, &scene, &target, &input, &args)?;
        let submitted = Instant::now();
        submits.push((submitted - render).as_secs_f64() * 1000.0);
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        let completed = Instant::now();
        times.push((completed - render).as_secs_f64() * 1000.0);
        completion_waits.push((completed - submitted).as_secs_f64() * 1000.0);
        if args.diagnose {
            renderer.poll_viewport_gpu_timing();
            if let Some(gpu) = renderer
                .viewport_statistics()
                .and_then(|view| view.gpu.as_ref())
            {
                gpu_frames
                    .entry(gpu.frame)
                    .or_insert_with(|| gpu.views.iter().map(|view| view.gpu_nanos).sum::<u64>());
            }
        }
        if first_trace.is_some() && !args.warm_replay {
            frames.push(trace(&scene, &simulation, &args, &assets)?);
        }
        if args.rgba_stream || args.verify_pixels || (!args.warm_replay && i == args.frames / 2) {
            let pixels = read_pixels(
                &renderer,
                output.as_ref().map_or(&target, |frame| frame.texture()),
            )?;
            if args.rgba_stream {
                use std::io::Write;
                std::io::stdout().lock().write_all(&pixels)?;
            }
            if args.verify_pixels {
                let mut hash = DefaultHasher::new();
                pixels.hash(&mut hash);
                pixel_hashes.push(format!("{:016x}", hash.finish()));
            }
            if i == args.frames / 2 {
                fs::write(args.output.join("midpoint.rgba"), &pixels)?;
            }
        }
    }
    let stats = renderer.scene_draw_stats();
    if args.workload.density() > 0 && stats.color_draws == baseline.color_draws {
        return Err("dense replay did not submit any geometry".into());
    }
    let logical_viewport = if matches!(args.workload, Workload::Parking) {
        PARK_VIEW_SIZE
    } else if review {
        VIEW_SIZE
    } else {
        logical_size
    };
    let viewport_size = logical_viewport.map(|side| side * args.pixel_ratio);
    if (trace_replay || args.uhd)
        && (stats.last_raster_size != viewport_size || stats.last_sample_count != 4)
    {
        return Err(format!(
            "expected a {viewport_size:?} viewport at 4× MSAA, rendered {:?} at {}×",
            stats.last_raster_size, stats.last_sample_count
        )
        .into());
    }
    let profiling =
        if args.diagnose {
            renderer.poll_viewport_gpu_timing();
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            renderer.poll_viewport_gpu_timing();
            renderer.viewport_statistics().map(|profile| {
                let gpu =
                    profile.gpu.as_ref().map(|frame| {
                        frame.views.iter().map(|view| json!({
                    "id": view.id, "nanos": view.gpu_nanos,
                    "passes": view.passes.iter().map(|pass| json!({
                        "name": pass.name, "count": pass.count, "nanos": pass.gpu_nanos,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>()
                    });
                json!({
                    "gpu_timing_supported": profile.gpu_timing_supported,
                    "gpu": gpu,
                    "views": profile.views.iter().map(|view| json!({
                        "id": view.id, "cpu_record_micros": view.cpu_record_micros,
                        "color_draws": view.mesh_draws, "vertices": view.mesh_vertices,
                    })).collect::<Vec<_>>(),
                })
            })
        } else {
            None
        };
    let layers = renderer.opacity_layer_stats();
    let mut report = json!({
        "adapter": adapter.name, "backend": format!("{:?}", adapter.backend), "size": size,
        "logical_size": logical_size, "pixel_ratio": args.pixel_ratio,
        "setup_ms": setup_ms, "cold_ms": cold_ms, "cold_submit_ms": cold_submit_ms,
        "cold_viewport_gpu_ns": cold_viewport_gpu_ns,
        "entry_to_first_frame_ms": entry_to_first_frame_ms,
        "render_ms": times, "prepare_ms": evaluations, "submit_ms": submits, "viewport_profile": profiling,
        "simulation_step_ms": simulation_steps, "component_eval_ms": component_evaluations,
        "scene_prepare_ms": scene_preparations, "gpu_completion_wait_ms": completion_waits,
        "dense_vehicles": args.workload.density(),
        "viewport_gpu_ns": first_viewport_frame.map(|first| {
            (first..first + args.frames as u64).map(|frame| gpu_frames.get(&frame).copied()).collect::<Vec<_>>()
        }),
        "isolated_viewport": args.isolate_viewport,
        "retained_layer_rasters": layers.rasterized - layer_baseline.rasterized,
        "retained_layer_hits": layers.reused - layer_baseline.reused,
        "viewport_renders": stats.viewport_renders - baseline.viewport_renders,
        "viewport_cache_hits": stats.viewport_cache_hits - baseline.viewport_cache_hits,
        "display_input_cache_hits": stats.display_input_cache_hits - baseline.display_input_cache_hits,
        "color_draws": stats.color_draws - baseline.color_draws,
        "color_vertex_references": stats.color_vertices - baseline.color_vertices,
        "culled_instances": stats.culled_instances - baseline.culled_instances,
        "viewport_blits": stats.viewport_blits - baseline.viewport_blits,
        "viewport_copies": stats.viewport_copies - baseline.viewport_copies,
        "viewport_frame_aliases": stats.viewport_frame_aliases - baseline.viewport_frame_aliases,
        "viewport_bundle_hits": stats.viewport_bundle_hits - baseline.viewport_bundle_hits,
        "viewport_transparent_bundle_hits": stats.viewport_transparent_bundle_hits - baseline.viewport_transparent_bundle_hits,
        "instance_upload_bytes": stats.instance_upload_bytes - baseline.instance_upload_bytes,
        "instance_buffer_allocations": stats.instance_buffer_allocations - baseline.instance_buffer_allocations,
        "shared_scene_writes": stats.shared_scene_writes - baseline.shared_scene_writes,
        "hdr_resolves": stats.hdr_resolves - baseline.hdr_resolves,
        "mesh_uploads": renderer.scene_mesh_uploads(), "pixel_hashes": pixel_hashes,
    });
    report["gpu_parent_dispatches"] =
        (stats.gpu_parent_dispatches - baseline.gpu_parent_dispatches).into();
    report["gpu_parent_instances"] =
        (stats.gpu_parent_instances - baseline.gpu_parent_instances).into();
    report["gpu_parent_bytes"] = (stats.gpu_parent_bytes - baseline.gpu_parent_bytes).into();
    report["gpu_local_transform_bytes"] =
        (stats.gpu_local_transform_bytes - baseline.gpu_local_transform_bytes).into();
    report["gpu_lod_batches"] = (stats.gpu_lod_batches - baseline.gpu_lod_batches).into();
    report["gpu_indirect_draws"] = (stats.gpu_indirect_draws - baseline.gpu_indirect_draws).into();
    fs::write(
        args.output.join("xrack.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    if let Some(first_trace) = first_trace {
        let mut replay = json!({
            "size": size, "names": OBJECTS, "samples": 4, "first": first_trace, "warm_replay": args.warm_replay,
            "schema_version": 2, "scenario": args.workload.scenario(), "dense_vehicles": args.workload.density(), "views": if matches!(args.workload, Workload::Parking) { 2 } else { 1 },
            "frames": frames,
            "review_cockpit": review && matches!(args.profile, Profile::Cockpit),
            "parking_cockpit": args.matched_parking,
            "review_events": if review { simulation.review_events()? } else { Json::Null },
        });
        if let Some(period) = replay_step_millis {
            replay["step_millis"] = json!(period);
        }
        if args.pixel_ratio != 1 {
            replay["pixel_ratio"] = json!(args.pixel_ratio);
        }
        fs::write(args.output.join("trace.json"), serde_json::to_vec(&replay)?)?;
    }
    Ok(())
}
