//! Single ABI library for the desktop C++ SDK and the iOS framework.
mod c;

#[cfg(target_os = "ios")]
mod mobile {
    mod ios;
}
