use signin_ui::BrowserSignIn;
use std::{cell::RefCell, rc::Rc};
use xrack_platform_winit::{
    Desktop,
    oauth::{AuthorizationResponse, BrowserAuthorization},
    spawn_local,
};

xrack_platform_winit::mobile_main!(setup);

const ENDPOINT: &str = "https://localhost:9443/authorize";

fn setup(desktop: &Desktop) -> Result<(), String> {
    let redirect = app_links::Route::SignIn
        .url(&[])
        .ok_or("Missing sign-in route")?;
    let page = BrowserSignIn::new();
    let weak = page.as_weak();
    let window = desktop.open(page)?;
    let mut page = weak.upgrade().ok_or("The sign-in page closed.")?;
    let pending = Rc::new(RefCell::new(None::<BrowserAuthorization>));
    let active = pending.clone();
    let callback_ui = weak.clone();
    desktop.on_open_url(move |link| {
        let mut current = active.borrow_mut();
        let Some(response) = current.as_mut().and_then(|flow| flow.receive(link)) else {
            return;
        };
        current.take();
        if let Some(mut page) = callback_ui.upgrade() {
            let message = match response {
                AuthorizationResponse::Code(_) => "Authorization code received",
                AuthorizationResponse::Denied(_) => "Authorization declined",
            };
            page.set_status(message.into());
            page.set_waiting(false);
        }
    })?;

    let canceled = pending.clone();
    let cancel_ui = weak.clone();
    page.on_cancel(move || {
        canceled.borrow_mut().take();
        if let Some(mut page) = cancel_ui.upgrade() {
            page.set_waiting(false);
            page.set_status("Sign-in canceled".into());
        }
    });
    page.on_begin(move || {
        let Some(mut page) = weak.upgrade() else {
            return;
        };
        let flow = match BrowserAuthorization::begin(ENDPOINT, "xrack-demo", &redirect, "read") {
            Ok(flow) => flow,
            Err(error) => {
                page.set_status(error.into());
                return;
            }
        };
        let url = flow.authorization_url().to_owned();
        pending.replace(Some(flow));
        page.set_waiting(true);
        page.set_status("Waiting for the browser".into());
        let pending_in_task = pending.clone();
        let weak = weak.clone();
        let window = window.clone();
        if let Err(error) = spawn_local(async move {
            if matches!(window.open_external_url(&url).await, Ok(true)) {
                return;
            }
            let mut active = pending_in_task.borrow_mut();
            if active
                .as_ref()
                .is_some_and(|flow| flow.authorization_url() == url)
            {
                active.take();
                if let Some(mut page) = weak.upgrade() {
                    page.set_waiting(false);
                    page.set_status("Could not open the system browser".into());
                }
            }
        }) {
            pending.borrow_mut().take();
            page.set_waiting(false);
            page.set_status(error.to_string());
        }
    });
    Ok(())
}
