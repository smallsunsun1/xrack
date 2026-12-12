use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) const DEFAULT_MAX_SECONDS: u32 = 60;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) const DEFAULT_MAX_BYTES: u64 = 256 * 1024 * 1024;
#[cfg(target_os = "android")]
pub(crate) const ANDROID_FILE_NAME: &str = "video.mp4";

/// A movie recorded with the system camera and stored in the app's temporary storage.
pub struct CapturedVideo {
    path: PathBuf,
    _directory: TempDir,
}

impl CapturedVideo {
    /// Keep this capture alive while playing, sharing, or saving the file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn finish(
        directory: TempDir,
        file_name: &str,
        max_bytes: u64,
    ) -> Result<Self, String> {
        let path = directory.path().join(file_name);
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("The camera did not write a video: {error}"))?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err("The camera did not return a video file.".into());
        }
        if metadata.len() > max_bytes {
            return Err("The recorded video exceeds the requested byte limit.".into());
        }
        Ok(Self {
            path,
            _directory: directory,
        })
    }
}

pub(crate) struct Limits {
    pub(crate) seconds: i32,
    pub(crate) bytes: i64,
}

impl Limits {
    pub(crate) fn new(seconds: u32, bytes: u64) -> Result<Self, String> {
        let seconds = i32::try_from(seconds)
            .ok()
            .filter(|seconds| *seconds > 0)
            .ok_or("The recording duration limit must be a positive 32-bit integer.")?;
        let bytes = i64::try_from(bytes)
            .ok()
            .filter(|bytes| *bytes > 0)
            .ok_or("The recording byte limit must be a positive 64-bit integer.")?;
        Ok(Self { seconds, bytes })
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) struct Request {
    pub(crate) limits: Limits,
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<Option<CapturedVideo>, String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_platform_limits() {
        assert!(Limits::new(0, 1).is_err());
        assert!(Limits::new(1, 0).is_err());
        assert!(Limits::new(u32::MAX, 1).is_err());
        assert!(Limits::new(1, u64::MAX).is_err());
        let limits = Limits::new(60, 100).unwrap();
        assert_eq!((limits.seconds, limits.bytes), (60, 100));
    }

    #[test]
    fn rejected_recording_removes_its_temporary_file() {
        for (data, limit) in [(b"".as_slice(), 1), (b"movie".as_slice(), 4)] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("video.mov");
            fs::write(&path, data).unwrap();
            assert!(CapturedVideo::finish(directory, "video.mov", limit).is_err());
            assert!(!path.exists());
        }
    }

    #[test]
    fn accepted_recording_lives_until_release() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("video.mov");
        fs::write(&path, b"movie").unwrap();
        let video = CapturedVideo::finish(directory, "video.mov", 5).unwrap();
        assert_eq!(video.path(), path);
        assert!(path.is_file());
        drop(video);
        assert!(!path.exists());
    }
}
