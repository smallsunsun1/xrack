use crate::{Interaction, LayoutNode, Target};
use xrack_runtime::{
    Component, FocusEvent, FocusReason, FocusTarget, ItemKind, Node, combo_editable, is_text_input,
};

pub(crate) struct FocusEntry {
    pub target: Target,
    pub focus: FocusTarget,
    pub direct: bool,
}

pub struct FocusDelivery {
    target: Target,
    focus: FocusTarget,
    pub event: FocusEvent,
}

impl FocusDelivery {
    pub fn apply(self, component: &mut impl Component, scene: &Node) -> bool {
        self.apply_in(component, scene, None)
    }

    fn apply_in(
        self,
        component: &mut impl Component,
        scene: &Node,
        frame: Option<&crate::PreparedFrame>,
    ) -> bool {
        let Some(handle) = self.focus.resolve() else {
            return false;
        };
        let path = &self.target.path;
        let same_target = |path| {
            scene.row_key_at(path) == self.target.row_key
                && scene
                    .at_path(path)
                    .is_some_and(|node| node.focus_target() == Some(&self.focus))
        };
        if same_target(path) {
            let delivered = component.focus_event_at(scene, path, self.event);
            if matches!(self.event, FocusEvent::Lost(_)) && !delivered {
                handle.discard_editor_changes();
            }
            return delivered;
        }
        if matches!(self.event, FocusEvent::Lost(_)) && handle.has_editor_changes() {
            let moved = match frame {
                Some(frame) if self.target.mounted_item().is_some() => frame
                    .resolve_target(&self.target)
                    .map(|item| item.path.into_owned()),
                _ => editor_path(scene, &self.focus, &mut Vec::new()),
            };
            if let Some(moved) = moved
                && same_target(&moved)
                && component.focus_event_at(scene, &moved, self.event)
            {
                return true;
            }
            handle.discard_editor_changes();
        }
        false
    }
}

// If a model moved the old editor, match its owning instance before delivering loss.
fn editor_path(node: &Node, focus: &FocusTarget, path: &mut Vec<usize>) -> Option<Vec<usize>> {
    if node.focus_target() == Some(focus) {
        return Some(path.clone());
    }
    node.materialized_children().find_map(|(index, child)| {
        path.push(index);
        let result = editor_path(child, focus, path);
        path.pop();
        result
    })
}

/// Publish focus to reactive handles before delivering the corresponding events.
#[derive(Default)]
pub struct FocusObservers {
    active: bool,
    entries: Vec<FocusEntry>,
}

impl FocusObservers {
    /// Publish focus and deliver callbacks in the same prepared frame.
    pub fn publish_frame(
        &mut self,
        input: &mut Interaction,
        component: &mut impl Component,
        frame: &crate::PreparedFrame,
        active: bool,
    ) {
        self.publish_frame_events(input, component, frame, active);
    }

    /// Report focus deliveries so preview can distinguish them from an
    /// unrelated scene invalidation that already exhausted layout retries.
    #[doc(hidden)]
    pub fn publish_frame_events(
        &mut self,
        input: &mut Interaction,
        component: &mut impl Component,
        frame: &crate::PreparedFrame,
        active: bool,
    ) -> bool {
        input.sync_editor(frame.scene());
        let events = self.sync(input, frame.scene(), frame.layout(), active);
        let changed = !events.is_empty();
        for event in events {
            event.apply_in(component, frame.scene(), Some(frame));
        }
        changed
    }

