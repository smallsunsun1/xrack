//! Portable profiles contain only allowlisted engine programs, never WGSL,
//! handles, or driver blobs. Vulkan binaries use a separate, trusted store.
use super::{GameProgram, Priority, Scheduler, Work};
use std::{
    hash::{Hash, Hasher},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
const VERSION: u32 = 1;
const MAX_PROFILE: u64 = 2048;
const MAX_DRIVER: u64 = 64 * 1024 * 1024;
const GROUPS: &[GameProgram] = &[
    GameProgram::Mesh,
    GameProgram::SunShadowPcf16,
    GameProgram::AmbientOcclusion,
    GameProgram::Display,
    GameProgram::Bloom,
    GameProgram::DepthOfField,
    GameProgram::Grid,
    GameProgram::InstanceCompaction,
    GameProgram::Crowd,
    GameProgram::Particles,
];

fn open_regular_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: never follow a link to imported bytes.
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}
fn read(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = open_regular_file(path)?;
    let len = file.metadata()?.len();
    if len > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}
fn replace(path: &Path, parts: &[&[u8]]) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    for part in parts {
        temporary.write_all(part)?;
    }
    temporary.flush()?;
    temporary.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub(super) struct Profile {
    path: PathBuf,
    scope: String,
    seen: Vec<GameProgram>,
}
impl Profile {
    fn for_adapter(root: PathBuf, info: &wgpu::AdapterInfo) -> Self {
        let app = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_owned()));
        let scope = format!(
            "{app:?}/{info:?}/{}",
            option_env!("CARGO_PKG_VERSION").unwrap_or("xrack")
        );
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        scope.hash(&mut hash);
        Self {
            path: root.join(format!("xrack-warm-{:016x}.json", hash.finish())),
            scope,
            seen: Vec::new(),
        }
    }
    fn previous(&self) -> Option<Vec<GameProgram>> {
        let data: serde_json::Value =
            serde_json::from_slice(&read(&self.path, MAX_PROFILE).ok()?).ok()?;
        if data.get("version")?.as_u64()? != u64::from(VERSION)
            || data.get("scope")?.as_str()? != self.scope
        {
            return None;
        }
        let list = data.get("programs")?.as_array()?;
        if list.len() > GROUPS.len() {
            return None;
        }
        let mut out = Vec::new();
        for item in list {
            let name = item.as_str()?;
            let group = GROUPS.iter().copied().find(|g| format!("{g:?}") == name)?;
            if out.contains(&group) {
                return None;
            }
            out.push(group);
        }
        Some(out)
    }
    pub(super) fn observe(&mut self, group: GameProgram) {
        if !self.seen.contains(&group) {
            self.seen.push(group);
        }
    }
    pub(super) fn save(&self) -> io::Result<()> {
        if self.seen.is_empty() {
            return Ok(());
        }
        let programs: Vec<_> = self.seen.iter().map(|g| format!("{g:?}")).collect();
        let data = serde_json::json!({"version":VERSION, "scope":self.scope, "programs":programs})
            .to_string();
        if data.len() as u64 > MAX_PROFILE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if read(&self.path, MAX_PROFILE).ok().as_deref() != Some(data.as_bytes()) {
            replace(&self.path, &[data.as_bytes()])?;
        }
        Ok(())
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        if let Err(e) = self.save() {
            tracing::warn!(%e,"could not persist GPU program profile");
        }
    }
}

impl Scheduler {
    pub(crate) fn for_device(device: &wgpu::Device, active: bool) -> Self {
        let mut scheduler = Self::new(active);
        if scheduler.enabled
            && let Some(root) =
                std::env::var_os("XRACK_PIPELINE_CACHE_DIR").filter(|s| !s.is_empty())
        {
            let profile = Profile::for_adapter(root.into(), &device.adapter_info());
            scheduler.restore(device, profile);
        }
        scheduler
    }
    fn restore(&mut self, device: &wgpu::Device, profile: Profile) {
        // Never count speculative replay as a demand in the next profile.
        if let Some(groups) = profile.previous() {
            for group in groups {
                if self.enqueue(Work::Game(group), Priority::Background) == Ok(true) {
                    self.stats.restored += 1;
                }
            }
            self.pump(device);
        }
        self.profile = Some(profile);
    }
}
impl crate::Renderer {
    /// Save the current level's observed program order now, outside the frame.
    /// Normal teardown saves automatically when a profile directory is configured.
    pub fn save_program_profile(&self) -> io::Result<()> {
        if let Some(profile) = &self.compilation.profile {
            profile.save()?;
        }
        Ok(())
    }
}

