//! Process-isolated workspace. The editor never links the game's types or
//! asks a project which executable to run. One request is in flight at a time.
use xrack_game_editor as studio;
#[cfg(test)]
mod checks;
mod client;
mod design;
mod devtools;
pub(crate) mod lab;
mod objects;
mod pair;
mod presenter;
mod project;
mod recording;
mod review;
mod scene;
mod tools;
use client::Client;
use connected_ui::ConnectedPlayer;
use presenter::Presenter;
use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use xrack_game_editor::ProjectDocument as Document;
use xrack_game_editor::ipc::frames::Lease;
use xrack_game_editor::ipc::{self as wire, Input, Reply, Request, invalid};
use xrack_runtime::{ComponentExt, Image, ImageFormat, LoadedImage, LocaleContext};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Transport {
    #[default]
    Auto,
    Metal,
    Vulkan,
    Staged,
    Png,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Surface {
    #[default]
    Scene,
    Workbench,
    Trial,
    Duel,
}

fn validate_frame(shared: bool, raster: wire::FrameSize, body: &[u8]) -> io::Result<()> {
    let [width, height] = raster.dimensions();
    if shared {
        if !body.is_empty() {
            return Err(invalid("Expected a shared frame"));
        }
    } else if body.get(0..8) != Some(b"\x89PNG\r\n\x1a\n")
        || body.get(16..20) != Some(&width.to_be_bytes())
        || body.get(20..24) != Some(&height.to_be_bytes())
    {
        return Err(invalid("Unexpected image dimensions or encoding"));
    }
    Ok(())
}
fn png(body: Vec<u8>, raster: wire::FrameSize) -> Image {
    Image::Loaded(
        LoadedImage::new(ImageFormat::Png, body, raster.dimensions()).with_recent_texture(),
    )
}
enum Pending {
    Frame {
        batch: Option<studio::TrialBatch>,
        seq: u64,
        lease: Arc<Lease>,
    },
    Presentation {
        seq: u64,
        lease: Arc<Lease>,
        tick: u64,
    },
    Command(Request),
}

type LinkResult = io::Result<(Client, Reply)>;
type Transfer = std::sync::mpsc::Receiver<(Client, LinkResult)>;
pub struct Launch {
    pub surface: Surface,
    pub check: Option<u32>,
    pub watch: bool,
    pub record: Option<PathBuf>,
}

#[derive(PartialEq, Eq, Clone)]
struct BuildStamp(PathBuf, std::time::SystemTime, u64);
impl BuildStamp {
    fn read(exe: &Path) -> io::Result<Self> {
        let path = exe.canonicalize()?;
        let meta = path.metadata()?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(invalid("Missing game host build"));
        }
        Ok(Self(path, meta.modified()?, meta.len()))
    }
}
struct HostWatch {
    seen: Option<BuildStamp>,
    candidate: Option<BuildStamp>,
    poll: Instant,
    pending: Option<std::sync::mpsc::Receiver<LinkResult>>,
}
impl HostWatch {
    fn new(exe: &Path) -> io::Result<Self> {
        Ok(Self {
            seen: Some(BuildStamp::read(exe)?),
            candidate: None,
            poll: Instant::now(),
            pending: None,
        })
    }
    fn changed(&mut self, exe: &Path, now: Instant) -> bool {
        if now < self.poll {
            return false;
        }
        self.poll = now + Duration::from_millis(500);
        let Ok(stamp) = BuildStamp::read(exe) else {
            self.candidate = None;
            return false;
        };
        if Some(&stamp) == self.seen.as_ref() {
            self.candidate = None;
            return false;
        }
        if self.candidate.as_ref() != Some(&stamp) {
            self.candidate = Some(stamp);
            return false;
        }
        self.seen = Some(stamp);
        self.candidate = None;
        true
    }
}
fn component_types(info: Option<&wire::ModuleInfo>, index: i64) -> Vec<String> {
    use xrack_game::ComponentDomain::*;
    let Some(catalog) = info else {
        return Vec::new();
    };
    let domain = match index {
        1 => Some(Animation),
        2 => Some(Physics),
        3 => Some(Input),
        _ => None,
    };
    let mut keys: Vec<_> = catalog
        .components
        .keys()
        .filter(|key| domain.is_none_or(|d| catalog.domains.get(*key) == Some(&d)))
        .cloned()
        .collect();
    keys.sort_by_key(|key| catalog.domains.contains_key(key));
    keys
}
struct Workspace {
    capture: Option<Rc<RefCell<recording::Capture>>>,
    trial_world: Option<u64>,
    trial_draft: Option<tools::Draft>,
    report: Option<wire::objects::SimulationReport>,
    pair: pair::Pair,
    desk: Option<tools::Desk>,
    staged: Option<tools::Draft>,
    panel: objects::Panel,
    outliner: scene::Outliner,
    reconnecting: Option<std::sync::mpsc::Receiver<LinkResult>>,
    watch: Option<HostWatch>,
    transfer: Option<Transfer>,
    cargo: Option<crate::cargo_project::Watch>,
    review: Option<review::Review>,
    rebase: Option<xrack_game::map::MapFile>,
    book: Option<project::Book>,
    changing: Option<(Document, std::sync::mpsc::Receiver<LinkResult>)>,
    document: Document,
    exe: PathBuf,
    transport: Transport,
    client: Option<Client>,
    pending: Option<Pending>,
    commands: VecDeque<Request>,
    events: Vec<Input>,
    display: Rc<RefCell<Presenter>>,
    sequence: u64,
    deadline: Instant,
    last_frame: Option<Instant>,
    raster: wire::FrameSize,
    sample_tick: Option<u64>,
    single: u32,
    refresh: bool,
    locale: LocaleContext,
}
impl Workspace {
    fn new(document: Document, exe: &Path, transport: Transport) -> Self {
        Self {
            capture: None,
            pair: Default::default(),
            trial_world: None,
            trial_draft: None,
            report: None,
            panel: objects::Panel::default(),
            desk: None,
            staged: None,
            outliner: scene::Outliner::new(&document),
            reconnecting: None,
            watch: None,
            transfer: None,
            cargo: None,
            review: None,
            rebase: None,
            book: None,
            changing: None,
            document,
            exe: exe.to_owned(),
            transport,
            client: None,
            pending: None,
            commands: VecDeque::new(),
            events: vec![],
            display: Rc::default(),
            sequence: 0,
            deadline: Instant::now(),
            last_frame: None,
            raster: Default::default(),
            sample_tick: None,
            single: 0,
            refresh: true,
            locale: LocaleContext::default(),
        }
    }
    fn connect(&mut self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        let mut doc = self.document.clone();
        doc.workspace = self.outliner.bundle_path().map(Path::to_owned);
        let (client, state) = Client::connect(&doc, &self.exe, self.transport)?;
        self.attach(ui, client, state)
    }
    fn attach(
        &mut self,
        ui: &mut ConnectedPlayer,
        mut client: Client,
        state: Reply,
    ) -> io::Result<()> {
        ui.set_locale_context(self.locale.clone());
        if let Some(bytes) = client.revision.take() {
            self.outliner.record(&bytes, None)?;
            self.document.bytes = bytes;
        }
        ui.set_standard_tools(client.catalog.as_ref().is_some_and(|c| c.standard_tools));
        ui.set_tool_mode(0);
        ui.set_cargo_project(self.book.is_some() && client.catalog.is_some());
        ui.set_group_index(0);
        ui.set_types(component_types(client.catalog.as_ref(), 0));
        ui.set_type_index(0);
        if let Some(book) = &self.book {
            ui.set_levels(book.levels.clone());
            ui.set_level_index(
                book.levels
                    .iter()
                    .position(|v| v == &self.document.level)
                    .unwrap_or(0) as i64,
            );
        }
        ui.set_game(self.document.game.clone());
        ui.set_level(self.document.level.clone());
        ui.set_player_build(client.build.clone());
        ui.set_interactive(client.session.input);
        ui.set_connecting(false);
        ui.set_disconnected(false);
        ui.set_notice(String::new());
        ui.set_failed(false);
        self.deadline = Instant::now();
        self.refresh = true;
        let session = client.session;
        client.wake_on_reply(ui.as_weak());
        self.client = Some(client);
        self.last_frame = None;
        self.sample_tick = None;
        self.panel = objects::Panel::default();
        Self::wire(ui, session);
        ui.set_tools_enabled(session.workbench);
        if session.workbench && self.desk.is_some() {
            self.show_tools(ui)?;
        } else {
            self.hide_tools(ui);
        }
        ui.set_pair_enabled(session.pair);
        ui.set_paused(true);
        match state {
            Reply::Opened { view } => self.opened(ui, view)?,
            _ => return Err(invalid("Missing initial game state")),
        }
        Ok(())
    }
    fn opened(&mut self, ui: &mut ConnectedPlayer, view: wire::objects::View) -> io::Result<()> {
        self.sample_tick = None;
        self.outliner.start(ui, &view);
        self.panel.open(ui, view)?;
        self.commands.push_front(self.outliner.request());
        self.events.clear();
        self.single = 0;
        self.refresh = true;
        self.deadline = Instant::now();
        Ok(())
    }
    fn wire(ui: &mut ConnectedPlayer, session: wire::Session) {
        ui.set_shared(session.shared());
        ui.set_wire(format!(
            "IPC {}   /   {}",
            wire::VERSION,
            if session.metal {
                "Metal · RGBA8"
            } else if session.vulkan {
                "Vulkan · RGBA8"
            } else if session.staged {
                "Shared · RGBA8"
            } else {
                "PNG"
            }
        ));
    }
    fn disconnect(&mut self, ui: &mut ConnectedPlayer, error: io::Error) {
        if let Some(capture) = &self.capture {
            capture.borrow_mut().invalidate();
        }
        if let Some(watch) = self.watch.as_mut() {
            watch.pending = None;
        }
        if ui.get_pair_open() {
            self.pair.stop(ui);
        }
        self.trial_world = None;
        self.trial_draft = None;
        self.report = None;
        ui.set_trial(false);
        self.transfer = None;
        self.changing = None;
        self.client = None;
        self.staged = None;
        self.hide_tools(ui);
        ui.set_applying(false);
        self.pending = None;
        self.commands.clear();
        self.events.clear();
        self.single = 0;
        ui.set_connecting(false);
        ui.set_disconnected(true);
        ui.set_paused(true);
        ui.set_failed(true);
        ui.set_notice(error.to_string());
    }
    fn save_copy(&mut self, ui: &mut ConnectedPlayer, scene: &[u8], projection: Option<&[u8]>) {
        let bundle = self.outliner.bundle_path().zip(projection);
        match self.document.save_copy(scene, bundle) {
            Ok(path) => {
                if self.book.is_none() {
                    self.outliner.saved(ui);
                    ui.set_dirty(false);
                }
                ui.set_saved(path.display().to_string());
                ui.set_notice(String::new());
                ui.set_failed(false);
            }
            Err(e) => {
                ui.set_notice(e.to_string());
                ui.set_failed(true);
            }
        }
    }
    fn receive(&mut self, ui: &mut ConnectedPlayer, wait: bool) -> io::Result<bool> {
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| invalid("Player stopped"))?;
        let (reply, body) = match client.poll(wait) {
            Ok(None) => return Ok(false),
            Ok(Some(packet)) => packet,
            Err(e)
                if e.kind() == io::ErrorKind::InvalidInput
                    && self.trial_world.is_some()
                    && matches!(
                        self.pending,
                        Some(Pending::Frame { .. } | Pending::Presentation { .. })
                    ) =>
            {
                self.pending = None;
                self.single = 0;
                self.events.clear();
                ui.set_failed(true);
                ui.set_paused(true);
                ui.set_notice(e.to_string());
                return Ok(true);
            }
            Err(e)
                if e.kind() == io::ErrorKind::InvalidInput
                    && matches!(
                        self.pending,
                        Some(Pending::Command(
                            Request::Reconfigure { .. }
                                | Request::Control { .. }
                                | Request::Trial { .. }
                                | Request::EndTrial { .. }
                                | Request::Publish { .. }
                                | Request::Checkout { .. }
                                | Request::Relink { .. }
                                | Request::Gesture { .. }
                                | Request::Center { .. }
                                | Request::Author { .. }
                                | Request::Restore { .. }
                                | Request::Travel { .. }
                                | Request::PatchMany { .. }
                                | Request::InspectMany { .. }
                                | Request::Export
                                | Request::Patch { .. }
                                | Request::Invoke { .. }
                                | Request::Inspect { .. }
                        ))
                    ) =>
            {
                if matches!(
                    self.pending,
                    Some(Pending::Command(Request::PatchMany { .. }))
                ) {
                    self.commands.push_front(self.outliner.inspect(0));
                }
                if let Some(Pending::Command(
                    Request::Patch { target, .. } | Request::Invoke { target, .. },
                )) = &self.pending
                    && self
                        .panel
                        .active
                        .as_ref()
                        .is_some_and(|a| a.target == *target)
                {
                    self.commands.push_front(Request::Inspect {
                        target: target.clone(),
                        offset: 0,
                    });
                }
                self.staged = None;
                ui.set_applying(false);
                self.pending = None;
                ui.set_failed(true);
                ui.set_notice(e.to_string());
                return Ok(true);
            }
            Err(e) => return Err(e),
        };
        match (self.pending.take(), reply) {
            (Some(Pending::Command(Request::Trial { world })), Reply::TrialStarted { view })
                if self.outliner.world == world && view.world != world && body.is_empty() =>
            {
                if let Some(capture) = &self.capture {
                    capture.borrow_mut().start(view.tick);
                }
                self.trial_world = Some(view.world);
                self.accept_trial(ui)?;
                ui.set_trial(true);
                self.hide_tools(ui);
                ui.set_applying(false);
                ui.set_paused(false);
                self.deadline = Instant::now();
                self.refresh = true;
                self.trial_report(ui, view)?;
            }
            (
                Some(Pending::Command(Request::Reconfigure { world, .. })),
                Reply::TrialReloaded { view },
            ) if self.trial_world == Some(world) && body.is_empty() => {
                if let Some(capture) = &self.capture {
                    capture.borrow_mut().invalidate();
                }
                self.accept_trial(ui)?;
                self.hide_tools(ui);
                ui.set_applying(false);
                ui.set_failed(false);
                ui.set_notice(String::new());
                ui.set_paused(true);
                self.refresh = true;
                self.trial_report(ui, view)?;
            }
            (
                Some(Pending::Command(Request::Control { world, action, .. })),
                Reply::Controlled { view, captured },
            ) if Some(world) == self.trial_world && body.is_empty() => {
                use wire::objects::{Captured, Control};
                let valid = match (&action, &captured) {
                    (
                        Control::KeepAppearance { id },
                        Some(Captured::Appearance { id: got, .. }),
                    )
                    | (Control::KeepPosition { id }, Some(Captured::Position { id: got, .. })) => {
                        id == got
                    }
                    (Control::KeepAppearance { .. } | Control::KeepPosition { .. }, _) => false,
                    (_, None) => true,
                    _ => false,
                };
                if !valid {
                    return Err(invalid("Mismatched captured property"));
                }
                self.trial_report(ui, view)?;
                ui.set_failed(false);
                ui.set_notice(String::new());
                if matches!(action, Control::Seek { .. }) {
                    if let Some(capture) = &self.capture {
                        capture.borrow_mut().invalidate();
                    }
                    self.refresh = true;
                }
                if let Some(value) = captured {
                    match self.keep_trial(value) {
                        Ok(()) => {
                            self.show_tools(ui)?;
                            ui.set_paused(true);
                            ui.set_confirm_discard(false);
                        }
                        Err(e) => {
                            ui.set_failed(true);
                            ui.set_notice(e.to_string());
                        }
                    }
                }
            }
            (Some(Pending::Command(Request::EndTrial { world })), Reply::TrialEnded { view })
                if self.trial_world == Some(world)
                    && view.world == self.outliner.world
                    && body.is_empty() =>
            {
                if let Some(capture) = &self.capture
                    && let Err(e) = capture.borrow_mut().finish()
                {
                    eprintln!("Trial recording failed: {e}");
                }
                self.trial_world = None;
                self.trial_draft = None;
                self.report = None;
                self.events.clear();
                self.single = 0;
                ui.set_trial(false);
                self.show_tools(ui)?;
                ui.set_paused(true);
                ui.set_breakpoint_hit(false);
                ui.set_tick(
                    view.tick
                        .try_into()
                        .map_err(|_| invalid("Invalid restored clock"))?,
                );
                ui.set_selected(view.selected);
                ui.set_units(view.visible.into());
                ui.set_failed(false);
                ui.set_notice(String::new());
                self.refresh = false;
            }
            (
                Some(Pending::Command(Request::Checkout { world, copy })),
                Reply::Workspace {
                    world: got,
                    mirrored,
                },
            ) if client.session.workbench
                && world == got
                && self.outliner.world == world
                && !body.is_empty()
                && body.len() <= wire::MAX_SCENE =>
            {
                if copy {
                    let scene = self.document.bytes.clone();
                    self.save_copy(ui, &scene, Some(&body));
                    return Ok(true);
                }
                match tools::Desk::open(
                    ui,
                    &body,
                    self.outliner.bundle_path(),
                    self.document.workspace.as_deref(),
                    self.outliner.selected(),
                    mirrored,
                ) {
                    Ok(desk) => {
                        self.desk = Some(desk);
                        self.show_tools(ui)?;
                        ui.set_failed(false);
                        ui.set_notice(String::new());
                    }
                    Err(e) => {
                        ui.set_notice(e.to_string());
                        ui.set_failed(true);
                    }
                }
            }
            (Some(Pending::Command(Request::Publish { world })), Reply::Published { view })
                if client.session.workbench
                    && world == self.outliner.world
                    && view.world != world
                    && view.can_export
                    && !body.is_empty()
                    && body.len() <= wire::MAX_SCENE =>
            {
                let draft = self
                    .staged
                    .take()
                    .ok_or_else(|| invalid("Missing workspace snapshot"))?;
                self.outliner.commit(
                    &body,
                    draft.selected.map(|id| vec![id]),
                    Some(draft.bundle),
                )?;
                self.document.bytes = body;
                ui.set_saved(String::new());
                self.close_tools(ui);
                self.opened(ui, view)?;
            }
            (
                Some(Pending::Presentation { seq, lease, tick }),
                Reply::Presented {
                    seq: response,
                    slot,
                    tick: at,
                },
            ) => {
                if !client.session.present
                    || !client.session.metal
                    || seq != response
                    || lease.index != slot
                    || tick != at
                    || !body.is_empty()
                {
                    return Err(invalid("Invalid presentation lease or tick"));
                }
                if !ui.get_paused() && self.sample_tick == Some(tick) {
                    self.display.borrow_mut().show(&client.frames, lease);
                    ui.set_revision(ui.get_revision().wrapping_add(1));
                }
            }
            (
                Some(Pending::Frame { seq, lease, batch }),
                Reply::Rendered {
                    seq: response,
                    slot,
                    view,
                },
            ) => {
                if seq != response
                    || slot != lease.index
                    || (view.can_export && !client.session.edit)
                {
                    return Err(invalid("Invalid game frame lease or edit permission"));
                }
                self.sample_tick =
                    (client.session.present && client.session.metal && !ui.get_paused())
                        .then_some(view.tick);
                validate_frame(client.session.shared(), lease.raster, &body)?;
                let [width, height] = lease.raster.dimensions();
                ui.set_raster_width(i64::from(width));
                ui.set_raster_height(i64::from(height));
                if client.session.shared() {
                    self.display.borrow_mut().show(&client.frames, lease);
                } else {
                    ui.set_frame(png(body, lease.raster));
                }
                ui.set_revision(ui.get_revision().wrapping_add(1));
                if self.trial_world.is_some() {
                    let tick = view.tick;
                    self.trial_report(ui, view)?;
                    if let (Some(capture), Some(batch)) = (&self.capture, batch) {
                        capture.borrow_mut().accept(batch, tick);
                    }
                } else {
                    self.report = view.simulation.clone();
                    self.outliner.observe(ui, &view);
                    if self.panel.frame(ui, view)? && self.commands.is_empty() {
                        self.commands.push_front(self.outliner.request());
                    }
                }
            }
            (Some(Pending::Command(Request::Outliner { world })), Reply::Tree { world: got })
                if world == got =>
            {
                let tree = wire::scene::Tree::decode(&body, world)?;
                let req = self.outliner.install(ui, &mut self.panel, tree)?;
                self.commands.push_front(req);
            }
            (
                Some(Pending::Command(Request::Center { world, .. })),
                Reply::Centered { world: got },
            ) if world == got && body.is_empty() => {
                self.refresh = true;
            }
            (
                Some(Pending::Command(Request::Gesture { world, extend, .. })),
                Reply::Picked { world: got, id },
            ) if world == got && body.is_empty() => {
                if let Some(id) = id {
                    self.pick(ui, id.into(), if extend { "toggle" } else { "pick" });
                } else if !extend {
                    self.command(ui, "clear-selection")?;
                }
            }
            (
                Some(Pending::Command(
                    Request::Author { world, .. } | Request::Gesture { world, .. },
                )),
                Reply::Authored { view, ids },
            ) if client.session.edit
                && ui.get_writable()
                && view.can_export
                && view.world != world
                && world == self.outliner.world
                && !body.is_empty()
                && body.len() <= wire::MAX_SCENE
                && ids.len() <= wire::scene::MAX_SELECTION =>
            {
                self.outliner.record(&body, Some(ids))?;
                self.document.bytes = body;
                ui.set_saved(String::new());
                ui.set_failed(false);
                ui.set_notice(String::new());
                self.opened(ui, view)?;
            }
            (
                Some(Pending::Command(Request::Restore { world, point })),
                Reply::Restored { view, point: got },
            ) if client.session.edit
                && ui.get_writable()
                && view.can_export
                && view.world != world
                && world == self.outliner.world
                && point == got
                && body.is_empty() =>
            {
                self.document.bytes = self.outliner.restored(point)?;
                ui.set_saved(String::new());
                ui.set_failed(false);
                ui.set_notice(String::new());
                self.opened(ui, view)?;
            }
            (
                Some(Pending::Command(
                    Request::Travel { world, .. } | Request::Relink { world, .. },
                )),
                Reply::Traveled { view },
            ) if client.session.edit
                && view.world == world
                && world == self.outliner.world
                && body.is_empty() =>
            {
                ui.set_failed(false);
                ui.set_notice(String::new());
                self.opened(ui, view)?;
            }
            (
                Some(Pending::Command(
                    Request::Relink { .. }
                    | Request::Author { .. }
                    | Request::Gesture { .. }
                    | Request::Patch { .. }
                    | Request::PatchMany { .. },
                )),
                Reply::Unchanged,
            ) if body.is_empty() => {
                ui.set_failed(false);
                ui.set_notice(String::new());
            }
            (Some(Pending::Command(command)), Reply::Opened { view })
                if (!view.can_export || client.session.edit) =>
            {
                match command {
                    Request::Patch { ref target, .. }
                        if client.session.edit
                            && ui.get_writable()
                            && !ui.get_live()
                            && self
                                .panel
                                .active
                                .as_ref()
                                .is_some_and(|a| a.target == *target)
                            && !body.is_empty()
                            && body.len() <= wire::MAX_SCENE =>
                    {
                        self.outliner.record(&body, None)?;
                        self.document.bytes = body;
                        ui.set_dirty(true);
                        ui.set_saved(String::new());
                    }
                    Request::PatchMany { ref targets, .. }
                        if client.session.edit
                            && ui.get_writable()
                            && !ui.get_live()
                            && targets == &self.outliner.targets
                            && !body.is_empty()
                            && body.len() <= wire::MAX_SCENE =>
                    {
                        self.outliner.record(&body, None)?;
                        self.document.bytes = body;
                        ui.set_saved(String::new());
                    }
                    Request::Portable if body.is_empty() => {
                        client.session.metal = false;
                        client.session.staged = false;
                        client.session.vulkan = false;
                        client.session.present = false;
                        self.sample_tick = None;
                        *self.display.borrow_mut() = Presenter::default();
                        Self::wire(ui, client.session);
                    }
                    Request::Restart | Request::Scrub { .. } if body.is_empty() => {}
                    _ => return Err(invalid("Unexpected replacement world")),
                }
                self.commands
                    .retain(|c| matches!(c, Request::Export | Request::Restart));
                self.opened(ui, view)?;
                ui.set_notice(String::new());
                ui.set_failed(false);
                self.refresh = true;
                self.deadline = Instant::now();
            }
            (
                Some(Pending::Command(Request::InspectMany { targets, offset })),
                Reply::Inspector { inspector },
            ) if body.is_empty()
                && targets == self.outliner.targets
                && targets.first() == Some(&inspector.target)
                && inspector.offset == offset =>
            {
                self.panel.accept(ui, inspector, client.session.edit)?;
            }
            (
                Some(Pending::Command(Request::PatchMany { targets, .. })),
                Reply::Updated {
                    inspector,
                    result: None,
                },
            ) if client.session.edit
                && ui.get_live()
                && body.is_empty()
                && targets == self.outliner.targets
                && targets.first() == Some(&inspector.target) =>
            {
                self.panel.accept(ui, inspector, true)?;
                ui.set_notice(String::new());
                ui.set_failed(false);
                self.refresh = true;
            }
            (
                Some(Pending::Command(Request::Inspect { target, offset })),
                Reply::Inspector { inspector },
            ) if body.is_empty() && inspector.target == target && inspector.offset == offset => {
                self.panel.accept(ui, inspector, client.session.edit)?;
            }
            (
                Some(Pending::Command(
                    Request::Patch { target, .. } | Request::Invoke { target, .. },
                )),
                Reply::Updated { inspector, result },
            ) if body.is_empty()
                && client.session.edit
                && inspector.target == target
                && ui.get_live() =>
            {
                self.panel.accept(ui, inspector, true)?;
                ui.set_observation(
                    result
                        .map(|v| format!("→ {}", v.text()))
                        .unwrap_or_default(),
                );
                ui.set_notice(String::new());
                ui.set_failed(false);
                self.refresh = true;
            }
            (Some(Pending::Command(Request::Unsubscribe)), Reply::Unsubscribed)
                if body.is_empty() => {}
            (Some(Pending::Command(Request::Export)), Reply::Document) if ui.get_writable() => {
                self.save_copy(ui, &body, None);
            }
            _ => return Err(invalid("Mismatched game reply or frame lease")),
        }
        Ok(true)
    }
    fn trial_report(
        &mut self,
        ui: &mut ConnectedPlayer,
        view: wire::objects::View,
    ) -> io::Result<()> {
        let r = view
            .simulation
            .filter(|r| r.trial && Some(view.world) == self.trial_world)
            .ok_or_else(|| invalid("Missing simulation report"))?;
        ui.set_tick(
            view.tick
                .try_into()
                .map_err(|_| invalid("Invalid game clock"))?,
        );
        ui.set_units(view.visible.into());
        ui.set_selected(view.selected);
        ui.set_observation(String::new());
        ui.set_simulation_tick(
            r.tick
                .try_into()
                .map_err(|_| invalid("Invalid simulation clock"))?,
        );
        ui.set_simulation_actors(r.actors.into());
        self.publish_controls(ui, &r)?;
        ui.set_breakpoint_hit(r.stopped.is_some());
        if let Some(hit) = &r.stopped {
            ui.set_paused(true);
            self.single = 0;
            ui.set_location_text(format!(
                "#{}   ·   actor.xr  {}:{}   ·   #{}",
                hit.actor, hit.line, hit.column, hit.node
            ));
            ui.set_debug_values(format!("{}\n{}", hit.frame, hit.locals.join("\n")));
        } else {
            ui.set_location_text(String::new());
            ui.set_debug_values(String::new());
        }
        ui.set_pose_text(
            r.sample
                .as_ref()
                .map(|p| {
                    format!(
                        "#{}    {}°    ×{:.2}\nΔ  {:.2}   {:.2}   {:.2}\n{}",
                        p.id,
                        p.yaw.unwrap_or_default(),
                        p.scale.unwrap_or(1.),
                        p.offset[0],
                        p.offset[1],
                        p.offset[2],
                        p.clip
                    )
                })
                .unwrap_or_default(),
        );
        self.report = Some(r);
        Ok(())
    }
    fn send_frame(&mut self, steps: u32) -> io::Result<bool> {
        self.submit_frame(steps, None, None, Instant::now())
    }
    fn submit_frame(
        &mut self,
        steps: u32,
        phase_micros: Option<u16>,
        sample: Option<u64>,
        now: Instant,
    ) -> io::Result<bool> {
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| invalid("Game process is not running"))?;
        self.display.borrow().poll();
        let raster = if client.session.native_frames {
            self.raster
        } else {
            wire::FrameSize::default()
        };
        let Some(lease) = client.frames.acquire_at(raster) else {
            return Ok(false);
        };
        self.sequence += 1;
        let seq = self.sequence;
        if let Some(tick) = sample {
            let phase_micros = phase_micros.ok_or_else(|| invalid("Missing presentation phase"))?;
            client.submit(Request::Present {
                raster,
                seq,
                slot: lease.index,
                tick,
                phase_micros,
            })?;
            self.pending = Some(Pending::Presentation { seq, lease, tick });
            self.last_frame = Some(now);
            return Ok(true);
        }
        let batch = self
            .capture
            .as_ref()
            .and_then(|c| c.borrow().pending(steps, &self.events));
        let request = Request::Step {
            raster,
            phase_micros,
            seq,
            slot: lease.index,
            steps,
            events: std::mem::take(&mut self.events),
        };
        client.submit(request)?;
        self.pending = Some(Pending::Frame { seq, lease, batch });
        self.last_frame = Some(now);
        Ok(true)
    }
    fn start_connection(&self) -> io::Result<std::sync::mpsc::Receiver<LinkResult>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let mut doc = self.document.clone();
        doc.workspace = self.outliner.bundle_path().map(Path::to_owned);
        let exe = self.exe.clone();
        let transport = self.transport;
        std::thread::Builder::new()
            .name("studio-reconnect".into())
            .spawn(move || {
                let _ = tx.send(Client::connect(&doc, &exe, transport));
            })?;
        Ok(rx)
    }
    // Keep the current process serving until a compatible replacement has
    // opened the same draft. Never reset a running trial or a paired client.
    fn poll_host(&mut self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        if let Some(rx) = &self.transfer {
            let (previous, result) = match rx.try_recv() {
                Ok(pair) => pair,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(()),
                Err(_) => {
                    self.transfer = None;
                    return Err(invalid("Game state transfer interrupted"));
                }
            };
            self.transfer = None;
            self.client = Some(previous);
            let (candidate, reply) = result?;
            return self.accept_build(ui, candidate, reply, true);
        }
        if let Some(result) = self
            .cargo
            .as_mut()
            .and_then(crate::cargo_project::Watch::poll)
        {
            let path = result?;
            self.exe = path;
            if let Some(watch) = &mut self.watch {
                watch.pending = None;
                watch.poll = Instant::now();
            }
            ui.set_notice("Cargo build ready. Pause the game to switch.".into());
        }
        let Some(watch) = self.watch.as_mut() else {
            return Ok(());
        };
        let ready = self.client.is_some()
            && self.pending.is_none()
            && self.commands.is_empty()
            && self.events.is_empty()
            && self.single == 0
            && ui.get_paused()
            && (ui.get_tick() == 0 || self.client.as_ref().is_some_and(|c| c.handoff))
            && !ui.get_trial()
            && !ui.get_pair_open()
            && !ui.get_tools_open()
            && !ui.get_live()
            && !ui.get_applying();
        if !ready {
            if watch.pending.take().is_some() {
                watch.candidate = None;
                watch.seen = None;
            }
            return Ok(());
        }
        if let Some(receiver) = &watch.pending {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(()),
                Err(_) => Err(invalid("Host build failed to start")),
            };
            watch.pending = None;
            let (mut candidate, reply) = result?;
            if self
                .client
                .as_ref()
                .is_none_or(|c| c.session != candidate.session)
                || !matches!(&reply,Reply::Opened{view} if view.can_export)
                || Some(BuildStamp::read(&self.exe)?) != watch.seen
            {
                return Err(invalid("Incompatible or superseded host build"));
            }
            if let Some(current) = self.client.as_ref().and_then(|c| c.catalog.as_ref())
                && candidate
                    .catalog
                    .as_ref()
                    .is_none_or(|next| !next.compatible_with(current))
            {
                return Err(invalid(
                    "Reopen the project to change the simulation clock or incompatible module schemas",
                ));
            }
            if self.client.as_ref().is_some_and(|c| c.handoff)
                && !(candidate.revision.is_some() && ui.get_tick() == 0)
            {
                let Reply::Opened { view } = reply else {
                    return Err(invalid("Missing candidate world"));
                };
                let old = self.outliner.world;
                let tick = ui.get_tick() as u64;
                let (send, recv) = std::sync::mpsc::sync_channel::<Client>(1);
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                // Keep the old host until the new one has restored, validated,
                // and acknowledged the checkpoint. IPC never blocks the UI.
                std::thread::Builder::new()
                    .name("studio-checkpoint".into())
                    .spawn(move || {
                        if let Ok(mut previous) = recv.recv() {
                            let result = previous.handoff_to(old, tick, &mut candidate, view.world);
                            let _ = tx.send((previous, result.map(|reply| (candidate, reply))));
                        }
                    })?;
                let previous = self
                    .client
                    .take()
                    .ok_or_else(|| invalid("Missing running game"))?;
                if let Err(e) = send.send(previous) {
                    self.client = Some(e.0);
                    return Err(invalid("Cannot start game state transfer"));
                }
                self.transfer = Some(rx);
            } else {
                self.accept_build(ui, candidate, reply, false)?;
            }
        } else if watch.changed(&self.exe, Instant::now()) {
            let rx = self.start_connection()?;
            if let Some(watch) = self.watch.as_mut() {
                watch.pending = Some(rx);
            }
        }
        Ok(())
    }
    fn accept_build(
        &mut self,
        ui: &mut ConnectedPlayer,
        candidate: Client,
        reply: Reply,
        restored: bool,
    ) -> io::Result<()> {
        self.attach(ui, candidate, reply)?;
        if let Some(cargo) = self.cargo.as_mut() {
            self.exe = cargo.finish(true);
        }
        ui.set_notice(
            if restored {
                "Game host rebuilt. Restored the paused simulation."
            } else {
                "Game host rebuilt. Reopened the scene draft"
            }
            .into(),
        );
        Ok(())
    }
    fn pump(&mut self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        if self.review.is_some() || ui.get_tool_mode() != 0 {
            return Ok(());
        }
        self.autosave(ui);
        if self.changing.is_some() {
            if let Err(e) = self.finish_switch(ui) {
                self.rebase = None;
                self.project_error(ui, e);
            }
            return Ok(());
        }
        if let Some(rx) = &self.reconnecting {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(()),
                Err(_) => Err(invalid("Player startup interrupted")),
            };
            self.reconnecting = None;
            let (client, state) = result?;
            self.attach(ui, client, state)?;
        }
        if let Err(error) = self.poll_host(ui) {
            if let Some(cargo) = self.cargo.as_mut() {
                self.exe = cargo.finish(false);
                self.watch = Some(HostWatch::new(&self.exe)?);
            }
            ui.set_failed(true);
            ui.set_notice(format!("Could not switch game host · {error}"));
        }
        if self.transfer.is_some() {
            return Ok(());
        }
        if self.pending.is_some() && !self.receive(ui, false)? {
            return Ok(());
        }
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| invalid("No active player"))?;
        if client.exited() {
            return Err(invalid("The player exited. Reconnect to reopen the draft."));
        }
        if ui.get_pair_open() {
            self.pair.pump(ui);
            return Ok(());
        }
        if ui.get_tools_open() && self.commands.is_empty() {
            return Ok(());
        }
        // Existing frames keep the raster in their lease until the new
        // output is ready, including during a paused window resize.
        let raster = if client.session.native_frames {
            wire::FrameSize::for_scale(ui.get_frame_scale())
        } else {
            wire::FrameSize::default()
        };
        if self.raster != raster {
            self.raster = raster;
            self.refresh = true;
        }
        let failure = self.display.borrow_mut().problem.take();
        if let Some(message) = failure {
            if matches!(
                self.transport,
                Transport::Metal | Transport::Vulkan | Transport::Staged
            ) {
                return Err(invalid(message));
            }
            self.commands.push_front(Request::Portable);
        }
        if let Some(command) = self.commands.pop_front() {
            if let Request::Restore { point, .. } = &command {
                let (bytes, path) = self.outliner.snapshot(*point)?;
                client.transfer(command.clone(), bytes, path)?;
            } else {
                client.submit(command.clone())?;
            }
            self.pending = Some(Pending::Command(command));
            return Ok(());
        }
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.deadline);
        let steps = if ui.get_paused() {
            self.single.min(1)
        } else {
            (elapsed.as_nanos() / client.step.as_nanos()).min(u128::from(wire::MAX_STEPS).min(16))
                as u32
        };
        let fixed = client.step;
        let active = !ui.get_paused() && client.session.present && client.session.metal;
        let phase = active.then(|| (elapsed.as_micros() % u128::from(wire::TICK_MICROS)) as u16);
        if steps == 0 && !self.refresh && self.events.is_empty() {
            // A pose-only request never advances the deadline or consumes
            // input. Stay bounded even with immediate completion callbacks.
            if active
                && let Some(tick) = self.sample_tick
                && self.last_frame.is_some_and(|previous| {
                    // Allow at most four pose samples per simulation period.
                    // A fast reply just before the next heartbeat should not
                    // leave a 30 ms gap on high-refresh displays.
                    now.saturating_duration_since(previous)
                        >= Duration::from_micros(u64::from(wire::TICK_MICROS) / 4)
                })
            {
                self.submit_frame(0, phase, Some(tick), now)?;
            }
            return Ok(());
        }
        if self.submit_frame(steps, phase, None, now)? {
            if ui.get_paused() {
                self.single = self.single.saturating_sub(steps);
            }
            if elapsed.as_millis() > 250 {
                self.deadline = now;
            } else {
                self.deadline += fixed * steps;
            }
            self.refresh = false;
        }
        Ok(())
    }
    fn command(&mut self, ui: &mut ConnectedPlayer, cmd: &str) -> io::Result<()> {
        if cmd == "locale" {
            let next = if ui.get_language() == "zh-CN" {
                "en-US"
            } else {
                "zh-CN"
            };
            self.locale.set_locale(next).map_err(io::Error::other)?;
            if let Err(e) = studio::remember_desktop_language(next) {
                ui.set_failed(true);
                ui.set_notice(format!("Could not save language: {e}"));
            }
            return Ok(());
        }
        if self.transfer.is_some() || self.changing.is_some() {
            return Ok(());
        }
        if self.review.is_none()
            && (ui.get_tool_mode() != 0 || matches!(cmd, "timeline" | "detector"))
        {
            if let Err(err) = self.design(ui, cmd) {
                self.project_error(ui, err);
            }
            return Ok(());
        }
        if self.review.is_some() || matches!(cmd, "review-scene" | "review-instance") {
            if let Err(e) = self.review_action(ui, cmd) {
                self.project_error(ui, e);
            }
            return Ok(());
        }
        if cmd == "reconnect" && self.client.is_none() && self.reconnecting.is_none() {
            self.reconnecting = Some(self.start_connection()?);
            ui.set_connecting(true);
            return Ok(());
        }
        if self.client.is_none() {
            return Ok(());
        }
        if ui.get_pair_open() {
            self.pair.command(ui, cmd);
            if !ui.get_pair_open() {
                self.refresh = true;
                self.deadline = Instant::now();
            }
            return Ok(());
        }
        if let Some(world) = self.trial_world
            && !ui.get_tools_open()
        {
            match cmd {
                "earlier" | "later" | "trial-record" | "trial-snapshot" | "keep-at"
                | "keep-look"
                    if self.panel_ready() =>
                {
                    self.trial_control(ui, cmd, None);
                    return Ok(());
                }
                "stop-trial" if self.panel_ready() => {
                    ui.set_paused(true);
                    self.single = 0;
                    self.events.clear();
                    self.commands.push_back(Request::EndTrial { world });
                    return Ok(());
                }
                "edit-trial"
                    if self.pending.is_none()
                        || matches!(
                            self.pending,
                            Some(Pending::Frame { .. } | Pending::Presentation { .. })
                        ) =>
                {
                    ui.set_paused(true);
                    self.show_tools(ui)?;
                    self.single = 0;
                    self.events.clear();
                    if let Some(hit) = self.report.as_ref().and_then(|r| r.stopped.as_ref())
                        && let Some(desk) = &self.desk
                        && let Ok(mut child) = desk.child()
                    {
                        child.invoke_send("select".into(), f64::from(hit.actor), 0., 0., 0.);
                        child.invoke_action("xr-open".into());
                        child.invoke_send("xr-select".into(), f64::from(hit.node), 0., 0., 0.);
                    }
                    return Ok(());
                }
                "step" | "pause" => {
                    ui.set_breakpoint_hit(false);
                }
                _ => return Ok(()),
            }
        }
        if cmd == "pair" && ui.get_pair_enabled() && self.panel_ready() && !ui.get_tools_open() {
            self.single = 0;
            self.events.clear();
            let mut doc = self.document.clone();
            doc.workspace = self.outliner.bundle_path().map(Path::to_owned);
            if let Err(e) = self.pair.start(ui, doc, self.exe.clone(), self.transport) {
                ui.set_failed(true);
                ui.set_notice(e.to_string());
            }
            return Ok(());
        }
        if ui.get_tools_open() || cmd == "workbench" {
            return self.tools_command(ui, cmd);
        }
        match cmd {
            "pause" => {
                ui.set_paused(!ui.get_paused());
                self.sample_tick = None;
                self.refresh = true;
                self.deadline = Instant::now();
                self.single = 0;
            }
            "step" => {
                ui.set_paused(true);
                self.single = (self.single + 1).min(4);
            }
            "restart" => {
                self.events.clear();
                self.single = 0;
                self.commands.push_back(Request::Restart);
            }
            "save" | "save-all" if ui.get_cargo_project() && ui.get_writable() => {
                if let Err(e) = self.save_levels(ui, cmd == "save-all") {
                    self.project_error(ui, e);
                }
            }
            "add-component" | "remove-component" if self.panel_ready() && !ui.get_trial() => {
                use wire::scene::Action;
                let available = component_types(
                    self.client.as_ref().and_then(|c| c.catalog.as_ref()),
                    ui.get_group_index(),
                );
                if let Some(component) = available.get(ui.get_type_index() as usize).cloned() {
                    let action = if cmd == "add-component" {
                        self.outliner.prefer(component.clone());
                        Action::Attach { component }
                    } else {
                        Action::Detach { component }
                    };
                    if let Some(request) = self.outliner.author(ui, action) {
                        self.commands.push_back(request);
                    }
                }
            }
            "export" if ui.get_writable() => {
                if self.outliner.bundle_path().is_some() {
                    if ui.get_tools_enabled() {
                        self.commands.push_back(Request::Checkout {
                            world: self.outliner.world,
                            copy: true,
                        });
                    } else {
                        ui.set_failed(true);
                        ui.set_notice("This session cannot export the Studio asset bundle".into());
                    }
                } else {
                    self.commands.push_back(Request::Export);
                }
            }
            _ if !ui.get_trial() && self.panel_ready() => {
                let request = self.outliner.command(ui, &mut self.panel, cmd);
                self.enqueue(ui, request);
            }
            _ => {}
        }
        Ok(())
    }
    fn enqueue(&mut self, ui: &mut ConnectedPlayer, result: io::Result<Option<Request>>) {
        match result {
            Ok(Some(request)) => {
                ui.set_failed(false);
                ui.set_notice(String::new());
                self.commands.push_back(request);
            }
            Err(e) => {
                ui.set_notice(e.to_string());
                ui.set_failed(true);
            }
            _ => {}
        }
    }
    fn pick(&mut self, ui: &mut ConnectedPlayer, key: i64, mode: &str) {
        if !self.panel_ready() || ui.get_trial() {
            return;
        }
        let req = self.outliner.pick(ui, &mut self.panel, key as u64, mode);
        self.enqueue(ui, req);
    }
    fn choose(&mut self, ui: &mut ConnectedPlayer, group: &str, item: String) {
        if group == "domain" && ui.get_cargo_project() {
            let keys = component_types(
                self.client.as_ref().and_then(|c| c.catalog.as_ref()),
                ui.get_group_index(),
            );
            let active = keys.iter().position(|name| self.panel.has(name));
            if let Some(i) = active
                && self.panel_ready()
            {
                let req = self
                    .outliner
                    .component(ui, &mut self.panel, keys[i].clone());
                self.enqueue(ui, req);
            }
            ui.set_types(keys);
            ui.set_type_index(active.unwrap_or_default() as i64);
        } else if group == "tool-type" && self.panel_ready() && self.panel.has(&item) {
            let req = self.outliner.component(ui, &mut self.panel, item);
            self.enqueue(ui, req);
        } else if group == "level" && ui.get_cargo_project() {
            if let Err(e) = self.switch_level(ui, &item) {
                self.project_error(ui, e);
            }
        } else if matches!(group, "moment" | "trial-actor") && self.panel_ready() && ui.get_trial()
        {
            self.trial_control(ui, group, Some(&item));
        } else if group == "filter" {
            ui.set_query(item);
            let result = self.outliner.rows(ui).map(|_| None);
            self.enqueue(ui, result);
        } else if group == "component" && !ui.get_trial() && self.panel_ready() {
            let req = self.outliner.component(ui, &mut self.panel, item);
            self.enqueue(ui, req);
        }
    }
    fn panel_ready(&self) -> bool {
        self.review.is_none()
            && self.changing.is_none()
            && self.client.is_some()
            && self.commands.is_empty()
            && !matches!(self.pending, Some(Pending::Command(_)))
    }
    fn edit(&mut self, ui: &mut ConnectedPlayer, name: String, text: String, method: bool) {
        if ui.get_trial() || !ui.get_paused() || !self.panel_ready() {
            return;
        }
        let request = if method {
            self.panel.invoke(name, &text)
        } else {
            self.panel.edit(name, &text)
        };
        if let Some(req) = request {
            self.commands.push_back(self.outliner.patch(req));
        } else {
            ui.set_notice("Invalid value or read-only field".into());
            ui.set_failed(true);
        }
    }
    fn event(&mut self, input: Input) {
        if self.review.is_some() || self.changing.is_some() {
            return;
        }
        if !input.valid() || self.client.as_ref().is_none_or(|c| !c.session.input) {
            return;
        }
        if matches!(input, Input::Pointer { phase: 1, .. })
            && matches!(self.events.last(), Some(Input::Pointer { phase: 1, .. }))
        {
            self.events.pop();
        }
        if self.events.len() >= wire::MAX_EVENTS {
            self.events.clear();
            self.events.push(Input::Pointer {
                phase: 3,
                x: 0,
                y: 0,
            });
        }
        self.events.push(input);
    }
}

