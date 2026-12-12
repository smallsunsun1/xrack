use super::{Length, PointerButton, PointerEventKind};
use pyo3::prelude::*;
use xrack_runtime as rt;

struct_value!(KeyModifiers {
    control: bool,
    shift: bool,
    alt: bool,
    meta: bool,
    primary: bool
});
struct_value!(KeyEvent {
    key: String,
    text: String,
    modifiers: KeyModifiers,
    repeat: bool
});
struct_value!(WheelEvent {
    x: Length,
    y: Length,
    delta_x: Length,
    delta_y: Length,
    lines_x: f64,
    lines_y: f64,
    is_line: bool,
    modifiers: KeyModifiers,
});
struct_value!(PointerEvent {
    kind: PointerEventKind,
    button: PointerButton,
    x: Length,
    y: Length,
    inside: bool,
    is_touch: bool,
    touch_finger_id: i64,
    modifiers: KeyModifiers,
});
struct_value!(TouchPoint {
    id: i64,
    x: Length,
    y: Length,
    start_x: Length,
    start_y: Length,
    inside: bool,
});

owned_value!(PointerButtons, rt::PointerButtons);

#[pymethods]
impl PointerButtons {
    #[new]
    fn new(buttons: Vec<PointerButton>) -> Self {
        Self(buttons.into_iter().map(rt::PointerButton::from).collect())
    }

    fn __contains__(&self, button: PointerButton) -> bool {
        self.0.contains(button.into())
    }
}

#[pyclass(frozen, eq, unsendable, skip_from_py_object, module = "xrack._native")]
#[derive(Clone, PartialEq)]
pub(super) struct TouchPoints(pub(super) rt::TouchPoints);

#[pymethods]
impl TouchPoints {
    #[new]
    fn new(points: Vec<PyRef<'_, TouchPoint>>) -> Self {
        Self(
            points
                .iter()
                .map(|point| point.0)
                .collect::<Vec<_>>()
                .into(),
        )
    }

    fn snapshot(&self) -> Vec<TouchPoint> {
        self.0.snapshot().into_iter().map(TouchPoint).collect()
    }
}
