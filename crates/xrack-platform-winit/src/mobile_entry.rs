/// Define the native Android and iOS entry points for an XRack application.
///
/// The setup function takes `&Desktop` and returns `Result<(), String>`.
/// Android invokes the entry through `XRackActivity`, and iOS uses XRack's C entry shim.
#[macro_export]
macro_rules! mobile_main {
    ($setup:path $(,)?) => {
        #[cfg(target_os = "android")]
        #[unsafe(no_mangle)]
        fn android_main(activity: $crate::AndroidApp) {
            if let Err(error) = $crate::run_android(activity, $setup) {
                ::std::eprintln!("XRack application failed: {error}");
            }
        }

        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub extern "C" fn xrack_ios_main() -> i32 {
            match $crate::run_desktop($setup) {
                Ok(()) => 0,
                Err(error) => {
                    ::std::eprintln!("XRack application failed: {error}");
                    1
                }
            }
        }
    };
}
