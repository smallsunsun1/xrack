//! Apply queued host commands and coordinate primary and secondary windows.

use super::*;

impl DesktopRuntime {
    fn retire(&mut self, key: WindowKey) {
        let children: Vec<_> = self
            .owned
            .iter()
            .filter_map(|(&child, owned)| (owned.owner == key).then_some(child))
            .collect();
        for child in children {
            self.retire(child);
        }
        self.owned.remove(&key);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.commands.foreground.close_window(key);
        if let Some(mut window) = self.windows.remove(&key) {
            if let Some(id) = window.window_id() {
                self.native.remove(&id);
            }
            window.close();
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self.screen_awake.close_window(key);
            self.sync_screen_awake();
        }
    }

    pub(super) fn finish_close(&mut self, key: WindowKey) {
        let registration = self.owned.get(&key).map(|owned| owned.registration.clone());
        self.retire(key);
        if let Some(registration) = registration {
            registration.closed();
        }
    }

    pub(super) fn request_close(&mut self, key: WindowKey) {
        let Some(window) = self.windows.get_mut(&key) else {
            return;
        };
        self.commands.checking_close.set(Some(key));
        let accepted = window.request_close();
        self.commands.checking_close.set(None);
        if accepted {
            self.finish_close(key);
        }
    }

    pub(super) fn consume_close_requests(&mut self) -> bool {
        let pending: Vec<_> = self
            .windows
            .iter_mut()
            .filter_map(|(&key, window)| window.take_close_request().then_some(key))
            .collect();
        let consumed = !pending.is_empty();
        for key in pending {
            self.request_close(key);
        }
        consumed
    }

    pub(super) fn exit_if_empty(&self, event_loop: &ActiveEventLoop) {
        if self.windows.is_empty()
            && self.trays.is_empty()
            && self.commands.pending.borrow().is_empty()
        {
            event_loop.exit();
        }
    }

    pub(super) fn apply_commands(&mut self, event_loop: &ActiveEventLoop) {
        let pending = self.commands.pending.take();
        for command in pending {
            match command {
                Command::Open(key, make) => {
                    let window = make(self.commands.events(key), self.clipboard.clone());
                    self.windows.insert(key, window);
                    #[cfg(any(target_os = "android", target_os = "ios"))]
                    if let Some(window) = self.windows.get_mut(&key) {
                        let state = *self.commands.application_state.borrow();
                        window.publish_application_state(state, false);
                    }
                }
                Command::Close(key) => self.request_close(key),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                Command::AddScreenAwake(key, request) => {
                    if self.windows.contains_key(&key) {
                        self.screen_awake.add(request, key);
                    }
                }
                #[cfg(any(target_os = "android", target_os = "ios"))]
                Command::RemoveScreenAwake(request) => self.screen_awake.remove(request),
                Command::OpenTray(key, tray) => {
                    self.trays.insert(key, tray);
                }
                Command::CloseTray(key) => {
                    self.trays.remove(&key);
                }
                Command::SetLocale(locale) => self.commands.locale.set_language(locale),
                Command::FollowSystemLocale => self.commands.locale.follow_system_locale(),
            }
        }
        self.consume_close_requests();
        if self.resumed {
            let keys: Vec<_> = self.windows.keys().copied().collect();
            for key in keys {
                self.mount_window(event_loop, key);
            }
            self.sync_secondary_windows(event_loop);
            self.sync_trays();
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_screen_awake();
        self.exit_if_empty(event_loop);
    }

    pub(super) fn sync_tray(&mut self, key: WindowKey) -> bool {
        let Some(tray) = self.trays.get_mut(&key) else {
            return false;
        };
        if let Err(error) = tray.sync() {
            self.error.get_or_insert(error);
            self.trays.remove(&key);
            false
        } else {
            true
        }
    }

    pub(super) fn sync_trays(&mut self) {
        if self.resumed {
            let keys: Vec<_> = self.trays.keys().copied().collect();
            for key in keys {
                self.sync_tray(key);
            }
        }
    }

    fn mount_window(&mut self, event_loop: &ActiveEventLoop, key: WindowKey) {
        let owner = self
            .owned
            .get(&key)
            .and_then(|owned| self.windows.get(&owned.owner))
            .and_then(|window| window.native_window());
        let Some(window) = self
            .windows
            .get_mut(&key)
            .filter(|window| window.window_id().is_none())
        else {
            return;
        };
        let graphics = self.graphics.get_or_insert_with(|| {
            DesktopGraphics::new(
                event_loop,
                self.commands.memory_hint.take().unwrap_or_default(),
            )
        });
        match window.resume(event_loop, graphics, owner.as_deref()) {
            Ok(id) => {
                self.native.insert(id, key);
            }
            Err(error) => {
                self.error.get_or_insert(error);
                self.finish_close(key);
            }
        }
    }

    pub(super) fn sync_secondary_windows(&mut self, event_loop: &ActiveEventLoop) {
        if !self.resumed {
            return;
        }
        let mut requested = BTreeMap::new();
        for (&owner, window) in &self.windows {
            if let Some(windows) = window.secondary_windows() {
                for registration in windows.iter() {
                    requested.insert((owner, registration.id()), registration.clone());
                }
            }
        }
        let hidden: Vec<_> = self
            .owned
            .iter()
            .filter_map(|(&key, owned)| {
                (!requested.contains_key(&(owned.owner, owned.registration.id()))).then_some(key)
            })
            .collect();
        for key in hidden {
            self.retire(key);
        }
        for owned in self.owned.values() {
            requested.remove(&(owned.owner, owned.registration.id()));
        }
        for ((owner, _), registration) in requested {
            if !self.windows.contains_key(&owner) {
                continue;
            }
            let Some(component) = registration.mount() else {
                continue;
            };
            let key = self.commands.key();
            let mut window = make_window(
                component,
                self.commands.events(key),
                self.clipboard.clone(),
                self.commands.frame_profile.clone(),
            );
            let closing = window.take_close_request();
            self.windows.insert(key, Box::new(window));
            self.owned.insert(
                key,
                OwnedWindow {
                    owner,
                    registration,
                },
            );
            if closing {
                self.request_close(key);
            }
            self.mount_window(event_loop, key);
        }
    }
}