/// The portable IPC path also works in CI without a Studio window. Validate
/// the returned PNG dimensions and sequence for every bounded step batch.
pub(super) fn check_release(doc: &Document, exe: &Path, steps: u32) -> io::Result<()> {
    if steps == 0 {
        return validate_game(doc, exe);
    }
    let (mut client, reply) = Client::connect(doc, exe, Transport::Png)?;
    let Reply::Opened { view } = reply else {
        return Err(invalid("Missing open response"));
    };
    if !view.can_export {
        return Err(invalid("Game host refused scene export"));
    }
    let mut tick = view.tick;
    let raster = wire::FrameSize::default();
    let mut remaining = steps;
    let mut seq = 0;
    while remaining > 0 {
        let batch = remaining.min(wire::MAX_STEPS);
        seq += 1;
        client.submit(Request::Step {
            raster,
            seq,
            slot: 0,
            steps: batch,
            events: Vec::new(),
            phase_micros: None,
        })?;
        let Some((reply, body)) = client.poll(true)? else {
            return Err(invalid("Missing frame response"));
        };
        let Reply::Rendered {
            seq: id,
            slot: 0,
            view,
        } = reply
        else {
            return Err(invalid("Unexpected frame response"));
        };
        tick = tick
            .checked_add(u64::from(batch))
            .ok_or_else(|| invalid("Tick overflow"))?;
        if id != seq || view.tick != tick || !view.can_export {
            return Err(invalid("Invalid frame sequence, tick or export permission"));
        }
        validate_frame(false, raster, &body)?;
        remaining -= batch;
    }
    client.close()
}