    pub fn sync(
        &mut self,
        input: &Interaction,
        scene: &Node,
        layout: &LayoutNode,
        active: bool,
    ) -> Vec<FocusDelivery> {
        let reason = if self.active != active {
            FocusReason::WindowActivation
        } else {
            input.focus_reason()
        };
        self.active = active;
        let next = if active {
            input.focus_entries(scene, layout)
        } else {
            Vec::new()
        };
        let previous = std::mem::replace(&mut self.entries, next);
        let game = if input.game_keys_allowed() {
            self.entries.iter().rev().find_map(|entry| {
                let node = entry.target.node_in(scene)?;
                if node.kind != ItemKind::FocusScope || !node.boolean("game-enabled", true) {
                    return None;
                }
                match node.properties.get("game-actions") {
                    Some(xrack_runtime::PropertyRef::RecordList(map)) => Some((&entry.focus, map)),
                    _ => None,
                }
            })
        } else {
            None
        };
        let mut events = Vec::new();
        let mut send = |entry: &FocusEntry, event| {
            events.push(FocusDelivery {
                target: entry.target.clone(),
                focus: entry.focus.clone(),
                event,
            })
        };
        for old in previous.iter().rev() {
            let Some(handle) = old.focus.resolve() else {
                continue;
            };
            let replacement = self.entries.iter().find(|entry| entry.focus == old.focus);
            if old.direct && !replacement.is_some_and(|entry| entry.direct) {
                if let Some((editor, node)) = input.retained_editor_for(scene, &old.target, &handle)
                {
                    let text = xrack_runtime::text_input_value(node);
                    let range = editor.selection(text);
                    let selected = if node.is_password() {
                        ""
                    } else {
                        &text[range.clone()]
                    };
                    handle.publish_text_selection(editor.caret(text), range, selected);
                    if node.editable_styled_text().is_none() || !active {
                        handle.publish_text_commands(Default::default());
                    }
                } else {
                    handle.clear_text_state();
                }
                send(replacement.unwrap_or(old), FocusEvent::Lost(reason));
            }
            if replacement.is_none() {
                handle.publish(false, false);
                send(
                    old,
                    FocusEvent::Within {
                        focused: false,
                        reason,
                    },
                );
            }
        }
        for entry in &self.entries {
            let Some(handle) = entry.focus.resolve() else {
                continue;
            };
            let old = previous.iter().find(|old| old.focus == entry.focus);
            handle.sync_game_actions(
                game.filter(|(focus, _)| *focus == &entry.focus)
                    .map(|(_, map)| map),
            );
            handle.publish(entry.direct, true);
            // A RadioGroup delegates its focus to its selected member.
            let focused = entry.direct
                || entry
                    .target
                    .node_in(scene)
                    .is_some_and(|node| node.kind == ItemKind::RadioGroup);
            handle.publish_visual_focus(
                focused
                    && matches!(
                        input.focus_reason(),
                        FocusReason::KeyboardNavigation
                            | FocusReason::TabNavigation
                            | FocusReason::Accessibility
                    ),
            );
            if old.is_none() {
                send(
                    entry,
                    FocusEvent::Within {
                        focused: true,
                        reason,
                    },
                );
            }
            if entry.direct && !old.is_some_and(|old| old.direct) {
                send(entry, FocusEvent::Gained(reason));
            }
        }
        self.sync_text_editor(input, scene);
        events
    }

    #[doc(hidden)]
    pub fn sync_text_editor(&self, input: &Interaction, scene: &Node) {
        // A focusable toolbar can observe can-undo/can-copy while the editor
        // retains its selection. Revalidate against the live owner every time.
        for selection in &input.retained_selections {
            let source = &selection.source;
            if source.document.is_none() {
                continue;
            }
            let Some(handle) = source
                .handle()
                .filter(|handle| handle.observes_text_commands())
            else {
                continue;
            };
            let mut commands = source
                .target
                .node_in(scene)
                .filter(|node| (self.active || !source.password) && source.matches(node))
                .map(|node| {
                    input.text_command_availability(
                        scene,
                        &source.target,
                        node,
                        &source.text,
                        !selection.editor.selection(&source.text).is_empty(),
                    )
                })
                .unwrap_or_default();
            // UI Automation moves focus to a toolbar button before
            // invoking it. Losing editor focus must not disable that
            // action in the middle of the same user gesture.
            if !self.active {
                commands.cut = false;
                commands.copy = false;
            }
            handle.publish_text_commands(commands);
        }
        let (target, handle) = if let Some(entry) = self.entries.iter().find(|entry| entry.direct) {
            let Some(handle) = entry.focus.resolve() else {
                return;
            };
            (&entry.target, handle)
        } else {
            // A native accessibility action can edit a persistent selection
            // while its window stays inactive. Keep the same editor's history
            // observable without claiming keyboard focus or clipboard access.
            let Some(source) = input.persistent_editor.as_ref().filter(|s| {
                !self.active
                    && !s.password
                    && s.document.is_some()
                    && input.focused.as_ref().is_some_and(|t| s.same_target(t))
                    && s.target.node_in(scene).is_some_and(|node| s.matches(node))
            }) else {
                return;
            };
            let Some(handle) = source.handle() else {
                return;
            };
            (&source.target, handle)
        };
        handle.publish_composing(
            self.active
                && input.focused.as_ref() == Some(target)
                && input
                    .editor
                    .as_ref()
                    .is_some_and(|editor| editor.is_composing()),
        );
        if !handle.observes_text_selection()
            && !handle.observes_text_commands()
            && !handle.has_editor_changes()
        {
            return;
        }
        let Some(node) = target.node_in(scene) else {
            handle.clear_text_state();
            return;
        };
        if !is_text_input(node.kind) && !combo_editable(node) && !node.selectable_styled_text() {
            handle.discard_editor_changes();
            handle.clear_text_state();
            return;
        }
        if !handle.observes_text_commands() && !handle.observes_text_selection() {
            return;
        }
        let text = input.editor_value(node);
        let (caret, range) = input.editor.as_ref().map_or_else(
            || (text.len(), text.len()..text.len()),
            |editor| (editor.caret(&text), editor.selection(&text)),
        );
        if handle.observes_text_commands() {
            let mut availability =
                input.text_command_availability(scene, target, node, &text, !range.is_empty());
            if !self.active {
                availability.cut = false;
                availability.copy = false;
            }
            handle.publish_text_commands(availability);
        }
        if handle.observes_text_selection() {
            let selected = if node.is_password() {
                ""
            } else {
                &text[range.clone()]
            };
            handle.publish_text_selection(caret, range, selected);
        }
    }

