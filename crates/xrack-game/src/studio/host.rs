//! Portable game-side implementation of the Studio session.
//! A renderer supplies GPU frames, the game owns all mutable ECS state.
use super::{
    FrameSize, Hello, Reply, Request, Session, invalid,
    objects::View,
    reflect::{Server, Update},
};
use crate::{
    Game, RunningGame,
    map::{Placement, WorldMap},
    save::SceneSave,
    scenes::ModuleRequirement,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::File, io};

pub type Reader = Box<dyn io::Read + Send>;
pub type Writer = Box<dyn io::Write + Send>;

/// The normal transport is stdin/stdout. On Apple silicon the standard input
/// descriptor can carry a private frame store and stdout a duplex socket.
pub fn child_io() -> io::Result<(Reader, Writer, Option<File>)> {
    #[cfg(unix)]
    if std::env::var_os("XRACK_FRAME_FD").as_deref() == Some(std::ffi::OsStr::new("stdin-v1")) {
        use std::os::{fd::AsFd, unix::net::UnixStream};
        let socket = UnixStream::from(std::io::stdout().as_fd().try_clone_to_owned()?);
        let file = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
        return Ok((Box::new(socket.try_clone()?), Box::new(socket), Some(file)));
    }
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("XRACK_STAGE_PATH") {
        let file = File::options().write(true).open(path)?;
        return Ok((Box::new(io::stdin()), Box::new(io::stdout()), Some(file)));
    }
    Ok((Box::new(io::stdin()), Box::new(io::stdout()), None))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleInfo {
    #[serde(default)]
    pub standard_tools: bool,
    pub game: String,
    #[serde(default)]
    pub step_nanos: u64,
    #[serde(default)]
    pub assets: std::collections::BTreeSet<String>,
    pub modules: Vec<ModuleRequirement>,
    pub components: BTreeMap<String, usize>,
    #[serde(default)]
    pub domains: BTreeMap<String, crate::ComponentDomain>,
    pub resources: BTreeMap<String, u32>,
    #[serde(default)]
    pub migrating: Vec<String>,
    #[serde(default)]
    pub migrating_resources: Vec<String>,
}
impl ModuleInfo {
    pub fn from_game(game: &Game) -> Self {
        let reg = game.modules().registry();
        Self {
            game: game.id().to_owned(),
            standard_tools: game.has_standard_components(),
            assets: Default::default(),
            step_nanos: game.fixed_step().as_nanos() as u64,
            modules: game.modules().requirements().to_vec(),
            domains: game.domains().clone(),
            components: reg
                .names()
                .filter_map(|name| Some((name.to_owned(), reg.version(name)?)))
                .collect(),
            migrating: reg
                .names()
                .filter(|name| {
                    reg.version(name).is_some_and(|v| v > 1) && reg.accepts_version(name, 1)
                })
                .map(String::from)
                .collect(),
            migrating_resources: game
                .modules()
                .resources()
                .migrations()
                .map(String::from)
                .collect(),
            resources: game
                .modules()
                .resources()
                .declarations()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        }
    }
    pub fn compatible_with(&self, old: &Self) -> bool {
        self.game == old.game
            && self.step_nanos == old.step_nanos
            && self.modules == old.modules
            && old.components.iter().all(|(name, version)| {
                self.components.get(name).is_some_and(|next| {
                    next == version || (next > version && self.migrating.contains(name))
                })
            })
            && old.resources.iter().all(|(name, v)| {
                self.resources.get(name).is_some_and(|current| {
                    current == v || current > v && self.migrating_resources.contains(name)
                })
            })
    }
}
pub struct Host<'a> {
    game: &'a Game,
    live: RunningGame,
    objects: Server,
    network: Option<super::net::Peer>,
    session: Session,
}
type Answer = io::Result<(Reply, Vec<u8>)>;