/// Exercise the host's own paired trial checkpoint without modifying the
/// source project. This is a same-build rewind check, not a disk save migration.
pub(super) fn check_trial(
    doc: &Document,
    exe: &Path,
    batches: &[studio::TrialBatch],
) -> io::Result<()> {
    use wire::objects::Control;
    let (mut client, opened) = Client::connect(doc, exe, Transport::Png)?;
    let Reply::Opened { view } = opened else {
        return Err(invalid("Expected a game world"));
    };
    client.submit(Request::Checkout {
        world: view.world,
        copy: false,
    })?;
    let Some((Reply::Workspace { .. }, scene)) = client.poll(true)? else {
        return Err(invalid("Host does not support isolated trials"));
    };
    client.transfer(
        Request::Trial { world: view.world },
        scene,
        doc.workspace.as_deref(),
    )?;
    let Some((Reply::TrialStarted { view }, _)) = client.poll(true)? else {
        return Err(invalid("Failed to start isolated trial"));
    };
    let sim = view
        .simulation
        .as_ref()
        .filter(|s| s.trial)
        .ok_or_else(|| invalid("No trial simulation"))?;
    let control = sim
        .controls
        .as_ref()
        .ok_or_else(|| invalid("No recording controls"))?;
    let point = control
        .moments
        .iter()
        .find(|p| p.tick == view.tick && p.simulation_tick == sim.tick)
        .ok_or_else(|| invalid("Missing initial checkpoint"))?;
    let raster = wire::FrameSize::default();
    let frame = |client: &mut Client, seq: u64, tick: u64, batch: &studio::TrialBatch| {
        wire::validate_step(client.session, batch.steps, 0, &batch.events)?;
        client.submit(Request::Step {
            raster,
            seq,
            slot: 0,
            steps: batch.steps,
            events: batch.events.clone(),
            phase_micros: None,
        })?;
        let Some((
            Reply::Rendered {
                seq: id,
                slot: 0,
                view: next,
            },
            png,
        )) = client.poll(true)?
        else {
            return Err(invalid("Missing trial frame"));
        };
        if id != seq
            || next.world != view.world
            || next.tick.checked_sub(tick) != Some(u64::from(batch.steps))
        {
            return Err(invalid("Trial clock or identity changed"));
        }
        validate_frame(false, raster, &png)?;
        let sim = next
            .simulation
            .filter(|s| s.trial)
            .ok_or_else(|| invalid("Host trial ended early"))?;
        let state = (
            next.tick,
            sim.tick,
            sim.actors,
            sim.sample,
            sim.stopped,
            next.visible,
            next.selected,
        );
        let image = xrack_assets::decode_png(&png).map_err(io::Error::other)?;
        Ok((state, xrack_game::content::digest(&image.rgba)))
    };
    let mut expected = Vec::new();
    let mut tick = view.tick;
    for (i, batch) in batches.iter().enumerate() {
        let sample = frame(&mut client, i as u64 + 1, tick, batch)?;
        tick = sample.0.0;
        expected.push(sample);
    }
    client.submit(Request::Control {
        world: view.world,
        revision: control.revision,
        action: Control::Seek { point: point.id },
    })?;
    let Some((Reply::Controlled { view: restored, .. }, _)) = client.poll(true)? else {
        return Err(invalid("Host rejected checkpoint rewind"));
    };
    if restored.world != view.world
        || restored.tick != view.tick
        || restored.simulation.as_ref().map(|s| s.tick) != Some(sim.tick)
    {
        return Err(invalid("Host rewind did not restore both clocks"));
    }
    tick = restored.tick;
    for (i, ((first, a), batch)) in expected.into_iter().zip(batches).enumerate() {
        let seq = (batches.len() + i + 1) as u64;
        let (second, b) = frame(&mut client, seq, tick, batch)?;
        tick = second.0;
        if first != second {
            return Err(invalid(format!(
                "Host trial state diverged at tick {tick} (batch {})",
                i + 1
            )));
        }
        if a != b {
            return Err(invalid(format!(
                "Host trial frame diverged at tick {tick} (batch {})",
                i + 1
            )));
        }
    }
    client.close()
}

