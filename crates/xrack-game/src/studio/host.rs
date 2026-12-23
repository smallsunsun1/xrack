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
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if std::env::var_os("XRACK_FRAME_FD").as_deref() == Some(std::ffi::OsStr::new("stdin-v1")) {
        use std::os::{fd::AsFd, unix::net::UnixStream};
        let socket = UnixStream::from(std::io::stdout().as_fd().try_clone_to_owned()?);
        let file = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
        return Ok((Box::new(socket.try_clone()?), Box::new(socket), Some(file)));
    }
    Ok((Box::new(io::stdin()), Box::new(io::stdout()), None))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleInfo {
    pub game: String,
    pub modules: Vec<ModuleRequirement>,
    pub components: BTreeMap<String, usize>,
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
            modules: game.modules().requirements().to_vec(),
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
        if live.app.time().delta != std::time::Duration::from_micros(u64::from(super::TICK_MICROS))
        {
            return Err(invalid("The connected player requires a 50 ms fixed step"));
        }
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
        let reply = match req {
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
                let mut tree = super::author::tree(&self.live.map, &self.objects, &["actor"])?;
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
                let (draft, selected) =
                    super::author::edit(&self.live.map, &ids, &action, &["actor"])?;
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
            Request::Restart => {
                *self = Self::mount(
                    self.game,
                    self.session,
                    self.game.start(self.live.map.clone())?,
                )?;
                Reply::Opened { view: self.view() }
            }
            Request::DescribeModules => {
                return Ok((
                    Reply::ModuleCatalog,
                    serde_json::to_vec(&ModuleInfo::from_game(self.game))?,
                ));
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
    let (mut reader, mut writer, _frames) = child_io()?;
    let (Request::Hello { offer }, body) = super::read(&mut reader)? else {
        return Err(invalid("Expected Studio handshake"));
    };
    if !body.is_empty() {
        return Err(invalid("Unexpected handshake payload"));
    }
    let mut host = Hello::new(game.id(), build, false);
    host.capabilities
        .retain(|c| !matches!(c.as_str(), super::PAIR | super::WORKBENCH));
    host.capabilities.push(super::HANDOFF.into());
    let selected = host.negotiate(&offer)?;
    super::write(
        &mut writer,
        &Reply::Ready {
            offer: host,
            selected,
        },
        &[],
    )?;
    let (Request::Open { schema: 1 }, doc) = super::read(&mut reader)? else {
        return Err(invalid("Expected a v1 WorldMap"));
    };
    let mut state = match Host::open(game, selected, &doc) {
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
    super::write(&mut writer, &Reply::Opened { view: state.view() }, &[])?;
    loop {
        let (request, body) = super::read::<Request>(&mut reader)?;
        if matches!(request, Request::Close) {
            return super::write(&mut writer, &Reply::Closed, &[]);
        }
        let raster = request.raster();
        let (reply, data) = state
            .handle(request, &body, &mut render)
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
