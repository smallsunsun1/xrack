//! Local editor / player protocol. Neither Rust object layouts nor platform
//! handles travel in the JSON header. Every packet has one bounded binary body.
pub mod author;
mod host;
pub use host::{Host, ModuleInfo, Reader, Writer, child_io, serve, serve_viewport};
pub const PROJECT: &str = "cargo-scenes-v1";
pub const HANDOFF: &str = "checkpoint-handoff-v1";
pub mod objects;
pub mod plugin_api;
pub mod reflect;
pub mod scene;
#[cfg(test)]
mod tests_host;
use objects::{Edit, Inspector, Target, Value, View};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
pub const SLOTS: usize = 3;
pub const FRAME_BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
pub const MAX_FRAME_BYTES: usize = FRAME_BYTES * 9;
pub const NATIVE_FRAMES: &str = "native-frame-size";

/// Output density in 16 by 9 pixel cells. Input coordinates and the
/// simulation remain in the 1280 by 720 logical space at every density.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct FrameSize(u16);
impl Default for FrameSize {
    fn default() -> Self {
        Self(80)
    }
}
impl TryFrom<u16> for FrameSize {
    type Error = io::Error;
    fn try_from(n: u16) -> io::Result<Self> {
        if (80..=240).contains(&n) {
            Ok(Self(n))
        } else {
            Err(invalid("Invalid viewport raster size"))
        }
    }
}
impl From<FrameSize> for u16 {
    fn from(size: FrameSize) -> Self {
        size.0
    }
}
impl FrameSize {
    pub fn for_scale(scale: f64) -> Self {
        if !scale.is_finite() {
            return Self::default();
        }
        Self(((scale.clamp(1., 3.) * 80.) - 1e-7).ceil() as u16)
    }
    pub fn dimensions(self) -> [u32; 2] {
        [u32::from(self.0) * 16, u32::from(self.0) * 9]
    }
    pub fn scale(self) -> f32 {
        f32::from(self.0) / 80.
    }
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    fn payload(self) -> usize {
        let [w, h] = self.dimensions();
        (w * h * 4) as usize + 64 * 1024
    }
}

pub const MAX_SCENE: usize = 2 * 1024 * 1024;
pub const MAX_EVENTS: usize = 96;
pub const MAX_STEPS: u32 = 120;
const HEADER: usize = 32 * 1024;
const PAYLOAD: usize = FRAME_BYTES + 64 * 1024;

pub mod net;
pub mod staging;
pub const VULKAN: &str = "vulkan-external-rgba8-v1";
pub const STAGED: &str = "staged-rgba8-v1";
pub const PNG: &str = "png";
pub const METAL: &str = "metal-shared-rgba8";
pub const INPUT: &str = "input";
pub const OBJECTS: &str = "objects";
pub const EDIT: &str = "object-edit";
pub const SCENE: &str = "scene";
pub const WORKBENCH: &str = "worldmap-workbench";
pub const PAIR: &str = "lockstep-pair";
pub const PRESENT: &str = "interpolated-frames";
pub const TICK_MICROS: u32 = 50_000;
/// Fraction of the current fixed step. Never advances the simulated clock.
pub fn frame_phase(session: Session, micros: u16) -> io::Result<f64> {
    if !session.metal || !session.present || u32::from(micros) >= TICK_MICROS {
        return Err(invalid("Invalid or unsupported presentation phase"));
    }
    Ok(f64::from(micros) / f64::from(TICK_MICROS))
}
pub const SIMULATION: &str = "authored-simulation";
pub const LIVE: &str = "live-simulation";
pub const VERSION: u16 = 2;
pub const SIM: &str = "simulation";

pub fn invalid(s: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s.into())
}

pub fn write<T: Serialize>(w: &mut impl Write, msg: &T, body: &[u8]) -> io::Result<()> {
    write_bounded(w, msg, body, PAYLOAD)
}

pub fn write_response(
    w: &mut impl Write,
    reply: &Reply,
    body: &[u8],
    raster: FrameSize,
) -> io::Result<()> {
    let limit = if matches!(reply, Reply::Rendered { .. } | Reply::PeerFrame { .. }) {
        raster.payload()
    } else {
        PAYLOAD
    };
    write_bounded(w, reply, body, limit)
}
fn write_bounded<T: Serialize>(
    w: &mut impl Write,
    msg: &T,
    body: &[u8],
    limit: usize,
) -> io::Result<()> {
    let header = serde_json::to_vec(msg)?;
    if header.len() > HEADER || body.len() > limit {
        return Err(invalid("Packet exceeds protocol limits"));
    }
    w.write_all(&(header.len() as u32).to_le_bytes())?;
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(&header)?;
    w.write_all(body)?;
    w.flush()
}