/// Exercise the same transfer used by a watched build, in independent processes.
pub(super) fn cargo_probe(
    doc: &Document,
    exe: &Path,
    steps: u32,
    transfer: bool,
) -> io::Result<wire::ModuleInfo> {
    let (mut current, reply) = Client::connect(doc, exe, Transport::Png)?;
    let Reply::Opened { view } = reply else {
        return Err(invalid("Game did not open"));
    };
    let info = current.modules()?;
    validate_content(doc, &info)?;
    if info.game != doc.game {
        return Err(invalid("Module catalog belongs to a different game"));
    }
    if transfer {
        let steps = steps.clamp(1, wire::MAX_STEPS);
        let step = |client: &mut Client, tick: u64| -> io::Result<()> {
            let raster = wire::FrameSize::default();
            client.submit(Request::Step {
                seq: 1,
                raster,
                slot: 0,
                steps,
                events: vec![],
                phase_micros: None,
            })?;
            let Some((
                Reply::Rendered {
                    seq: 1,
                    slot: 0,
                    view: sample,
                },
                bytes,
            )) = client.poll(true)?
            else {
                return Err(invalid("Missing game preview frame"));
            };
            if sample.tick != tick {
                return Err(invalid("Unexpected game clock after transfer"));
            }
            validate_frame(false, raster, &bytes)
        };
        step(&mut current, u64::from(steps))?;
        let (mut candidate, reply) = Client::connect(doc, exe, Transport::Png)?;
        let Reply::Opened { view: other } = reply else {
            return Err(invalid("Missing candidate world"));
        };
        current.handoff_to(view.world, u64::from(steps), &mut candidate, other.world)?;
        step(&mut candidate, u64::from(steps) * 2)?;
        candidate.close()?;
    }
    current.close()?;
    Ok(info)
}

