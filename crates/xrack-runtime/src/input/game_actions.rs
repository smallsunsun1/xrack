use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use crate::{ChangeSignal, KeyEvent, RecordList, RecordValue, Value, VecModel};

/// Logical key identity shared by FocusScope and fixed-step input maps.
pub fn normalize_key(key: &str) -> String {
    if key == " " {
        "Space".into()
    } else if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
        key.to_ascii_lowercase()
    } else {
        key.to_owned()
    }
}

#[derive(Default)]
pub(super) struct GameActions {
    state: RefCell<State>,
    changed: ChangeSignal,
    projected: RefCell<Option<((u64, u64), RecordList)>>,
}

#[derive(Default)]
struct State {
    stamp: Option<(u64, u64)>,
    active: bool,
    actions: BTreeMap<String, Action>,
    held: BTreeSet<String>,
}

#[derive(Clone, Default)]
struct Action {
    keys: BTreeSet<String>,
    pressed: bool,
    presses: i64,
    releases: i64,
}

impl Action {
    fn update(&mut self, pressed: bool) -> bool {
        if self.pressed == pressed {
            return false;
        }
        self.pressed = pressed;
        let count = if pressed {
            &mut self.presses
        } else {
            &mut self.releases
        };
        *count = count.saturating_add(1);
        true
    }
}

impl State {
    fn clear_holds(&mut self) -> bool {
        self.held.clear();
        let mut changed = false;
        for action in self.actions.values_mut() {
            changed |= action.update(false);
        }
        changed
    }

    fn refresh_bindings(&mut self, map: &RecordList) -> bool {
        let stamp = map.model().edit_stamp();
        if self.stamp == Some(stamp) {
            return false;
        }
        self.stamp = Some(stamp);
        let mut bindings: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for row in map.model().snapshot_untracked() {
            let (Some(Value::String(action)), Some(Value::String(key))) =
                (row.field("action"), row.field("key"))
            else {
                continue;
            };
            if !action.is_empty() && !key.is_empty() {
                bindings
                    .entry(action.to_string())
                    .or_default()
                    .insert(normalize_key(key));
            }
        }
        if bindings.iter().eq(self
            .actions
            .iter()
            .map(|(name, action)| (name, &action.keys)))
        {
            return false;
        }
        self.clear_holds();
        let mut previous = std::mem::take(&mut self.actions);
        self.actions = bindings
            .into_iter()
            .map(|(name, keys)| {
                let mut action = previous.remove(&name).unwrap_or_default();
                action.keys = keys;
                (name, action)
            })
            .collect();
        true
    }

    fn key(&mut self, event: &KeyEvent, pressed: bool) -> (bool, bool) {
        if !self.active
            || pressed
                && (event.modifiers.control
                    || event.modifiers.alt
                    || event.modifiers.meta
                    || event.modifiers.primary)
        {
            return (false, false);
        }
        let key = normalize_key(&event.key);
        if !self
            .actions
            .values()
            .any(|action| action.keys.contains(&key))
        {
            return (false, false);
        }
        let updated = if pressed {
            !event.repeat && self.held.insert(key.clone())
        } else {
            self.held.remove(&key)
        };
        let mut changed = false;
        if updated {
            for action in self
                .actions
                .values_mut()
                .filter(|action| action.keys.contains(&key))
            {
                changed |= action.update(!action.keys.is_disjoint(&self.held));
            }
        }
        (true, changed)
    }
}

impl GameActions {
    pub(super) fn project<T: Clone>(
        &self,
        model: &VecModel<T>,
        fields: impl Fn(&T) -> (&str, &str),
    ) -> RecordList {
        let stamp = model.contents_stamp();
        if let Some((_, list)) = self
            .projected
            .borrow()
            .as_ref()
            .filter(|(version, _)| *version == stamp)
        {
            return list.clone();
        }
        let rows = model
            .snapshot_untracked()
            .iter()
            .map(|row| {
                let (action, key) = fields(row);
                RecordValue::new(
                    "GameKey",
                    BTreeMap::from([
                        ("action".into(), action.to_owned().into()),
                        ("key".into(), key.to_owned().into()),
                    ]),
                )
            })
            .collect();
        let list = RecordList::new("GameKey", rows);
        *self.projected.borrow_mut() = Some((stamp, list.clone()));
        list
    }

    pub(super) fn configure(&self, map: &RecordList) {
        let changed = {
            let mut state = self.state.borrow_mut();
            state.active = true;
            state.refresh_bindings(map)
        };
        if changed {
            self.changed.notify();
        }
    }

    pub(super) fn suspend(&self) {
        let changed = {
            let mut state = self.state.borrow_mut();
            state.active = false;
            state.clear_holds()
        };
        if changed {
            self.changed.notify();
        }
    }

    pub(super) fn active(&self) -> bool {
        self.state.borrow().active
    }

    pub(super) fn key(&self, event: &KeyEvent, pressed: bool) -> bool {
        let (matched, changed) = self.state.borrow_mut().key(event, pressed);
        if changed {
            self.changed.notify();
        }
        matched
    }

    pub(super) fn pressed(&self, action: &str) -> bool {
        self.changed.track();
        self.state
            .borrow()
            .actions
            .get(action)
            .is_some_and(|value| value.pressed)
    }

    pub(super) fn count(&self, action: &str, presses: bool) -> i64 {
        self.changed.track();
        self.state.borrow().actions.get(action).map_or(0, |value| {
            if presses {
                value.presses
            } else {
                value.releases
            }
        })
    }
}