pub fn read<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<(T, Vec<u8>)> {
    read_bounded(r, |_| PAYLOAD)
}
/// Large binary bodies are permitted only for requested frame responses.
pub fn read_response(r: &mut impl Read, request: &Request) -> io::Result<(Reply, Vec<u8>)> {
    read_bounded(r, |reply| match (request, reply) {
        (Request::Step { raster, .. }, Reply::Rendered { .. })
        | (Request::PeerStep { raster, .. }, Reply::PeerFrame { .. }) => raster.payload(),
        _ => PAYLOAD,
    })
}
fn read_bounded<T: DeserializeOwned>(
    r: &mut impl Read,
    limit: impl FnOnce(&T) -> usize,
) -> io::Result<(T, Vec<u8>)> {
    let mut word = [0; 4];
    r.read_exact(&mut word)?;
    let size = u32::from_le_bytes(word) as usize;
    r.read_exact(&mut word)?;
    let payload = u32::from_le_bytes(word) as usize;
    if !(1..=HEADER).contains(&size) || payload > MAX_FRAME_BYTES + 64 * 1024 {
        return Err(invalid("Bad packet size"));
    }
    let mut header = vec![0; size];
    r.read_exact(&mut header)?;
    let message = serde_json::from_slice(&header)?;
    if payload > limit(&message) {
        return Err(invalid("Unexpected packet size"));
    }
    let mut bytes = vec![0; payload];
    r.read_exact(&mut bytes)?;
    Ok((message, bytes))
}