impl<'a> Host<'a> {
    pub fn open(game: &'a Game, session: Session, bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > super::MAX_SCENE {
            return Err(invalid("Scene is too large"));
        }
        Self::mount(game, session, game.start(WorldMap::from_tiled(bytes)?)?)
    }
    fn mount(game: &'a Game, session: Session, live: RunningGame) -> io::Result<Self> {
        let mut objects = Server::new(game.modules().registry().clone(), session.edit);
        objects.enable_history();
        for p in &live.map.objects {
            if let Some(data) = live.map.scene.components(p.id) {
                objects.add_document(
                    p.id,
                    live.map.label(p.id).unwrap_or(&p.kind).to_owned(),
                    data,
                    session.edit,
                );
            }
        }
        let mut host = Self {
            network: None,
            game,
            session,
            live,
            objects,
        };
        host.sync();
        Ok(host)
    }
    fn sync(&mut self) {
        let w = &self.live.app.world;
        self.objects.sync(w, |id| {
            let placement = w.get::<Placement>(id)?;
            Some(
                self.live
                    .map
                    .label(placement.id)
                    .unwrap_or(&placement.kind)
                    .into(),
            )
        });
    }
    pub fn view(&mut self) -> View {
        self.objects.view(
            &self.live.app.world,
            self.live.app.time().tick,
            self.live.map.objects.len() as u32,
            self.game.id().to_owned(),
            self.session.edit,
        )
    }
    fn replace(&mut self, map: WorldMap, ids: Option<Vec<u32>>) -> Answer {
        if !self.session.edit {
            return Err(invalid("Read-only session"));
        }
        if map == self.live.map {
            return Ok((Reply::Unchanged, Vec::new()));
        }
        let bytes = map.to_tiled()?;
        if bytes.len() > super::MAX_SCENE {
            return Err(invalid("Edited scene is too large"));
        }
        let next = Self::mount(self.game, self.session, self.game.start(map)?)?;
        *self = next;
        let view = self.view();
        Ok((
            match ids {
                Some(ids) => Reply::Authored { view, ids },
                None => Reply::Opened { view },
            },
            bytes,
        ))
    }
    fn update(&mut self, change: Update) -> Answer {
        let patches = match change {
            Update::Live { inspector, result } => {
                return Ok((Reply::Updated { inspector, result }, Vec::new()));
            }
            Update::Draft { id, data } => vec![(id, data)],
            Update::Drafts(rows) => rows,
        };
        let mut next = self.live.map.clone();
        for (id, data) in patches {
            next.set_components(id, data)?;
        }
        self.replace(next, None)
    }
    /// Only projected handles may be edited. New worlds invalidate all handles.
    pub fn handle(
        &mut self,
        req: Request,
        body: &[u8],
        render: &mut impl FnMut(&RunningGame, FrameSize) -> io::Result<Vec<u8>>,
    ) -> Answer {
        if !body.is_empty()
            && !matches!(
                req,
                Request::Restore { .. } | Request::ResumeCheckpoint { .. }
            )
        {
            return Err(invalid("Unexpected request body"));
        }
        let current = self.objects.world();
        let next_tick = self.live.app.time().tick.checked_add(1);
        let reply = match req {
            Request::JoinLab { port, seat }
                if self.session.input && self.network.is_none() && next_tick == Some(1) =>
            {
                let peer = super::net::Peer::connect(port, seat)?;
                let port = peer.port()?;
                self.network = Some(peer);
                Reply::LabPort { port }
            }
            Request::SendLab { tick, events } if Some(tick) == next_tick => {
                self.network
                    .as_ref()
                    .ok_or_else(|| invalid("Join the network lab first"))?
                    .send(tick, events)?;
                Reply::LabInput {
                    tick,
                    available: true,
                }
            }
            Request::ReceiveLab { tick } if Some(tick) == next_tick => {
                let available = self
                    .network
                    .as_mut()
                    .ok_or_else(|| invalid("Join the network lab first"))?
                    .receive(tick)?;
                Reply::LabInput { tick, available }
            }
            Request::Step {
                seq,
                slot,
                steps,
                events,
                raster,
                phase_micros,
            } => {
                super::validate_step(self.session, steps, slot, &events)?;
                if phase_micros.is_some()
                    || (!self.session.native_frames && raster != FrameSize::default())
                {
                    return Err(invalid("Unsupported frame parameters"));
                }
                if let Some(peer) = &mut self.network {
                    if steps != 1 || !events.is_empty() {
                        return Err(invalid("Network steps require one committed UDP frame"));
                    }
                    let inputs = peer
                        .pending
                        .take()
                        .ok_or_else(|| invalid("Missing room input"))?;
                    for input in inputs {
                        self.live.app.world.send(input.event.clone());
                        self.live.app.world.send(input);
                    }
                }
                for e in events {
                    self.live.app.world.send(e);
                }
                for _ in 0..steps {
                    self.live.app.step().map_err(io::Error::other)?;
                    self.objects
                        .observe(&self.live.app.world, self.live.app.time().tick);
                }
                self.sync();
                let bytes = render(&self.live, raster)?;
                return Ok((
                    Reply::Rendered {
                        seq,
                        slot,
                        view: self.view(),
                    },
                    bytes,
                ));
            }
            Request::Outliner { world } if world == current => {
                let mut tree = super::author::tree(
                    &self.live.map,
                    &self.objects,
                    &self.game.palette().collect::<Vec<_>>(),
                )?;
                tree.prefabs = self
                    .live
                    .map
                    .scene
                    .prefabs()
                    .iter()
                    .map(|v| (v.name.clone(), v.is_spatial()))
                    .collect();
                tree.live = self.objects.live_nodes(&self.live.app.world);
                return Ok((Reply::Tree { world }, tree.encode()?));
            }
            Request::Inspect { target, offset } => Reply::Inspector {
                inspector: self.objects.inspect(&self.live.app.world, target, offset)?,
            },
            Request::InspectMany { targets, offset } => Reply::Inspector {
                inspector: self
                    .objects
                    .inspect_many(&self.live.app.world, &targets, offset)?,
            },
            Request::Unsubscribe => {
                self.objects.unsubscribe();
                Reply::Unsubscribed
            }
            Request::Author { world, ids, action } if world == current && self.session.edit => {
                use super::scene::Action;
                if ids.len() > super::scene::MAX_SELECTION {
                    return Err(invalid("Too many selected objects"));
                }
                match &action {
                    Action::EditLayer { .. } | Action::EditDetector { .. }
                        if self.game.has_standard_components() =>
                    {
                        let [id] = ids.as_slice() else {
                            return Err(invalid("Select one object"));
                        };
                        let mut map = self.live.map.clone();
                        super::author::edit_tool(
                            &mut map,
                            *id,
                            &action,
                            self.game.modules().registry(),
                        )?;
                        return self.replace(map, Some(ids));
                    }
                    Action::ResolveOverride {
                        member,
                        index,
                        promote,
                    } => {
                        if !ids.contains(member) {
                            return Err(invalid("Select an instance to inspect overrides"));
                        }
                        let row = self
                            .live
                            .map
                            .prefab_overrides(*member)?
                            .into_iter()
                            .nth(*index)
                            .ok_or_else(|| invalid("Missing override"))?;
                        let mut draft = self.live.map.clone();
                        draft.resolve_override(&row, *promote, self.game.modules().registry())?;
                        return self.replace(draft, Some(ids));
                    }
                    Action::CapturePrefab { name } => {
                        let mut draft = self.live.map.clone();
                        if name.trim().is_empty()
                            || name.len() > 128
                            || draft.scene.prefabs().iter().any(|p| p.name == *name)
                        {
                            return Err(invalid("Choose a unique prefab name"));
                        }
                        draft.capture_prefab(name.clone(), &ids)?;
                        return self.replace(draft, Some(ids));
                    }
                    Action::PlacePrefab { index, .. }
                    | Action::PlaceSpatialPrefab { index, .. } => {
                        let mut draft = self.live.map.clone();
                        let prefab = draft
                            .scene
                            .prefabs()
                            .get(*index)
                            .ok_or_else(|| invalid("Missing prefab"))?;
                        let placed = match action {
                            Action::PlacePrefab { index, at } if !prefab.is_spatial() => {
                                draft.instantiate(index, at)?
                            }
                            Action::PlaceSpatialPrefab { index, position }
                                if prefab.is_spatial()
                                    && position.iter().all(|v| v.is_finite()) =>
                            {
                                draft.instantiate_3d(index, position)?
                            }
                            _ => return Err(invalid("Invalid prefab coordinates")),
                        };
                        let root = placed
                            .first()
                            .copied()
                            .ok_or_else(|| invalid("Empty instance"))?;
                        return self.replace(draft, Some(vec![root]));
                    }
                    _ => {}
                }
                if let Action::Attach { component } | Action::Detach { component } = &action {
                    let reg = self.game.modules().registry();
                    let mut draft = self.live.map.clone();
                    let mut seen = std::collections::BTreeSet::new();
                    if ids.is_empty() || ids.len() > super::scene::MAX_SELECTION {
                        return Err(invalid("Select objects first"));
                    }
                    for &id in &ids {
                        if !seen.insert(id) || !draft.objects.iter().any(|p| p.id == id) {
                            return Err(invalid("Missing or duplicate object"));
                        }
                        let mut data = draft.scene.components(id).cloned().unwrap_or_default();
                        if matches!(action, Action::Attach { .. }) {
                            reg.attach_data(&mut data, component)
                                .map_err(io::Error::other)?;
                        } else if !reg
                            .detach_data(&mut data, component)
                            .map_err(io::Error::other)?
                        {
                            return Err(invalid("Component is absent from the selection"));
                        }
                        draft.set_components(id, data)?;
                    }
                    return self.replace(draft, Some(ids));
                }
                let (mut draft, selected) = super::author::edit(
                    &self.live.map,
                    &ids,
                    &action,
                    &self.game.palette().collect::<Vec<_>>(),
                )?;
                if let Action::Create { kind, .. } | Action::CreateSpatial { kind, .. } = &action {
                    let id = selected[0];
                    let mut data = self.game.defaults(kind)?;
                    if let Some(existing) = draft.scene.components(id) {
                        data.extend(existing.clone())
                    }
                    if !data.is_empty() {
                        draft.set_components(id, data)?;
                    }
                }
                return self.replace(draft, Some(selected));
            }
            Request::Patch {
                target,
                revision,
                edits,
            } if self.session.edit => {
                let result =
                    self.objects
                        .patch(&mut self.live.app.world, target, revision, &edits)?;
                return self.update(result);
            }
            Request::PatchMany {
                targets,
                revision,
                edits,
            } if self.session.edit => {
                let result = self.objects.patch_targets(
                    &mut self.live.app.world,
                    &targets,
                    revision,
                    &edits,
                )?;
                return self.update(result);
            }
            Request::Invoke {
                target,
                revision,
                method,
                args,
            } => {
                let result = self.objects.invoke(
                    &mut self.live.app.world,
                    target,
                    revision,
                    &method,
                    &args,
                )?;
                return self.update(result);
            }
            Request::Relink {
                world,
                catalog,
                ids,
                parent,
            } if self.session.edit => {
                if !self
                    .objects
                    .relink(&mut self.live.app.world, world, catalog, &ids, parent)?
                {
                    return Ok((Reply::Unchanged, vec![]));
                }
                self.sync();
                Reply::Traveled { view: self.view() }
            }
            Request::Travel {
                world,
                revision,
                redo,
            } if self.session.edit => {
                self.objects
                    .travel(&mut self.live.app.world, world, revision, redo)?;
                self.sync();
                Reply::Traveled { view: self.view() }
            }
            Request::Restore { world, point } if world == current && self.session.edit => {
                *self = Self::open(self.game, self.session, body)?;
                Reply::Restored {
                    view: self.view(),
                    point,
                }
            }
            Request::Scrub { world, tick }
                if world == current
                    && self.network.is_none()
                    && self.session.edit
                    && tick <= 1200 =>
            {
                let preview = self.game.headless(self.live.map.clone(), u64::from(tick))?;
                *self = Self::mount(self.game, self.session, preview)?;
                Reply::Opened { view: self.view() }
            }
            Request::Restart => {
                *self = Self::mount(
                    self.game,
                    self.session,
                    self.game.start(self.live.map.clone())?,
                )?;
                Reply::Opened { view: self.view() }
            }
            Request::DescribeModules => {
                let mut info = ModuleInfo::from_game(self.game);
                self.live
                    .map
                    .validate_assets(self.game.modules().registry(), |key| {
                        info.assets
                            .insert(key.strip_prefix("asset://").unwrap_or(key).to_owned());
                        true
                    })?;
                return Ok((Reply::ModuleCatalog, serde_json::to_vec(&info)?));
            }
            Request::Checkpoint { world } if world == current => {
                let save = self.game.checkpoint(&self.live)?.encode()?;
                if save.len() > super::PAYLOAD {
                    return Err(invalid("Checkpoint exceeds the IPC budget"));
                }
                return Ok((
                    Reply::Checkpoint {
                        tick: self.live.app.time().tick,
                    },
                    save,
                ));
            }
            Request::ResumeCheckpoint { world }
                if world == current && self.live.app.time().tick == 0 =>
            {
                let restored = self
                    .game
                    .restore(&self.live.map, &SceneSave::decode(body)?)?;
                *self = Self::mount(self.game, self.session, restored)?;
                Reply::Opened { view: self.view() }
            }
            Request::Export if self.session.edit => {
                return Ok((Reply::Document, self.live.map.to_tiled()?));
            }
            _ => {
                return Err(invalid(
                    "Unsupported request, stale world or read-only session",
                ));
            }
        };
        Ok((reply, Vec::new()))
    }
}