    pub fn clear(&mut self) {
        for entry in self.entries.drain(..) {
            if let Some(handle) = entry.focus.resolve() {
                handle.publish(false, false);
                handle.clear_text_state();
                handle.discard_editor_changes();
            }
        }
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::{FocusHandle, VecModel};

    #[derive(Default)]
    struct Recorder(Vec<Vec<usize>>);

    impl Component for Recorder {
        xrack_runtime::component_capabilities!(InputRouter);

        fn render(&self) -> Node {
            Node::new("Window", None)
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }
    impl xrack_runtime::capabilities::InputRouter for Recorder {
        fn focus_event_at(&mut self, scene: &Node, path: &[usize], event: FocusEvent) -> bool {
            let Some(editor) = scene.focus_event_target(path, event) else {
                return false;
            };
            if !editor
                .focus_handle()
                .is_some_and(|handle| handle.take_editor_changes("edited"))
            {
                return false;
            }
            self.0.push(path.to_vec());
            true
        }
    }

    #[test]
    fn restoring_a_selection_on_a_new_revision_retires_the_previous_handle_state() {
        let handle = FocusHandle::with_text_selection();
        let editor = |revision: i64, s: &str| {
            let mut field = Node::new("TextArea", Some("body"));
            field.set_focus_handle(&handle);
            field.write_input("persistent-selection", true);
            field.write_input("document-revision", revision);
            field.set_editable_styled_text(xrack_runtime::StyledText::from_plain_text(s));
            field
        };
        let mut input = Interaction::default();
        let first = editor(1, "left");
        input.set_focus(Some(Target::from_node(vec![], &first, true, None)));
        input.sync_editor(&first);
        input.clear_focus();
        assert_eq!(input.retained_selections.len(), 1);
        let second = editor(2, "right");
        let target = Target::from_node(vec![], &second, true, None);
        input.set_focus(Some(target.clone()));
        input.sync_editor(&second);
        input.apply_text_selection(
            &second,
            xrack_runtime::TextCommand::SetSelection {
                anchor: 0,
                focus: 5,
            },
        );
        let mut view = FocusObservers::default();
        view.entries.push(FocusEntry {
            target,
            focus: second.focus_target().unwrap().clone(),
            direct: true,
        });
        view.sync_text_editor(&input, &second);
        assert_eq!(handle.selected_text(), "right");
        assert!(input.retained_selections.is_empty());
    }

    #[test]
    fn observed_target_rejects_a_replacement_at_the_same_path() {
        let old = FocusHandle::default();
        let current = FocusHandle::default();
        let mut node = Node::new("LineEdit", Some("editor"));
        node.set_focus_handle(&old);
        let target = Target::from_node(Vec::new(), &node, true, None);
        assert!(target.node_in(&node).is_some());
        drop(old);
        assert!(target.node_in(&node).is_none());

        node.set_focus_handle(&current);
        assert!(target.node_in(&node).is_none());
        assert!(
            Target::from_node(Vec::new(), &node, true, None)
                .node_in(&node)
                .is_some()
        );
    }

    #[test]
    fn editing_loss_follows_the_moved_editor_and_discards_a_removed_editor() {
        let model = VecModel::from(vec![0_i64, 1]);
        let mut scene = Node::new("Window", None);
        let handle = FocusHandle::default();
        let other = FocusHandle::default();
        for index in 0..2 {
            let mut row = Node::new("ListRow", None);
            row.set_row_key(model.row_key(index));
            let mut editor = Node::new("LineEdit", Some("editor"));
            editor.set_focus_handle(if index == 0 { &handle } else { &other });
            row.push_child(editor);
            scene.push_child(row);
        }
        let delivery = |scene: &Node, path: Vec<usize>| {
            let target = Target::from_node(
                path.clone(),
                scene.at_path(&path).unwrap(),
                true,
                scene.row_key_at(&path),
            );
            FocusDelivery {
                target,
                focus: scene
                    .at_path(&path)
                    .unwrap()
                    .focus_target()
                    .unwrap()
                    .clone(),
                event: FocusEvent::Lost(FocusReason::TabNavigation),
            }
        };
        handle.record_editor_edit("", "edited");
        let moved = delivery(&scene, vec![0, 0]);
        scene.children_mut().swap(0, 1);
        let mut ui = Recorder::default();
        assert!(moved.apply(&mut ui, &scene));
        assert_eq!(ui.0, [vec![1, 0]]);

        handle.record_editor_edit("", "edited");
        let removed = delivery(&scene, vec![1, 0]);
        scene.pop_child();
        assert!(!removed.apply(&mut ui, &scene));
        assert!(!handle.has_editor_changes());
        assert_eq!(ui.0.len(), 1);
    }
}