/// Outcome of a single driver checkpoint. Byte counts exclude the envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VulkanCheckpoint {
    Stored(usize),
    Unchanged(usize),
    /// An oversized union of an old archive and this workload would never
    /// fit. The next launch will seed the archive from the active programs.
    Rebuild(usize),
    /// Keep the earlier title checkpoint. Both overflow outcomes report
    /// the size rejected, so a host can decide to split a workload.
    Retained(usize),
    Unavailable,
}

/// Device-specific Vulkan cache for a host-owned private directory.
/// Flush once loading or rendering has stopped, off the interactive path.
#[derive(Debug)]
pub struct VulkanArchive {
    cache: wgpu::PipelineCache,
    file: DriverFile,
    loaded_bytes: usize,
}

const MAGIC: &[u8; 8] = b"XRVK0002";
const HEADER: usize = 16;

fn header(data: &[u8]) -> [u8; HEADER] {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    let mut head = [0; HEADER];
    head[..8].copy_from_slice(MAGIC);
    head[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
    head[12..].copy_from_slice(&crc.sum().to_le_bytes());
    head
}

fn decode(bytes: &[u8]) -> Option<&[u8]> {
    let (head, data) = bytes.split_at_checked(HEADER)?;
    if data.is_empty() || data.len() as u64 > MAX_DRIVER {
        return None;
    }
    (head == header(data)).then_some(data)
}

#[derive(Debug)]
struct DriverFile {
    path: PathBuf,
    // Identifies the last valid blob loaded or stored by this session.
    stamp: Option<[u8; HEADER]>,
    checkpointed: bool,
}

impl DriverFile {
    fn new(path: PathBuf, bytes: &[u8]) -> (Self, Option<&[u8]>) {
        let data = decode(bytes);
        let stamp = data.and_then(|_| bytes.first_chunk::<HEADER>().copied());
        (
            Self {
                path,
                stamp,
                checkpointed: false,
            },
            data,
        )
    }

    // Only writers take this lock. A concurrent game window can always
    // read the last atomic checkpoint while another window compiles.
    fn writer(&self) -> io::Result<std::fs::File> {
        std::fs::create_dir_all(self.path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000);
        }
        let lock = options.open(self.path.with_extension("lock"))?;
        if !lock.metadata()?.is_file() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        lock.try_lock()?;
        if let Some(stamp) = self.stamp {
            let mut current = [0; HEADER];
            open_regular_file(&self.path)?.read_exact(&mut current)?;
            if current != stamp {
                return Err(io::Error::other("Vulkan archive changed during warmup"));
            }
        } else {
            // Two hosts may both start without a usable archive. Once the
            // first publishes a valid checkpoint, the other must leave it
            // intact. An empty marker or a damaged file is still repairable.
            match read(&self.path, MAX_DRIVER + HEADER as u64) {
                Ok(bytes) if decode(&bytes).is_some() => {
                    return Err(io::Error::other("Vulkan archive created during warmup"));
                }
                Err(e)
                    if !matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                    ) =>
                {
                    return Err(e);
                }
                _ => {}
            }
        }
        Ok(lock)
    }

    fn checkpoint(&mut self, data: &[u8], limit: u64) -> io::Result<VulkanCheckpoint> {
        if data.is_empty() {
            return Err(io::Error::other("empty Vulkan driver data"));
        }
        if data.len() as u64 > limit {
            return self.overflow(data.len(), limit);
        }
        let stamp = header(data);
        if self.stamp == Some(stamp) {
            self.checkpointed = true;
            return Ok(VulkanCheckpoint::Unchanged(data.len()));
        }
        // Keep the O(driver size) allocation returned by wgpu as the only
        // payload buffer. Header and body are published atomically together.
        let _guard = self.writer()?;
        replace(&self.path, &[&stamp, data])?;
        self.stamp = Some(stamp);
        self.checkpointed = true;
        Ok(VulkanCheckpoint::Stored(data.len()))
    }

    fn overflow(&mut self, size: usize, limit: u64) -> io::Result<VulkanCheckpoint> {
        if self.checkpointed {
            // A title that fits by itself should stay warm when later levels
            // add too much data. Never hand a truncated Vulkan blob to wgpu.
            return Ok(if self.stamp.is_some() {
                VulkanCheckpoint::Retained(size)
            } else {
                VulkanCheckpoint::Rebuild(size)
            });
        }
        if self.stamp.is_none() {
            return Err(io::Error::other(format!(
                "fresh Vulkan archive exceeds budget ({size} > {limit} bytes)"
            )));
        }
        let _guard = self.writer()?;
        // A header without a payload requests a fresh cache on next open.
        // This also handles an app whose old pipelines no longer fit after
        // shader changes. On failure keep the original file and allow retry.
        replace(&self.path, &[&header(&[])])?;
        self.stamp = None;
        self.checkpointed = true;
        Ok(VulkanCheckpoint::Rebuild(size))
    }
}

