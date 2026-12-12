//! Native transfers that remain associated with the application across launches.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadStatus {
    pub state: DownloadState,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub file: Option<PathBuf>,
    pub error_code: Option<i64>,
}

/// The app's system download service. Store each returned ID with application state.
#[derive(Clone)]
pub struct MobileDownloads {
    #[cfg(target_os = "android")]
    pub(crate) app: android_activity::AndroidApp,
}

impl MobileDownloads {
    /// Queue an HTTP(S) transfer and return the identifier to persist.
    pub async fn enqueue(&self, url: &str, title: Option<&str>) -> Result<String, String> {
        let url = crate::mobile_navigation::absolute_external_url(url)?;
        let parsed = url::Url::parse(&url).map_err(|error| error.to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("A download needs an HTTP or HTTPS URL.".into());
        }
        #[cfg(target_os = "android")]
        return crate::android::downloads::enqueue(self.app.clone(), url, title.map(str::to_owned))
            .await;
        #[cfg(target_os = "ios")]
        {
            let _ = title;
            crate::ios::downloads::enqueue(&url)
        }
    }

    /// Read an active or completed download, including after a process restart.
    pub async fn status(&self, id: &str) -> Result<Option<DownloadStatus>, String> {
        #[cfg(target_os = "android")]
        return crate::android::downloads::status(self.app.clone(), id).await;
        #[cfg(target_os = "ios")]
        crate::ios::downloads::status(id).await
    }

    /// Cancel a transfer or remove its completed file.
    pub async fn remove(&self, id: &str) -> Result<bool, String> {
        #[cfg(target_os = "android")]
        return crate::android::downloads::remove(self.app.clone(), id).await;
        #[cfg(target_os = "ios")]
        crate::ios::downloads::remove(id).await
    }
}

pub(crate) fn status_from_native(
    state: i32,
    received: i64,
    total: i64,
    error: i64,
    file: Option<PathBuf>,
) -> Option<DownloadStatus> {
    let state = match state {
        1 => DownloadState::Queued,
        2 => DownloadState::Running,
        3 => DownloadState::Completed,
        4 => DownloadState::Failed,
        _ => return None,
    };
    Some(DownloadStatus {
        state,
        received_bytes: received.max(0) as u64,
        total_bytes: u64::try_from(total).ok(),
        file,
        error_code: (state == DownloadState::Failed).then_some(error),
    })
}
