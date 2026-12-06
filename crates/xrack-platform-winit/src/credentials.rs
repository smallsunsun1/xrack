use tokio::sync::oneshot;

/// Application-private storage for small credentials on Android and iOS.
///
/// Operations run off the UI thread and can be awaited from `spawn_local`.
/// The store is scoped to the application's OS identity on the current device.
#[derive(Clone)]
pub struct MobileCredentialStore {
    #[cfg(target_os = "android")]
    app: android_activity::AndroidApp,
    #[cfg(target_os = "ios")]
    _private: (),
}

pub(crate) enum Operation {
    Read,
    Write(Vec<u8>),
    Remove,
}

impl MobileCredentialStore {
    #[cfg(target_os = "android")]
    pub(crate) fn new(app: android_activity::AndroidApp) -> Self {
        Self { app }
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn new() -> Self {
        Self { _private: () }
    }

    /// Read a credential by name. Returns `Ok(None)` when it is absent.
    pub async fn read(&self, name: impl Into<String>) -> Result<Option<Vec<u8>>, String> {
        self.perform(name.into(), Operation::Read).await
    }

    /// Atomically create or replace a credential. Empty byte values are stored as values.
    pub async fn write(
        &self,
        name: impl Into<String>,
        value: impl Into<Vec<u8>>,
    ) -> Result<(), String> {
        self.perform(name.into(), Operation::Write(value.into()))
            .await?;
        Ok(())
    }

    /// Delete a credential. Removing an absent entry succeeds.
    pub async fn remove(&self, name: impl Into<String>) -> Result<(), String> {
        self.perform(name.into(), Operation::Remove).await?;
        Ok(())
    }

    async fn perform(&self, name: String, operation: Operation) -> Result<Option<Vec<u8>>, String> {
        if name.is_empty() || name.contains('\0') {
            return Err("A credential name must be nonempty and contain no NUL characters.".into());
        }
        #[cfg(target_os = "android")]
        let app = self.app.clone();
        let (reply, result) = oneshot::channel();
        std::thread::Builder::new()
            .name("xrack-credentials".into())
            .spawn(move || {
                #[cfg(target_os = "android")]
                let output = crate::android::credentials::perform(&app, &name, operation);
                #[cfg(target_os = "ios")]
                let output = crate::ios::credentials::perform(&name, operation);
                let _ = reply.send(output);
            })
            .map_err(|error| format!("Could not start the credential storage worker ({error})."))?;
        result
            .await
            .map_err(|_| "The credential storage worker stopped.")?
    }
}
