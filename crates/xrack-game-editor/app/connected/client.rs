//! No paths, executables or component types cross the project trust boundary.
//! The launcher resolves the selected file, then sends opaque scene bytes.
use super::{Document, Transport};
use std::{
    io,
    path::{Path, PathBuf},
    process::Child,
    sync::Arc,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use xrack_game_editor::ipc::frames::Frames;
use xrack_game_editor::ipc::{self as wire, Hello, Reply, Request, Session, invalid};

type Response = io::Result<(Reply, Vec<u8>)>;
const TIMEOUT: Duration = Duration::from_secs(20);
type Wake = xrack_runtime::WeakComponent<connected_ui::ConnectedPlayer>;
type Job = (Request, Vec<u8>, Option<PathBuf>, Option<Wake>);
struct Pipe {
    child: Child,
    tx: SyncSender<Job>,
    rx: Receiver<Response>,
    started: Option<Instant>,
    wake: Option<Wake>,
}
impl Pipe {
    fn start(exe: &Path, frames: Option<&Frames>) -> io::Result<Self> {
        let (child, mut input, mut output) = xrack_game_editor::ipc::frames::spawn(exe, frames)?;
        let (tx, requests) = mpsc::sync_channel::<Job>(1);
        let (responses, rx) = mpsc::sync_channel(1);
        let pipe = Self {
            child,
            tx,
            rx,
            started: None,
            wake: None,
        };
        std::thread::Builder::new()
            .name("studio-player-io".into())
            .spawn(move || {
                while let Ok((message, data, bundle, wake)) = requests.recv() {
                    if let Some(path) = bundle {
                        let uploaded =
                            xrack_game_editor::ipc::pack::send(Some(&path), |req, bytes| {
                                wire::write(&mut output, &req, bytes)?;
                                let (reply, body) = wire::read::<Reply>(&mut input)?;
                                if !body.is_empty() {
                                    return Err(invalid("Unexpected asset response body"));
                                }
                                Ok(reply)
                            });
                        if let Err(err) = uploaded {
                            if responses
                                .send(Ok((
                                    Reply::Error {
                                        message: err.to_string(),
                                    },
                                    Vec::new(),
                                )))
                                .is_err()
                            {
                                break;
                            }
                            continue;
                        }
                    }
                    let result = wire::write(&mut output, &message, &data)
                        .and_then(|()| wire::read_response(&mut input, &message));
                    let done = result.is_err() || matches!(result, Ok((Reply::Closed, _)));
                    if responses.send(result).is_err() || done {
                        break;
                    }
                    // Deliver a completed frame without waiting for another
                    // polling interval. Heartbeats still cover idle hosts.
                    if let Some(ui) = wake {
                        let _ = ui.upgrade_in_event_loop(|mut ui| ui.invoke_pulse());
                    }
                }
            })?;
        Ok(pipe)
    }
    fn terminate(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
    fn submit(&mut self, message: Request, data: Vec<u8>) -> io::Result<()> {
        self.transfer(message, data, None)
    }
    fn transfer(
        &mut self,
        message: Request,
        data: Vec<u8>,
        bundle: Option<PathBuf>,
    ) -> io::Result<()> {
        if self.started.is_some() {
            return Err(invalid("Pending game request"));
        }
        self.tx
            .try_send((message, data, bundle, self.wake.clone()))
            .map_err(|_| invalid("Game host disconnected"))?;
        self.started = Some(Instant::now());
        Ok(())
    }
    fn receive(&mut self, wait: bool) -> io::Result<Option<(Reply, Vec<u8>)>> {
        let start = self
            .started
            .ok_or_else(|| invalid("Unexpected game reply"))?;
        let result = if wait {
            self.rx
                .recv_timeout(TIMEOUT)
                .map_err(|e| invalid(format!("Game host did not respond: {e}")))?
        } else {
            match self.rx.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) if start.elapsed() < TIMEOUT => return Ok(None),
                Err(mpsc::TryRecvError::Empty) => return Err(invalid("Game host timed out")),
                Err(_) => return Err(invalid("Game host disconnected")),
            }
        };
        self.started = None;
        let (reply, body) =
            result.map_err(|e| io::Error::other(format!("Game host connection lost: {e}")))?;
        match reply {
            Reply::Error { message } => Err(io::Error::new(io::ErrorKind::InvalidInput, message)),
            _ => Ok(Some((reply, body))),
        }
    }
    fn call(&mut self, message: Request, bytes: Vec<u8>) -> Response {
        self.submit(message, bytes)?;
        self.receive(true)?.ok_or_else(|| invalid("Missing reply"))
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        self.terminate();
    }
}

pub struct Client {
    pipe: Pipe,
    pub session: Session,
    pub frames: Arc<Frames>,
    pub build: String,
    pub(super) handoff: bool,
}
impl Client {
    pub fn wake_on_reply(&mut self, ui: Wake) {
        self.pipe.wake = Some(ui);
    }

