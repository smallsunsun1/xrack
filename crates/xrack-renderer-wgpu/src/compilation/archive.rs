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

fn read(path: &Path, max: u64) -> io::Result<Vec<u8>> {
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
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    temporary.write_all(bytes)?;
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
            replace(&self.path, data.as_bytes())?;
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

/// Device-specific Vulkan cache for a host-owned private directory.
/// Flush once loading or rendering has stopped, off the interactive path.
#[derive(Debug)]
pub struct VulkanArchive {
    cache: wgpu::PipelineCache,
    path: PathBuf,
    loaded_bytes: usize,
}

fn encode(data: &[u8]) -> Vec<u8> {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    let mut output = Vec::with_capacity(data.len() + 12);
    output.extend_from_slice(b"XRVK0001");
    output.extend_from_slice(&crc.sum().to_le_bytes());
    output.extend_from_slice(data);
    output
}
fn decode(bytes: &[u8]) -> Option<&[u8]> {
    let rest = bytes.strip_prefix(b"XRVK0001")?;
    let (sum, data) = rest.split_at_checked(4)?;
    if data.is_empty() || data.len() as u64 > MAX_DRIVER {
        return None;
    }
    let mut crc = flate2::Crc::new();
    crc.update(data);
    (crc.sum().to_le_bytes() == sum).then_some(data)
}
impl VulkanArchive {
    /// Valid archive bytes offered to the driver. The driver may still
    /// discard incompatible entries and build them on demand.
    pub fn loaded_bytes(&self) -> usize {
        self.loaded_bytes
    }

    pub fn save(&self) -> io::Result<usize> {
        let Some(data) = self.cache.get_data() else {
            return Ok(0);
        };
        if data.is_empty() || data.len() as u64 > MAX_DRIVER {
            return Err(io::ErrorKind::InvalidData.into());
        }
        replace(&self.path, &encode(&data))?;
        Ok(data.len())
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
        let bytes = match read(&path, MAX_DRIVER + 12) {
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
        let data = bytes.as_deref().and_then(decode);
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
            path,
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
            replace(&p.path, bad.as_bytes()).unwrap();
            assert!(p.previous().is_none());
        }
        replace(&p.path, &[0; MAX_PROFILE as usize + 1]).unwrap();
        assert!(p.previous().is_none());
    }
    #[test]
    fn archive_rejects_damage_and_short_input() {
        let bytes = encode(b"test-data");
        assert_eq!(decode(&bytes), Some(b"test-data".as_slice()));
        for i in 0..bytes.len() {
            assert!(decode(&bytes[..i]).is_none());
            let mut corrupt = bytes.clone();
            corrupt[i] ^= 1;
            assert!(decode(&corrupt).is_none());
        }
    }
}
