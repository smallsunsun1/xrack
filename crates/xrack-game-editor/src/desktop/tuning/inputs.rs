//! Author one actor's reflected action table. The monitor owns an isolated
//! copy so testing a control cannot move an actor or touch the undo stack.
use super::{Editor, PluginEvent, Studio, history, invalid};
use crate::{
    play,
    studio_ui::{ActionForm, ActionRow},
};
use std::io;
use xrack_ecs::Inspection;
use xrack_game::{
    activity::{ActionBinding, BindingConflict, InputActions, MovementAxis, PadButton},
    map::WorldMap,
    navigation::TopDownController,
};
use xrack_runtime::GamepadEvent;

const NAME: &str = "InputActions";
const MOVER: &str = "TopDownController";

pub(super) struct Inputs {
    actor: u32,
    slot: usize,
    monitor: Option<InputActions>,
}

fn load(map: &WorldMap, actor: u32) -> io::Result<Option<InputActions>> {
    if !map.objects.iter().any(|p| p.id == actor) {
        return Err(invalid("Select a local input actor"));
    }
    if !map
        .scene
        .components(actor)
        .is_some_and(|c| c.contains_key(NAME))
    {
        return Ok(None);
    }
    let table = play::read::<InputActions>(map, actor, NAME)
        .ok_or_else(|| invalid("Invalid input bindings"))?;
    table.validate().map_err(invalid)?;
    Ok(Some(table))
}

impl Inputs {
    pub(super) fn open(map: &WorldMap, actor: u32, ui: &mut Studio) -> io::Result<Self> {
        let mut input = Self {
            actor,
            slot: 0,
            monitor: None,
        };
        input.publish(map, ui)?;
        ui.set_input_swap(false);
        ui.set_input_open(true);
        Ok(input)
    }

    fn publish(&mut self, map: &WorldMap, ui: &mut Studio) -> io::Result<()> {
        let object = map
            .objects
            .iter()
            .find(|o| o.id == self.actor)
            .ok_or_else(|| invalid("The selected actor is no longer in the scene"))?;
        let saved = load(map, self.actor)?;
        let controller = play::read::<TopDownController>(map, self.actor, MOVER);
        let settings = controller.unwrap_or_default();
        let attached = saved.is_some();
        let state = saved.unwrap_or_default();
        self.slot = self.slot.min(state.bindings().len().saturating_sub(1));
        let selected = state.bindings().get(self.slot);
        let mut form = ActionForm {
            actor: self.actor.into(),
            multiple: map.objects.len() > 1,
            label: map.label(self.actor).unwrap_or(&object.kind).into(),
            attached,
            direct: controller.is_some_and(|v| v.enabled),
            speed: settings.speed.into(),
            radius: settings.radius.into(),
            testing: self.monitor.is_some(),
            index: self.slot as i64,
            dead_zone: state.dead_zone().into(),
            rows: Self::rows(&state).into(),
            ..Default::default()
        };
        ui.set_input_capture(0);
        ui.set_input_name(selected.map(|b| b.name.clone()).unwrap_or_default());
        if let Some(test) = &mut self.monitor {
            Self::sample(test, &mut form);
        }
        ui.set_input_form(form);
        Ok(())
    }

    fn rows(state: &InputActions) -> Vec<ActionRow> {
        state
            .bindings()
            .iter()
            .enumerate()
            .map(|(slot, b)| ActionRow {
                slot: slot as i64,
                name: b.name.clone(),
                primary: b.key.clone(),
                alternate: b.alternate.clone(),
                pad: PadButton::ALL
                    .iter()
                    .position(|p| *p == b.button)
                    .unwrap_or_default() as i64,
                direction: b.direction as i64,
                held: state.held(&b.name),
            })
            .collect()
    }

    fn sample(input: &mut InputActions, form: &mut ActionForm) {
        let frame = input.consume();
        form.move_x = frame.movement.x;
        form.move_z = frame.movement.z;
        if frame.pressed != 0 || frame.released != 0 {
            form.rows = Self::rows(input).into();
        }
    }

    pub(super) fn observe(&mut self, ui: &mut Studio, pad: Option<GamepadEvent>) {
        if let Some(test) = &mut self.monitor {
            if let Some(event) = pad {
                test.gamepad(event);
            } else {
                test.release_all();
            }
            let mut form = ui.get_input_form();
            Self::sample(test, &mut form);
            ui.set_input_form(form);
        }
    }

