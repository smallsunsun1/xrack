use std::collections::BTreeSet;
use xrack_ecs::Reflect;
use xrack_runtime::native::input::normalize_key;

/// Positional buttons in a Window gamepad-changed event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Reflect)]
#[repr(i64)]
pub enum PadButton {
    #[default]
    None = 0,
    South = 1,
    East = 2,
    West = 4,
    North = 8,
    LeftShoulder = 16,
    RightShoulder = 32,
    LeftStick = 64,
    RightStick = 128,
    Menu = 256,
    Options = 512,
    Up = 1024,
    Down = 2048,
    Left = 4096,
    Right = 8192,
    LeftTrigger = 16384,
    RightTrigger = 32768,
}
impl PadButton {
    pub const ALL: [Self; 17] = [
        Self::None,
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::LeftStick,
        Self::RightStick,
        Self::Menu,
        Self::Options,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::LeftTrigger,
        Self::RightTrigger,
    ];
    pub fn from_mask(mask: i64) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.mask() == mask)
    }
    pub fn mask(self) -> i64 {
        self as i64
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Reflect)]
pub enum MovementAxis {
    #[default]
    None,
    Left,
    Right,
    Up,
    Down,
}
impl MovementAxis {
    pub const ALL: [Self; 5] = [Self::None, Self::Left, Self::Right, Self::Up, Self::Down];
    pub(super) fn vector(self) -> (f64, f64) {
        match self {
            Self::Left => (-1., 0.),
            Self::Right => (1., 0.),
            Self::Up => (0., -1.),
            Self::Down => (0., 1.),
            Self::None => (0., 0.),
        }
    }
}

/// A row can also be driven only by touch or a trusted native host.
#[derive(Clone, Debug, Default, PartialEq, Eq, Reflect)]
pub struct ActionBinding {
    pub name: String,
    pub key: String,
    pub alternate: String,
    pub button: PadButton,
    pub direction: MovementAxis,
}

impl ActionBinding {
    pub(super) fn key_mut(&mut self, alternate: bool) -> &mut String {
        if alternate {
            &mut self.alternate
        } else {
            &mut self.key
        }
    }
    pub(super) fn slot(&self, key: &str) -> Option<usize> {
        [&self.key, &self.alternate]
            .iter()
            .position(|v| *v == key || (v.len() == 1 && normalize_key(v) == key))
    }
}

pub(super) fn defaults() -> Vec<ActionBinding> {
    [
        (
            "left",
            "a",
            "ArrowLeft",
            PadButton::Left,
            MovementAxis::Left,
        ),
        (
            "right",
            "d",
            "ArrowRight",
            PadButton::Right,
            MovementAxis::Right,
        ),
        ("up", "w", "ArrowUp", PadButton::Up, MovementAxis::Up),
        (
            "down",
            "s",
            "ArrowDown",
            PadButton::Down,
            MovementAxis::Down,
        ),
        (
            "interact",
            "Space",
            "",
            PadButton::South,
            MovementAxis::None,
        ),
    ]
    .into_iter()
    .map(|(name, key, alternate, button, direction)| ActionBinding {
        name: name.into(),
        key: key.into(),
        alternate: alternate.into(),
        button,
        direction,
    })
    .collect()
}
pub(super) fn validate(bindings: &[ActionBinding]) -> Result<(), &'static str> {
    let mut names = BTreeSet::new();
    let mut keys = BTreeSet::new();
    let mut buttons = BTreeSet::new();
    let mut directions = BTreeSet::new();
    let valid = |s: &str| {
        !s.is_empty()
            && s.trim() == s
            && s.chars().count() <= 64
            && !s.chars().any(char::is_control)
    };
    for b in bindings {
        if !valid(&b.name) || !names.insert(&b.name) {
            return Err("Use a unique action name of 1 to 64 characters");
        }
        for key in [&b.key, &b.alternate] {
            if key.is_empty() {
                continue;
            }
            let key = normalize_key(key);
            if !valid(&key) || matches!(key.as_str(), "Unidentified" | "Dead") {
                return Err("Invalid action key");
            }
            if !keys.insert(key) {
                return Err("Key is already bound");
            }
        }
        if b.button != PadButton::None && !buttons.insert(b.button) {
            return Err("Gamepad button is already bound");
        }
        if b.direction != MovementAxis::None && !directions.insert(b.direction) {
            return Err("Movement direction is already bound");
        }
    }
    Ok(())
}