impl VulkanArchive {
    /// Valid archive bytes offered to the driver. The driver may still
    /// discard incompatible entries and build them on demand.
    pub fn loaded_bytes(&self) -> usize {
        self.loaded_bytes
    }

    pub fn save(&mut self) -> io::Result<VulkanCheckpoint> {
        let Some(data) = self.cache.get_data() else {
            return Ok(VulkanCheckpoint::Unavailable);
        };
        self.file.checkpoint(&data, MAX_DRIVER)
    }
}

impl crate::RenderDevice {
    /// Attach before creating a renderer. Returns None on other backends.
    /// Caller-provided pipeline caches always take precedence.
    ///
    /// # Safety
    /// The directory must be private to the host. Every existing driver blob
    /// must originate from VulkanArchive::save, with no untrusted writers.
    /// The checksum detects damage, it does not establish provenance.
    pub unsafe fn attach_vulkan_archive(
        &self,
        root: &Path,
    ) -> Result<Option<VulkanArchive>, String> {
        if !self.programs.active()
            || !self
                .device
                .features()
                .contains(wgpu::Features::PIPELINE_CACHE)
        {
            return Ok(None);
        }
        let Some(key) = wgpu::util::pipeline_cache_key(&self.adapter_info()) else {
            return Ok(None);
        };
        let path = root.join(format!("xrack-{key}.bin"));
        let bytes = match read(&path, MAX_DRIVER + HEADER as u64) {
            Ok(bytes) => Some(bytes),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                ) =>
            {
                None
            }
            Err(e) => return Err(e.to_string()),
        };
        let (file, data) = DriverFile::new(path, bytes.as_deref().unwrap_or_default());
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        // SAFETY: the caller guarantees exclusive trusted storage of wgpu
        // output. The header is removed before passing the original bytes.
        let cache = unsafe {
            self.device
                .create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                    label: Some("XRack Vulkan pipeline cache"),
                    data,
                    fallback: true,
                })
        };
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.to_string());
        }
        self.programs.attach_driver(cache.clone())?;
        Ok(Some(VulkanArchive {
            cache,
            file,
            loaded_bytes: data.map_or(0, <[u8]>::len),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_is_bounded_scoped_and_ordered() {
        let temp = tempfile::tempdir().unwrap();
        let mut p = Profile {
            path: temp.path().join("order"),
            scope: "a".into(),
            seen: Vec::new(),
        };
        assert!(p.previous().is_none());
        p.observe(GameProgram::Bloom);
        p.observe(GameProgram::Grid);
        p.observe(GameProgram::Bloom);
        p.save().unwrap();
        assert_eq!(
            p.previous(),
            Some(vec![GameProgram::Bloom, GameProgram::Grid])
        );
        p.scope = "other".into();
        assert!(p.previous().is_none());
        p.scope = "a".into();
        for bad in [
            "x",
            r#"{"scope":"a","version":1,"programs":["arbitrary"]}"#,
            r#"{"scope":"a","version":1,"programs":["Mesh","Mesh"]}"#,
        ] {
            replace(&p.path, &[bad.as_bytes()]).unwrap();
            assert!(p.previous().is_none());
        }
        replace(&p.path, &[&[0; MAX_PROFILE as usize + 1]]).unwrap();
        assert!(p.previous().is_none());
    }
    #[test]
    fn fresh_checkpoint_unchanged_shutdown_and_overflow_do_not_rewrite_the_title() -> io::Result<()>
    {
        let d = tempfile::tempdir()?;
        let p = d.path().join("session.bin");
        let (mut file, initial) = DriverFile::new(p.clone(), &[]);
        assert!(initial.is_none());
        assert_eq!(
            file.checkpoint(b"startup!", 8)?,
            VulkanCheckpoint::Stored(8)
        );
        let saved = std::fs::read(&p)?;
        assert_eq!(decode(&saved), Some(b"startup!".as_slice()));
        let guard = file.writer()?;
        assert_eq!(
            file.checkpoint(b"startup!", 8)?,
            VulkanCheckpoint::Unchanged(8)
        );
        drop(guard);
        assert_eq!(
            file.checkpoint(b"new levels", 8)?,
            VulkanCheckpoint::Retained(10)
        );
        assert_eq!(std::fs::read(&p)?, saved);
        Ok(())
    }

    #[test]
    fn oversized_restored_union_seeds_a_fresh_archive_on_the_next_open() -> io::Result<()> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("app.bin");
        let old = b"1234567";
        replace(&p, &[&header(old), old])?;
        let data = read(&p, HEADER as u64 + 8)?;
        let (mut warm, prior) = DriverFile::new(p.clone(), &data);
        assert_eq!(prior, Some(old.as_slice()));
        assert_eq!(
            warm.checkpoint(b"123456789", 8)?,
            VulkanCheckpoint::Rebuild(9)
        );
        assert_eq!(
            warm.checkpoint(b"1234567890", 8)?,
            VulkanCheckpoint::Rebuild(10)
        );
        let reset = std::fs::read(&p)?;
        assert_eq!(reset, header(&[]));
        let (mut cold, prior) = DriverFile::new(p.clone(), &reset);
        assert!(prior.is_none());
        assert_eq!(cold.checkpoint(b"new", 8)?, VulkanCheckpoint::Stored(3));
        let renewed = std::fs::read(&p)?;
        let (mut next, warm) = DriverFile::new(p, &renewed);
        assert_eq!(warm, Some(b"new".as_slice()));
        assert_eq!(next.checkpoint(b"new", 8)?, VulkanCheckpoint::Unchanged(3));
        Ok(())
    }

    #[test]
    fn failed_and_stale_writers_cannot_retire_a_newer_snapshot() -> io::Result<()> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("app.bin");
        let (mut first, _) = DriverFile::new(p.clone(), &[]);
        assert!(first.checkpoint(&[], 8).is_err());
        assert!(first.checkpoint(b"oversized", 8).is_err());
        assert!(!p.exists());
        first.checkpoint(b"start", 8)?;
        let data = std::fs::read(&p)?;
        let (mut stale, _) = DriverFile::new(p.clone(), &data);
        let guard = first.writer()?;
        assert!(stale.checkpoint(b"oversized", 8).is_err());
        assert!(stale.checkpoint(b"other", 8).is_err());
        drop(guard);
        first.checkpoint(b"newer", 8)?;
        assert!(stale.checkpoint(b"oversized", 8).is_err());
        assert!(stale.checkpoint(b"other", 8).is_err());
        let data = std::fs::read(&p)?;
        assert_eq!(decode(&data), Some(b"newer".as_slice()));
        Ok(())
    }

    #[test]
    fn simultaneous_first_launch_preserves_the_first_complete_archive() -> io::Result<()> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("new.bin");
        replace(&p, &[b"corrupted"])?;
        let corrupt = std::fs::read(&p)?;
        let (mut a, _) = DriverFile::new(p.clone(), &corrupt);
        let (mut b, _) = DriverFile::new(p.clone(), &corrupt);
        assert_eq!(a.checkpoint(b"first", 8)?, VulkanCheckpoint::Stored(5));
        assert!(b.checkpoint(b"second", 8).is_err());
        assert_eq!(decode(&std::fs::read(&p)?), Some(b"first".as_slice()));
        Ok(())
    }

    #[test]
    fn accepts_only_the_current_payload_envelope() {
        assert!(decode(&[b"XRVK0001".as_slice(), &[0; 4], b"old"].concat()).is_none());
        assert!(decode(&header(&[])).is_none());
        let mut changed = [&header(b"abc")[..], b"abc"].concat();
        changed.push(0);
        assert!(decode(&changed).is_none());
        changed.truncate(HEADER);
        assert!(decode(&changed).is_none());
    }

    #[test]
    fn archive_rejects_damage_and_short_input() {
        let bytes = [&header(b"test-data")[..], b"test-data"].concat();
        assert_eq!(decode(&bytes), Some(b"test-data".as_slice()));
        for i in 0..bytes.len() {
            assert!(decode(&bytes[..i]).is_none());
            let mut corrupt = bytes.clone();
            corrupt[i] ^= 1;
            assert!(decode(&corrupt).is_none());
        }
    }
}
