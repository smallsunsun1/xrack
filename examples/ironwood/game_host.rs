//! Ironwood owns the Rust types, scene reader, simulation and renderer.
//! Studio understands only a versioned stream of messages and rendered frames.
mod trial;
use clap::Parser;
use ironwood_game::{Playtest, balance};
use ironwood_ui::Ironwood;
use std::{io, rc::Rc, time::Duration};
use xrack_game::map::WorldMap;
use xrack_game_editor::ipc::frames::Producer;
use xrack_game_editor::ipc::objects::View;
use xrack_game_editor::ipc::objects::{Breakpoint, PoseSample, SimulationReport};
use xrack_game_editor::ipc::reflect::{Server, Update};
use xrack_game_editor::ipc::{self as wire, Hello, Input, Reply, Request, Session, invalid};
use xrack_game_editor::{Simulation, assets::Assets};
use xrack_layout::Point;
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
use xrack_runtime::{KeyEvent, KeyModifiers, SceneScope, WeakComponent};

#[derive(Parser)]
struct Options {
    /// Serve the private XRack Studio control stream.
    #[arg(long)]
    studio_ipc: bool,
    #[arg(long, conflicts_with = "studio_ipc")]
    level: Option<String>,
    #[arg(long, conflicts_with = "studio_ipc")]
    check: Option<u32>,
    /// Render the exported 3D viewport at 3840 by 2160.
    #[arg(long = "4k", visible_alias = "uhd", conflicts_with = "studio_ipc")]
    uhd: bool,
}

