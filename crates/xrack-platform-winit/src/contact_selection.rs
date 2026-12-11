//! The contact data explicitly selected in a system picker.

/// Which contact property the user can select.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContactField {
    Phone,
    Email,
}

/// A display name and the selected property, copied out of the picker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelectedContact {
    pub name: String,
    pub value: String,
}

pub(crate) type Selection = Result<Option<SelectedContact>, String>;

pub(crate) struct Request {
    pub(crate) field: ContactField,
    pub(crate) reply: tokio::sync::oneshot::Sender<Selection>,
}
