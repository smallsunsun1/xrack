//! A standalone extension edits selected hit points using the host's numeric
//! schema. It sees no world handles, local asset paths or script bodies.
fn main() -> std::io::Result<()> {
    plugin_sdk::serve(|selection| {
        selection
            .iter()
            .filter_map(|actor| {
                let hp = actor.scalar("Attributes", "health")?;
                Some((|| {
                    let current = actor.read::<u32>("Attributes", "health")?;
                    let max = hp
                        .max
                        .as_deref()
                        .map(str::parse::<u32>)
                        .transpose()
                        .map_err(std::io::Error::other)?
                        .unwrap_or(u32::MAX);
                    actor.set("Attributes", "health", current.saturating_add(25).min(max))
                })())
            })
            .collect()
    })
}
