//! Semantic touch feedback supplied by the mobile host.

/// System touch feedback associated with a user interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum HapticFeedback {
    Selection = 0,
    LightImpact = 1,
    MediumImpact = 2,
    HeavyImpact = 3,
    Success = 4,
    Warning = 5,
    Error = 6,
}

impl HapticFeedback {
    /// Convert the stable native SDK value to a feedback request.
    #[doc(hidden)]
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Selection),
            1 => Some(Self::LightImpact),
            2 => Some(Self::MediumImpact),
            3 => Some(Self::HeavyImpact),
            4 => Some(Self::Success),
            5 => Some(Self::Warning),
            6 => Some(Self::Error),
            _ => None,
        }
    }
}

#[cfg(target_os = "android")]
pub(super) fn android(app: &android_activity::AndroidApp, feedback: HapticFeedback) {
    use jni::{jni_sig, jni_str, objects::JValue};

    let _ = crate::android::directory::with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("performXrackHapticFeedback"),
            jni_sig!("(I)V"),
            &[JValue::Int(feedback as i32)],
        )?;
        Ok(())
    });
}

#[cfg(target_os = "ios")]
pub(super) fn ios(view: &objc2_ui_kit::UIView, feedback: HapticFeedback) -> bool {
    use objc2_foundation::MainThreadMarker;
    use objc2_ui_kit::{
        UIApplication, UIApplicationState, UIImpactFeedbackGenerator, UIImpactFeedbackStyle,
        UINotificationFeedbackGenerator, UINotificationFeedbackType, UISceneActivationState,
        UISelectionFeedbackGenerator,
    };

    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    // SAFETY: UIKit owns the view hierarchy and this call runs on its main thread.
    unsafe {
        let Some(window) = view.window() else {
            return false;
        };
        if !window.isKeyWindow()
            || !window.windowScene().map_or_else(
                || {
                    UIApplication::sharedApplication(main).applicationState()
                        == UIApplicationState::Active
                },
                |scene| scene.activationState() == UISceneActivationState::ForegroundActive,
            )
        {
            return false;
        }
        match feedback {
            HapticFeedback::Selection => {
                UISelectionFeedbackGenerator::feedbackGeneratorForView(view).selectionChanged()
            }
            HapticFeedback::LightImpact => {
                UIImpactFeedbackGenerator::feedbackGeneratorWithStyle_forView(
                    UIImpactFeedbackStyle::Light,
                    view,
                )
                .impactOccurred()
            }
            HapticFeedback::MediumImpact => {
                UIImpactFeedbackGenerator::feedbackGeneratorWithStyle_forView(
                    UIImpactFeedbackStyle::Medium,
                    view,
                )
                .impactOccurred()
            }
            HapticFeedback::HeavyImpact => {
                UIImpactFeedbackGenerator::feedbackGeneratorWithStyle_forView(
                    UIImpactFeedbackStyle::Heavy,
                    view,
                )
                .impactOccurred()
            }
            HapticFeedback::Success => {
                UINotificationFeedbackGenerator::feedbackGeneratorForView(view)
                    .notificationOccurred(UINotificationFeedbackType::Success)
            }
            HapticFeedback::Warning => {
                UINotificationFeedbackGenerator::feedbackGeneratorForView(view)
                    .notificationOccurred(UINotificationFeedbackType::Warning)
            }
            HapticFeedback::Error => {
                UINotificationFeedbackGenerator::feedbackGeneratorForView(view)
                    .notificationOccurred(UINotificationFeedbackType::Error)
            }
        }
    }
    true
}

/// Send feedback from a UIKit SDK host.
///
/// # Safety
/// `view` must designate a live `UIView` for the duration of this call.
#[cfg(target_os = "ios")]
#[doc(hidden)]
pub unsafe fn embedded_ios_haptic_feedback(
    view: std::ptr::NonNull<std::ffi::c_void>,
    feedback: HapticFeedback,
) -> bool {
    if objc2_foundation::MainThreadMarker::new().is_none() {
        return false;
    }
    // SAFETY: The caller supplies a UIKit view that stays alive on the main thread.
    ios(
        unsafe { view.cast::<objc2_ui_kit::UIView>().as_ref() },
        feedback,
    )
}