    pub(super) fn action(
        &mut self,
        editor: &mut Editor,
        ui: &mut Studio,
        verb: &str,
        key: i64,
        value: &str,
    ) -> io::Result<()> {
        if verb == "watch" {
            self.monitor = if self.monitor.is_some() {
                None
            } else {
                Some(load(editor.doc.current(), self.actor)?.unwrap_or_default())
            };
            return self.publish(editor.doc.current(), ui);
        }
        if let Some(test) = &mut self.monitor {
            if !matches!(verb, "down" | "up") {
                return Err(invalid("Stop testing before editing controls"));
            }
            test.key(value, verb == "down");
            let mut form = ui.get_input_form();
            Self::sample(test, &mut form);
            ui.set_input_form(form);
            return Ok(());
        }
        if verb == "actor" {
            let map = editor.doc.current();
            let old = map
                .objects
                .iter()
                .position(|o| o.id == self.actor)
                .ok_or_else(|| invalid("Input actor is missing"))?;
            let index = (old as i64 + key.signum()).rem_euclid(map.objects.len() as i64) as usize;
            let mut next = Self {
                actor: map.objects[index].id,
                slot: 0,
                monitor: None,
            };
            next.publish(map, ui)?;
            ui.set_input_swap(false);
            *self = next;
            return Ok(());
        }
        if matches!(verb, "undo" | "redo") {
            history(editor, ui, verb)?;
            return self.publish(editor.doc.current(), ui);
        }
        let saved = load(editor.doc.current(), self.actor)?;
        if saved.is_none() && verb != "attach" {
            return Err(invalid("Attach input actions before editing"));
        }
        let mut table = saved.unwrap_or_default();
        let mut controller =
            play::read::<TopDownController>(editor.doc.current(), self.actor, MOVER);
        let policy = if ui.get_input_swap() {
            BindingConflict::Swap
        } else {
            BindingConflict::Reject
        };
        let mut rows = table.bindings().to_vec();
        let original_action = rows.get(self.slot).map(|a| a.name.clone());
        let selected = || invalid("Select an input action");
        let name = || {
            rows.get(self.slot)
                .map(|b| b.name.as_str())
                .ok_or_else(selected)
        };
        let mut next = self.slot;
        match verb {
            "attach" => {}
            "direct" => {
                controller = match controller {
                    Some(enabled) if enabled.enabled => None,
                    Some(disabled) => Some(TopDownController {
                        enabled: true,
                        ..disabled
                    }),
                    None => Some(TopDownController::default()),
                };
            }
            "speed" | "radius" => {
                let drive = controller
                    .as_mut()
                    .ok_or_else(|| invalid("Enable top-down movement first"))?;
                match (verb, key) {
                    ("speed", 1..=10000) => drive.speed = key as u16,
                    ("radius", 0..=1000) => drive.radius = key as u16,
                    _ => return Err(invalid("Invalid movement setting")),
                }
            }
            "pick" if (0..rows.len() as i64).contains(&key) => {
                self.slot = key as usize;
                return self.publish(editor.doc.current(), ui);
            }
            "primary" | "alternate" => {
                table
                    .rebind_key(name()?, verb == "alternate", value, policy)
                    .map_err(invalid)?;
            }
            "pad" | "pad-choice" => {
                let button = if verb == "pad" {
                    PadButton::from_mask(key)
                } else {
                    PadButton::ALL.get(key as usize).copied()
                }
                .ok_or_else(|| invalid("Press a single gamepad button"))?;
                table
                    .rebind_button(name()?, button, policy)
                    .map_err(invalid)?;
            }
            "dead-zone" => {
                let percent = u8::try_from(key).map_err(|_| invalid("Invalid stick dead zone"))?;
                table = InputActions::new(rows, percent).map_err(invalid)?;
            }
            "add" | "rename" | "remove" | "direction" => {
                let edited = ui.get_input_name();
                let title = edited.trim();
                match verb {
                    "add" => {
                        next = rows.len();
                        rows.push(ActionBinding {
                            name: title.into(),
                            ..Default::default()
                        });
                    }
                    "remove" => {
                        name()?;
                        rows.remove(self.slot);
                    }
                    "rename" => {
                        rows.get_mut(self.slot).ok_or_else(selected)?.name = title.into();
                    }
                    _ => {
                        let direction = MovementAxis::ALL
                            .get(key as usize)
                            .copied()
                            .ok_or_else(selected)?;
                        let old = rows.get(self.slot).ok_or_else(selected)?.direction;
                        if direction != MovementAxis::None
                            && policy == BindingConflict::Swap
                            && let Some(other) = rows.iter_mut().find(|b| b.direction == direction)
                        {
                            other.direction = old;
                        }
                        rows[self.slot].direction = direction;
                    }
                }
                table = InputActions::new(rows, table.dead_zone()).map_err(invalid)?;
            }
            _ => return Err(invalid("Choose a valid input binding")),
        }
        let profile = editor.inspector.profile();
        let changed =
            editor.doc.transaction("Edit input actions", |map| {
                let mut components = map
                    .scene
                    .components(self.actor)
                    .cloned()
                    .unwrap_or_default();
                components.insert(NAME.into(), Inspection::collect(&table).stored);
                if matches!(verb, "rename" | "remove")
                    && let Some(name) = original_action.as_ref()
                    && let Some(mut driver) = play::read::<
                        xrack_game::activity::CharacterController3D,
                    >(
                        map, self.actor, "CharacterController3D"
                    )
                    && &driver.jump_action == name
                {
                    driver.jump_action = if verb == "rename" {
                        table
                            .bindings()
                            .get(self.slot)
                            .ok_or_else(selected)?
                            .name
                            .clone()
                    } else {
                        String::new()
                    };
                    components.insert(
                        "CharacterController3D".into(),
                        Inspection::collect(&driver).stored,
                    );
                }
                if matches!(verb, "rename" | "remove")
                    && let Some(name) = original_action.as_ref()
                    && let Some(mut platform) = play::read::<
                        xrack_game::platform::PlatformController2D,
                    >(
                        map, self.actor, "PlatformController2D"
                    )
                    && &platform.jump_action == name
                {
                    platform.jump_action = if verb == "rename" {
                        table
                            .bindings()
                            .get(self.slot)
                            .ok_or_else(selected)?
                            .name
                            .clone()
                    } else {
                        String::new()
                    };
                    components.insert(
                        "PlatformController2D".into(),
                        Inspection::collect(&platform).stored,
                    );
                }
                if matches!(verb, "direct" | "speed" | "radius") {
                    if let Some(mover) = controller {
                        components.insert(MOVER.into(), Inspection::collect(&mover).stored);
                    } else {
                        components.remove(MOVER);
                    }
                }
                map.set_components(self.actor, components)?;
                map.validate_components(profile)?;
                profile.start(map, Default::default())?;
                Ok::<_, io::Error>(())
            })?;
        if changed {
            editor.plugin_event(PluginEvent::SceneChanged);
            editor.draw(ui, false);
        }
        self.slot = next;
        self.publish(editor.doc.current(), ui)
    }
}
