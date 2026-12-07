//! Appearance and visibility preferences for the mobile operating system's bars.

/// Foreground appearance for system icons and text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum SystemBarContent {
    /// Follow the native window's appearance.
    #[default]
    System,
    Light,
    Dark,
}

/// System bar preferences for an Android or iOS window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobileSystemBars {
    pub status_bar_visible: bool,
    /// Shows the Android navigation bar, or keeps the iOS home indicator visible.
    /// On iOS a false value requests UIKit's automatic hiding behavior.
    pub navigation_bar_visible: bool,
    pub content: SystemBarContent,
}

impl Default for MobileSystemBars {
    fn default() -> Self {
        Self {
            status_bar_visible: true,
            navigation_bar_visible: true,
            content: SystemBarContent::System,
        }
    }
}

#[cfg(target_os = "ios")]
pub(crate) fn apply_ios(window: &winit::window::Window, options: MobileSystemBars) {
    use winit::platform::ios::{StatusBarStyle, WindowExtIOS};

    let style = match options.content {
        SystemBarContent::System => StatusBarStyle::Default,
        SystemBarContent::Light => StatusBarStyle::LightContent,
        SystemBarContent::Dark => StatusBarStyle::DarkContent,
    };
    window.set_preferred_status_bar_style(style);
    window.set_prefers_status_bar_hidden(!options.status_bar_visible);
    window.set_prefers_home_indicator_hidden(!options.navigation_bar_visible);
}

#[cfg(target_os = "android")]
pub(crate) fn apply_android(
    app: &android_activity::AndroidApp,
    options: MobileSystemBars,
) -> Result<(), String> {
    use jni::{jni_sig, jni_str, objects::JValue};

    crate::android::directory::with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("setXrackSystemBars"),
            jni_sig!("(ZZI)V"),
            &[
                JValue::Bool(options.status_bar_visible),
                JValue::Bool(options.navigation_bar_visible),
                JValue::Int(options.content as i32),
            ],
        )?;
        Ok(())
    })
}
