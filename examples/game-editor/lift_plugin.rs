//! Separately compiled example. Studio validates the reply before publication.
fn main() -> std::io::Result<()> {
    plugin_sdk::serve(|rows| {
        Ok(vec![plugin_sdk::Change::Translate {
            ids: rows.iter().map(|row| row.id).collect(),
            delta: [0., 1.25, 0.],
        }])
    })
}
