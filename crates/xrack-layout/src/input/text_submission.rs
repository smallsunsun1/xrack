use super::*;
use xrack_runtime::ReturnKey;

/// Focus policy captured before a submission callback can change the UI.
#[doc(hidden)]
pub struct EditorSubmission {
    target: Target,
    reverse: Option<bool>,
    dismiss: bool,
}

impl Interaction {
    /// Validate and dispatch one editor action. The host applies any returned
    /// control action and settles bindings and explicit focus requests before
    /// calling finish_editor_submission with the updated scene.
    #[doc(hidden)]
    pub fn submit_editor(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        layout: &LayoutNode,
        navigation: Option<bool>,
    ) -> Option<(EditorSubmission, Option<ControlInput>)> {
        let target = self.focused.clone()?;
        let node = target.node_in(scene)?;
        if self
            .editor
            .as_ref()
            .is_none_or(|editor| !editor.preedit.is_empty())
            || node.text_read_only()
            || self.table_cell_editing(&target.path)
        {
            return None;
        }
        if let Some(reverse) = navigation {
            let [previous, next] = self.adjacent_text_fields(scene, layout);
            if !node.keyboard_navigation() || (if reverse { previous } else { next }).is_none() {
                return None;
            }
        } else if is_multiline_text_input(node.kind) {
            return None;
        }

        let key = node.return_key();
        let submission = EditorSubmission {
            target,
            reverse: navigation.or_else(|| key.reverse_navigation()),
            dismiss: navigation.is_none() && node.dismiss_after_submit(),
        };
        let path = &submission.target.path;
        let control = if spin_editable(node) {
            self.commit_spin_draft()
        } else if node.kind == ItemKind::SearchField || combo_editable(node) {
            let input = self.choice_key(scene, layout, ChoiceKey::Accept)?;
            if input.action == ControlAction::AcceptComboText && !node.accepts_text_submission() {
                return None;
            }
            Some(input)
        } else if is_text_input(node.kind) {
            if !component.control_at(scene, path, ControlAction::ValidateTextSubmission)
                || !node.accepts_text_submission()
            {
                return None;
            }
            if !component.dispatch_at(scene, path, "accepted")
                && navigation.is_none()
                && key == ReturnKey::Auto
            {
                self.dialog_accept(scene, layout)
            } else {
                None
            }
        } else {
            return None;
        };
        Some((submission, control))
    }

    /// Applies implicit navigation only to the original still-focused editor.
    /// Returns whether revealing the destination changed scroll geometry.
    #[doc(hidden)]
    pub fn finish_editor_submission(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        submission: EditorSubmission,
    ) -> bool {
        if self.focused.as_ref() != Some(&submission.target)
            || submission.target.node_in(scene).is_none()
        {
            return false;
        }
        if let Some(reverse) = submission.reverse
            && let Some(revealed) = self.focus_adjacent_text_field(scene, layout, reverse)
        {
            return revealed;
        }
        if submission.dismiss {
            self.clear_focus();
        }
        false
    }
}
