use super::*;

impl Interaction {
    pub fn combo_completion(&self, node: &Node, path: &[usize]) -> Option<ComboCompletion> {
        let target = self
            .focused
            .as_ref()
            .filter(|target| target.path == path && target.matches_node(node))?;
        if !combo_editable(node)
            || node.is_password()
            || !node.boolean("auto-complete", false)
            || self.choice_open()
            || self.menu_open()
            || self
                .transitioning_stacks
                .iter()
                .any(|stack| path.starts_with(stack))
        {
            return None;
        }
        let draft = text_input_value(node);
        let editor = self.editor.as_ref()?;
        if !editor.preedit.is_empty()
            || editor.caret(draft) != draft.len()
            || !editor.selection(draft).is_empty()
            || self.dismissed_combo_draft.as_deref() == Some(draft)
        {
            return None;
        }
        let value = crate::choice::completion_value(node, draft)?;
        Some(ComboCompletion {
            target: target.clone(),
            value: value.into_owned(),
            draft_len: draft.len(),
        })
    }

    pub fn set_painted_combo_completion(&mut self, completion: Option<ComboCompletion>) {
        self.painted_combo_completion = completion;
    }

    pub fn painted_combo_completion_for(
        &self,
        node: &Node,
        path: &[usize],
    ) -> Option<&ComboCompletion> {
        let painted = self.painted_combo_completion.as_ref()?;
        (self.combo_completion(node, path).as_ref() == Some(painted)).then_some(painted)
    }

    pub fn combo_completion_accepts(&self, key: NavigationKey) -> bool {
        matches!(key, NavigationKey::Left | NavigationKey::Right)
            && self
                .painted_combo_completion
                .as_ref()
                .is_some_and(|completion| {
                    (key == NavigationKey::Left) == completion.continues_left()
                })
    }

    fn take_current_combo_completion(&mut self, scene: &Node) -> Option<ComboCompletion> {
        let painted = self.painted_combo_completion.take()?;
        let path = &painted.target.path;
        let node = scene.interactive_at_path(path)?;
        if !painted.target.matches_node(node) || scene.row_key_at(path) != painted.target.row_key {
            return None;
        }
        (self.combo_completion(node, path)? == painted).then_some(painted)
    }

    pub fn accept_combo_completion(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        now: Instant,
    ) -> bool {
        let Some(completion) = self.take_current_combo_completion(scene) else {
            return false;
        };
        self.edit_text(
            component,
            scene,
            EditAction::Insert(completion.suffix()),
            EditSource::Atomic,
            now,
        )
    }

    pub fn dismiss_combo_completion(&mut self, scene: &Node) -> bool {
        let Some(completion) = self.take_current_combo_completion(scene) else {
            return false;
        };
        self.dismissed_combo_draft = Some(completion.value[..completion.draft_len].to_owned());
        true
    }

    pub fn open_choice(&mut self, scene: &Node, layout: &LayoutNode, target: Target) -> bool {
        if scene.at_path(&target.path).is_some_and(combo_editable)
            && self
                .editor
                .as_ref()
                .is_some_and(|edit| !edit.preedit.is_empty())
        {
            return false;
        }
        if let Some(handle) =
            valid_item(&target, scene, layout).and_then(|item| item.node.combo_surface())
        {
            self.set_focus(Some(target));
            self.cancel_shortcut_sequence();
            self.dismiss_choice();
            return handle.set_content_open(true);
        }
        let Some(mut popup) = ChoicePopup::open(target.clone(), scene, layout) else {
            return false;
        };
        self.set_focus(Some(target));
        self.cancel_shortcut_sequence();
        Self::clear_choice(&mut self.choice);
        popup.mounted(scene);
        self.choice = Some(popup);
        self.choice_typeahead = Typeahead::default();
        self.pressed = None;
        self.pressed_radio = None;
        self.hovered = None;
        self.set_split_hover(None);
        self.hovered_radio = None;
        true
    }

    pub fn open_choice_at_pointer(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
    ) -> bool {
        let origin = self.press_origin.take();
        let Some(placed) = valid_item(&target, scene, layout) else {
            return false;
        };
        let event = ItemEvent::ChoiceTrigger {
            press: origin.and_then(|point| placed.window_to_local(point)),
            release: self.pointer.and_then(|point| placed.window_to_local(point)),
        };
        if placed.event(event) != Some(ItemAction::OpenChoice) {
            return false;
        }
        if let Some(handle) = placed.node.combo_surface()
            && handle.popup_open()
        {
            return handle.set_content_open(false);
        }
        self.open_choice(scene, layout, target)
    }

    pub fn choice_open(&self) -> bool {
        self.choice.is_some()
    }

    pub fn choice_is_open_for(&self, path: &[usize]) -> bool {
        self.choice
            .as_ref()
            .is_some_and(|popup| popup.target.path == path)
    }