/// Engine builds may differ, but the protocol and selected game must match.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub game: String,
    pub build: String,
    pub version: u16,
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
}
impl Hello {
    pub fn new(game: &str, build: &str, metal: bool) -> Self {
        let mut capabilities = vec![
            SIM.into(),
            NATIVE_FRAMES.into(),
            PNG.into(),
            INPUT.into(),
            OBJECTS.into(),
            EDIT.into(),
            SCENE.into(),
            WORKBENCH.into(),
            PAIR.into(),
            SIMULATION.into(),
            LIVE.into(),
        ];
        if metal {
            capabilities.push(METAL.into());
            capabilities.push(PRESENT.into());
        }
        Self {
            game: game.into(),
            build: build.into(),
            version: VERSION,
            capabilities,
            requires: vec![SIM.into()],
        }
    }
    pub fn negotiate(&self, peer: &Self) -> io::Result<Session> {
        if self.game.is_empty() || self.game != peer.game {
            return Err(invalid(format!(
                "Project requires '{}', host provides '{}'",
                self.game, peer.game
            )));
        }
        if self.version != VERSION || peer.version != VERSION {
            return Err(invalid(format!(
                "IPC {VERSION} required, received versions {} and {}",
                self.version, peer.version
            )));
        }
        let supports = |name: &str| {
            self.capabilities.iter().any(|c| c == name)
                && peer.capabilities.iter().any(|c| c == name)
        };
        let input = supports(INPUT);
        let edit = supports(EDIT);
        let workbench = edit && supports(WORKBENCH);
        let pair = input && supports(PAIR);
        for name in self
            .requires
            .iter()
            .chain(&peer.requires)
            .map(String::as_str)
            .chain([SIM, OBJECTS, SCENE, SIMULATION, LIVE])
        {
            let available = match name {
                WORKBENCH => workbench,
                PAIR => pair,
                PRESENT => supports(METAL) && supports(PRESENT),
                NATIVE_FRAMES => supports(NATIVE_FRAMES),
                SIM | OBJECTS | SCENE | SIMULATION | LIVE | METAL | PNG | INPUT | EDIT
                | PROJECT | HANDOFF | STAGED | VULKAN => supports(name),
                _ => false,
            };
            if !available {
                return Err(invalid(format!("Unsupported required capability: {name}")));
            }
        }
        if !supports(METAL) && !supports(VULKAN) && !supports(STAGED) && !supports(PNG) {
            return Err(invalid("No common frame transport"));
        }
        Ok(Session {
            metal: supports(METAL),
            vulkan: !supports(METAL) && supports(VULKAN),
            staged: !supports(METAL) && !supports(VULKAN) && supports(STAGED),
            native_frames: supports(NATIVE_FRAMES),
            present: supports(METAL) && supports(PRESENT),
            input,
            edit,
            workbench,
            pair,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub metal: bool,
    #[serde(default)]
    pub staged: bool,
    #[serde(default)]
    pub vulkan: bool,
    #[serde(default)]
    pub native_frames: bool,
    #[serde(default)]
    pub present: bool,
    pub input: bool,
    pub edit: bool,
    pub workbench: bool,
    pub pair: bool,
}
impl Session {
    pub fn shared(&self) -> bool {
        self.metal || self.staged || self.vulkan
    }
    pub fn transport(&self) -> &'static str {
        if self.metal {
            METAL
        } else if self.vulkan {
            VULKAN
        } else if self.staged {
            STAGED
        } else {
            PNG
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    Key {
        key: String,
        down: bool,
        shift: bool,
        control: bool,
    },
    Pointer {
        phase: u8,
        x: u16,
        y: u16,
    },
    Wheel {
        x: u16,
        y: u16,
        amount: i32,
    },
    Order {
        x: u16,
        y: u16,
        queued: bool,
    },
}
impl Input {
    pub fn valid(&self) -> bool {
        let inside = |x: u16, y: u16| u32::from(x) < WIDTH && u32::from(y) < HEIGHT;
        match self {
            Self::Key { key, .. } => !key.is_empty() && key.len() <= 48,
            Self::Pointer { phase, x, y } => *phase <= 3 && inside(*x, *y),
            Self::Wheel { x, y, amount } => inside(*x, *y) && amount.unsigned_abs() <= 4096,
            Self::Order { x, y, .. } => inside(*x, *y),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Hello {
        offer: Hello,
    },
    OpenLevel {
        schema: u32,
        level: String,
    },
    Open {
        schema: u32,
    },
    Step {
        #[serde(default, skip_serializing_if = "FrameSize::is_default")]
        raster: FrameSize,
        seq: u64,
        slot: usize,
        steps: u32,
        events: Vec<Input>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase_micros: Option<u16>,
    },
    Present {
        #[serde(default, skip_serializing_if = "FrameSize::is_default")]
        raster: FrameSize,
        seq: u64,
        slot: usize,
        tick: u64,
        phase_micros: u16,
    },
    Inspect {
        target: Target,
        offset: u32,
    },
    PrepareAssets,
    AssetPart {
        index: u32,
        offset: u64,
        size: u64,
    },
    Trial {
        world: u64,
    },
    Reconfigure {
        world: u64,
        revision: u64,
        reuse: bool,
        scene_len: u32,
    },
    Control {
        world: u64,
        revision: u64,
        action: objects::Control,
    },
    EndTrial {
        world: u64,
    },
    Checkout {
        world: u64,
        copy: bool,
    },
    Publish {
        world: u64,
    },
    Listen {
        world: u64,
    },
    Accept,
    Join {
        world: u64,
        port: u16,
    },
    PeerStep {
        #[serde(default, skip_serializing_if = "FrameSize::is_default")]
        raster: FrameSize,
        seq: u64,
        slot: usize,
        steps: u32,
        events: Vec<Input>,
    },
    Outliner {
        world: u64,
    },
    Gesture {
        world: u64,
        ids: Vec<u32>,
        tool: scene::Tool,
        from: [u16; 2],
        to: [u16; 2],
        extend: bool,
    },
    Center {
        world: u64,
        id: u32,
    },
    Author {
        world: u64,
        ids: Vec<u32>,
        action: scene::Action,
    },
    Restore {
        world: u64,
        point: u64,
    },
    Relink {
        world: u64,
        catalog: u64,
        ids: Vec<u64>,
        parent: Option<u64>,
    },
    Travel {
        world: u64,
        revision: u64,
        redo: bool,
    },
    InspectMany {
        #[serde(with = "scene::selection")]
        targets: Vec<Target>,
        offset: u32,
    },
    PatchMany {
        #[serde(with = "scene::selection")]
        targets: Vec<Target>,
        revision: u64,
        edits: Vec<Edit>,
    },
    Unsubscribe,
    Patch {
        target: Target,
        revision: u64,
        edits: Vec<Edit>,
    },
    Invoke {
        target: Target,
        revision: u64,
        method: String,
        args: Vec<Value>,
    },
    Restart,
    Portable,
    JoinLab {
        port: u16,
        seat: u8,
    },
    SendLab {
        tick: u64,
        events: Vec<Input>,
    },
    ReceiveLab {
        tick: u64,
    },
    Scrub {
        world: u64,
        tick: u32,
    },
    DescribeModules,
    Checkpoint {
        world: u64,
    },
    ResumeCheckpoint {
        world: u64,
    },
    Export,
    Close,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Reply {
    LabPort {
        port: u16,
    },
    LabInput {
        tick: u64,
        available: bool,
    },
    Ready {
        offer: Hello,
        selected: Session,
    },
    Opened {
        view: View,
    },
    Inspector {
        inspector: Inspector,
    },
    Updated {
        inspector: Inspector,
        result: Option<Value>,
    },
    Picked {
        world: u64,
        id: Option<u32>,
    },
    Centered {
        world: u64,
    },
    Stored,
    TrialStarted {
        view: View,
    },
    Controlled {
        view: View,
        captured: Option<objects::Captured>,
    },
    TrialReloaded {
        view: View,
    },
    TrialEnded {
        view: View,
    },
    Workspace {
        world: u64,
        mirrored: bool,
    },
    Published {
        view: View,
    },
    Listening {
        port: u16,
    },
    Joined {
        east: bool,
        tick: u64,
        digest: u64,
    },
    PeerFrame {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        simulation: Option<(u64, u64)>,
        seq: u64,
        slot: usize,
        tick: u64,
        digest: u64,
        selected: String,
        visible: u32,
        #[serde(default)]
        metrics: Vec<(String, String)>,
        #[serde(default)]
        update_us: u64,
        #[serde(default)]
        render_us: u64,
    },
    Unchanged,
    Tree {
        world: u64,
    },
    Authored {
        view: View,
        ids: Vec<u32>,
    },
    Restored {
        view: View,
        point: u64,
    },
    Traveled {
        view: View,
    },
    Unsubscribed,
    Presented {
        seq: u64,
        slot: usize,
        tick: u64,
    },
    Rendered {
        seq: u64,
        slot: usize,
        view: View,
    },
    ModuleCatalog,
    Checkpoint {
        tick: u64,
    },
    Document,
    Error {
        message: String,
    },
    Closed,
}

impl Request {
    pub fn raster(&self) -> FrameSize {
        match self {
            Self::Step { raster, .. }
            | Self::PeerStep { raster, .. }
            | Self::Present { raster, .. } => *raster,
            _ => FrameSize::default(),
        }
    }
}

pub fn validate_step(
    session: Session,
    steps: u32,
    slot: usize,
    events: &[Input],
) -> io::Result<()> {
    if steps > MAX_STEPS
        || slot >= SLOTS
        || events.len() > MAX_EVENTS
        || !session.input && !events.is_empty()
        || !events.iter().all(Input::valid)
    {
        return Err(invalid("Invalid step or input batch"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_protocol_and_required_features_are_checked_before_open() {
        let a = Hello::new("ironwood", "editor", true);
        let mut b = Hello::new("ironwood", "player", false);
        assert!(!a.negotiate(&b).unwrap().metal);
        for v in [0, VERSION - 1, VERSION + 1] {
            b.version = v;
            assert!(a.negotiate(&b).is_err());
        }
        b.version = VERSION;
        b.game = "another".into();
        assert!(a.negotiate(&b).is_err());
        for cap in [OBJECTS, SCENE, SIMULATION, LIVE, PNG] {
            let mut missing = Hello::new("ironwood", "player", false);
            missing.capabilities.retain(|c| c != cap);
            assert!(a.negotiate(&missing).is_err(), "{cap}");
        }
        for packet in [
            r#"{"op":"set","name":"cost","value":1}"#,
            r#"{"op":"list","world":1,"offset":0}"#,
            r#"{"op":"reload_trial","world":1}"#,
        ] {
            assert!(serde_json::from_str::<Request>(packet).is_err());
        }
    }

    #[test]
    fn presentation_needs_both_peers_shared_frames_and_a_bounded_phase() {
        let client = Hello::new("sample", "editor", true);
        let mut host = Hello::new("sample", "player", true);
        let session = client.negotiate(&host).unwrap();
        assert_eq!(frame_phase(session, 25000).unwrap(), 0.5);
        assert!(frame_phase(session, 50000).is_err());
        host.capabilities.retain(|s| s != PRESENT);
        assert!(!client.negotiate(&host).unwrap().present);
        let portable = client
            .negotiate(&Hello::new("sample", "other", false))
            .unwrap();
        assert!(frame_phase(portable, 1).is_err());
    }
    #[test]
    fn raster_density_is_bounded_without_rescaling_input() {
        assert_eq!(FrameSize::for_scale(f64::NAN).dimensions(), [1280, 720]);
        assert_eq!(FrameSize::for_scale(0.45).dimensions(), [1280, 720]);
        assert_eq!(FrameSize::for_scale(1.4125).dimensions(), [1808, 1017]);
        assert_eq!(FrameSize::for_scale(2.).dimensions(), [2560, 1440]);
        assert_eq!(FrameSize::for_scale(100.).dimensions(), [3840, 2160]);
        for n in [0, 79, 241, 65535] {
            assert!(serde_json::from_str::<FrameSize>(&n.to_string()).is_err());
        }
        let mut old = Hello::new("demo", "a", true);
        let new = old.clone();
        old.capabilities.retain(|f| f != NATIVE_FRAMES);
        assert!(!new.negotiate(&old).unwrap().native_frames);
        let session = new.negotiate(&new).unwrap();
        assert!(session.native_frames);
        assert!(
            validate_step(
                session,
                1,
                0,
                &[Input::Pointer {
                    phase: 0,
                    x: 1280,
                    y: 720
                }]
            )
            .is_err()
        );
        let mut oversized = Vec::new();
        let header = br#"{"op":"closed"}"#;
        oversized.extend_from_slice(&(header.len() as u32).to_le_bytes());
        oversized.extend_from_slice(&((PAYLOAD + 1) as u32).to_le_bytes());
        oversized.extend_from_slice(header);
        assert_eq!(
            read::<Reply>(&mut oversized.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    #[test]
    fn optional_permissions_do_not_change_the_protocol() {
        let mut a = Hello::new("ironwood", "editor", true);
        let mut b = Hello::new("ironwood", "host", true);
        assert!(a.negotiate(&b).unwrap().metal);
        b.capabilities.retain(|c| c != EDIT && c != INPUT);
        let s = a.negotiate(&b).unwrap();
        assert!(!s.edit && !s.workbench && !s.input && !s.pair);
        for name in [WORKBENCH, PAIR, "unknown"] {
            a.requires = vec![name.into()];
            assert!(a.negotiate(&b).is_err());
        }
    }
    #[test]
    fn one_full_selection_fits_in_the_control_header() {
        let mut targets: Vec<_> = (0..scene::MAX_SELECTION)
            .map(|index| Target {
                world: u64::MAX,
                object: u64::MAX - index as u64,
                component: "R".repeat(objects::MAX_PATH),
                version: u32::MAX,
            })
            .collect();
        let mut packet = Vec::new();
        write(
            &mut packet,
            &Request::InspectMany {
                targets: targets.clone(),
                offset: 0,
            },
            &[],
        )
        .unwrap();
        assert!(packet.len() < 8 * 1024);
        let (
            Request::InspectMany {
                targets: restored, ..
            },
            _,
        ) = read::<Request>(&mut &packet[..]).unwrap()
        else {
            panic!()
        };
        assert_eq!(restored, targets);
        targets[1].version = 1;
        assert!(
            write(
                &mut Vec::new(),
                &Request::InspectMany { targets, offset: 0 },
                &[]
            )
            .is_err()
        );
    }
    #[test]
    fn future_json_fields_are_optional_but_unknown_commands_fail() {
        let raw = br#"{"op":"step","seq":1,"slot":0,"steps":1,"events":[],"future":true}"#;
        assert!(matches!(
            serde_json::from_slice::<Request>(raw).unwrap(),
            Request::Step { seq: 1, .. }
        ));
        assert!(serde_json::from_str::<Request>(r#"{"op":"run_binary"}"#).is_err());
    }
    #[test]
    fn frames_reject_overflow_truncation_and_untrusted_coordinates() {
        let mut bytes = vec![];
        write(&mut bytes, &Request::Restart, b"map").unwrap();
        for n in 0..bytes.len() {
            assert!(read::<Request>(&mut &bytes[..n]).is_err());
        }
        assert_eq!(read::<Request>(&mut bytes.as_slice()).unwrap().1, b"map");
        assert!(read::<Request>(&mut [255u8; 8].as_slice()).is_err());
        let peer = Hello::new("ironwood", "1", true);
        let s = peer.negotiate(&peer).unwrap();
        assert!(validate_step(s, 1, 3, &[]).is_err());
        assert!(validate_step(s, 121, 0, &[]).is_err());
        assert!(
            validate_step(
                s,
                1,
                1,
                &[Input::Pointer {
                    phase: 1,
                    x: 1280,
                    y: 0
                }]
            )
            .is_err()
        );
    }
}