fn validate_content(doc: &Document, info: &wire::ModuleInfo) -> io::Result<()> {
    if doc.workspace.is_some() {
        return Ok(());
    }
    let root = doc
        .path
        .parent()
        .ok_or_else(|| invalid("Missing scene directory"))?;
    let library = studio::game_content::Library::open(root)?;
    library.validate()?;
    for key in &info.assets {
        if library.db.source(key).is_none() {
            return Err(invalid(format!(
                "Scene {} references a missing asset: {key}",
                doc.level
            )));
        }
    }
    Ok(())
}

pub fn validate_game(doc: &Document, exe: &Path) -> io::Result<()> {
    let (mut client, reply) = Client::connect(doc, exe, Transport::Png)?;
    if !matches!(reply,Reply::Opened{view} if view.can_export) {
        return Err(invalid("Game host refused scene export"));
    }
    if let Some(catalog) = &client.catalog {
        validate_content(doc, catalog)?;
    }
    client.close()
}

pub fn run(
    root: &Path,
    level: Option<&str>,
    exe: &Path,
    transport: Transport,
    launch: Launch,
) -> io::Result<()> {
    run_inner(root, level, exe, transport, launch, None, None)
}
pub(crate) fn run_cargo(
    root: &Path,
    level: Option<&str>,
    exe: &Path,
    transport: Transport,
    launch: Launch,
    cargo: Option<crate::cargo_project::Watch>,
    recover: bool,
) -> io::Result<()> {
    run_inner(root, level, exe, transport, launch, cargo, Some(recover))
}
fn run_inner(
    root: &Path,
    level: Option<&str>,
    exe: &Path,
    transport: Transport,
    launch: Launch,
    cargo: Option<crate::cargo_project::Watch>,
    project: Option<bool>,
) -> io::Result<()> {
    let Launch {
        surface,
        check,
        watch,
        record,
    } = launch;
    let exe = cargo.as_ref().map_or(exe, |c| c.initial());
    let recording = record
        .map(recording::Capture::new)
        .transpose()?
        .map(|c| Rc::new(RefCell::new(c)));
    if recording.is_some() && surface != Surface::Trial {
        return Err(invalid("Input recording requires the trial surface"));
    }
    let document = Document::load(root, level)?;
    let mut state = Workspace::new(document, exe, transport);
    state.capture = recording.clone();
    if watch {
        state.watch = Some(HostWatch::new(exe)?);
    }
    let mut ui = ConnectedPlayer::new();
    state.cargo = cargo;
    if let Some(recover) = project {
        state.book = Some(project::Book::open(root, &state.document)?);
        if recover {
            state.recover_draft()?;
        }
    }
    if check.is_none()
        && let Ok(Some(language)) = studio::desktop_language()
    {
        state
            .locale
            .set_locale(&language)
            .map_err(io::Error::other)?;
    }
    state.connect(&mut ui)?;
    let _paint = Presenter::register(&state.display).map_err(io::Error::other)?;
    let _west =
        Presenter::register_as(&state.pair.screens[0], "studio-west").map_err(io::Error::other)?;
    let _east =
        Presenter::register_as(&state.pair.screens[1], "studio-east").map_err(io::Error::other)?;
    if surface != Surface::Scene {
        drain(&mut state, &mut ui)?;
        match surface {
            Surface::Workbench | Surface::Trial if ui.get_tools_enabled() && ui.get_writable() => {
                state.command(&mut ui, "workbench")?;
                drain(&mut state, &mut ui)?;
                if !ui.get_tools_open() {
                    return Err(invalid(ui.get_notice()));
                }
                if surface == Surface::Trial {
                    state.command(&mut ui, "run-trial")?;
                    drain(&mut state, &mut ui)?;
                    if !ui.get_trial() {
                        return Err(invalid(ui.get_notice()));
                    }
                }
            }
            Surface::Duel if ui.get_pair_enabled() && check.is_none() => {
                state.command(&mut ui, "pair")?
            }
            Surface::Duel if ui.get_pair_enabled() => {}
            _ => {
                return Err(invalid(
                    "Selected workspace is unavailable for this session",
                ));
            }
        }
    }
    if let Some(steps) = check {
        probe(&mut state, ui, steps, surface)?;
        if let Some(capture) = recording {
            capture.borrow_mut().finish()?;
        }
        return Ok(());
    }
    bind(&mut ui, state);
    let mut profile = xrack_platform_winit::FrameProfileOptions::default();
    if std::env::var_os("XRACK_FRAME_PROFILE_DIR").is_some_and(|dir| !dir.is_empty()) {
        profile.presentation = xrack_platform_winit::PresentationProfile::Presented;
    }
    xrack_platform_winit::run_with_viewport_metrics_and_frame_profile(
        ui,
        |ui, metrics| {
            ui.set_device_scale(metrics.scale_factor);
        },
        profile,
    )
    .map_err(io::Error::other)?;
    if let Some(capture) = recording {
        capture.borrow_mut().finish()?;
    }
    Ok(())
}