    pub fn connect(doc: &Document, exe: &Path, transport: Transport) -> io::Result<(Self, Reply)> {
        let exe = exe.canonicalize()?;
        if !exe.is_file() {
            return Err(invalid("Choose a trusted game host executable"));
        }
        let frames = Arc::new(Frames::allocate()?);
        let metal = transport != Transport::Png && xrack_game_editor::ipc::frames::SUPPORTED;
        let mut offer = Hello::new(&doc.game, env!("CARGO_PKG_VERSION"), metal);
        offer.capabilities.push(wire::HANDOFF.into());
        offer.requires.extend(doc.requires.iter().cloned());
        if transport == Transport::Metal {
            offer.requires.push(wire::METAL.into());
        }
        let mut pipe = Pipe::start(&exe, metal.then_some(frames.as_ref()))?;
        let (
            Reply::Ready {
                offer: host,
                selected,
            },
            body,
        ) = pipe.call(
            Request::Hello {
                offer: offer.clone(),
            },
            Vec::new(),
        )?
        else {
            return Err(invalid("Expected a protocol offer"));
        };
        if !body.is_empty() || selected != offer.negotiate(&host)? {
            return Err(invalid("Game selected an unnegotiated protocol"));
        }
        pipe.transfer(
            Request::Open { schema: doc.schema },
            doc.bytes.clone(),
            doc.workspace.clone(),
        )?;
        let (opened, body) = pipe
            .receive(true)?
            .ok_or_else(|| invalid("Missing initial world"))?;
        match &opened {
            Reply::Opened { view } if !view.can_export || selected.edit => {}
            _ => return Err(invalid("Game returned an incompatible level")),
        }
        if !body.is_empty() {
            return Err(invalid("Unexpected map response body"));
        }
        Ok((
            Self {
                pipe,
                session: selected,
                frames,
                handoff: host.capabilities.iter().any(|s| s == wire::HANDOFF),
                build: host.build,
            },
            opened,
        ))
    }
    pub(super) fn modules(&mut self) -> io::Result<wire::ModuleInfo> {
        if !self.handoff {
            return Err(invalid("Game host does not publish its module catalog"));
        }
        let (Reply::ModuleCatalog, bytes) = self.pipe.call(Request::DescribeModules, vec![])?
        else {
            return Err(invalid("Missing game module catalog"));
        };
        Ok(serde_json::from_slice(&bytes)?)
    }
    pub(super) fn handoff_to(
        &mut self,
        old: u64,
        tick: u64,
        next: &mut Client,
        world: u64,
    ) -> io::Result<Reply> {
        let previous = self.modules()?;
        let incoming = next.modules()?;
        if self.session != next.session || !incoming.compatible_with(&previous) {
            return Err(invalid(
                "Incompatible game module, component or resource schema",
            ));
        }
        let (Reply::Checkpoint { tick: at }, snapshot) =
            self.pipe.call(Request::Checkpoint { world: old }, vec![])?
        else {
            return Err(invalid("Game did not supply a checkpoint"));
        };
        if at != tick || snapshot.is_empty() {
            return Err(invalid("Checkpoint clock changed"));
        }
        let unchanged = previous == incoming;
        let expected = if unchanged {
            Some(xrack_game::save::SceneSave::decode(&snapshot)?.state_digest()?)
        } else {
            None
        };
        let (reply, data) = next
            .pipe
            .call(Request::ResumeCheckpoint { world }, snapshot)?;
        if !data.is_empty()
            || !matches!(&reply,Reply::Opened{view} if view.tick==tick&&view.can_export&&view.world!=world)
        {
            return Err(invalid("Candidate failed to restore the paused world"));
        }
        if let Some(expected) = expected
            && let Reply::Opened { view } = &reply
        {
            let (Reply::Checkpoint { tick: at }, saved) = next
                .pipe
                .call(Request::Checkpoint { world: view.world }, vec![])?
            else {
                return Err(invalid("Candidate did not confirm restored data"));
            };
            if at != tick
                || xrack_game::save::SceneSave::decode(&saved)?.state_digest()? != expected
            {
                return Err(invalid("The rebuilt game changed the restored state"));
            }
        }
        Ok(reply)
    }
    pub fn transfer(
        &mut self,
        request: Request,
        bytes: Vec<u8>,
        project: Option<&Path>,
    ) -> io::Result<()> {
        self.pipe
            .transfer(request, bytes, project.map(Path::to_owned))
    }
    #[cfg(test)]
    pub fn restore(&mut self, request: Request, bytes: Vec<u8>) -> io::Result<()> {
        self.pipe.submit(request, bytes)
    }
    pub fn submit(&mut self, request: Request) -> io::Result<()> {
        self.pipe.submit(request, Vec::new())
    }
    pub fn poll(&mut self, wait: bool) -> io::Result<Option<(Reply, Vec<u8>)>> {
        self.pipe.receive(wait)
    }
    pub fn exited(&mut self) -> bool {
        matches!(self.pipe.child.try_wait(), Ok(Some(_)))
    }
    pub fn close(&mut self) -> io::Result<()> {
        let (Reply::Closed, body) = self.pipe.call(Request::Close, vec![])? else {
            return Err(invalid("Invalid close response"));
        };
        if !body.is_empty() {
            return Err(invalid("Unexpected close response body"));
        }
        Ok(())
    }
}
#[cfg(test)]
impl Client {
    pub(super) fn pid(&self) -> u32 {
        self.pipe.child.id()
    }
    pub(super) fn terminate_for_test(&mut self) {
        self.pipe.terminate();
    }
}
