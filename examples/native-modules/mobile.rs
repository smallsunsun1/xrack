use native_modules_ui::BrowserDemo;
use xrack_platform_winit::{Desktop, WebView, WebViewOptions};

fn attach(desktop: &Desktop) -> Result<WebView, String> {
    let window = desktop.open(BrowserDemo::new())?;
    window.attach_web_view(WebViewOptions {
        anchor: "browser-slot".into(),
        url: "https://example.org/".into(),
        enable_messages: false,
    })
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(activity: xrack_platform_winit::AndroidApp) {
    let mut web_view = None;
    if let Err(error) = xrack_platform_winit::run_android(activity, |desktop| {
        web_view = Some(attach(desktop)?);
        Ok(())
    }) {
        eprintln!("XRack WebView failed: {error}");
    }
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub extern "C" fn xrack_ios_main() -> i32 {
    let mut web_view = None;
    match xrack_platform_winit::run_desktop(|desktop| {
        web_view = Some(attach(desktop)?);
        Ok(())
    }) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("XRack WebView failed: {error}");
            1
        }
    }
}
