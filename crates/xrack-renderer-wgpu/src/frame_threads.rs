//! Optional Windows CPU set selection, scoped to the thread doing the work.
//! Driver, asset-loading and audio threads retain the host's policy.
use libloading::os::windows::Library;
use std::{ffi::c_void, marker::PhantomData, ptr, rc::Rc};

type Handle = *mut c_void;
type Current = unsafe extern "system" fn() -> Handle;
type Topology = unsafe extern "system" fn(*mut c_void, u32, *mut u32, Handle, u32) -> i32;
type Affinity = unsafe extern "system" fn(Handle, *mut usize, *mut usize) -> i32;
type GetSets = unsafe extern "system" fn(Handle, *mut u32, u32, *mut u32) -> i32;
type Select = unsafe extern "system" fn(Handle, *const u32, u32) -> i32;

// SYSTEM_CPU_SET_INFORMATION consists of size-prefixed records. Only
// consume the public CPU-set prefix. Ignore unknown record types.
fn performance_sets(mut bytes: &[u8], allowed: usize) -> Option<Vec<u32>> {
    let mut best = 0;
    let mut lowest = u8::MAX;
    let mut ids = Vec::new();
    while !bytes.is_empty() {
        let size = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        if size < 8 || size > bytes.len() {
            return None;
        }
        let (record, tail) = bytes.split_at(size);
        bytes = tail;
        if record[4..8] != [0; 4] {
            continue;
        }
        let prefix = record.get(..20)?;
        if prefix[12..14] != [0; 2] {
            // The process affinity mask describes one processor group.
            return None;
        }
        let logical = prefix[14];
        let class = prefix[18];
        let flags = prefix[19];
        if allowed & 1usize.checked_shl(u32::from(logical))? == 0
            || flags & 8 != 0
            || flags & 6 == 2
        {
            continue;
        }
        lowest = lowest.min(class);
        if class > best {
            best = class;
            ids.clear();
        }
        if class == best {
            ids.push(u32::from_le_bytes(prefix[8..12].try_into().ok()?));
        }
    }
    (lowest < best && !ids.is_empty()).then_some(ids)
}

struct Selection {
    _module: Library,
    selected: GetSets,
    select: Select,
    thread: Handle,
    ids: Vec<u32>,
    _local: PhantomData<Rc<()>>,
}

impl Selection {
    fn enter(role: &str) -> Option<Self> {
        if std::env::var("XRACK_WINDOWS_FRAME_THREADS").as_deref() != Ok("performance") {
            return None;
        }
        let api = Library::open_already_loaded("kernel32.dll").ok()?;
        // SAFETY: These signatures follow processthreadsapi.h. All pointers
        // refer to local buffers of the indicated sizes. Keep kernel32 loaded
        // and the pseudo-handle confined to its originating thread.
        unsafe {
            let thread = api.get::<Current>(b"GetCurrentThread").ok()?();
            let process = api.get::<Current>(b"GetCurrentProcess").ok()?();
            let topology = *api.get::<Topology>(b"GetSystemCpuSetInformation").ok()?;
            let affinity = *api.get::<Affinity>(b"GetProcessAffinityMask").ok()?;
            let selected = *api.get::<GetSets>(b"GetThreadSelectedCpuSets").ok()?;
            let defaults = *api.get::<GetSets>(b"GetProcessDefaultCpuSets").ok()?;
            let select = *api.get::<Select>(b"SetThreadSelectedCpuSets").ok()?;
            // Leave explicit host assignments alone.
            for (get, handle) in [(defaults, process), (selected, thread)] {
                let mut count = 0;
                let mut first = 0;
                if get(handle, &mut first, 1, &mut count) == 0 || count != 0 {
                    return None;
                }
            }
            let (mut allowed, mut system) = (0, 0);
            if affinity(process, &mut allowed, &mut system) == 0 {
                return None;
            }
            let mut len = 0;
            topology(ptr::null_mut(), 0, &mut len, process, 0);
            if len == 0 || len > 1024 * 1024 {
                return None;
            }
            let mut words = vec![0u64; (len as usize).div_ceil(8)];
            if topology(words.as_mut_ptr().cast(), len, &mut len, process, 0) == 0 {
                return None;
            }
            let bytes = std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 8);
            let mut ids = performance_sets(bytes.get(..len as usize)?, allowed)?;
            ids.sort_unstable();
            if select(thread, ids.as_ptr(), ids.len() as u32) == 0 {
                return None;
            }
            if std::env::var_os("XRACK_GPU_CAPABILITIES").is_some() {
                eprintln!(
                    "XRack frame thread {role}: {} performance CPU sets",
                    ids.len()
                );
            }
            Some(Self {
                _module: api,
                selected,
                select,
                thread,
                ids,
                _local: PhantomData,
            })
        }
    }
}

impl Drop for Selection {
    fn drop(&mut self) {
        // SAFETY: Selection is !Send and owns the library. Avoid undoing
        // a policy change made by the host after window creation.
        unsafe {
            let mut current = vec![0u32; self.ids.len()];
            let mut count = 0;
            if (self.selected)(
                self.thread,
                current.as_mut_ptr(),
                current.len() as u32,
                &mut count,
            ) != 0
                && count as usize == current.len()
            {
                current.sort_unstable();
                if current == self.ids {
                    (self.select)(self.thread, ptr::null(), 0);
                }
            }
        }
    }
}

#[must_use]
pub struct WindowScope {
    _selection: Option<Selection>,
}

/// Preserves the host's original scheduling policy when the event loop exits.
pub fn window_scope() -> WindowScope {
    WindowScope {
        _selection: Selection::enter("window"),
    }
}

pub(crate) fn on_render_worker() {
    thread_local! {static SCOPE:Option<Selection>=Selection::enter("render");}
    SCOPE.with(|_| {});
}

#[test]
fn honors_cpu_set_ids_reservations_and_existing_limits() {
    fn core(id: u32, logical: u8, class: u8, flags: u8) -> [u8; 32] {
        let mut r = [0; 32];
        r[0] = 32;
        r[8..12].copy_from_slice(&id.to_le_bytes());
        r[14] = logical;
        r[18] = class;
        r[19] = flags;
        r
    }
    let mut input = [
        core(92, 0, 0, 0),
        core(19, 1, 1, 0),
        core(120, 2, 1, 2),
        core(18, 3, 1, 6),
    ]
    .concat();
    assert_eq!(performance_sets(&input, 15), Some(vec![19, 18]));
    assert_eq!(performance_sets(&input, 3), Some(vec![19]));
    assert_eq!(performance_sets(&input, 14), None);
    assert_eq!(performance_sets(&input[..31], 15), None);
    input[12] = 1;
    assert_eq!(performance_sets(&input, 15), None);
    input[0] = 0;
    assert_eq!(performance_sets(&input, 15), None);
}