fn bind(ui: &mut ConnectedPlayer, state: Workspace) {
    let state = Rc::new(RefCell::new(state));
    let inspection = devtools::listen(ui, &state)
        .inspect_err(|error| eprintln!("Connected Studio DevTools unavailable: {error}"))
        .ok();
    let clock = state.clone();
    let weak = ui.as_weak();
    ui.on_pulse(move || {
        let _keep_inspection_alive = &inspection;
        if let Some(mut ui) = weak.upgrade() {
            let mut runtime = clock.borrow_mut();
            if let Err(e) = runtime.pump(&mut ui) {
                runtime.disconnect(&mut ui, e)
            }
        }
    });
    let controls = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |cmd| {
        if let Some(mut ui) = weak.upgrade() {
            let mut runtime = controls.borrow_mut();
            if runtime.commands.len() >= 8 {
                return;
            }
            if let Err(e) = runtime.command(&mut ui, &cmd) {
                runtime.disconnect(&mut ui, e)
            }
        }
    });
    let panel = state.clone();
    let weak = ui.as_weak();
    ui.on_choose(move |group, item| {
        if let Some(mut ui) = weak.upgrade() {
            panel.borrow_mut().choose(&mut ui, &group, item);
        }
    });
    let rows = state.clone();
    let weak = ui.as_weak();
    ui.on_pick(move |key, mode| {
        if let Some(mut ui) = weak.upgrade() {
            rows.borrow_mut().pick(&mut ui, key, &mode);
        }
    });
    let tools = state.clone();
    let weak = ui.as_weak();
    ui.on_author(move |op, x, z, kind| {
        if let Some(mut ui) = weak.upgrade() {
            let mut state = tools.borrow_mut();
            if state.panel_ready() {
                let req = state.outliner.tool(&ui, op, &x, &z, kind);
                state.enqueue(&mut ui, req);
            }
        }
    });
    let settings = state.clone();
    let weak = ui.as_weak();
    ui.on_edit(move |name, text| {
        if let Some(mut ui) = weak.upgrade() {
            settings.borrow_mut().edit(&mut ui, name, text, false);
        }
    });
    let methods = state.clone();
    let weak = ui.as_weak();
    ui.on_invoke_method(move |name, text| {
        if let Some(mut ui) = weak.upgrade() {
            methods.borrow_mut().edit(&mut ui, name, text, true);
        }
    });
    let keys = state.clone();
    let weak = ui.as_weak();
    ui.on_key_input(move |key, down, shift, control| {
        if control
            && (key.eq_ignore_ascii_case("z") || key.eq_ignore_ascii_case("y"))
            && let Some(mut ui) = weak.upgrade()
            && !ui.get_trial()
        {
            if down {
                let action = if shift || key.eq_ignore_ascii_case("y") {
                    "redo"
                } else {
                    "undo"
                };
                let mut state = keys.borrow_mut();
                if let Err(e) = state.command(&mut ui, action) {
                    state.disconnect(&mut ui, e);
                }
            }
            return;
        }
        keys.borrow_mut().event(Input::Key {
            key,
            down,
            shift,
            control,
        })
    });
    let seat_keys = state.clone();
    ui.on_seat_key(move |east, key, down, shift, control| {
        seat_keys.borrow_mut().pair.input(
            east,
            Input::Key {
                key,
                down,
                shift,
                control,
            },
        )
    });
    let pointer = state.clone();
    let coords = |x: f64, y: f64| {
        (
            (x as u16).min(wire::WIDTH as u16 - 1),
            (y as u16).min(wire::HEIGHT as u16 - 1),
        )
    };
    let weak = ui.as_weak();
    let seat_points = state.clone();
    ui.on_seat_point(move |east, phase, x, y, shift| {
        let (x, y) = coords(x, y);
        seat_points.borrow_mut().pair.input(
            east,
            if phase == 4 {
                Input::Order {
                    x,
                    y,
                    queued: shift,
                }
            } else {
                Input::Pointer {
                    phase: phase as u8,
                    x,
                    y,
                }
            },
        );
    });
    let seat_wheels = state.clone();
    ui.on_seat_wheel(move |east, x, y, amount| {
        let (x, y) = coords(x, y);
        seat_wheels.borrow_mut().pair.input(
            east,
            Input::Wheel {
                x,
                y,
                amount: (amount as i32).clamp(-4096, 4096),
            },
        );
    });
    ui.on_pointer(move |phase, x, y, shift| {
        let (x, y) = coords(x, y);
        let mut state = pointer.borrow_mut();
        if let Some(mut ui) = weak.upgrade()
            && !ui.get_trial()
            && let Some(result) = state.outliner.pointer(&ui, phase, [x, y], shift)
        {
            if state.panel_ready() {
                state.enqueue(&mut ui, result);
            }
            return;
        }
        state.event(if phase == 4 {
            Input::Order {
                x,
                y,
                queued: shift,
            }
        } else {
            Input::Pointer {
                phase: phase as u8,
                x,
                y,
            }
        })
    });
    ui.on_wheel(move |x, y, amount| {
        let (x, y) = coords(x, y);
        state.borrow_mut().event(Input::Wheel {
            x,
            y,
            amount: (amount as i32).clamp(-4096, 4096),
        })
    });
}

