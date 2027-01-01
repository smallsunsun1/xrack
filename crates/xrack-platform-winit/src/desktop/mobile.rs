//! Drive mobile platform services from a hosted window.

use super::*;

impl DesktopWindow {
    /// Run a fresh UI-thread future once per active period. Going inactive
    /// drops the previous future, including on rapid background/return cycles.
    /// Completion waits for a new activation. Closing the window or calling
    /// ForegroundTask::abort stops all future runs of this registration.
    pub fn repeat_while_active<F: Future<Output = ()> + 'static>(
        &self,
        start: impl Fn() -> F + 'static,
    ) -> Result<crate::ForegroundTask, String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        commands.foreground.register(self.key, start)
    }

    /// Obtain one foreground position after requesting `MobilePermission::Location`.
    /// The request ends when the application leaves the foreground.
    pub async fn current_location(&self) -> Result<crate::LocationFix, String> {
        let (events, lifecycle) = self.location_context()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::CurrentLocation(crate::location::Request {
            lifecycle,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the location request finished")?
    }

    /// Subscribe to positions after requesting `MobilePermission::Location`.
    ///
    /// Pass zero to receive fixes at the system's cadence, or request a minimum
    /// movement in meters. Dropping the handle or leaving the foreground ends
    /// the subscription. Provider errors surface through `next_fix()`.
    pub fn watch_location(
        &self,
        minimum_distance_meters: f32,
    ) -> Result<crate::LocationUpdates, String> {
        let (events, lifecycle) = self.location_context()?;
        let (request, updates) =
            crate::location::WatchRequest::new(minimum_distance_meters, lifecycle)?;
        if events.post(UserEvent::WatchLocation(request)) {
            Ok(updates)
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    fn location_context(
        &self,
    ) -> Result<(WindowEvents, tokio::sync::watch::Receiver<ApplicationState>), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        let lifecycle = commands.application_state.subscribe();
        if *lifecycle.borrow() != ApplicationState::Active {
            return Err("Request a location from the active application.".into());
        }
        Ok((commands.events(self.key), lifecycle))
    }

    /// Render a pending animation from the display-link event on the UI thread.
    /// Ordinary windows retain UIKit redraw scheduling by default.
    #[cfg(target_os = "ios")]
    pub fn set_display_link_rendering(&self, enabled: bool) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::RenderOnDisplayLink(enabled))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Observe foreground surface submissions without changing resolution,
    /// effects or refresh policy. Replaces any existing observer on this window.
    /// The callback runs on the UI thread and should return immediately.
    pub fn observe_submissions(
        &self,
        report: impl FnMut(crate::SubmissionPacing) + Send + 'static,
    ) -> Result<(), String> {
        self.set_submission_monitor(Some(crate::mobile_frame_rate::monitor::Monitor::new(
            report,
        )))
    }

    pub fn stop_observing_submissions(&self) -> Result<(), String> {
        self.set_submission_monitor(None)
    }

    fn set_submission_monitor(
        &self,
        monitor: Option<crate::mobile_frame_rate::monitor::Monitor>,
    ) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::ObserveSubmissions(monitor))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Limit continuous animation refreshes for this window. Zero uses the display cadence.
    ///
    /// The window may refresh sooner for user input, layout changes, and ordinary timers.
    pub fn set_animation_frame_rate(&self, frames_per_second: u16) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::SetAnimationFrameRate(frames_per_second))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Request that the system keep the screen awake while this window is open
    /// and the app is active. Dropping the guard releases the request.
    pub fn keep_screen_awake(&self) -> Result<ScreenAwakeGuard, String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        let request = commands.key();
        commands.enqueue(Command::AddScreenAwake(self.key, request))?;
        Ok(ScreenAwakeGuard {
            desktop: self.desktop.clone(),
            request,
        })
    }

    /// Set the orientation policy of this Android Activity or iOS scene.
    /// `Ok` means the request was queued. The OS may retain its current
    /// orientation, for example in multi-window mode.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn set_screen_orientation(
        &self,
        orientation: crate::ScreenOrientation,
    ) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::ScreenOrientation(orientation))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Set mobile system bar visibility and icon appearance for this window.
    /// Android allows temporarily revealing hidden bars with edge gestures.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn set_system_bars(&self, options: crate::MobileSystemBars) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::MobileSystemBars(options))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Apply the native screen privacy policy while this window displays sensitive content.
    /// Android protects the window's captured pixels. iOS covers the view when its scene
    /// resigns activity or indicates an active capture.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn set_screen_privacy_enabled(&self, enabled: bool) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::ScreenPrivacy(enabled))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Queue system touch feedback from a user interaction in this mobile window.
    /// The host rechecks focus when it delivers the request.
    pub fn perform_haptic_feedback(&self, feedback: crate::HapticFeedback) -> Result<(), String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        if events.post(UserEvent::HapticFeedback(feedback)) {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Ask the operating system to open an absolute link in its registered app.
    /// Call from a user action. Returns whether the system accepted the launch.
    pub async fn open_external_url(&self, url: &str) -> Result<bool, String> {
        let url = crate::mobile_navigation::absolute_external_url(url)?;
        self.mobile_navigation(crate::mobile_navigation::Target::Url(url))
            .await
    }

    /// Open this app's system settings so the user can manage its permissions.
    /// Returns whether the system accepted the launch.
    pub async fn open_app_settings(&self) -> Result<bool, String> {
        self.mobile_navigation(crate::mobile_navigation::Target::AppSettings)
            .await
    }

    /// Open this application's notification settings, or its reminder channel on Android.
    pub async fn open_notification_settings(&self) -> Result<bool, String> {
        self.mobile_navigation(crate::mobile_navigation::Target::NotificationSettings)
            .await
    }

    async fn mobile_navigation(
        &self,
        target: crate::mobile_navigation::Target,
    ) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::MobileNavigation(
            crate::mobile_navigation::Request { target, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the system handled the link")?
    }

    /// Query a configured mobile permission from an active window without prompting the user.
    pub async fn permission_status(
        &self,
        permission: crate::MobilePermission,
    ) -> Result<crate::PermissionStatus, String> {
        self.permission_operation(permission, crate::permission::Operation::Query)
            .await
    }

    /// Ask the operating system for a configured permission from an active window.
    /// Call in response to a user action. If already granted, returns without prompting.
    pub async fn request_permission(
        &self,
        permission: crate::MobilePermission,
    ) -> Result<crate::PermissionStatus, String> {
        let status = self
            .permission_operation(permission, crate::permission::Operation::Request)
            .await?;
        self.refresh_permission_observers();
        Ok(status)
    }

    /// Observe a configured permission without prompting the user.
    /// The observation refreshes on window activation and after permission requests.
    pub fn observe_permission(
        &self,
        permission: crate::MobilePermission,
    ) -> Result<crate::PermissionUpdates, String> {
        self.observe_setting(|updates| {
            crate::permission::Observation::Permission(permission, updates)
        })
    }

    pub async fn location_authorization(&self) -> Result<crate::LocationAuthorization, String> {
        crate::permission::read(
            &self.mobile_window_events()?,
            UserEvent::LocationAuthorization,
        )
        .await
    }

    /// Observe foreground location permission and its precision without starting a location request.
    pub fn observe_location_authorization(
        &self,
    ) -> Result<crate::MobileSettingsUpdates<crate::LocationAuthorization>, String> {
        self.observe_setting(crate::permission::Observation::Location)
    }

    pub async fn notification_settings(&self) -> Result<crate::MobileNotificationSettings, String> {
        crate::permission::read(
            &self.mobile_window_events()?,
            UserEvent::NotificationSettings,
        )
        .await
    }

    /// Observe notification permission and the platform's delivery settings.
    pub fn observe_notification_settings(
        &self,
    ) -> Result<crate::MobileSettingsUpdates<crate::MobileNotificationSettings>, String> {
        self.observe_setting(crate::permission::Observation::Notifications)
    }

    fn observe_setting<T>(
        &self,
        observe: impl FnOnce(crate::permission::Updates<T>) -> crate::permission::Observation,
    ) -> Result<crate::MobileSettingsUpdates<T>, String> {
        let events = self.mobile_window_events()?;
        let (updates, receiver) = tokio::sync::watch::channel(None);
        if !events.post(UserEvent::ObservePermission(observe(updates))) {
            return Err("the XRack desktop is closed".into());
        }
        Ok(crate::MobileSettingsUpdates(receiver))
    }

    fn mobile_window_events(&self) -> Result<WindowEvents, String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        Ok(commands.events(self.key))
    }

    /// Ask the active mobile window to present system device-owner authentication.
    /// Call in response to a user action. Dropping the future cancels the request.
    pub async fn authenticate_device(
        &self,
        reason: impl Into<String>,
    ) -> Result<crate::DeviceAuthentication, String> {
        let reason = reason.into();
        let reason = reason.trim();
        if reason.is_empty() {
            return Err("Device authentication requires a nonempty reason.".into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AuthenticateDevice(
            crate::device_authentication::Request {
                reason: reason.to_owned(),
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before authentication finished")?
    }

    /// Open the mobile system camera and return its temporary JPEG, if the user takes a photo.
    /// Call from a user action. iOS requires `NSCameraUsageDescription` in the application's Info.plist.
    pub async fn capture_photo(&self) -> Result<Option<crate::CapturedPhoto>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::CapturePhoto(crate::photo_capture::Request {
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the camera finished")?
    }

    /// Open the mobile system camera to record a private movie with audio.
    /// The default limits are 60 seconds and a 256 MiB output file.
    pub async fn record_video(&self) -> Result<Option<crate::CapturedVideo>, String> {
        self.record_video_with_limits(
            crate::video_capture::DEFAULT_MAX_SECONDS,
            crate::video_capture::DEFAULT_MAX_BYTES,
        )
        .await
    }

    /// Set the camera's duration limit and the maximum accepted file size.
    /// Android delegates recording limits to the system camera and enforces the
    /// file size on return. iOS requires camera and microphone usage descriptions.
    /// Returns `Ok(None)` when the user dismisses the camera.
    pub async fn record_video_with_limits(
        &self,
        max_seconds: u32,
        max_bytes: u64,
    ) -> Result<Option<crate::CapturedVideo>, String> {
        let limits = crate::video_capture::Limits::new(max_seconds, max_bytes)?;
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::RecordVideo(crate::video_capture::Request {
            limits,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before recording finished")?
    }

    /// Save a local image to the mobile system photo library after a user action.
    /// Keep the source file alive until the request completes. On iOS declare
    /// `NSPhotoLibraryAddUsageDescription` in the application's Info.plist.
    pub async fn save_photo_to_library(
        &self,
        path: impl Into<std::path::PathBuf>,
    ) -> Result<(), String> {
        self.save_media_to_library(path.into(), crate::media_selection::MediaKind::Photos)
            .await
    }

    /// Add a local video to the system photo library. Keep the source file alive until completion.
    /// On iOS declare `NSPhotoLibraryAddUsageDescription` in the application's Info.plist.
    pub async fn save_video_to_library(
        &self,
        path: impl Into<std::path::PathBuf>,
    ) -> Result<(), String> {
        self.save_media_to_library(path.into(), crate::media_selection::MediaKind::Videos)
            .await
    }

    async fn save_media_to_library(
        &self,
        path: std::path::PathBuf,
        kind: crate::media_selection::MediaKind,
    ) -> Result<(), String> {
        if !path.is_absolute() || path.file_name().is_none() {
            let error = match kind {
                crate::media_selection::MediaKind::Photos => {
                    "Provide an absolute local image path."
                }
                crate::media_selection::MediaKind::Videos => {
                    "Provide an absolute local video path."
                }
            };
            return Err(error.into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SaveToPhotoLibrary(
            crate::photo_library::Request { path, kind, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the media file was saved")?
    }

    /// Open the system print panel for a local PDF. Returns true when the
    /// system accepts the document and false if the user cancels.
    pub async fn print_pdf(
        &self,
        path: impl Into<std::path::PathBuf>,
        title: impl Into<String>,
    ) -> Result<bool, String> {
        let path = path.into();
        let title = title.into();
        if !path.is_absolute() || title.trim().is_empty() {
            return Err("Printing requires an absolute PDF path and a job name.".into());
        }
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::PrintPdf(crate::native_dialog::PrintPdfRequest {
            path,
            title,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "The window closed before the print dialog finished.")?
    }

    /// Preview a read-only snapshot of a local file. Returns false if a
    /// suitable preview is unavailable. Android returns after launching the
    /// viewer. iOS returns after Quick Look is dismissed.
    pub async fn preview_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        let path = path.into();
        if !path.is_absolute() {
            return Err("Document preview requires an absolute file path.".into());
        }
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::PreviewFile(
            crate::native_dialog::PreviewFileRequest { path, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "The window closed before the document preview finished.")?
    }

    /// Present the system editor for a new event. The user chooses whether to
    /// save it. Android reports handoff, while iOS reports the editor outcome.
    pub async fn edit_calendar_event(
        &self,
        draft: crate::CalendarEvent,
    ) -> Result<crate::CalendarEventOutcome, String> {
        draft.validate_title()?;
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::EditCalendarEvent(
            crate::calendar_event::Request { draft, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "The window closed before the calendar editor finished.")?
    }

    /// Present the native mobile date picker. Canceling returns `None`.
    pub async fn pick_date(
        &self,
        initial: xrack_runtime::Date,
        range: std::ops::RangeInclusive<xrack_runtime::Date>,
    ) -> Result<Option<xrack_runtime::Date>, String> {
        let picker = crate::calendar_selection::Picker::date(initial, range)?;
        self.pick_date_time(picker)
            .await?
            .map(|value| picker.selected_date(value))
            .transpose()
    }

    /// Present the native mobile time picker and preserve the initial seconds.
    /// The user selects hours and minutes within the inclusive range.
    pub async fn pick_time(
        &self,
        initial: xrack_runtime::Time,
        range: std::ops::RangeInclusive<xrack_runtime::Time>,
    ) -> Result<Option<xrack_runtime::Time>, String> {
        let picker = crate::calendar_selection::Picker::time(initial, range)?;
        self.pick_date_time(picker)
            .await?
            .map(|value| picker.selected_time(value))
            .transpose()
    }

    async fn pick_date_time(
        &self,
        picker: crate::calendar_selection::Picker,
    ) -> Result<Option<i32>, String> {
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SelectDateTime(
            crate::calendar_selection::Request { picker, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the date or time picker finished")?
    }

    /// Open a live camera scanner and return the first recognized textual barcode.
    /// Canceling or dropping the request closes the scanner.
    pub async fn scan_barcode(&self) -> Result<Option<crate::DecodedBarcode>, String> {
        #[cfg(target_os = "android")]
        if self
            .request_permission(crate::MobilePermission::Camera)
            .await?
            != crate::PermissionStatus::Granted
        {
            return Err("Camera access is unavailable.".into());
        }
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::ScanBarcode(crate::barcode::ScanRequest {
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the barcode scanner finished")?
    }

    /// Pick one phone or email through the system contacts interface.
    /// Cancellation returns `Ok(None)`.
    pub async fn select_contact(
        &self,
        field: crate::ContactField,
    ) -> Result<Option<crate::SelectedContact>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SelectContact(
            crate::contact_selection::Request { field, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the contact picker finished")?
    }

    /// Pick images with the mobile system picker. The selection owns app-local copies.
    /// The selection limit must be positive. Cancellation returns `Ok(None)`.
    pub async fn select_photos(
        &self,
        selection_limit: usize,
    ) -> Result<Option<crate::PhotoSelection>, String> {
        if selection_limit == 0 {
            return Err("The photo selection limit must be positive.".into());
        }
        self.select_media(
            crate::media_selection::MediaKind::Photos,
            selection_limit,
            None,
        )
        .await
        .map(|selection| selection.map(crate::PhotoSelection))
    }

    /// Pick videos without an application-level size budget. The copies
    /// require free space. Use `select_videos_with_byte_limit` for a quota.
    ///
    /// Keep the returned selection alive while playing or copying its files.
    /// Cancellation returns `Ok(None)`.
    pub async fn select_videos(
        &self,
        selection_limit: usize,
    ) -> Result<Option<crate::VideoSelection>, String> {
        self.pick_videos(selection_limit, None).await
    }

    /// Pick up to 32 videos and limit the total size of the app-local copies.
    pub async fn select_videos_with_byte_limit(
        &self,
        selection_limit: usize,
        max_total_bytes: u64,
    ) -> Result<Option<crate::VideoSelection>, String> {
        self.pick_videos(selection_limit, Some(max_total_bytes))
            .await
    }

    async fn pick_videos(
        &self,
        selection_limit: usize,
        max_total_bytes: Option<u64>,
    ) -> Result<Option<crate::VideoSelection>, String> {
        if !(1..=32).contains(&selection_limit) {
            return Err("The video selection limit must be between 1 and 32.".into());
        }
        if max_total_bytes.is_some_and(|n| n == 0 || n > i64::MAX as u64) {
            return Err("The video selection byte limit must be positive and fit in a signed 64-bit integer.".into());
        }
        self.select_media(
            crate::media_selection::MediaKind::Videos,
            selection_limit,
            max_total_bytes,
        )
        .await
        .map(|selection| selection.map(crate::VideoSelection))
    }

    async fn select_media(
        &self,
        kind: crate::media_selection::MediaKind,
        limit: usize,
        max_total_bytes: Option<u64>,
    ) -> Result<Option<crate::media_selection::MediaSelection>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SelectMedia(crate::media_selection::Request {
            kind,
            limit,
            max_total_bytes,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the media picker finished")?
    }

    /// Schedule a local notification. The app must already have notification authorization.
    pub async fn schedule_local_notification(
        &self,
        notification: crate::LocalNotification,
    ) -> Result<(), String> {
        self.schedule_local_notification_with_actions(notification, Vec::new())
            .await
    }

    /// Schedule a reminder with foreground buttons that each open an application route.
    pub async fn schedule_local_notification_with_actions(
        &self,
        notification: crate::LocalNotification,
        actions: Vec<crate::LocalNotificationAction>,
    ) -> Result<(), String> {
        crate::local_notification::validate_id(&notification.id)?;
        crate::local_notification::validate_actions(&actions)?;
        if notification.title.trim().is_empty() {
            return Err("A local notification requires a nonempty title.".into());
        }
        if self
            .permission_status(crate::MobilePermission::Notifications)
            .await?
            != crate::PermissionStatus::Granted
        {
            return Err("Notification permission has not been granted.".into());
        }
        self.local_notification(crate::local_notification::Operation::Schedule(
            notification,
            actions,
        ))
        .await?;
        self.refresh_permission_observers();
        Ok(())
    }

    /// Cancel pending delivery and remove any displayed notification with this ID.
    pub async fn cancel_local_notification(&self, id: impl Into<String>) -> Result<(), String> {
        let id = id.into();
        crate::local_notification::validate_id(&id)?;
        self.local_notification(crate::local_notification::Operation::Cancel(id))
            .await
    }

    async fn local_notification(
        &self,
        operation: crate::local_notification::Operation,
    ) -> Result<(), String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::LocalNotification(
            crate::local_notification::Request { operation, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the notification operation finished")?
    }

    /// Request microphone authorization and start receiving voice frames from the current input.
    /// Call in response to a user action. Keep the returned capture alive while the app uses it.
    #[cfg(feature = "media")]
    pub async fn start_voice_capture(&self) -> Result<crate::voice::VoiceCapture, String> {
        let status = self
            .request_permission(crate::MobilePermission::Microphone)
            .await?;
        if status != crate::PermissionStatus::Granted {
            return Err(
                "Microphone access is unavailable. Check the application's permissions.".into(),
            );
        }
        crate::voice::VoiceCapture::start(None).map_err(|error| error.to_string())
    }

    /// Record a new PCM WAV file from the current microphone after a user action.
    /// Stop the recorder when the application goes into the background.
    #[cfg(feature = "media")]
    pub async fn start_voice_recording(
        &self,
        destination: impl Into<std::path::PathBuf>,
        max_seconds: u32,
    ) -> Result<crate::voice::VoiceRecorder, String> {
        let capture = self.start_voice_capture().await?;
        crate::voice::VoiceRecorder::start(capture, destination.into(), max_seconds)
            .map_err(|error| error.to_string())
    }

    async fn permission_operation(
        &self,
        permission: crate::MobilePermission,
        operation: crate::permission::Operation,
    ) -> Result<crate::PermissionStatus, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        crate::permission::run(&events, permission, operation).await
    }

    fn refresh_permission_observers(&self) {
        if let Ok(events) = self.mobile_window_events() {
            events.post(UserEvent::RefreshPermissions);
        }
    }
}
