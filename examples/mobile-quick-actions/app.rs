use xrack_platform_winit::Desktop;

mod orders;
mod session;

xrack_platform_winit::mobile_main!(setup);

#[cfg(any(target_os = "android", target_os = "ios"))]
fn setup(desktop: &Desktop) -> Result<(), String> {
    use quick_actions_ui::AppLinksConsumer;
    use xrack_platform_winit::{AppShortcut, spawn_local};

    #[cfg(feature = "xrack-mobile-live")]
    xrack_preview::initialize(desktop.application_cache_dir()?)?;
    #[cfg(feature = "xrack-mobile-live")]
    let mut page = AppLinksConsumer::try_new()?;
    #[cfg(not(feature = "xrack-mobile-live"))]
    let mut page = AppLinksConsumer::new();
    page.set_show_shortcuts(true);
    page.set_show_link_actions(false);
    page.set_show_orders(true);
    page.set_page_transition(200);
    let save = page.as_weak();
    let restore = page.as_weak();
    desktop.on_session_state(
        move || save.upgrade().map(|page| session::save(&page)).transpose(),
        move |bytes| {
            if let Some(mut page) = restore.upgrade() {
                session::restore(&mut page, bytes)?;
            }
            Ok(())
        },
    )?;
    let weak = page.as_weak();
    desktop.on_open_url(move |route| {
        let (Some(target), Some(mut page)) = (orders::destination(route), weak.upgrade()) else {
            return;
        };
        page.invoke_visit(target.order, target.title);
    })?;
    let actions = [
        (
            "order-42",
            "Review order 42",
            orders::link("42", "quick review")?,
        ),
        (
            "order-43",
            "Review order 43",
            orders::link("43", "next order")?,
        ),
    ]
    .map(|(id, title, route)| AppShortcut {
        id: id.into(),
        title: title.into(),
        route,
        subtitle: None,
    });
    let host = desktop.clone();
    let weak = page.as_weak();
    let update = move |install: bool| {
        let Some(mut page) = weak.upgrade() else {
            return;
        };
        page.set_busy(true);
        let host = host.clone();
        let weak = weak.clone();
        let actions = actions.clone();
        if let Err(error) = spawn_local(async move {
            let (actions, message) = if install {
                (actions.as_slice(), "Quick actions installed")
            } else {
                (&[][..], "Quick actions cleared")
            };
            let result = host.set_app_shortcuts(actions).await;
            if let Some(mut page) = weak.upgrade() {
                page.set_status(result.map_or_else(|error| error, |()| message.into()));
                page.set_busy(false);
            }
        }) {
            page.set_status(error.to_string());
            page.set_busy(false);
        }
    };
    let publish = update.clone();
    page.on_install_shortcuts(move || publish(true));
    page.on_clear_shortcuts(move || update(false));
    desktop.open(page)?;
    Ok(())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn setup(_: &Desktop) -> Result<(), String> {
    Err("Run the quick actions example on Android or iOS.".into())
}