fn drain(state: &mut Workspace, ui: &mut ConnectedPlayer) -> io::Result<()> {
    while !state.commands.is_empty() || state.pending.is_some() {
        if state.pending.is_none() {
            state.pump(ui)?;
        }
        if state.pending.is_some() {
            state.receive(ui, true)?;
        }
    }
    Ok(())
}
fn probe(
    state: &mut Workspace,
    mut ui: ConnectedPlayer,
    steps: u32,
    surface: Surface,
) -> io::Result<()> {
    if steps > 7200 {
        return Err(invalid("Check at most 7200 simulation steps"));
    }
    let capture = std::env::var_os("XRACK_STUDIO_CAPTURE");
    let scale = match std::env::var("XRACK_STUDIO_CAPTURE_SCALE") {
        Ok(s) => s
            .parse::<f32>()
            .ok()
            .filter(|s| (1.0..=2.5).contains(s))
            .ok_or_else(|| invalid("Capture scale must be between 1 and 2.5"))?,
        Err(_) => {
            if capture.is_some() {
                2.
            } else {
                1.
            }
        }
    };
    ui.set_device_scale(f64::from(scale));
    ui.set_paused(true);
    // Evaluate the actual client layout before asking the game to render.
    // A new component has no content size until its first layout pass.
    let handle = ui.as_weak();
    let mut gpu = pollster::block_on(xrack_renderer_wgpu::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(io::Error::other)?;
    let mut scene = xrack_renderer_wgpu::preview::PreviewScene::new(Box::new(ui));
    scene.set_simulation_paused(true);
    scene.advance(&mut gpu);
    let mut ui = handle
        .upgrade()
        .ok_or_else(|| invalid("Released preview window"))?;
    drain(state, &mut ui)?;
    if state
        .client
        .as_ref()
        .is_some_and(|client| client.session.native_frames)
    {
        state.raster = wire::FrameSize::for_scale(ui.get_frame_scale());
    }
    if surface == Surface::Duel {
        let mut players = pair::Players::connect(&state.document, &state.exe, state.transport)?;
        ui.set_pair_open(true);
        ui.set_pair_ready(true);
        players.set_density(ui.get_seat_scale());
        // Exercise repeated slot reuse and collect a full timing history
        // while keeping long headless checks bounded to 60 presentations.
        let batch = steps.div_ceil(60).clamp(1, wire::MAX_STEPS);
        let mut left = steps;
        loop {
            let count = left.min(batch);
            if !players.submit(count, &state.pair.screens)?
                || !players.receive(&mut ui, &state.pair.screens, true)?
            {
                return Err(invalid("Incomplete peer turn"));
            }
            left -= count;
            if left == 0 {
                break;
            }
        }
        println!("Two network players · {}", ui.get_pair_status());
        state.pair.players = Some(players);
    } else if surface == Surface::Workbench {
        let mut child = state
            .desk
            .as_ref()
            .ok_or_else(|| invalid("Missing Studio project"))?
            .child()?;
        if steps > 0 {
            child.invoke_action("play".into());
            if !child.get_playing() || child.get_failed() {
                return Err(invalid(child.get_notice()));
            }
            for _ in 0..steps {
                child.invoke_action("step".into());
                if child.get_failed() {
                    return Err(invalid(child.get_notice()));
                }
            }
        }
        println!(
            "Studio project · {} · tick {}",
            child.get_file_name(),
            child.get_play_tick()
        );
    } else {
        let mut left = steps;
        loop {
            let count = if ui.get_breakpoint_hit() {
                0
            } else {
                left.min(wire::MAX_STEPS)
            };
            if !state.send_frame(count)? {
                return Err(invalid("No available output slot"));
            }
            state.receive(&mut ui, true)?;
            left -= count;
            if left == 0 || ui.get_breakpoint_hit() {
                break;
            }
        }
        if let Some(report) = &state.report {
            println!(
                "Authored simulation · tick {} · {} actors · breakpoint={} · {:?}",
                report.tick,
                report.actors,
                report.stopped.is_some(),
                report.sample
            );
        }
        println!(
            "{} {} · {} · {} · tick {} · {} objects · {} fields · writable={}",
            ui.get_game(),
            ui.get_level(),
            ui.get_player_build(),
            ui.get_wire(),
            ui.get_tick(),
            ui.get_object_count(),
            ui.get_fields().len(),
            ui.get_writable()
        );
    }
    if let Some(tool) = std::env::var_os("XRACK_STUDIO_CAPTURE_TOOL")
        && capture.is_some()
    {
        let name = tool.to_str().ok_or_else(|| invalid("Invalid tool name"))?;
        if !matches!(name, "timeline" | "detector") {
            return Err(invalid("Choose timeline or detector"));
        }
        ui.set_group_index(if name == "timeline" { 1 } else { 2 });
        state.design(&mut ui, name)?;
    }
    let png = scene
        .render_scaled(&mut gpu, scale)
        .map_err(io::Error::other)?;
    if let Some(e) = state.display.borrow_mut().problem.take() {
        return Err(invalid(e));
    }
    for surface in &state.pair.screens {
        if let Some(e) = surface.borrow_mut().problem.take() {
            return Err(invalid(e));
        }
    }
    if let Some(path) = capture {
        std::fs::write(path, png)?;
    }
    let img = xrack_assets::decode_png(png).map_err(io::Error::other)?;
    println!("GPU composition {}x{}", img.size[0], img.size[1]);
    if matches!(surface, Surface::Scene | Surface::Trial) {
        let [w, h] = state.raster.dimensions();
        println!("Game raster {w}x{h}");
    }
    if let Some(client) = &mut state.client {
        client.close()?;
    }
    Ok(())
}
