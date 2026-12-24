use super::*;

impl Interaction {
    pub fn popup_outside_press(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let path = self.popups(layout).next()?;
        let point = self.pointer?;
        let popup = scene.at_path(path)?;
        let (_, anchor) = path.split_last()?;
        let anchor_clicked = self
            .target_at(scene, layout, point)
            .is_some_and(|target| target.path == anchor);
        (!anchor_clicked
            && !layout.at_path(path)?.bounds_contain_window_point(point)
            && popup.boolean("close-on-outside", true))
        .then(|| ControlInput {
            path: path.to_vec(),
            action: ControlAction::Popup(false),
        })
    }

    pub fn dialog_button(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<ControlInput> {
        let path = self.active_dialog(layout)?;
        let node = scene.at_path(&target.path)?;
        if !target.path.starts_with(path)
            || scene.at_path(path)?.kind != ItemKind::Dialog
            || self
                .popups(layout)
                .any(|popup| target.path.starts_with(popup))
            || !valid(target, scene, layout)
        {
            return None;
        }
        Some(ControlInput {
            path: path.to_vec(),
            action: dialog_button_action(node)?,
        })
    }

    pub fn dialog_accept(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        if self.focused_popup(layout).is_some() {
            return None;
        }
        let path = self.active_dialog(layout)?;
        focus_targets(scene, layout, path)
            .iter()
            .filter_map(|target| {
                let action = self.dialog_button(scene, layout, target)?;
                if action.action != ControlAction::Dialog(DialogRole::Accept) {
                    return None;
                }
                let primary = scene.at_path(&target.path)?.boolean("primary", false);
                Some((!primary, action))
            })
            .min_by_key(|(secondary, _)| *secondary)
            .map(|(_, action)| action)
    }

    pub fn dialog_escape(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let path = self
            .popups(layout)
            .next()
            .or_else(|| self.active_dialog(layout))?;
        let node = scene.at_path(path)?;
        node.boolean("close-on-escape", true).then(|| ControlInput {
            path: path.to_vec(),
            action: dismiss_overlay(node),
        })
    }

    /// Keep focus on the dialog when pressing its backdrop or empty panel area.
    pub fn dialog_pointer_press(&mut self, layout: &LayoutNode) -> bool {
        self.dialog_backdrop = None;
        let Some(path) = self.active_dialog(layout) else {
            return false;
        };
        let Some(point) = self.pointer else {
            return false;
        };
        if self.popup_at(layout, point).is_some() {
            return false;
        }
        let Some(item) = layout.at_path(path) else {
            return false;
        };
        let outside = !item.bounds_contain_window_point(point);
        if !outside
            && self
                .hovered
                .as_ref()
                .is_some_and(|target| target.path.starts_with(path))
        {
            return false;
        }
        let backdrop = outside.then(|| path.to_vec());
        self.cancel_press();
        self.dialog_backdrop = backdrop;
        true
    }

    pub fn dialog_pointer_release(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ControlInput> {
        let pressed = self.dialog_backdrop.take()?;
        let path = self.active_dialog(layout)?;
        let node = scene.at_path(path)?;
        if pressed != path
            || layout
                .at_path(path)?
                .bounds_contain_window_point(self.pointer?)
            || self.popup_at(layout, self.pointer?).is_some()
            || !node.boolean(
                "close-on-outside",
                matches!(node.kind, ItemKind::Drawer | ItemKind::PopupWindow),
            )
        {
            return None;
        }
        Some(ControlInput {
            path: pressed,
            action: dismiss_overlay(node),
        })
    }
}
