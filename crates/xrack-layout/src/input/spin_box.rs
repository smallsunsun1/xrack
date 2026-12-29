use super::*;

impl Interaction {
    pub fn edit_spin(&mut self, node: &Node, action: EditAction<'_>) {
        self.edit_spin_from(node, action, EditSource::Keyboard, Instant::now());
    }

    pub fn edit_spin_from(
        &mut self,
        node: &Node,
        action: EditAction<'_>,
        source: EditSource,
        now: Instant,
    ) {
        if !spin_editable(node) {
            return;
        }
        let text = self.editor_value(node).into_owned();
        let edit = self.editor.get_or_insert_with(|| TextEdit::at_end(&text));
        let previous = edit.clone();
        let Some(change) = edit
            .apply_mode(&text, action, false, false)
            .filter(|change| change.text != text)
        else {
            self.break_text_edit_group();
            return;
        };
        let mode = self
            .spin_draft
            .as_ref()
            .map_or_else(|| SpinDraftMode::for_node(node), |draft| draft.mode);
        if !spin_text_is_valid(&change.text, mode.separator()) {
            *edit = previous;
            return;
        }
        let before = previous.selection_state(&text);
        let group = Group::for_edit(source, action, &before, &change);
        let after = edit.selection_state(&change.text);
        let (next, record) = Record::new(change, before, after);
        let draft = self.spin_draft.get_or_insert_with(|| SpinDraft {
            text: text.clone(),
            mode,
            history: TextHistory::default(),
        });
        draft.history.observe(&text);
        draft.text = next.clone();
        draft.history.push(next, record, group, now);
    }

    pub fn discard_spin_draft(&mut self) {
        self.spin_draft = None;
        self.editor = None;
    }

    pub fn commit_spin_draft(&mut self) -> Option<ControlInput> {
        let draft = self.spin_draft.take()?;
        self.editor = None;
        let path = self.focused.as_ref()?.path.clone();
        let action = draft.mode.commit(&draft.text)?;
        Some(ControlInput {
            path,
            action: ControlAction::Spin(action),
        })
    }

    /// Resolve a step from this editor's draft as a single guarded write.
    #[doc(hidden)]
    pub fn resolve_spin_action(
        &self,
        scene: &Node,
        path: &[usize],
        action: SpinAction,
    ) -> Option<SpinAction> {
        let steps = match action {
            SpinAction::Increase => 1,
            SpinAction::Decrease => -1,
            SpinAction::Step(steps) => steps,
            _ => return Some(action),
        };
        let Some(target) = self.focused.as_ref().filter(|target| target.path == path) else {
            return Some(action);
        };
        let node = target.node_in(scene)?;
        if self.editor.as_ref().is_some_and(TextEdit::is_composing) {
            return None;
        }
        let commit = self
            .spin_draft
            .as_ref()
            .filter(|draft| draft.mode.is_current(node))
            .and_then(|draft| draft.mode.commit(&draft.text));
        Some(match commit {
            Some(SpinAction::Commit(draft)) => SpinAction::StepFromIntegerDraft {
                original: None,
                draft,
                steps,
            },
            Some(SpinAction::CommitIfCurrent { original, value }) => {
                SpinAction::StepFromIntegerDraft {
                    original: Some(original),
                    draft: value,
                    steps,
                }
            }
            Some(SpinAction::CommitDecimalIfCurrent { original, value }) => {
                SpinAction::StepFromDecimalDraft {
                    original,
                    draft: value,
                    steps,
                }
            }
            _ => action,
        })
    }

    pub fn spin_press(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        self.spin_pressed = (|| {
            let target = self.pressed.as_ref()?;
            let item = valid_item(target, scene, layout)?;
            let point = item.window_to_local(self.pointer?)?;
            let ItemAction::Control(ControlAction::Spin(action)) =
                item.event(ItemEvent::HitTarget(point))?
            else {
                return None;
            };
            Some(action)
        })();
        self.spin_pressed.is_some()
    }

    pub fn spin_release(&mut self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let pressed = self.spin_pressed.take()?;
        let target = self.pointer_release_target()?;
        let item = valid_item(&target, scene, layout)?;
        let point = item.window_to_local(self.pointer?)?;
        let ItemAction::Control(ControlAction::Spin(action)) =
            item.event(ItemEvent::HitTarget(point))?
        else {
            return None;
        };
        (action == pressed).then_some(ControlInput {
            path: target.path,
            action: ControlAction::Spin(action),
        })
    }
}
