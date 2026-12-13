use consumer_aot::{MobileOrder, RestorationConsumer};
use serde::{Deserialize, Serialize};
use xrack_runtime::Length;

#[cfg(not(test))]
xrack_platform_winit::mobile_main!(setup);

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    draft: String,
    saved_count: i64,
    orders: Vec<Order>,
    #[serde(default)]
    routes: Vec<String>,
    #[serde(default)]
    route_arguments: Option<Vec<String>>,
    #[serde(default)]
    history_y: f64,
}

#[derive(Serialize, Deserialize)]
struct Order {
    title: String,
    tags: Vec<String>,
    identifiers: Vec<i64>,
}

#[cfg(not(test))]
fn setup(desktop: &xrack_platform_winit::Desktop) -> Result<(), String> {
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
        if let Some(link) = app_links::parse(url)
            && link.route == app_links::Route::Home
            && link.query.is_empty()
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
        route_arguments: ui
            .stack_snapshot("navigation")
            .map(|snapshot| snapshot.arguments().to_vec()),
        history_y: ui.get_history_y().0,
    };
    serde_json::to_vec(&state).map_err(|error| error.to_string())
}

fn restore_state(ui: &mut RestorationConsumer, bytes: &[u8]) -> Result<(), String> {
    let state: Snapshot = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if state.version != 1 {
        return Err("This snapshot has an unsupported version.".into());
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
    // An app update can retire a page. StackView validates the entire path
    // before applying it, independently of the restored draft and orders.
    ui.set_history_y(Length(state.history_y));
    if let Some(arguments) = state.route_arguments {
        ui.invoke_restore_entries(state.routes, arguments);
    } else {
        // Snapshots saved before page arguments only contain route IDs.
        ui.set_route_path(state.routes);
        ui.set_route_arguments(Vec::new());
        ui.invoke_restore_navigation();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_history_can_visit_the_same_page_for_different_orders() {
        let mut original = RestorationConsumer::new();
        original.invoke_restore_entries(
            ["home", "details", "details"].map(str::to_owned).to_vec(),
            ["", "57", "81"].map(str::to_owned).to_vec(),
        );
        let mut restored = RestorationConsumer::new();
        restore_state(&mut restored, &save_state(&original).unwrap()).unwrap();
        assert_eq!(restored.get_current_id(), "81");
        assert!(restored.navigate_stack("navigation", xrack_runtime::StackNavigation::Pop));
        assert_eq!(restored.get_route_path(), ["home", "details"]);
        assert_eq!(restored.get_current_id(), "57");
    }

    #[test]
    fn restoring_an_order_keeps_its_id_and_the_covered_history_filter() {
        let mut original = RestorationConsumer::new();
        original.invoke_restore_entries(
            ["home", "history", "details"].map(str::to_owned).to_vec(),
            ["", "待发", "57"].map(str::to_owned).to_vec(),
        );
        let mut restored = RestorationConsumer::new();
        restore_state(&mut restored, &save_state(&original).unwrap()).unwrap();
        assert_eq!(restored.get_current_id(), "57");
        assert_eq!(restored.get_route_arguments(), ["", "待发", "57"]);
        let bad = serde_json::json!({
            "version": 1, "draft": "still here", "saved_count": 2, "orders": [],
            "routes": ["home", "details"], "route_arguments": ["81"],
        });
        restore_state(&mut restored, bad.to_string().as_bytes()).unwrap();
        assert_eq!(restored.get_route_arguments(), ["", "待发", "57"]);
        assert_eq!(restored.get_draft(), "still here");
    }

    #[test]
    fn older_routes_preserve_the_draft_and_save_a_valid_path() {
        for (routes, expected) in [
            (vec!["home", "details"], vec!["home", "details"]),
            (
                vec!["home", "history", "details"],
                vec!["home", "history", "details"],
            ),
            (vec!["home", "retired", "details"], vec!["home"]),
            (vec!["home", "history", "history"], vec!["home"]),
            (vec!["history", "details"], vec!["home"]),
            (vec![], vec!["home"]),
        ] {
            let saved = serde_json::json!({
                "version": 1, "draft": "草稿🚀", "saved_count": 17,
                "orders": [{"title": "待发", "tags": ["重要"], "identifiers": [42]}],
                "routes": routes,
            });
            let mut ui = RestorationConsumer::new();
            restore_state(&mut ui, saved.to_string().as_bytes()).unwrap();
            let next: Snapshot = serde_json::from_slice(&save_state(&ui).unwrap()).unwrap();
            assert_eq!(next.routes, expected, "{routes:?}");
            assert_eq!(next.draft, "草稿🚀");
            assert_eq!(next.saved_count, 17);
            assert_eq!(next.orders[0].identifiers, [42]);
        }
    }

    #[test]
    fn missing_path_defaults_to_home_and_bad_data_leaves_live_state_intact() {
        let mut ui = RestorationConsumer::new();
        let saved = br#"{"version":1,"draft":"kept","saved_count":3,"orders":[]}"#;
        restore_state(&mut ui, saved).unwrap();
        assert_eq!(ui.get_route_path(), ["home"]);
        assert_eq!(ui.get_history_y(), Length(0.0));
        ui.set_history_y(Length(-1333.25));
        let before = save_state(&ui).unwrap();
        let mut restored = RestorationConsumer::new();
        restore_state(&mut restored, &before).unwrap();
        assert_eq!(restored.get_history_y(), Length(-1333.25));
        let newer = br#"{"version":2,"draft":"replacement","saved_count":7,"orders":[]}"#;
        assert!(restore_state(&mut ui, newer).is_err());
        assert!(restore_state(&mut ui, &saved[..saved.len() - 1]).is_err());
        assert_eq!(save_state(&ui).unwrap(), before);
    }
}
