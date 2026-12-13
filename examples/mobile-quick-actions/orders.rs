use app_links::Route;

pub fn link(id: &str, note: &str) -> Result<String, String> {
    Route::Order { id: id.into() }
        .url(&[("note", note)])
        .ok_or_else(|| "Invalid order shortcut".into())
}

#[derive(Debug, PartialEq)]
pub struct Destination {
    pub order: String,
    pub title: String,
}

pub fn valid_id(id: &str) -> bool {
    id.parse::<std::num::NonZeroU64>()
        .is_ok_and(|number| number.to_string() == id)
}

pub fn destination(url: &str) -> Option<Destination> {
    let link = app_links::parse(url)?;
    match link.route {
        Route::Inbox => link.query.is_empty().then(|| Destination {
            order: String::new(),
            title: "All orders".into(),
        }),
        Route::Order { id } => {
            if !valid_id(&id) {
                return None;
            }
            let title = match (link.query.len(), link.query.get("note")) {
                (0, _) => format!("Order {id}"),
                (1, Some(note)) if note.chars().count() <= 80 && !note.trim().is_empty() => {
                    format!("Order {id}: {note}")
                }
                _ => return None,
            };
            Some(Destination { order: id, title })
        }
    }
}