/// Run the scoped editor transport on the owning thread. stdout is reserved
/// for packets. GPU drawing stays in the game's renderer.
pub fn serve(
    game: &Game,
    build: &str,
    mut render: impl FnMut(&RunningGame, FrameSize) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    run_viewport(game, build, false, |_, _| {
        Ok((
            false,
            move |live: &RunningGame, raster, _: Option<usize>| render(live, raster),
        ))
    })
}

/// Allocate shared textures only when both peers have offered them. A frame
/// with a slot must be complete on the GPU before its acknowledgement.
pub fn serve_viewport<F>(
    game: &Game,
    build: &str,
    init: impl FnOnce(Option<File>, bool) -> io::Result<(bool, F)>,
) -> io::Result<()>
where
    F: FnMut(&RunningGame, FrameSize, Option<usize>) -> io::Result<Vec<u8>>,
{
    run_viewport(game, build, true, init)
}
fn run_viewport<F>(
    game: &Game,
    build: &str,
    allow_staging: bool,
    init: impl FnOnce(Option<File>, bool) -> io::Result<(bool, F)>,
) -> io::Result<()>
where
    F: FnMut(&RunningGame, FrameSize, Option<usize>) -> io::Result<Vec<u8>>,
{
    let (mut reader, mut writer, mut frames) = child_io()?;
    let (Request::Hello { offer }, body) = super::read(&mut reader)? else {
        return Err(invalid("Expected Studio handshake"));
    };
    if !body.is_empty() {
        return Err(invalid("Unexpected handshake payload"));
    }
    let staging = if allow_staging
        && offer.capabilities.iter().any(|v| v == super::STAGED)
        && frames
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|m| m.is_file() && m.len() == super::staging::CAPACITY)
    {
        frames.take()
    } else {
        None
    };
    let external = cfg!(any(target_os = "linux", windows))
        && allow_staging
        && offer.capabilities.iter().any(|v| v == super::VULKAN);
    let frames =
        frames.filter(|_| external || offer.capabilities.iter().any(|v| v == super::METAL));
    let (shared, mut render) = init(
        frames,
        offer.capabilities.iter().any(|v| v == super::NATIVE_FRAMES),
    )?;
    let mut host = Hello::new(game.id(), build, shared && !external);
    if shared && external {
        host.capabilities.push(super::VULKAN.into());
    }
    host.capabilities
        .retain(|c| !matches!(c.as_str(), super::PAIR | super::WORKBENCH | super::PRESENT));
    host.capabilities.push(super::HANDOFF.into());
    host.capabilities.push(super::PROJECT.into());
    if staging.is_some() {
        host.capabilities.push(super::STAGED.into());
    }
    let selected = host.negotiate(&offer)?;
    super::write(
        &mut writer,
        &Reply::Ready {
            offer: host,
            selected,
        },
        &[],
    )?;
    let (open, doc) = super::read::<Request>(&mut reader)?;
    let mut changed = Vec::new();
    let mut state = match (|| match open {
        Request::Open { schema: 1 } => Host::open(game, selected, &doc),
        Request::OpenLevel { schema: 1, level }
            if offer.capabilities.iter().any(|v| v == super::PROJECT) =>
        {
            if doc.len() > super::MAX_SCENE {
                return Err(invalid("Scene is too large"));
            }
            let map = WorldMap::from_tiled(&doc)?;
            let next = game.reconcile_scene(&level, map.clone())?;
            if next != map {
                changed = next.to_tiled()?;
                if changed.len() > super::MAX_SCENE {
                    return Err(invalid("Generated scene is too large"));
                }
            }
            Host::mount(game, selected, game.start(next)?)
        }
        _ => Err(invalid("Expected a v1 WorldMap")),
    })() {
        Ok(s) => s,
        Err(e) => {
            return super::write(
                &mut writer,
                &Reply::Error {
                    message: e.to_string(),
                },
                &[],
            );
        }
    };
    super::write(&mut writer, &Reply::Opened { view: state.view() }, &changed)?;
    loop {
        let (request, body) = super::read::<Request>(&mut reader)?;
        if matches!(request, Request::Close) {
            return super::write(&mut writer, &Reply::Closed, &[]);
        }
        if matches!(request, Request::Portable)
            && body.is_empty()
            && state.session.shared()
            && offer.capabilities.iter().any(|s| s == super::PNG)
            && !offer
                .requires
                .iter()
                .any(|s| s == super::METAL || s == super::STAGED || s == super::VULKAN)
        {
            state.session.metal = false;
            state.session.staged = false;
            state.session.vulkan = false;
            super::write(&mut writer, &Reply::Opened { view: state.view() }, &[])?;
            continue;
        }
        let slot = match &request {
            Request::Step { slot, .. } if state.session.shared() => Some(*slot),
            _ => None,
        };
        let raster = request.raster();
        let staged = state.session.staged;
        let (reply, data) = state
            .handle(request, &body, &mut |live, raster| {
                let bytes = render(live, raster, slot)?;
                if staged && let (Some(file), Some(slot)) = (&staging, slot) {
                    super::staging::publish(file, slot, raster, &bytes)?;
                    return Ok(Vec::new());
                }
                Ok(bytes)
            })
            .unwrap_or_else(|e| {
                (
                    Reply::Error {
                        message: e.to_string(),
                    },
                    Vec::new(),
                )
            });
        super::write_response(&mut writer, &reply, &data, raster)?;
    }
}
