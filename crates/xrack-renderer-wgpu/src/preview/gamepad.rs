use super::PreviewScene;
use serde_json::Value;
use xrack_runtime::{GamepadEvent, Vector3D};

/// Ordered gamepad snapshots from the editor, optionally preceded by a reset.
#[doc(hidden)]
pub struct GamepadInput {
    reset: bool,
    samples: Vec<GamepadEvent>,
}

impl GamepadInput {
    pub fn decode(mut input: Value) -> Result<Self, String> {
        let reset = input["reset"].as_bool().ok_or("invalid gamepad reset")?;
        let samples = input
            .get_mut("samples")
            .and_then(Value::as_array_mut)
            .filter(|samples| samples.len() <= 128)
            .ok_or("invalid gamepad batch")?;
        let samples = samples
            .iter_mut()
            .map(decode_sample)
            .collect::<Result<_, _>>()?;
        Ok(Self { reset, samples })
    }
}

fn decode_sample(sample: &mut Value) -> Result<GamepadEvent, String> {
    let device = sample["device"]
        .as_i64()
        .filter(|id| (1..=32).contains(id))
        .ok_or("invalid gamepad device")?;
    if !sample["connected"]
        .as_bool()
        .ok_or("invalid gamepad connection")?
    {
        return Ok(GamepadEvent::disconnected(device));
    }
    let mut pair = |name: &str, min: f64| -> Result<[f64; 2], String> {
        let axes: [f64; 2] = serde_json::from_value(
            sample
                .get_mut(name)
                .ok_or_else(|| format!("missing gamepad {name}"))?
                .take(),
        )
        .map_err(|_| format!("invalid gamepad {name}"))?;
        if !axes.into_iter().all(|axis| (min..=1.0).contains(&axis)) {
            return Err(format!("invalid gamepad {name}"));
        }
        Ok(axes)
    };
    let [lx, ly] = pair("left", -1.0)?;
    let [rx, ry] = pair("right", -1.0)?;
    let [left_trigger, right_trigger] = pair("triggers", 0.0)?;
    let buttons = sample["buttons"]
        .as_i64()
        .filter(|mask| (0..=i64::from(u16::MAX)).contains(mask))
        .ok_or("invalid gamepad buttons")?;
    Ok(GamepadEvent {
        device,
        connected: true,
        left_stick: Vector3D::new(lx, ly, 0.0),
        right_stick: Vector3D::new(rx, ry, 0.0),
        buttons,
        left_trigger,
        right_trigger,
    })
}

impl PreviewScene {
    #[doc(hidden)]
    pub fn accepts_gamepad(&self) -> bool {
        self.window_status.active && !self.window_closed && self.component.accepts_gamepad()
    }

    #[doc(hidden)]
    pub fn gamepad_input(&mut self, input: GamepadInput) -> bool {
        if !self.accepts_gamepad() {
            return false;
        }
        let mut changed = input.reset && self.release_gamepads();
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        for event in input.samples {
            let deliver = if event.connected {
                self.gamepads.insert(event.device, event) != Some(event)
            } else {
                self.gamepads.remove(&event.device).is_some()
            };
            if deliver {
                self.component.gamepad_changed(event);
                changed = true;
            }
        }
        changed
    }

    /// Neutralize inputs saved in the root properties of a reloaded preview.
    #[doc(hidden)]
    pub fn release_restored_gamepads(&mut self, previous: &Self) {
        if self.accepts_gamepad() {
            self.gamepads.clone_from(&previous.gamepads);
            self.release_gamepads();
        }
    }

    pub(super) fn release_gamepads(&mut self) -> bool {
        if self.gamepads.is_empty() {
            return false;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        for (device, _) in std::mem::take(&mut self.gamepads) {
            self.component
                .gamepad_changed(GamepadEvent::disconnected(device));
        }
        true
    }
}
