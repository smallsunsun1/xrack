//! Handle platform file selection, sharing, and document interaction.

use super::*;

#[cfg(target_os = "ios")]
impl DesktopWindow {
    /// Present the iOS color picker and return its final color when dismissed.
    /// With alpha controls hidden, the returned color keeps the initial alpha.
    /// Dropping the future cancels the native request.
    pub async fn select_color(
        &self,
        initial: xrack_runtime::Color,
        show_alpha: bool,
    ) -> Result<xrack_runtime::Color, String> {
        self.request_color(initial, show_alpha, None)?
            .await
            .map_err(|_| "the window closed before the color picker finished")?
    }

    /// Present the iOS color picker with live color previews.
    /// The callback runs in the task awaiting this future. Rapid updates may
    /// be combined. The return value is the final color after dismissal.
    /// Dropping this future cancels the request and stops the callback.
    pub async fn select_color_with_preview(
        &self,
        initial: xrack_runtime::Color,
        show_alpha: bool,
        on_preview: impl FnMut(xrack_runtime::Color),
    ) -> Result<xrack_runtime::Color, String> {
        let (preview, updates) = tokio::sync::watch::channel(initial);
        let result = self.request_color(initial, show_alpha, Some(preview))?;
        crate::native_dialog::receive_color_with_preview(result, updates, on_preview).await
    }

    fn request_color(
        &self,
        initial: xrack_runtime::Color,
        show_alpha: bool,
        preview: Option<tokio::sync::watch::Sender<xrack_runtime::Color>>,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<xrack_runtime::Color, String>>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::IosSelectColor(
            crate::native_dialog::ColorRequest {
                initial,
                show_alpha,
                preview,
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        Ok(result)
    }

    /// Present the iOS share sheet with text from this window.
    /// Returns false if the activity was canceled.
    pub async fn share_text(&self, text: impl Into<String>) -> Result<bool, String> {
        self.transfer(crate::native_dialog::Transfer::ShareText(text.into()))
            .await
    }

    /// Present the iOS share sheet for an existing file with an absolute path.
    /// Keep the source file available until this future completes.
    pub async fn share_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        self.share_files([path.into()]).await
    }

    /// Present one iOS share sheet for a nonempty batch of existing local files.
    /// Keep all source files available until this future completes.
    /// Returns false if the activity was canceled.
    pub async fn share_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to share.".into());
        }
        self.transfer(crate::native_dialog::Transfer::ShareFiles(paths))
            .await
    }

    /// Let the user export a copy of an existing file to Files.
    /// Keep the source file available until this future completes.
    /// Returns false if the user canceled the export.
    pub async fn export_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        self.export_files([path.into()]).await
    }

    /// Copy a nonempty batch of existing local files to a destination selected in Files.
    /// Keep the source files available until this future completes.
    /// Returns false if the folder picker is canceled and true after all copies are written.
    /// Existing files are kept. Copies with conflicting names receive a numeric suffix.
    pub async fn export_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to export.".into());
        }
        self.transfer(crate::native_dialog::Transfer::ExportFiles(paths))
            .await
    }

    /// Let the user grant access to an existing directory through iOS Files.
    /// Returns `Ok(None)` if the selection is canceled.
    pub async fn select_directory(&self) -> Result<Option<crate::IosDirectory>, String> {
        self.select_ios_directory(false).await
    }

    /// Select a directory where the application can create new files and folders.
    pub async fn select_writable_directory(&self) -> Result<Option<crate::IosDirectory>, String> {
        self.select_ios_directory(true).await
    }

    async fn select_ios_directory(
        &self,
        writable: bool,
    ) -> Result<Option<crate::IosDirectory>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::IosSelectDirectory(
            crate::native_dialog::DirectoryRequest { reply, writable },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the directory picker finished")?
    }

    async fn transfer(&self, operation: crate::native_dialog::Transfer) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::IosTransfer(
            crate::native_dialog::TransferRequest { operation, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the system operation finished")?
    }
}

#[cfg(target_os = "android")]
impl DesktopWindow {
    /// Copy a nonempty batch of local files into a directory selected by the user.
    /// Keep the source files available until this future completes. Returns false on cancellation.
    /// Creates new documents, preserving existing files with the same name.
    pub async fn export_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to export.".into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ExportFiles { paths, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the export finished")?
    }

    /// Share text through Android's system share sheet.
    /// Returns true when the user selects a receiving application, false on dismissal.
    pub async fn share_text(&self, text: impl Into<String>) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ShareText {
                text: text.into(),
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the share sheet finished")?
    }

    /// Present the Android share sheet for an existing file with an absolute path.
    pub async fn share_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        self.share_files([path.into()]).await
    }

    /// Share a nonempty batch of local files through one Android share sheet.
    /// Keep the sources available until this future completes. The chosen application receives
    /// temporary read-only access to copies. Returns false when the chooser is dismissed.
    pub async fn share_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to share.".into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ShareFiles { paths, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the share sheet finished")?
    }

    /// Export an existing absolute file through Android's system document picker.
    /// Keep the source file available until this future completes.
    pub async fn export_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ExportFile {
                path: path.into(),
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the export finished")?
    }

    /// Grant access to a directory through Android's system document picker.
    /// Returns `Ok(None)` when the user cancels.
    pub async fn select_directory(&self) -> Result<Option<crate::AndroidDirectory>, String> {
        self.select_android_directory(false).await
    }

    /// Select a directory where the application can create new files and folders.
    pub async fn select_writable_directory(
        &self,
    ) -> Result<Option<crate::AndroidDirectory>, String> {
        self.select_android_directory(true).await
    }

    async fn select_android_directory(
        &self,
        writable: bool,
    ) -> Result<Option<crate::AndroidDirectory>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::SelectDirectory { reply, writable },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the directory picker finished")?
    }
}

impl DesktopWindow {
    /// Open an original document through the Android or iOS file picker.
    /// An empty list accepts all file types. Returns None on cancellation.
    /// Call `MobileDocument::bookmark_data` on a worker thread to keep access.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn open_document(
        &self,
        extensions: impl IntoIterator<Item = impl Into<String>>,
        writable: bool,
    ) -> Result<Option<crate::MobileDocument>, String> {
        let extensions = extensions.into_iter().map(Into::into).collect();
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        #[cfg(target_os = "android")]
        let request =
            UserEvent::AndroidSystem(crate::native_dialog::AndroidSystemRequest::OpenDocument {
                reply,
                extensions,
                writable,
            });
        #[cfg(target_os = "ios")]
        let request = UserEvent::IosOpenDocument(crate::native_dialog::OpenDocumentRequest {
            reply,
            extensions,
            writable,
        });
        if !events.post(request) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the document picker finished")?
    }

    /// Queue a native webpage mount at a named XRack layout element.
    pub fn attach_web_view(
        &self,
        options: crate::WebViewOptions,
    ) -> Result<crate::WebView, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        crate::web_view::attach(events, options)
    }

    /// Offer a private snapshot of files from a dedicated region of a mobile window.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn attach_file_drag(
        &self,
        options: crate::FileDragOptions,
    ) -> Result<crate::FileDrag, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        crate::file_drag::attach(events, options).await
    }

    /// Queue a close request for the window's close handler.
    pub fn close(&self) -> Result<(), String> {
        self.desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .enqueue(Command::Close(self.key))
    }
}
