use crate::ItemKind;
use crate::{KeyModifiers, Length};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragAction {
    #[default]
    None,
    Copy,
    Move,
    Link,
}

impl KeyModifiers {
    #[doc(hidden)]
    pub fn drag_action(self) -> Option<DragAction> {
        match (self.control, self.shift) {
            (false, false) => None,
            (true, false) => Some(DragAction::Copy),
            (false, true) => Some(DragAction::Move),
            (true, true) => Some(DragAction::Link),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DragEvent {
    Started,
    Finished(DragAction),
    Entered { data: String, action: DragAction },
    FilesEntered(Arc<[String]>),
    Moved { x: Length, y: Length },
    Exited,
    Dropped { data: String, action: DragAction },
    FilesDropped(Arc<[String]>),
    FilesFailed(String),
}

/// Borrowed arguments for a DSL drag handler.
#[doc(hidden)]
pub enum DragArguments<'a> {
    None,
    Action(DragAction),
    Data(&'a str, DragAction),
    Files(&'a [String]),
    Message(&'a str),
    Position(Length, Length),
}

impl DragArguments<'_> {
    /// Convert a drag notification to the shared callback ABI.
    pub fn into_values(self) -> Vec<crate::Value> {
        use crate::Value;
        match self {
            Self::None => vec![],
            Self::Action(action) => vec![action.into()],
            Self::Data(data, action) => {
                vec![data.to_owned().into(), action.into()]
            }
            Self::Files(paths) => {
                vec![Value::StringModel(paths.to_vec().into())]
            }
            Self::Message(message) => vec![message.to_owned().into()],
            Self::Position(x, y) => vec![x.into(), y.into()],
        }
    }
}

impl DragEvent {
    #[doc(hidden)]
    pub fn notification(&self) -> (&'static str, DragArguments<'_>) {
        use DragArguments::*;
        match self {
            Self::Started => ("drag-started", None),
            Self::Finished(action) => ("drag-finished", Action(*action)),
            Self::Entered { data, action } => ("entered", Data(data, *action)),
            Self::Dropped { data, action } => ("dropped", Data(data, *action)),
            Self::FilesEntered(paths) => ("files-entered", Files(paths)),
            Self::FilesDropped(paths) => ("files-dropped", Files(paths)),
            Self::FilesFailed(message) => ("files-failed", Message(message)),
            Self::Moved { x, y } => ("position-changed", Position(*x, *y)),
            Self::Exited => ("exited", None),
        }
    }

    #[doc(hidden)]
    pub fn target_kind(&self) -> ItemKind {
        match self {
            Self::Started | Self::Finished(_) => ItemKind::DragArea,
            _ => ItemKind::DropArea,
        }
    }

    #[doc(hidden)]
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Exited | Self::Finished(_))
    }
}

pub fn is_drag_area(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::DragArea | ItemKind::DropArea)
}
