//! Native orientation preferences for a mobile application window.

/// Orientation supported by the current page. The operating system decides
/// whether its window can rotate, independently of the XRack content size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum ScreenOrientation {
    /// Restore the host's normal rotation policy.
    #[default]
    System = 0,
    Portrait = 1,
    Landscape = 2,
}

#[cfg(target_os = "android")]
pub(crate) fn apply_android(
    app: &android_activity::AndroidApp,
    orientation: ScreenOrientation,
) -> Result<(), String> {
    use jni::{jni_sig, jni_str, objects::JValue};

    crate::android::directory::with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("setXrackScreenOrientation"),
            jni_sig!("(I)V"),
            &[JValue::Int(orientation as i32)],
        )?;
        Ok(())
    })
}

#[cfg(target_os = "ios")]
pub(crate) fn apply_ios(window: &winit::window::Window, orientation: ScreenOrientation) {
    use block2::RcBlock;
    use objc2::ClassType;
    use objc2_foundation::{MainThreadMarker, NSError};
    use objc2_ui_kit::{
        UIApplication, UIInterfaceOrientation, UIInterfaceOrientationMask,
        UIWindowSceneGeometryPreferencesIOS,
    };
    use std::ptr::NonNull;
    use winit::platform::ios::{ValidOrientations, WindowExtIOS};

    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let Some(native) = crate::ios::view(window).and_then(|view| view.window()) else {
        return;
    };
    let (valid, requested) = match orientation {
        ScreenOrientation::System => (
            ValidOrientations::LandscapeAndPortrait,
            UIInterfaceOrientationMask::All,
        ),
        ScreenOrientation::Portrait => (
            ValidOrientations::Portrait,
            UIInterfaceOrientationMask::Portrait | UIInterfaceOrientationMask::PortraitUpsideDown,
        ),
        ScreenOrientation::Landscape => (
            ValidOrientations::Landscape,
            UIInterfaceOrientationMask::Landscape,
        ),
    };
    // SAFETY: UIKit objects and their orientation policy are accessed on the main thread.
    unsafe {
        let configured = UIApplication::sharedApplication(main)
            .supportedInterfaceOrientationsForWindow(Some(&native));
        if !requested.intersects(configured) {
            eprintln!(
                "XRack iOS screen orientation is disabled by the application's orientation policy"
            );
            return;
        }
        window.set_valid_orientations(valid);
        let Some(controller) = native.rootViewController() else {
            return;
        };
        controller.setNeedsUpdateOfSupportedInterfaceOrientations();
        let Some(scene) = native.windowScene() else {
            return;
        };
        let current = scene.interfaceOrientation();
        let allowed = controller.supportedInterfaceOrientations() & configured;
        if orientation == ScreenOrientation::System
            || (current != UIInterfaceOrientation::Unknown
                && u32::try_from(current.0)
                    .ok()
                    .and_then(|bit| 1usize.checked_shl(bit))
                    .is_some_and(|bit| allowed.contains(UIInterfaceOrientationMask(bit))))
        {
            return;
        }
        let preferences = UIWindowSceneGeometryPreferencesIOS::initWithInterfaceOrientations(
            UIWindowSceneGeometryPreferencesIOS::alloc(),
            allowed,
        );
        let rejected = RcBlock::new(|error: NonNull<NSError>| {
            eprintln!(
                "XRack iOS screen orientation: {}",
                error.as_ref().localizedDescription()
            );
        });
        scene.requestGeometryUpdateWithPreferences_errorHandler(&preferences, Some(&rejected));
    }
}
