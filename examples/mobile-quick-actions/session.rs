//! Opt in to restoring open orders, including editors covered by another page.
use quick_actions_ui::{AppLinksConsumer, OrderDraft};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use xrack_runtime::StackNavigation;

#[derive(Serialize, Deserialize)]
struct Session {
    version: u32,
    orders: Vec<Order>,
    shipment: bool,
    deliveries: i64,
    locked: bool,
}

#[derive(Serialize, Deserialize)]
struct Order {
    number: String,
    draft: String,
    linked_title: Option<String>,
}

pub fn save(page: &AppLinksConsumer) -> Result<Vec<u8>, String> {
    let stack = page
        .stack_snapshot("navigation")
        .ok_or("Missing order navigation")?;
    let drafts = page.get_drafts();
    let linked = page.get_linked_id();
    let orders = stack
        .routes()
        .iter()
        .zip(stack.arguments())
        .filter(|(name, _)| *name == "order")
        .map(|(_, number)| Order {
            number: number.clone(),
            draft: drafts
                .iter()
                .find(|note| note.number == *number)
                .map(|note| note.text.clone())
                .unwrap_or_default(),
            linked_title: (number == &linked).then(|| page.get_linked_title()),
        })
        .collect();
    let session = Session {
        version: 1,
        orders,
        shipment: stack.current() == Some("shipment"),
        deliveries: page.get_deliveries(),
        locked: page.get_locked(),
    };
    serde_json::to_vec(&session).map_err(|error| error.to_string())
}

pub fn restore(page: &mut AppLinksConsumer, bytes: &[u8]) -> Result<(), String> {
    let session: Session = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    // Only the inbox, a linked order, one related order and its shipment
    // are reachable. Never replay a saved URL or run an app shortcut here.
    if session.version != 1
        || !(0..i64::MAX).contains(&session.deliveries)
        || session.orders.len() > 2
        || (session.orders.is_empty() && (session.shipment || session.locked))
        || !page
            .stack_snapshot("navigation")
            .is_some_and(|stack| stack.depth() == 1 && stack.current() == Some("inbox"))
    {
        return Err("Invalid or stale order session".into());
    }
    let mut routes = vec!["inbox".to_owned()];
    let mut args = vec![String::new()];
    let mut drafts = Vec::new();
    let mut linked = None;
    let mut title = if session.deliveries == 0 {
        "No link opened"
    } else {
        "All orders"
    }
    .to_owned();
    for order in session.orders {
        // Match LineEdit.maximum-length, including combining marks and emoji.
        if !crate::orders::valid_id(&order.number)
            || order.draft.graphemes(true).nth(2048).is_some()
        {
            return Err("Invalid order in session".into());
        }
        title = format!("Order {}", order.number);
        if let Some(label) = order.linked_title {
            if linked.is_some() || label.chars().count() > 108 {
                return Err("Invalid linked order in session".into());
            }
            title = label;
            linked = Some((order.number.clone(), title.clone()));
        }
        if !order.draft.is_empty() {
            drafts.push(OrderDraft {
                number: order.number.clone(),
                text: order.draft,
            });
        }
        routes.push("order".to_owned());
        args.push(order.number);
    }
    if session.shipment {
        let number = args.last().ok_or("Missing shipment order")?;
        routes.push("shipment".to_owned());
        args.push(format!("S-{number}"));
    }
    // StackView rejects unknown pages and duplicate entries atomically.
    // Publish the saved values only after the path has been accepted.
    if routes.len() > 1
        && !page.navigate_stack(
            "navigation",
            StackNavigation::ResetToWithArguments(&routes, &args),
        )
    {
        return Err("The saved order path is no longer available".into());
    }
    let (id, label) = linked.unwrap_or_default();
    page.set_linked_id(id);
    page.set_linked_title(label);
    page.set_route(title);
    page.set_deliveries(session.deliveries);
    page.set_drafts(drafts);
    page.set_locked(session.locked);
    Ok(())
}
