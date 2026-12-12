use consumer_aot::{MobileOrder, RestorationConsumer};
use serde::{Deserialize, Serialize};
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    draft: String,
    saved_count: i64,
    orders: Vec<Order>,
    routes: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Order {
    title: String,
    tags: Vec<String>,
    identifiers: Vec<i64>,
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = RestorationConsumer::new();
    let save = ui.as_weak();
    let restore = ui.as_weak();
    let links = ui.as_weak();
    let fresh = std::env::args_os().any(|argument| argument == "--fresh-session");
    desktop.on_session_state(
        move || {
            let Some(ui) = save.upgrade() else {
                return Ok(None);
            };
            save_state(&ui).map(Some)
        },
        move |bytes| {
            if fresh {
                return Ok(());
            }
            let Some(mut ui) = restore.upgrade() else {
                return Ok(());
            };
            restore_state(&mut ui, bytes)
        },
    )?;
    desktop.on_open_url(move |url| {
        if url == "xrack-session://home"
            && let Some(mut ui) = links.upgrade()
        {
            ui.invoke_open_home_from_link();
        }
    })?;
    desktop.open(ui)?;
    Ok(())
}

fn save_state(ui: &RestorationConsumer) -> Result<Vec<u8>, String> {
    let state = Snapshot {
        version: 1,
        draft: ui.get_draft(),
        saved_count: ui.get_save_count(),
        orders: ui
            .get_orders()
            .into_iter()
            .map(|order| Order {
                title: order.title,
                tags: order.tags.snapshot(),
                identifiers: order.identifiers.snapshot(),
            })
            .collect(),
        routes: ui.get_route_path(),
    };
    serde_json::to_vec(&state).map_err(|error| error.to_string())
}

fn restore_state(ui: &mut RestorationConsumer, bytes: &[u8]) -> Result<(), String> {
    let state: Snapshot = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let routes: Vec<_> = state.routes.iter().map(String::as_str).collect();
    if state.version != 1
        || !matches!(
            routes.as_slice(),
            ["home"] | ["home", "details" | "history"] | ["home", "history", "details"]
        )
    {
        return Err("This snapshot has an unsupported version or page stack.".into());
    }
    ui.set_draft(state.draft);
    ui.set_save_count(state.saved_count);
    ui.set_orders(
        state
            .orders
            .into_iter()
            .map(|order| MobileOrder {
                title: order.title,
                tags: order.tags.into(),
                identifiers: order.identifiers.into(),
            })
            .collect(),
    );
    ui.set_route_path(state.routes);
    ui.invoke_restore_navigation();
    Ok(())
}