    #[doc(hidden)]
    pub fn choice_artwork_dirty(&self, scene: &Node, layout: &LayoutNode) -> bool {
        self.choice
            .as_ref()
            .is_some_and(|popup| popup.artwork_dirty(scene, layout))
    }

    pub fn dismiss_choice(&mut self) {
        Self::clear_choice(&mut self.choice);
        self.search_query = None;
        self.choice_typeahead = Typeahead::default();
    }

    pub(super) fn clear_choice(choice: &mut Option<ChoicePopup>) {
        if let Some(popup) = choice.take() {
            popup.closed();
        }
    }

    pub(super) fn reconcile_search_choice(&mut self, scene: &Node, layout: &LayoutNode) {
        let Some(query) = &self.search_query else {
            return;
        };
        let Some(target) = self
            .focused
            .as_ref()
            .filter(|target| valid(target, scene, layout))
        else {
            self.dismiss_choice();
            return;
        };
        if !scene.at_path(&target.path).is_some_and(|node| {
            matches!(item_paint(node), ItemPaint::SearchEntry) && text_input_value(node) == query
        }) || self.menu_open()
            || !target
                .path
                .starts_with(self.active_dialog(layout).unwrap_or_default())
        {
            self.dismiss_choice();
            return;
        }
        if self.choice.is_none() {
            self.choice = ChoicePopup::open(target.clone(), scene, layout);
        }
    }

