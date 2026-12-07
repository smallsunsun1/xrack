use super::{
    ABS, Axis, BUTTONS, Decoder, EVENT_BYTES, KEY, PadState, TRACKED_AXES, accepts_device,
    decode_event,
};
use std::{
    collections::BTreeMap,
    ffi::{c_int, c_ulong},
    fs::{File, Metadata, OpenOptions},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use xrack_runtime::GamepadEvent;

const ACTIVE_INTERVAL: Duration = Duration::from_millis(8);
const DISCOVERY_INTERVAL: Duration = Duration::from_millis(250);
const NONBLOCK: i32 = 0x800;

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

// Linux's asm-generic ioctl layout on the supported x86_64 and AArch64 targets.
const fn read_request<T>(number: u8) -> c_ulong {
    (2 << 30) | ((size_of::<T>() as c_ulong) << 16) | ((b'E' as c_ulong) << 8) | number as c_ulong
}

fn query<T: Default>(file: &File, number: u8) -> io::Result<T> {
    let mut result = T::default();
    // Every request below uses the matching fixed-size UAPI output buffer.
    let status = unsafe { ioctl(file.as_raw_fd(), read_request::<T>(number), &raw mut result) };
    if status < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

#[repr(C)]
#[derive(Default)]
struct AbsInfo {
    value: i32,
    min: i32,
    max: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(transparent)]
struct KeyBits([u8; 96]);

impl Default for KeyBits {
    fn default() -> Self {
        Self([0; 96])
    }
}

fn bit(bytes: &[u8], code: usize) -> bool {
    bytes
        .get(code / 8)
        .is_some_and(|byte| byte & (1 << (code % 8)) != 0)
}

fn read_state(file: &File, supported_axes: &[u8; 8]) -> io::Result<PadState> {
    let keys: KeyBits = query(file, 0x18)?; // EVIOCGKEY
    let mut state = PadState::default();
    for code in BUTTONS {
        state.button(code, bit(&keys.0, usize::from(code)));
    }
    for code in TRACKED_AXES {
        if bit(supported_axes, code) {
            let current: AbsInfo = query(file, 0x40 + code as u8)?; // EVIOCGABS
            state.axes[code] = Axis::new(current.min, current.max, current.value);
        }
    }
    Ok(state)
}

fn identity(metadata: &Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

struct Device {
    file: File,
    identity: (u64, u64),
    axes: [u8; 8],
    decoder: Decoder,
}

impl Device {
    fn open(path: &Path, id: i64) -> io::Result<Option<Self>> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(NONBLOCK)
            .open(path)?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_char_device() {
            return Ok(None);
        }
        let keys: KeyBits = query(&file, 0x20 + KEY as u8)?; // EVIOCGBIT(EV_KEY)
        let axes: [u8; 8] = query(&file, 0x20 + ABS as u8)?; // EVIOCGBIT(EV_ABS)
        if !accepts_device(
            |code| bit(&keys.0, usize::from(code)),
            |code| bit(&axes, code),
        ) {
            return Ok(None);
        }
        let state = read_state(&file, &axes)?;
        Ok(Some(Self {
            file,
            identity: identity(&metadata),
            axes,
            decoder: Decoder::new(id, state),
        }))
    }

    fn drain(&mut self, changes: &mut Vec<GamepadEvent>) -> io::Result<()> {
        let mut bytes = [0; 64 * EVENT_BYTES];
        // Bound the work per event-loop turn even if a device fills its queue again.
        for _ in 0..16 {
            let length = match self.file.read(&mut bytes) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(length) if length % EVENT_BYTES == 0 => length,
                Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if self.decoder.needs_resync() {
                        let snapshot = read_state(&self.file, &self.axes)?;
                        changes.extend(self.decoder.resync(snapshot));
                    }
                    return Ok(());
                }
                Err(error) => return Err(error),
            };
            for event in bytes[..length]
                .chunks_exact(EVENT_BYTES)
                .filter_map(decode_event)
            {
                changes.extend(self.decoder.apply(event));
            }
        }
        Ok(())
    }

    fn disconnect(&self) -> GamepadEvent {
        GamepadEvent::disconnected(self.decoder.current.device)
    }
}

pub(crate) struct Monitor {
    devices: BTreeMap<PathBuf, Device>,
    ignored: BTreeMap<PathBuf, (u64, u64)>,
    next_scan: Instant,
    next_sample: Instant,
    next_id: i64,
}

impl Monitor {
    pub(crate) fn new() -> Option<Self> {
        if !cfg!(all(
            target_endian = "little",
            any(target_arch = "aarch64", target_arch = "x86_64")
        )) {
            return None;
        }
        let now = Instant::now();
        Some(Self {
            devices: BTreeMap::new(),
            ignored: BTreeMap::new(),
            next_scan: now,
            next_sample: now,
            next_id: 0,
        })
    }

    fn discover(&mut self, changes: &mut Vec<GamepadEvent>) {
        let nodes: BTreeMap<_, _> = std::fs::read_dir("/dev/input")
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name();
                let number = name.to_str()?.strip_prefix("event")?;
                if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                let metadata = entry.metadata().ok()?;
                metadata
                    .file_type()
                    .is_char_device()
                    .then(|| (entry.path(), identity(&metadata)))
            })
            .collect();
        self.devices.retain(|path, device| {
            let retain = nodes.get(path) == Some(&device.identity);
            if !retain {
                changes.push(device.disconnect());
            }
            retain
        });
        self.ignored
            .retain(|path, previous| nodes.get(path) == Some(previous));
        for (path, node) in nodes {
            if self.devices.contains_key(&path) || self.ignored.contains_key(&path) {
                continue;
            }
            let Some(id) = self.next_id.checked_add(1) else {
                break;
            };
            match Device::open(&path, id) {
                Ok(Some(device)) => {
                    self.next_id = id;
                    changes.push(device.decoder.current);
                    self.devices.insert(path, device);
                }
                Ok(None) => {
                    self.ignored.insert(path, node);
                }
                Err(_) => {} // A device can become readable after session ACLs are installed.
            }
        }
    }

    pub(crate) fn poll(
        &mut self,
        now: Instant,
    ) -> (impl Iterator<Item = GamepadEvent> + use<>, Instant) {
        let mut changes = Vec::new();
        if now >= self.next_scan {
            self.discover(&mut changes);
            self.next_scan = now + DISCOVERY_INTERVAL;
        }
        if !self.devices.is_empty() && now >= self.next_sample {
            self.devices.retain(|_, device| {
                if device.drain(&mut changes).is_ok() {
                    true
                } else {
                    changes.push(device.disconnect());
                    false
                }
            });
            self.next_sample = now + ACTIVE_INTERVAL;
        }
        let next = if self.devices.is_empty() {
            self.next_scan
        } else {
            self.next_scan.min(self.next_sample)
        };
        (changes.into_iter(), next)
    }

    pub(crate) fn stop(self) -> impl Iterator<Item = GamepadEvent> {
        self.devices.into_values().map(|device| device.disconnect())
    }
}

#[cfg(all(test, any(target_arch = "aarch64", target_arch = "x86_64")))]
mod tests {
    use super::*;

    const _: () = {
        assert!(read_request::<KeyBits>(0x18) == 0x8060_4518);
        assert!(read_request::<[u8; 8]>(0x23) == 0x8008_4523);
        assert!(read_request::<AbsInfo>(0x40) == 0x8018_4540);
        assert!(EVENT_BYTES == 24);
    };
}
