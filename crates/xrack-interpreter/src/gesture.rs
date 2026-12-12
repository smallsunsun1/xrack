use std::{cell::RefCell, collections::BTreeMap};
use xrack_mlir::OperationKind;
use xrack_runtime::{ScaleRotateHandle, SwipeHandle, Value};

#[derive(Clone, Copy)]
pub(crate) enum Metric {
    Swiping,
    PressedX,
    PressedY,
    CurrentX,
    CurrentY,
    Active,
    Scale,
    Rotation,
    CenterX,
    CenterY,
}

impl Metric {
    pub(crate) fn parse(operation: OperationKind, name: &str) -> Option<Self> {
        Some(match (operation, name) {
            (OperationKind::SwipeRead, "swiping") => Self::Swiping,
            (OperationKind::SwipeRead, "pressed-x") => Self::PressedX,
            (OperationKind::SwipeRead, "pressed-y") => Self::PressedY,
            (OperationKind::SwipeRead, "current-x") => Self::CurrentX,
            (OperationKind::SwipeRead, "current-y") => Self::CurrentY,
            (OperationKind::ScaleRotateRead, "active") => Self::Active,
            (OperationKind::ScaleRotateRead, "scale") => Self::Scale,
            (OperationKind::ScaleRotateRead, "rotation") => Self::Rotation,
            (OperationKind::ScaleRotateRead, "center-x") => Self::CenterX,
            (OperationKind::ScaleRotateRead, "center-y") => Self::CenterY,
            _ => return None,
        })
    }
}

#[derive(Default)]
pub(crate) struct Handles {
    swipes: RefCell<BTreeMap<String, SwipeHandle>>,
    scale_rotate: RefCell<BTreeMap<String, ScaleRotateHandle>>,
}

impl Handles {
    pub(crate) fn swipe(&self, key: &str) -> SwipeHandle {
        self.swipes
            .borrow_mut()
            .entry(key.into())
            .or_default()
            .clone()
    }

    pub(crate) fn scale_rotate(&self, key: &str) -> ScaleRotateHandle {
        self.scale_rotate
            .borrow_mut()
            .entry(key.into())
            .or_default()
            .clone()
    }

    pub(crate) fn read(&self, key: &str, metric: Metric) -> Value {
        match metric {
            Metric::Swiping => self.swipe(key).swiping().into(),
            Metric::PressedX => self.swipe(key).pressed_x().into(),
            Metric::PressedY => self.swipe(key).pressed_y().into(),
            Metric::CurrentX => self.swipe(key).current_x().into(),
            Metric::CurrentY => self.swipe(key).current_y().into(),
            Metric::Active => self.scale_rotate(key).active().into(),
            Metric::Scale => self.scale_rotate(key).scale().into(),
            Metric::Rotation => self.scale_rotate(key).rotation().into(),
            Metric::CenterX => self.scale_rotate(key).center_x().into(),
            Metric::CenterY => self.scale_rotate(key).center_y().into(),
        }
    }
}
