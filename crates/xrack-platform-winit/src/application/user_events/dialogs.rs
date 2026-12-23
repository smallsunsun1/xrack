//! Native requests and their completion paths. Only a completed live dialog triggers a refresh.
use super::*;

impl<C: Component> Application<C> {
    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_transfer(&mut self, request: native_dialog::TransferRequest) {
        if let Some(state) = &self.state {
            let _ = self
                .tasks
                .spawn(request.present(state.window.clone(), state.ios_modal_queue.clone()));
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_select_directory(&mut self, request: native_dialog::DirectoryRequest) {
        if let Some(state) = &self.state {
            let _ = self
                .tasks
                .spawn(request.present(state.window.clone(), state.ios_modal_queue.clone()));
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_open_document(&mut self, request: native_dialog::OpenDocumentRequest) {
        if let Some(state) = &self.state {
            let _ = self
                .tasks
                .spawn(request.present(state.window.clone(), state.ios_modal_queue.clone()));
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_select_contact(&mut self, request: contact_selection::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::select_contact(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::select_contact(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_scan_barcode(&mut self, request: barcode::ScanRequest) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::scan_barcode(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::scan_barcode(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_print_pdf(&mut self, request: native_dialog::PrintPdfRequest) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::print_pdf(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::print_pdf(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_preview_file(&mut self, request: native_dialog::PreviewFileRequest) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::preview_file(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::preview_file(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_edit_calendar_event(&mut self, request: calendar_event::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task =
                android::native_dialog::edit_calendar_event(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::edit_calendar_event(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_select_date_time(&mut self, request: calendar_selection::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::select_date_time(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::select_date_time(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_select_media(&mut self, request: media_selection::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::select_media(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::select_media(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_select_color(&mut self, request: native_dialog::ColorRequest) {
        if let Some(state) = &self.state {
            let _ = self
                .tasks
                .spawn(request.present(state.window.clone(), state.ios_modal_queue.clone()));
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_folders_imported(
        &mut self,
        id: u64,
        folders: native_dialog::ImportedFolders,
    ) -> bool {
        if self.state.is_some() {
            let live = self.native_dialogs.is_active_request_live(id);
            let completed = self
                .native_dialogs
                .complete(id, NativeDialogResult::Files(folders.paths));
            if live && completed {
                self.imported_folders.push(folders.directory);
            }
            completed
        } else {
            self.native_dialogs
                .complete(id, NativeDialogResult::Abandoned)
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn event_android_documents_imported(
        &mut self,
        id: u64,
        mut files: native_dialog::ImportedFiles,
    ) -> bool {
        let live = self.native_dialogs.is_active_request_live(id);
        let result = NativeDialogResult::Files(std::mem::take(&mut files.paths));
        let completed = self.native_dialogs.complete(id, result);
        if live
            && completed
            && let Some(directory) = files.retain()
        {
            self.imported_folders.push(directory);
        }
        completed
    }

    #[cfg(target_os = "android")]
    pub(super) fn event_android_system(&mut self, request: native_dialog::AndroidSystemRequest) {
        if let Some(state) = &self.state {
            let _ = self.tasks.spawn(request.present(state.android_app.clone()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_capture_photo(&mut self, request: photo_capture::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::capture_photo(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::capture_photo(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_record_video(&mut self, request: video_capture::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task = android::native_dialog::record_video(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::native_dialog::record_video(
                request,
                state.window.clone(),
                state.ios_modal_queue.clone(),
            );
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_save_to_photo_library(&mut self, request: photo_library::Request) {
        if let Some(state) = &self.state {
            #[cfg(target_os = "android")]
            let task =
                android::native_dialog::save_to_photo_library(request, state.android_app.clone());
            #[cfg(target_os = "ios")]
            let task = ios::photo_library::save(request, state.ios_modal_queue.clone());
            let _ = self.tasks.spawn(task);
        } else {
            let _ = request.reply.send(Err("the window is unavailable".into()));
        }
    }
}
