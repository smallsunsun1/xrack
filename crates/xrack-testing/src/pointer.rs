use crate::{Point, TextMeasurer, UiDriver};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Instant};
use xrack_layout::{DirectPointerCaptures, DirectPointerContact, DirectPointerContext};
use xrack_runtime::{Component, PointerButton, PointerEvent, PointerEventKind};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerDevice {
    Mouse,
    Touch,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactPhase {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactButton {
    #[default]
    Primary,
    Secondary,
    Middle,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PointerStep {
    pub contact: u64,
    pub device: PointerDevice,
    pub phase: ContactPhase,
    pub at: [f32; 2],
    #[serde(default)]
    pub button: ContactButton,
}

impl PointerStep {
    pub(crate) fn validate(self) -> Result<(), String> {
        if self.contact == 0 || self.contact > (1 << 53) - 1 {
            return Err(
                "pointer contact must be a positive, exactly representable JSON integer".into(),
            );
        }
        if !self.at.iter().all(|axis| axis.is_finite()) {
            return Err("pointer coordinates must be finite logical pixels".into());
        }
        if self.device == PointerDevice::Touch && self.button != ContactButton::Primary {
            return Err("a touch contact uses the primary button".into());
        }
        Ok(())
    }

    fn event(self) -> PointerEvent {
        PointerEvent {
            kind: match self.phase {
                ContactPhase::Down => PointerEventKind::Down,
                ContactPhase::Move => PointerEventKind::Move,
                ContactPhase::Up => PointerEventKind::Up,
                ContactPhase::Cancel => PointerEventKind::Cancel,
            },
            button: match self.button {
                ContactButton::Primary => PointerButton::Primary,
                ContactButton::Secondary => PointerButton::Secondary,
                ContactButton::Middle => PointerButton::Middle,
            },
            is_touch: self.device == PointerDevice::Touch,
            ..PointerEvent::default()
        }
    }
}

struct ActiveContact {
    device: PointerDevice,
    button: ContactButton,
    primary: bool,
}

#[derive(Default)]
pub(super) struct PointerStream {
    captures: DirectPointerCaptures,
    active: BTreeMap<u64, ActiveContact>,
}

impl PointerStream {
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.captures.deadline()
    }
}

impl<C: Component, T: TextMeasurer> UiDriver<C, T> {
    pub(super) fn cancel_contacts(&mut self) {
        let (scene, layout) = self.frame.parts();
        self.pointers.active.clear();
        self.pointers
            .captures
            .cancel_all(&mut DirectPointerContext {
                input: &mut self.input,
                component: &mut self.component,
                scene,
                layout,
            });
        self.pointers.captures.clear();
    }

    /// Deliver one direct TouchArea contact at a viewport position.
    pub fn dispatch_pointer_event(&mut self, step: PointerStep) -> Result<(), String> {
        step.validate()?;
        if step.phase == ContactPhase::Down
            && self
                .window_geometry()
                .keyboard
                .is_some_and(|[x, y, width, height]| {
                    crate::Rect::new(x as f32, y as f32, width as f32, height as f32).contains(
                        Point {
                            x: step.at[0],
                            y: step.at[1],
                        },
                    )
                })
        {
            return Err(format!(
                "pointer contact {} starts inside the keyboard",
                step.contact
            ));
        }
        let active = self.pointers.active.get(&step.contact);
        let primary = match (step.phase, active) {
            (ContactPhase::Down, None) => {
                let occupied = self
                    .pointers
                    .active
                    .values()
                    .any(|other| other.device == step.device);
                if occupied && step.device == PointerDevice::Mouse {
                    return Err("a mouse contact is already down".into());
                }
                !occupied
            }
            (ContactPhase::Down, Some(_)) => {
                return Err(format!("pointer contact {} is already down", step.contact));
            }
            (_, Some(contact))
                if contact.device == step.device && contact.button == step.button =>
            {
                contact.primary
            }
            (_, Some(_)) => {
                return Err(format!(
                    "pointer contact {} changed device or button",
                    step.contact
                ));
            }
            (_, None) => return Err(format!("pointer contact {} is not down", step.contact)),
        };

        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let point = Point {
            x: step.at[0],
            y: step.at[1],
        };
        let (scene, layout) = self.frame.parts();
        if step.device == PointerDevice::Mouse && step.phase != ContactPhase::Cancel {
            self.input.pointer_move(scene, layout, point);
        }
        let mut context = DirectPointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        let contact = DirectPointerContact {
            id: step.contact,
            primary,
            event: step.event(),
        };

        match step.phase {
            ContactPhase::Down => {
                if !self
                    .pointers
                    .captures
                    .begin(&mut context, contact, point, self.now)
                {
                    return Err(format!(
                        "pointer contact {} did not reach an enabled TouchArea",
                        step.contact
                    ));
                }
                self.pointers.active.insert(
                    step.contact,
                    ActiveContact {
                        device: step.device,
                        button: step.button,
                        primary,
                    },
                );
            }
            ContactPhase::Move => {
                self.pointers.captures.advance(&mut context, contact, point);
            }
            ContactPhase::Up | ContactPhase::Cancel => {
                let canceled = step.phase == ContactPhase::Cancel;
                let released =
                    self.pointers
                        .captures
                        .release(&mut context, contact, point, canceled);
                self.pointers.active.remove(&step.contact);
                if step.device == PointerDevice::Mouse && step.button == ContactButton::Primary {
                    let activated = context.input.pointer_release_target();
                    if !canceled
                        && let Some(target) = released.and_then(|release| release.target)
                        && activated.as_ref() == Some(&target)
                    {
                        self.pointers.captures.click(
                            &mut context,
                            &target,
                            contact,
                            point,
                            self.now,
                        );
                    } else {
                        self.pointers.captures.clear_click();
                    }
                }
            }
        }
        self.refresh();
        Ok(())
    }

    pub(super) fn sync_direct_pointers(&mut self) -> bool {
        let (scene, layout) = self.frame.parts();
        self.pointers.captures.sync(
            &mut DirectPointerContext {
                input: &mut self.input,
                component: &mut self.component,
                scene,
                layout,
            },
            self.now,
        )
    }
}
