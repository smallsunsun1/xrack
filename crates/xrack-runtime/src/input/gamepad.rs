use crate::scene3d::Vector3D;

/// Snapshot delivered to a window that declares a `gamepad-changed` handler.
/// Stick axes are unitless, with right and down positive. Trigger values are 0–1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GamepadEvent {
    pub device: i64,
    pub connected: bool,
    pub left_stick: Vector3D,
    pub right_stick: Vector3D,
    pub buttons: i64,
    pub left_trigger: f64,
    pub right_trigger: f64,
}

impl GamepadEvent {
    pub fn disconnected(device: i64) -> Self {
        Self {
            device,
            ..Self::default()
        }
    }
}
