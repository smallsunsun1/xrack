//! Return a valid edit followed by one outside the selection. The host must
//! reject the entire transaction, including the first rename.
use plugin_sdk::Change;

fn main() -> std::io::Result<()> {
    plugin_sdk::serve(|_| {
        Ok(vec![
            Change::Rename {
                id: 1,
                label: "First".into(),
            },
            Change::Rename {
                id: 2,
                label: "Other".into(),
            },
        ])
    })
}