    pub fn choice_menu<'a>(&self, scene: &'a Node, layout: &LayoutNode) -> Option<ChoiceMenu<'a>> {
        self.choice.as_ref()?.view(scene, layout)
    }

    pub fn choice_press(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let Some(popup) = &mut self.choice else {
            return false;
        };
        if let Some(point) = self.pointer {
            if popup.press(scene, layout, point) {
                return true;
            }
            let within_search = scene
                .at_path(&popup.target.path)
                .is_some_and(|node| matches!(item_paint(node), ItemPaint::SearchEntry))
                && layout
                    .at_path(&popup.target.path)
                    .is_some_and(|item| item.contains_subtree_point(point));
            self.dismiss_choice();
            if within_search {
                self.pointer_move(scene, layout, point);
                return false;
            }
        } else {
            self.dismiss_choice();
        }
        true
    }

    pub fn choice_release(&mut self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let popup = self.choice.as_mut()?;
        let (placed, index) = popup.release(scene, layout, self.pointer?)?;
        let path = popup.target.path.clone();
        let Some(ItemAction::Control(action)) = placed.event(ItemEvent::ChoiceSelected(index))
        else {
            return None;
        };
        self.dismiss_choice();
        if combo_editable(placed.node) {
            self.editor = None;
        }
        Some(ControlInput { path, action })
    }

    pub fn choice_scroll(&mut self, scene: &Node, layout: &LayoutNode, rows: isize) -> bool {
        if let Some(popup) = &mut self.choice {
            popup.scroll(scene, layout, rows);
            true
        } else {
            false
        }
    }

    #[doc(hidden)]
    pub fn choice_page(&mut self, scene: &Node, layout: &LayoutNode, backward: bool) -> bool {
        let Some(popup) = &mut self.choice else {
            return false;
        };
        let Some(menu) = popup
            .view(scene, layout)
            .filter(|menu| menu.can_scroll(backward))
        else {
            return false;
        };
        let page = menu.rows.len() as isize;
        popup.scroll(scene, layout, if backward { -page } else { page })
    }

    pub fn choice_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: ChoiceKey,
    ) -> Option<ControlInput> {
        self.choice_typeahead = Typeahead::default();
        if let Some(popup) = &mut self.choice {
            return match key {
                ChoiceKey::Escape | ChoiceKey::Open => {
                    self.dismiss_choice();
                    None
                }
                ChoiceKey::Accept => {
                    let path = popup.target.path.clone();
                    let action = if let Some(index) = popup.selected(scene, layout) {
                        ControlAction::Select(index)
                    } else if scene
                        .at_path(&path)
                        .is_some_and(|node| matches!(item_paint(node), ItemPaint::SearchEntry))
                    {
                        ControlAction::SubmitSearch
                    } else {
                        return None;
                    };
                    self.dismiss_choice();
                    if scene.at_path(&path).is_some_and(combo_editable) {
                        self.editor = None;
                    }
                    Some(ControlInput { path, action })
                }
                _ => {
                    popup.move_highlight(scene, layout, key);
                    None
                }
            };
        }
        let target = self.focused.as_ref()?;
        if !valid(target, scene, layout) {
            return None;
        }
        let node = scene.at_path(&target.path)?;
        if matches!(item_paint(node), ItemPaint::SearchEntry) {
            return match key {
                ChoiceKey::Accept => {
                    let path = target.path.clone();
                    self.dismiss_choice();
                    Some(ControlInput {
                        path,
                        action: ControlAction::SubmitSearch,
                    })
                }
                ChoiceKey::Open | ChoiceKey::Down | ChoiceKey::Up => {
                    let text = text_input_value(node);
                    self.search_query = (!text.is_empty()).then(|| text.to_owned());
                    self.reconcile_search_choice(scene, layout);
                    if let Some(popup) = &mut self.choice {
                        popup.move_highlight(scene, layout, key);
                    }
                    None
                }
                ChoiceKey::Escape => {
                    self.dismiss_choice();
                    None
                }
                _ => None,
            };
        }
        if !matches!(item_paint(node), ItemPaint::Combo) {
            return None;
        }
        if key == ChoiceKey::Open
            || combo_editable(node) && matches!(key, ChoiceKey::Up | ChoiceKey::Down)
        {
            self.open_choice(scene, layout, target.clone());
            return None;
        }
        if combo_editable(node) {
            return (key == ChoiceKey::Accept
                && self
                    .editor
                    .as_ref()
                    .is_none_or(|edit| edit.preedit.is_empty()))
            .then(|| ControlInput {
                path: target.path.clone(),
                action: ControlAction::AcceptComboText,
            });
        }
        let current = combo_index(node);
        let index = next_choice(node, current, key, CHOICE_PAGE)?;
        (current != Some(index)).then(|| ControlInput {
            path: target.path.clone(),
            action: ControlAction::Select(index),
        })
    }

    pub fn choice_typeahead(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        text: &str,
        now: Instant,
    ) -> Option<ControlInput> {
        let target = self
            .focused
            .as_ref()
            .filter(|target| valid(target, scene, layout))?;
        let node = scene.at_path(&target.path)?;
        if !matches!(item_paint(node), ItemPaint::Combo) || combo_editable(node) {
            return None;
        }
        if let Some(popup) = &mut self.choice {
            popup.typeahead(scene, layout, &mut self.choice_typeahead, text, now);
            return None;
        }
        let current = combo_index(node);
        let index = self.choice_typeahead.find(node, text, now, current)?;
        (current != Some(index)).then(|| ControlInput {
            path: target.path.clone(),
            action: ControlAction::Select(index),
        })
    }

    fn typeahead_view<'a>(&self, scene: &Node, focus: &'a Target) -> &'a [usize] {
        list_item_delegate_row(scene, &focus.path).map_or(focus.path.as_slice(), |(view, _)| view)
    }

    pub fn list_typeahead_focus(&self, scene: &Node) -> Option<&Target> {
        if self.editor.is_some() || self.menu_open() || self.choice_open() {
            return None;
        }
        let focus = self.focused.as_ref()?;
        let view = self.typeahead_view(scene, focus);
        scene
            .interactive_at_path(view)?
            .list_text_search()
            .as_ref()?;
        Some(focus)
    }

    pub fn list_typeahead_ime_area(&self, scene: &Node, layout: &LayoutNode) -> Option<Rect> {
        let focus = self
            .list_typeahead_focus(scene)
            .filter(|focus| valid(focus, scene, layout))?;
        let item = layout.at_path(self.typeahead_view(scene, focus))?;
        let bounds = item.visible_window_bounds(item.bounds);
        (bounds.width > 0.0 && bounds.height > 0.0).then(|| {
            let offset = if item.layout_direction == LayoutDirection::RightToLeft {
                (bounds.width - 6.0).max(0.0)
            } else {
                6.0_f32.min(bounds.width)
            };
            Rect::new(bounds.x + offset, bounds.y, 1.0, bounds.height.min(28.0))
        })
    }

    pub fn reset_list_typeahead(&mut self) {
        self.list_typeahead = Typeahead::default();
    }

    pub fn list_typeahead(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        text: &str,
        now: Instant,
    ) -> Option<ControlInput> {
        if text.trim().is_empty() {
            return None;
        }
        let focus = self
            .list_typeahead_focus(scene)
            .filter(|focus| valid(focus, scene, layout))?;
        let path = self.typeahead_view(scene, focus).to_vec();
        let from_delegate = focus.path != path;
        let node = scene.interactive_at_path(&path)?;
        let search = node.list_text_search()?;
        let item = layout.at_path(&path)?;
        let current = ListMetrics::selection(node)
            .and_then(|index| usize::try_from(index).ok())
            .filter(|&index| node.list.is_some_and(|list| index < list.row_count));
        let index = self
            .list_typeahead
            .find_with(text, now, current, |start, prefix| {
                search.find(start, |label| matches_prefix(label, prefix))
            })?;
        self.reveal_row(&path, node, item, index);
        if from_delegate {
            let saved = std::mem::take(&mut self.list_typeahead);
            self.set_focus(Some(Target::from_node(
                path.clone(),
                node,
                true,
                scene.row_key_at(&path),
            )));
            self.list_typeahead = saved;
        }
        Some(ControlInput {
            path,
            action: ControlAction::Select(index),
        })
    }
}