struct Player {
    tape: trial::Tape,
    authored: Option<Simulation>,
    assets: Rc<Assets>,
    trial: bool,
    listener: Option<std::net::TcpListener>,
    peer: Option<ironwood_game::DebugSeat>,
    simulation: Playtest,
    objects: Server,
    session: Session,
    map: WorldMap,
    scene: PreviewScene,
    view: WeakComponent<Ironwood>,
    _scope: SceneScope,
    editable: bool,
    held: bool,
    projected: Option<[f64; 3]>,
}
impl Player {
    fn new(
        map: WorldMap,
        editable: bool,
        session: Session,
        renderer: &mut Renderer,
        assets: Rc<Assets>,
        trial: bool,
    ) -> io::Result<Self> {
        balance::validate(&map)?;
        let (mut game, scope, simulation) = ironwood_game::inspectable_playtest(map.clone())?;
        let mut objects = Server::new(
            Playtest::registry().map_err(io::Error::other)?,
            session.edit,
        );
        if session.edit {
            objects.enable_history();
        }
        for obj in &map.objects {
            if let Some(data) = map.scene.components(obj.id) {
                objects.add_document(obj.id, obj.kind.clone(), data, editable);
            }
        }
        let authored = ironwood_game::start_simulation(
            &map,
            assets.clone(),
            trial,
            simulation.actor_health(),
        )?;
        if let Some(runtime) = &authored {
            simulation.apply_poses(runtime.poses());
            simulation.redraw(&mut game);
        }
        game.set_playing(false);
        game.set_hosted(true);
        game.set_profiling_allowed(false);
        let view = game.as_weak();
        let mut scene = PreviewScene::new(Box::new(game));
        scene.set_simulation_paused(true);
        scene.advance(renderer);
        Ok(Self {
            tape: Default::default(),
            authored,
            assets,
            trial,
            listener: None,
            peer: None,
            simulation,
            objects,
            session,
            map,
            scene,
            view,
            _scope: scope,
            editable,
            held: false,
            projected: None,
        })
    }
    fn attach_seat(
        &mut self,
        seat: (ironwood_game::DebugSeat, Ironwood, SceneScope),
        east: bool,
        gpu: &mut Renderer,
    ) -> Reply {
        let (peer, game, scope) = seat;
        let (tick, digest) = peer.sample();
        self.view = game.as_weak();
        self.scene = PreviewScene::new(Box::new(game));
        self.scene.set_simulation_paused(true);
        self.scene.advance(gpu);
        self._scope = scope;
        self.peer = Some(peer);
        self.held = false;
        Reply::Joined { east, tick, digest }
    }
    fn remote_view(&mut self) -> io::Result<View> {
        let game = self
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        let w = self.simulation.world();
        self.objects
            .sync_structure(&w, |id| Playtest::label(&w, id));
        let mut view = self.objects.view(
            &w,
            self.simulation.tick(),
            game.get_figures().len() as u32,
            game.get_selection(),
            self.editable,
        );
        view.focus = self
            .simulation
            .selection()
            .and_then(|id| self.objects.handle(id));
        if self.projected != Some(self.simulation.camera()) {
            self.projected = Some(self.simulation.camera());
            view.projection = Some(self.simulation.project(&self.map));
        }
        view.simulation = self.authored.as_ref().map(|runtime| {
            let stopped = runtime.hit().map(|h| {
                let trace = h.sample.hit.and_then(|i| h.sample.trace.steps.get(i));
                let locals = trace
                    .into_iter()
                    .flat_map(|s| s.locals.iter())
                    .filter(|(n, v)| {
                        !h.sample
                            .args
                            .split("    ")
                            .any(|arg| arg == format!("{n} = {v}"))
                    })
                    .take(6)
                    .map(|(n, v)| format!("{n} = {v}").chars().take(72).collect())
                    .collect();
                Breakpoint {
                    actor: h.actor,
                    node: h.key as u32,
                    line: trace.map_or(0, |s| s.line as u32),
                    column: trace.map_or(0, |s| s.column as u32),
                    frame: h.sample.args.chars().take(160).collect(),
                    locals,
                }
            });
            let sample = match self
                .tape
                .selected
                .or_else(|| stopped.as_ref().map(|h| h.actor))
            {
                Some(id) => runtime.poses().get_key_value(&id),
                None => runtime.poses().first_key_value(),
            }
            .map(|(id, p)| PoseSample {
                id: *id,
                yaw: p.orientation.map(|a| a[1]),
                scale: p.scale,
                offset: p.translation,
                model: p.model.is_loaded(),
                material: p.material.valid,
                clip: p
                    .animation
                    .as_ref()
                    .map(|a| a.source.clone())
                    .unwrap_or_default(),
                collider: p.collision_radius.is_some(),
            });
            SimulationReport {
                controls: self.trial.then(|| self.tape.status()),
                tick: runtime.tick(),
                actors: runtime.poses().len() as u32,
                trial: self.trial,
                stopped,
                sample,
            }
        });
        Ok(view)
    }
    fn opened(&mut self) -> io::Result<Reply> {
        Ok(Reply::Opened {
            view: self.remote_view()?,
        })
    }
    fn replacement(
        &self,
        draft: WorldMap,
        gpu: &mut Renderer,
    ) -> io::Result<(Self, View, Vec<u8>)> {
        balance::validate(&draft)?;
        let bytes = draft.to_tiled()?;
        if bytes.len() > wire::MAX_SCENE {
            return Err(invalid("Draft scene too large"));
        }
        let mut next = Self::new(draft, true, self.session, gpu, self.assets.clone(), false)?;
        let mut ui = next
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        next.simulation
            .restore_camera(&mut ui, self.simulation.camera());
        let view = next.remote_view()?;
        Ok((next, view, bytes))
    }
    fn authored(
        &mut self,
        draft: WorldMap,
        ids: Vec<u32>,
        gpu: &mut Renderer,
    ) -> io::Result<(Reply, Vec<u8>)> {
        if draft == self.map {
            return Ok((Reply::Unchanged, Vec::new()));
        }
        let (next, view, bytes) = self.replacement(draft, gpu)?;
        *self = next;
        Ok((Reply::Authored { view, ids }, bytes))
    }
    fn update(&mut self, update: Update, gpu: &mut Renderer) -> io::Result<(Reply, Vec<u8>)> {
        match update {
            Update::Draft { id, data } => self.update(Update::Drafts(vec![(id, data)]), gpu),
            Update::Drafts(changes) => {
                let mut draft = self.map.clone();
                for (id, data) in changes {
                    draft.set_components(id, data)?;
                }
                if draft == self.map {
                    return Ok((Reply::Unchanged, Vec::new()));
                }
                let (next, view, bytes) = self.replacement(draft, gpu)?;
                *self = next;
                Ok((Reply::Opened { view }, bytes))
            }
            Update::Live { inspector, result } => {
                let mut ui = self
                    .view
                    .upgrade()
                    .ok_or_else(|| invalid("Detached player"))?;
                self.simulation.redraw(&mut ui);
                Ok((Reply::Updated { inspector, result }, Vec::new()))
            }
        }
    }
    fn motion(&mut self, enabled: bool) -> io::Result<()> {
        let mut ui = self
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        if ui.get_smooth_motion() != enabled {
            ui.set_smooth_motion(enabled);
            self.simulation.redraw(&mut ui);
        }
        Ok(())
    }
    fn present(&mut self, phase: Option<f64>) -> io::Result<()> {
        let Some(phase) = phase else { return Ok(()) };
        let mut ui = self
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        if ui.get_paused()
            || !ui.get_result().is_empty()
            || self.authored.as_ref().is_some_and(|r| r.hit().is_some())
        {
            return self.motion(false);
        }
        if ui.get_smooth_motion() {
            self.simulation.sample_motion(&mut ui, phase);
        }
        Ok(())
    }
    fn step(&mut self, renderer: &mut Renderer, events: Vec<Input>, steps: u32) -> io::Result<()> {
        let mut game = self
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        let point = |x: u16, y: u16| Point {
            x: x.into(),
            y: y.into(),
        };
        if !events.is_empty() {
            self.before_input();
        }
        for event in events {
            match event {
                Input::Key {
                    key,
                    down,
                    shift,
                    control,
                } => {
                    self.scene.keyboard(
                        renderer,
                        &KeyEvent {
                            key,
                            modifiers: KeyModifiers {
                                shift,
                                control,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        down,
                    );
                }
                Input::Pointer { phase, x, y } => {
                    let p = point(x, y);
                    match phase {
                        0 => {
                            self.scene.begin_pointer(p);
                            self.held = true;
                        }
                        1 => {
                            self.scene.move_pointer(p);
                        }
                        2 if self.held => {
                            self.scene.release_pointer(p, true);
                            self.held = false;
                        }
                        _ => {
                            self.scene.cancel_pointer();
                            self.held = false;
                        }
                    }
                }
                Input::Order { x, y, queued } => game.invoke_send(
                    if queued { "append" } else { "order" }.into(),
                    x.into(),
                    y.into(),
                    x.into(),
                    y.into(),
                ),
                Input::Wheel { x, y, amount } => {
                    game.invoke_send("wheel".into(), amount.into(), 0., x.into(), y.into())
                }
            }
        }
        if let Some(peer) = &mut self.peer {
            if let Some(runtime) = &mut self.authored {
                for _ in 0..steps {
                    runtime.set_health(peer.health());
                    runtime.advance_to(Duration::from_millis((peer.tick() + 1) * 50))?;
                    peer.apply_poses(runtime.poses());
                    peer.turn()?;
                }
                if steps == 0 {
                    peer.apply_poses(runtime.poses());
                }
                return peer.advance(&mut game, 0);
            }
            return peer.advance(&mut game, steps);
        }
        for _ in 0..steps {
            self.before_input();
            let before = self.simulation.tick();
            if let Some(runtime) = &mut self.authored {
                runtime.set_health(self.simulation.actor_health());
                runtime.advance_to(Duration::from_millis((before + 1) * 50))?;
                self.simulation.apply_poses(runtime.poses());
                if runtime.hit().is_some() {
                    self.simulation.redraw(&mut game);
                    self.after_turn()?;
                    break;
                }
            }
            game.emit_frame();
            self.after_turn()?;
            if self.simulation.tick() != before {
                self.objects
                    .observe(&self.simulation.world(), self.simulation.tick());
            }
        }
        Ok(())
    }
}

fn main() -> io::Result<()> {
    let options = Options::parse();
    if !options.studio_ipc {
        let exe = std::env::current_exe()?;
        if exe.file_stem() != Some(std::ffi::OsStr::new("xrack-player")) {
            return Err(invalid("Use --studio-ipc or run an exported player"));
        }
        let dir = exe.with_file_name("content.xrgame");
        let (mut ui, _scope) =
            ironwood_game::play_project(&dir, options.level.as_deref(), options.uhd)?;
        // SoundEffect uses file paths. Keep bundled PCM alive for the
        // whole window lifetime, even when the install is read-only.
        let audio = tempfile::tempdir()?;
        for (name, bytes) in [
            ("horn.wav", include_bytes!("assets/horn.wav").as_slice()),
            ("clash.wav", include_bytes!("assets/clash.wav").as_slice()),
            ("fall.wav", include_bytes!("assets/fall.wav").as_slice()),
        ] {
            std::fs::write(audio.path().join(name), bytes)?;
        }
        ui.set_sounds(format!("{}/", audio.path().display()));
        if let Some(ticks) = options.check {
            println!("Starting gold={} timber={}", ui.get_gold(), ui.get_timber());
            for _ in 0..ticks {
                ui.emit_frame()
            }
            println!(
                "Checked {ticks} frames, gold={} timber={}",
                ui.get_gold(),
                ui.get_timber()
            );
            return Ok(());
        }
        ui.set_smooth_motion(true);
        return xrack_platform_winit::run_game_window(
            ui,
            xrack_platform_winit::GameWindowOptions {
                max_frames_in_flight: 2,
                frame_rate_limit: 60,
                ..Default::default()
            },
            Default::default(),
        )
        .map_err(io::Error::other);
    }
    let (mut input, mut output, file) = xrack_game_editor::ipc::frames::child_io()?;
    let (Request::Hello { offer }, empty) = wire::read(&mut input)? else {
        return Err(invalid("Expected Hello"));
    };
    if !empty.is_empty() {
        return Err(invalid("Unexpected handshake payload"));
    }
    let mut host = Hello::new(
        "ironwood",
        concat!("ironwood/", env!("CARGO_PKG_VERSION")),
        file.is_some(),
    );
    if let Err(e) = host.negotiate(&offer) {
        return wire::write(
            &mut output,
            &Reply::Error {
                message: e.to_string(),
            },
            &[],
        );
    }
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(io::Error::other)?;
    let native = host.negotiate(&offer)?.native_frames;
    let mut producer = file.and_then(|f| match Producer::with_density(f, &gpu.device, native) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("Metal frame transport disabled: {e}");
            None
        }
    });
    if producer.is_none() {
        host.capabilities.retain(|c| c != wire::METAL)
    }
    let mut session = host.negotiate(&offer)?;
    wire::write(
        &mut output,
        &Reply::Ready {
            offer: host,
            selected: session,
        },
        &[],
    )?;
    let mut connection = Connection::default();
    loop {
        let (request, blob) = wire::read::<Request>(&mut input)?;
        if matches!(request, Request::Close) {
            return wire::write(&mut output, &Reply::Closed, &[]);
        }
        if matches!(request, Request::Portable)
            && blob.is_empty()
            && session.metal
            && offer.capabilities.iter().any(|c| c == wire::PNG)
            && !offer.requires.iter().any(|c| c == wire::METAL)
            && let Some(game) = &mut connection.player
        {
            session.metal = false;
            session.present = false;
            game.session.metal = false;
            wire::write(&mut output, &game.opened()?, &[])?;
            continue;
        }
        let raster = request.raster();
        if !session.native_frames && !raster.is_default() {
            wire::write(
                &mut output,
                &Reply::Error {
                    message: "Native frames were not negotiated".into(),
                },
                &[],
            )?;
            continue;
        }
        if session.metal
            && matches!(
                request,
                Request::Step { .. } | Request::Present { .. } | Request::PeerStep { .. }
            )
            && let Some(store) = producer.as_mut()
        {
            store.resize(&gpu.device, raster)?;
        }
        match serve(
            request,
            blob,
            session,
            &mut connection,
            &mut gpu,
            producer.as_ref(),
        ) {
            Ok((reply, body)) => wire::write_response(&mut output, &reply, &body, raster)?,
            Err(e) => wire::write(
                &mut output,
                &Reply::Error {
                    message: e.to_string(),
                },
                &[],
            )?,
        }
    }
}

