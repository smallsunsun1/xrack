use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Requests(BTreeMap<u64, u64>);

impl Requests {
    pub(crate) fn add(&mut self, request: u64, window: u64) {
        self.0.insert(request, window);
    }

    pub(crate) fn remove(&mut self, request: u64) {
        self.0.remove(&request);
    }

    pub(crate) fn close_window(&mut self, window: u64) {
        self.0.retain(|_, owner| *owner != window);
    }

    pub(crate) fn effective(&self, active: bool) -> bool {
        active && !self.0.is_empty()
    }
}

#[cfg(target_os = "android")]
pub(crate) struct IdleTimer {
    app: android_activity::AndroidApp,
    awake: bool,
}

#[cfg(target_os = "android")]
impl IdleTimer {
    pub(crate) fn new(app: android_activity::AndroidApp) -> Self {
        Self { app, awake: false }
    }

    pub(crate) fn set_awake(&mut self, awake: bool) -> Result<(), String> {
        use jni::{jni_sig, jni_str, objects::JValue};

        if self.awake != awake {
            crate::android::directory::with_activity(&self.app, |env, activity| {
                env.call_method(
                    activity,
                    jni_str!("setXrackScreenAwake"),
                    jni_sig!("(Z)V"),
                    &[JValue::Bool(awake)],
                )?
                .v()
            })?;
            self.awake = awake;
        }
        Ok(())
    }
}

#[cfg(target_os = "ios")]
#[derive(Default)]
pub(crate) struct IdleTimer {
    previous: Option<bool>,
}

#[cfg(target_os = "ios")]
impl IdleTimer {
    pub(crate) fn set_awake(&mut self, awake: bool) -> Result<(), String> {
        if self.previous.is_some() == awake {
            return Ok(());
        }
        let main = objc2_foundation::MainThreadMarker::new()
            .ok_or("The iOS idle timer requires the main thread.")?;
        // SAFETY: The main-thread marker ensures access to UIKit on its owning thread.
        unsafe {
            let app = objc2_ui_kit::UIApplication::sharedApplication(main);
            if awake {
                self.previous = Some(app.isIdleTimerDisabled());
                app.setIdleTimerDisabled(true);
            } else if let Some(previous) = self.previous.take() {
                app.setIdleTimerDisabled(previous);
            }
        }
        Ok(())
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
impl Drop for IdleTimer {
    fn drop(&mut self) {
        let _ = self.set_awake(false);
    }
}

#[cfg(test)]
mod tests {
    use super::Requests;

    #[test]
    fn keeps_independent_requests_until_release_or_window_close() {
        let mut requests = Requests::default();
        requests.add(11, 1);
        requests.add(12, 1);
        requests.add(21, 2);
        requests.remove(11);
        assert!(requests.effective(true));
        assert!(!requests.effective(false));

        // Returning to the foreground restores the outstanding requests.
        assert!(requests.effective(true));
        requests.close_window(1);
        assert!(requests.effective(true));
        requests.remove(21);
        assert!(!requests.effective(true));

        requests.add(31, 3);
        requests.remove(12);
        assert!(requests.effective(true));
        requests.close_window(3);
        assert!(!requests.effective(true));
    }
}