#[derive(Default)]
struct Connection {
    player: Option<Player>,
    retained: Option<Player>,
    upload: Option<xrack_game_editor::ipc::pack::Upload>,
    seq: u64,
}
fn assets(upload: &mut Option<xrack_game_editor::ipc::pack::Upload>) -> io::Result<Rc<Assets>> {
    let Some(batch) = upload.take() else {
        return Ok(Rc::default());
    };
    let folder = batch.finish()?;
    Ok(Rc::new(Assets::load(folder.path())?))
}
fn serve(
    request: Request,
    blob: Vec<u8>,
    session: Session,
    connection: &mut Connection,
    gpu: &mut Renderer,
    producer: Option<&Producer>,
) -> io::Result<(Reply, Vec<u8>)> {
    let Connection {
        player,
        retained,
        upload,
        seq: last,
    } = connection;
    match request {
        Request::PrepareAssets => {
            *upload = None;
            *upload = Some(xrack_game_editor::ipc::pack::Upload::begin(&blob)?);
            return Ok((Reply::Stored, Vec::new()));
        }
        Request::AssetPart {
            index,
            offset,
            size,
        } => {
            let mut pending = upload
                .take()
                .ok_or_else(|| invalid("Begin the asset transfer first"))?;
            pending.part(index, offset, size, &blob)?;
            *upload = Some(pending);
            return Ok((Reply::Stored, Vec::new()));
        }
        _ => {}
    }
    if retained.is_some()
        && !matches!(
            request,
            Request::Step { .. }
                | Request::Present { .. }
                | Request::EndTrial { .. }
                | Request::Control { .. }
                | Request::Reconfigure { .. }
        )
    {
        return Err(invalid(
            "Stop the isolated simulation before editing the project",
        ));
    }
    let staged = if matches!(
        request,
        Request::Open { .. }
            | Request::Restore { .. }
            | Request::Reconfigure { reuse: false, .. }
            | Request::Publish { .. }
            | Request::Trial { .. }
    ) {
        Some(assets(upload)?)
    } else {
        None
    };

    if let Request::Open { schema } = request {
        if schema != 1 || blob.len() > wire::MAX_SCENE {
            return Err(invalid("This player requires Tiled scene schema 1"));
        }
        let map = WorldMap::from_tiled(&blob)?;
        // Decline edits if this reader would discard any unknown scene data.
        let editable = session.edit
            && serde_json::from_slice::<serde_json::Value>(&blob)?
                == serde_json::from_slice::<serde_json::Value>(&map.to_tiled()?)?;
        let mut game = Player::new(
            map,
            editable,
            session,
            gpu,
            staged.unwrap_or_default(),
            false,
        )?;
        let reply = game.opened()?;
        *player = Some(game);
        return Ok((reply, Vec::new()));
    }
    let game = player.as_mut().ok_or_else(|| invalid("Open a map first"))?;
    if game.peer.is_some() && !matches!(&request, Request::PeerStep { .. }) {
        return Err(invalid("A linked seat accepts only peer frames"));
    }
    if let Request::Control {
        world,
        revision,
        action,
    } = request
    {
        if !blob.is_empty() {
            return Err(invalid("Unexpected control payload"));
        }
        let seek = matches!(&action, wire::objects::Control::Seek { .. });
        let reply = game.control(world, revision, action)?;
        if seek {
            gpu.reset_frame_history();
        }
        return Ok((reply, Vec::new()));
    }
    if let Request::Reconfigure {
        world,
        revision,
        reuse,
        scene_len,
    } = request
    {
        if !game.trial || blob.len() < scene_len as usize {
            return Err(invalid("Invalid live edit"));
        }
        let (scene, marks) = blob.split_at(scene_len as usize);
        let pack = if reuse {
            if marks.len() > 256 * 1024 || upload.is_some() {
                return Err(invalid("Invalid debug metadata"));
            }
            let mut assets = (*game.assets).clone();
            assets.marks = if marks.is_empty() {
                Default::default()
            } else {
                serde_json::from_slice(marks)?
            };
            Rc::new(assets)
        } else {
            if !marks.is_empty() {
                return Err(invalid("Unexpected metadata"));
            }
            staged.unwrap_or_default()
        };
        return Ok((game.reconfigure(world, revision, scene, pack)?, Vec::new()));
    }
    if let Request::EndTrial { world } = request {
        if !game.trial || world != game.objects.world() || !blob.is_empty() {
            return Err(invalid("Expired simulation"));
        }
        *game = retained
            .take()
            .ok_or_else(|| invalid("No retained player"))?;
        game.session = session;
        game.projected = None;
        return Ok((
            Reply::TrialEnded {
                view: game.remote_view()?,
            },
            Vec::new(),
        ));
    }
    if let Request::Publish { world } | Request::Trial { world } = request {
        let trial = matches!(request, Request::Trial { .. });
        if !session.workbench
            || !game.editable
            || world != game.objects.world()
            || blob.is_empty()
            || blob.len() > wire::MAX_SCENE
        {
            return Err(invalid("Read-only, oversized or expired workspace"));
        }
        let mut draft = WorldMap::from_tiled(&blob)?;
        if serde_json::from_slice::<serde_json::Value>(&blob)?
            != serde_json::from_slice::<serde_json::Value>(&draft.to_tiled()?)?
        {
            return Err(invalid(
                "This player cannot round-trip the workspace schema",
            ));
        }
        xrack_game_editor::ipc::author::restore_private(&game.map, &mut draft, &[balance::NAME])?;
        let bytes = draft.to_tiled()?;
        if bytes.len() > wire::MAX_SCENE {
            return Err(invalid("Workspace exceeds scene budget"));
        }
        let mut next = Player::new(
            draft,
            !trial,
            session,
            gpu,
            staged.unwrap_or_default(),
            trial,
        )?;
        let mut ui = next
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        next.simulation
            .restore_camera(&mut ui, game.simulation.camera());
        next.capture_initial()?;
        let view = next.remote_view()?;
        if trial {
            gpu.reset_frame_history();
            *retained = Some(std::mem::replace(game, next));
            return Ok((Reply::TrialStarted { view }, Vec::new()));
        }
        *game = next;
        return Ok((Reply::Published { view }, bytes));
    }
    if let Request::Restore { world, point } = request {
        if !game.editable || world != game.objects.world() || blob.len() > wire::MAX_SCENE {
            return Err(invalid("Invalid history destination or read-only scene"));
        }
        let draft = WorldMap::from_tiled(&blob)?;
        if serde_json::from_slice::<serde_json::Value>(&blob)?
            != serde_json::from_slice::<serde_json::Value>(&draft.to_tiled()?)?
        {
            return Err(invalid("Cannot losslessly restore this snapshot"));
        }
        let mut next = Player::new(draft, true, session, gpu, staged.unwrap_or_default(), false)?;
        let mut ui = next
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        next.simulation
            .restore_camera(&mut ui, game.simulation.camera());
        let view = next.remote_view()?;
        *game = next;
        return Ok((Reply::Restored { view, point }, Vec::new()));
    }
    if !blob.is_empty() {
        return Err(invalid("Unexpected request body"));
    }
    let reply = match request {
        Request::Checkout { world, .. }
            if session.workbench && game.editable && world == game.objects.world() =>
        {
            let projection = xrack_game_editor::ipc::author::checkout(&game.map, &[balance::NAME])?
                .to_tiled()?;
            if projection.len() > wire::MAX_SCENE {
                return Err(invalid("Workspace exceeds scene budget"));
            }
            return Ok((
                Reply::Workspace {
                    world,
                    mirrored: true,
                },
                projection,
            ));
        }
        Request::Listen { world }
            if session.pair && world == game.objects.world() && game.listener.is_none() =>
        {
            let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
            let port = listener.local_addr()?.port();
            game.listener = Some(listener);
            Reply::Listening { port }
        }
        Request::Accept if session.pair => {
            let listener = game
                .listener
                .take()
                .ok_or_else(|| invalid("No pending local duel"))?;
            game.attach_seat(
                ironwood_game::DebugSeat::accept(listener, game.map.clone())?,
                false,
                gpu,
            )
        }
        Request::Join { world, port }
            if session.pair
                && world == game.objects.world()
                && game.listener.is_none()
                && port != 0 =>
        {
            game.attach_seat(ironwood_game::DebugSeat::join(port)?, true, gpu)
        }
        Request::Outliner { world } if world == game.objects.world() => {
            let mut tree = xrack_game_editor::ipc::author::tree(
                &game.map,
                &game.objects,
                ironwood_game::PALETTE,
            )?;
            tree.viewport = Some(wire::scene::Viewport {
                bounds: [0, 49, 1279, 543],
                brushes: ironwood_game::BRUSHES
                    .iter()
                    .map(|v| v.to_string())
                    .collect(),
            });
            tree.live = game.objects.live_nodes(&game.simulation.world());
            tree.focus = game
                .simulation
                .selection()
                .and_then(|e| game.objects.handle(e));
            return Ok((Reply::Tree { world }, tree.encode()?));
        }
        Request::Author { world, ids, action }
            if game.editable && world == game.objects.world() =>
        {
            let (draft, ids) = xrack_game_editor::ipc::author::edit(
                &game.map,
                &ids,
                &action,
                ironwood_game::PALETTE,
            )?;
            return game.authored(draft, ids, gpu);
        }
        Request::Center { world, id } if world == game.objects.world() => {
            let point = game
                .map
                .objects
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| invalid("Unknown camera target"))?;
            let mut ui = game
                .view
                .upgrade()
                .ok_or_else(|| invalid("Detached player"))?;
            game.simulation.center(&mut ui, point);
            Reply::Centered { world }
        }
        Request::Gesture {
            world,
            ids,
            tool,
            from,
            to,
            ..
        } if world == game.objects.world() => {
            use wire::scene::{Action, Tool};
            if ids.len() > wire::scene::MAX_SELECTION
                || [from, to]
                    .iter()
                    .any(|p| u32::from(p[0]) >= wire::WIDTH || !(49..544).contains(&p[1]))
                || ids
                    .iter()
                    .any(|id| !game.map.objects.iter().any(|p| p.id == *id))
            {
                return Err(invalid("Invalid viewport gesture"));
            }
            let (draft, selection) = match tool {
                Tool::Pick => {
                    let hit = game.simulation.hit(&game.map, from);
                    let dx = i64::from(from[0]) - i64::from(to[0]);
                    let dy = i64::from(from[1]) - i64::from(to[1]);
                    let Some(id) = hit.filter(|_| dx * dx + dy * dy >= 25 && game.editable) else {
                        return Ok((Reply::Picked { world, id: hit }, Vec::new()));
                    };
                    let selected = if ids.contains(&id) { ids } else { vec![id] };
                    let delta = game.simulation.drag(from, to);
                    xrack_game_editor::ipc::author::edit(
                        &game.map,
                        &selected,
                        &Action::Translate { delta },
                        ironwood_game::PALETTE,
                    )?
                }
                Tool::Place { kind } if game.editable => {
                    let at = game.simulation.map_point(to);
                    xrack_game_editor::ipc::author::edit(
                        &game.map,
                        &[],
                        &Action::Create {
                            kind,
                            at,
                            parent: None,
                        },
                        ironwood_game::PALETTE,
                    )?
                }
                Tool::Paint { brush, radius } if game.editable => (
                    game.simulation
                        .paint(&game.map, from, to, brush.into(), radius)?,
                    ids,
                ),
                _ => return Err(invalid("Read-only scene")),
            };
            return game.authored(draft, selection, gpu);
        }
        Request::Relink {
            world,
            catalog,
            ids,
            parent,
        } if session.edit => {
            if game.objects.relink(
                &mut game.simulation.world_mut(),
                world,
                catalog,
                &ids,
                parent,
            )? {
                Reply::Traveled {
                    view: game.remote_view()?,
                }
            } else {
                Reply::Unchanged
            }
        }
        Request::Travel {
            world,
            revision,
            redo,
        } if session.edit => {
            game.objects
                .travel(&mut game.simulation.world_mut(), world, revision, redo)?;
            let mut ui = game
                .view
                .upgrade()
                .ok_or_else(|| invalid("Detached player"))?;
            game.simulation.redraw(&mut ui);
            Reply::Traveled {
                view: game.remote_view()?,
            }
        }
        Request::InspectMany { targets, offset } => Reply::Inspector {
            inspector: game
                .objects
                .inspect_many(&game.simulation.world(), &targets, offset)?,
        },
        Request::PatchMany {
            targets,
            revision,
            edits,
        } if session.edit && targets.len() > 1 => {
            let update = game.objects.patch_targets(
                &mut game.simulation.world_mut(),
                &targets,
                revision,
                &edits,
            )?;
            return game.update(update, gpu);
        }
        Request::Inspect { target, offset } => Reply::Inspector {
            inspector: game
                .objects
                .inspect(&game.simulation.world(), target, offset)?,
        },
        Request::Unsubscribe => {
            game.objects.unsubscribe();
            Reply::Unsubscribed
        }
        Request::Patch {
            target,
            revision,
            edits,
        } if session.edit => {
            let update =
                game.objects
                    .patch(&mut game.simulation.world_mut(), target, revision, &edits)?;
            return game.update(update, gpu);
        }
        Request::Invoke {
            target,
            revision,
            method,
            args,
        } if session.edit => {
            let update = game.objects.invoke(
                &mut game.simulation.world_mut(),
                target,
                revision,
                &method,
                &args,
            )?;
            return game.update(update, gpu);
        }
        Request::PeerStep {
            raster,
            seq,
            slot,
            steps,
            events,
        } if session.pair && game.peer.is_some() => {
            wire::validate_step(session, steps, slot, &events)?;
            if seq <= *last {
                return Err(invalid("Stale peer sequence"));
            }
            *last = seq;
            let began = std::time::Instant::now();
            game.step(gpu, events, steps)?;
            let update_us = began.elapsed().as_micros() as u64;
            let render_start = std::time::Instant::now();
            let body = render(game, gpu, producer, slot, raster)?;
            let render_us = render_start.elapsed().as_micros() as u64;
            let (tick, digest) = game
                .peer
                .as_ref()
                .ok_or_else(|| invalid("Peer closed"))?
                .sample();
            let ui = game
                .view
                .upgrade()
                .ok_or_else(|| invalid("Missing peer viewport"))?;
            return Ok((
                Reply::PeerFrame {
                    simulation: game
                        .authored
                        .as_ref()
                        .map(|sim| (sim.tick(), sim.pose_digest())),
                    seq,
                    slot,
                    tick,
                    digest,
                    selected: ui.get_selection(),
                    metrics: vec![
                        ("Gold".into(), ui.get_gold().to_string()),
                        ("Wood".into(), ui.get_timber().to_string()),
                        ("Visible".into(), ui.get_figures().len().to_string()),
                        ("Selection HP".into(), format!("{:.0}%", 100. * ui.get_hp())),
                    ],
                    update_us,
                    render_us,
                    visible: ui.get_figures().len() as u32,
                },
                body,
            ));
        }
        Request::Present {
            raster,
            seq,
            slot,
            tick,
            phase_micros,
        } => {
            wire::validate_step(session, 0, slot, &[])?;
            let alpha = wire::frame_phase(session, phase_micros)?;
            if seq <= *last || tick != game.simulation.tick() {
                return Err(invalid("Stale presentation request"));
            }
            *last = seq;
            game.present(Some(alpha))?;
            let body = render(game, gpu, producer, slot, raster)?;
            return Ok((Reply::Presented { seq, slot, tick }, body));
        }
        Request::Step {
            raster,
            seq,
            slot,
            steps,
            events,
            phase_micros,
        } => {
            wire::validate_step(session, steps, slot, &events)?;
            let phase = phase_micros
                .map(|us| wire::frame_phase(session, us))
                .transpose()?;
            if seq <= *last {
                return Err(invalid("Stale frame sequence"));
            }
            *last = seq;
            if steps != 0 || !events.is_empty() {
                game.objects.invalidate_history();
            }
            game.motion(phase.is_some())?;
            game.step(gpu, events, steps)?;
            game.present(phase)?;
            let (body, view) = if session.metal {
                let fence = producer
                    .ok_or_else(|| invalid("Missing frame store"))?
                    .submit(&mut game.scene, gpu, slot)?;
                let view = game.remote_view();
                fence.complete()?;
                (Vec::new(), view?)
            } else {
                (
                    render(game, gpu, producer, slot, raster)?,
                    game.remote_view()?,
                )
            };
            return Ok((Reply::Rendered { seq, slot, view }, body));
        }
        Request::Restart => {
            *game = Player::new(
                game.map.clone(),
                game.editable,
                session,
                gpu,
                game.assets.clone(),
                false,
            )?;
            game.opened()?
        }
        Request::Export if game.editable => return Ok((Reply::Document, game.map.to_tiled()?)),
        _ => return Err(invalid("Unsupported command or read-only session")),
    };
    Ok((reply, Vec::new()))
}

fn render(
    game: &mut Player,
    gpu: &mut Renderer,
    producer: Option<&Producer>,
    slot: usize,
    raster: wire::FrameSize,
) -> io::Result<Vec<u8>> {
    if game.session.metal {
        producer
            .ok_or_else(|| invalid("Missing Metal frame store"))?
            .draw(&mut game.scene, gpu, slot)?;
        Ok(Vec::new())
    } else {
        game.scene
            .render_local_png_at(gpu, raster.dimensions())
            .map_err(io::Error::other)
    }
}
