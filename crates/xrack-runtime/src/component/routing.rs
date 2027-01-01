//! Typed input, stale target checks and table query results.
use crate::*;

#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TableEditNavigation<'a> {
    pub origin: TableEditPosition,
    pub columns: &'a [usize],
    pub backward: bool,
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum TableQuery<'a> {
    Copy(&'a [usize]),
    NextEdit(TableEditNavigation<'a>),
}

impl TableQuery<'_> {
    pub fn run(
        self,
        ui: &(impl Component + ?Sized),
        scene: &Node,
        path: &[usize],
    ) -> Option<TableQueryResult> {
        RoutedEvent::QueryTable(self)
            .with_input(scene, path, |input| {
                ui.route_table_query(scene, path, input)
            })
            .flatten()
    }
}

#[doc(hidden)]
pub enum TableQueryResult {
    Text(String),
    Position(TableEditPosition),
}

impl TableQueryResult {
    pub fn text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            Self::Position(_) => None,
        }
    }

    pub fn position(self) -> Option<TableEditPosition> {
        match self {
            Self::Position(position) => Some(position),
            Self::Text(_) => None,
        }
    }
}

#[doc(hidden)]
pub enum RoutedEvent<'a> {
    Dispatch(&'a str),
    Edit(&'a str),
    EditStyled(&'a StyledText),
    CommitCell { original: &'a str, text: &'a str },
    PasteTable(TablePasteInput<'a>),
    ReplayTable { redo: bool },
    QueryTable(TableQuery<'a>),
    Range(RangeAction),
    Control(ControlAction),
    Drag(&'a DragEvent),
    Key(KeyPhase, &'a KeyEvent),
    Wheel(&'a WheelEvent),
    Pointer(&'a PointerEvent),
    Focus(FocusEvent),
    ResizeSplit(&'a [(usize, f32)]),
    ResizeSplitSizes(&'a [(usize, f32)]),
}

/// Carries one availability check through all component instances on an input path.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct InputRoute<'a> {
    event: &'a RoutedEvent<'a>,
    reads: Option<&'a property::ReadWatch>,
    root_visibility_overridden: bool,
}

impl<'a> InputRoute<'a> {
    pub fn event(self) -> &'a RoutedEvent<'a> {
        self.event
    }

    pub fn checks_availability(self) -> bool {
        self.reads.is_some()
    }

    pub fn root_visibility_overridden(self) -> bool {
        self.root_visibility_overridden
    }

    pub fn with_root_visibility_override(mut self, overridden: bool) -> Self {
        self.root_visibility_overridden = overridden;
        self
    }

    pub fn record_root_visibility_override(self, lifetime: &ComponentLifetime) {
        if self.root_visibility_overridden && self.checks_availability() {
            lifetime.record_input_root_override();
        }
    }

    pub fn try_visible<E>(self, visible: impl FnOnce() -> Result<bool, E>) -> Result<bool, E> {
        if self.root_visibility_overridden {
            Ok(true)
        } else {
            visible()
        }
    }

    pub fn visible(self, visible: impl FnOnce() -> bool) -> bool {
        self.root_visibility_overridden || visible()
    }

    pub fn is_current(self) -> bool {
        self.reads.is_none_or(|reads| !reads.changed())
    }

    /// Run a handler without making the input target depend on reads made by its body.
    /// Writes to dependencies that were already observed still invalidate the route.
    pub fn without_new_reads<T>(self, handler: impl FnOnce() -> T) -> T {
        match self.reads {
            Some(reads) => reads.without_new_reads(handler),
            None => handler(),
        }
    }

    pub fn can_open_drawer(self, node: &Node, is_target: bool) -> bool {
        is_target
            && node.kind == ItemKind::Drawer
            && matches!(
                self.event,
                RoutedEvent::Control(ControlAction::Drawer(true))
            )
    }

    pub fn try_available<E>(self, available: impl FnOnce() -> Result<bool, E>) -> Result<bool, E> {
        match self.reads {
            Some(reads) => Ok(!reads.changed()
                && property::track_input_availability(available)?
                && !reads.changed()),
            None => Ok(true),
        }
    }

    pub fn available(self, available: impl FnOnce() -> bool) -> bool {
        self.try_available(|| Ok::<_, std::convert::Infallible>(available()))
            .unwrap_or_else(|error| match error {})
    }

    /// Only run preparation after availability checks pass and discard its result if input changes.
    pub fn try_prepare<T, E>(
        self,
        available: impl FnOnce() -> Result<bool, E>,
        prepare: impl FnOnce() -> Result<Option<T>, E>,
    ) -> Result<Option<T>, E> {
        if !self.try_available(available)? {
            return Ok(None);
        }
        Ok(prepare()?.filter(|_| self.is_current()))
    }

    pub fn prepare<T>(
        self,
        available: impl FnOnce() -> bool,
        prepare: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        self.try_prepare(
            || Ok::<_, std::convert::Infallible>(available()),
            || Ok(prepare()),
        )
        .unwrap_or_else(|error| match error {})
    }
}

impl RoutedEvent<'_> {
    /// Recheck the complete owner value at delivery. Replacing a document
    /// can change its marks without changing any of its visible characters.
    pub fn styled_update(
        &self,
        node: &Node,
        current: &StyledText,
        revision: i64,
    ) -> Option<StyledText> {
        if node.editable_styled_text() != Some(current) || node.text_document_revision() != revision
        {
            return None;
        }
        match self {
            Self::EditStyled(value) => Some((*value).clone()),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn activates_item_delegate(&self, has_action: bool) -> bool {
        matches!(
            self,
            Self::Dispatch("clicked" | "toggled") | Self::Control(ControlAction::SetSwitch(_))
        ) || has_action && matches!(self, Self::Control(ControlAction::ActivateAction))
    }

    #[doc(hidden)]
    pub fn checked_after(&self, current: bool) -> Option<bool> {
        match *self {
            Self::Dispatch("clicked") => Some(!current),
            Self::Control(ControlAction::SetSwitch(checked)) if checked != current => Some(checked),
            _ => None,
        }
    }

    fn is_input_cleanup(&self) -> bool {
        match self {
            Self::Focus(event) => event.is_loss(),
            Self::Pointer(event) => event.kind == PointerEventKind::Cancel,
            Self::Drag(event) => event.is_terminal(),
            _ => false,
        }
    }

    /// Cleanup events can follow an existing delegate to a new position.
    pub fn follows_row(&self, scene: &Node, path: &[usize]) -> bool {
        match self {
            Self::Dispatch(event) => scene
                .at_path(path)
                .is_some_and(|node| node.terminal_dispatch(event)),
            _ => self.is_input_cleanup(),
        }
    }

    /// Resolve input against the scene that produced it.
    pub fn input_target<'a>(&self, scene: &'a Node, path: &[usize]) -> Option<&'a Node> {
        let target = || {
            if self.is_input_cleanup() {
                scene.at_path(path)
            } else {
                scene.interactive_at_path(path)
            }
        };
        match self {
            Self::Dispatch(event) => scene.dispatch_target(path, event),
            Self::Control(action) => scene.control_target(path, *action),
            Self::Range(_) => scene.range_target(path),
            Self::CommitCell { original, .. } => scene.table_cell_commit_target(path, original),
            Self::PasteTable(_) => scene.interactive_at_path(path).filter(|node| {
                node.kind == ItemKind::TableView && node.boolean("pasteable", false)
            }),
            Self::ReplayTable { .. } => {
                scene.table_edit_history_model(path)?;
                scene.at_path(path)
            }
            Self::QueryTable(query) => scene.interactive_at_path(path).filter(|node| {
                node.kind == ItemKind::TableView
                    && node.boolean(
                        match query {
                            TableQuery::Copy(_) => "copyable",
                            TableQuery::NextEdit(_) => "edit-on-tab",
                        },
                        false,
                    )
            }),
            Self::ResizeSplit(_) | Self::ResizeSplitSizes(_) => scene
                .interactive_at_path(path)
                .filter(|node| node.kind == ItemKind::SplitView),
            Self::Edit(text) => scene.interactive_at_path(path).filter(|node| {
                node.editable_styled_text().is_none() && node.accepts_editor_update(text)
            }),
            Self::EditStyled(value) => scene.interactive_at_path(path).filter(|node| {
                !node.text_read_only()
                    && node.editable_styled_text().is_some_and(|old| {
                        old != *value
                            && (old.text() == value.text() || node.allows_text_edit(value.text()))
                    })
            }),
            Self::Focus(event) => scene.focus_event_target(path, *event),
            Self::Key(phase, _) => scene.key_event_target(path, *phase),
            Self::Wheel(_) => scene
                .interactive_at_path(path)
                .filter(|node| node.handles_wheel()),
            Self::Pointer(_) => target().filter(|node| node.pointer_handle().is_some()),
            Self::Drag(event) => target().filter(|node| node.kind == event.target_kind()),
        }
    }

    pub fn with_input<T>(
        &self,
        scene: &Node,
        path: &[usize],
        route: impl FnOnce(InputRoute<'_>) -> T,
    ) -> Option<T> {
        let node = self.input_target(scene, path)?;
        if node.mounted_item().is_some_and(|item| !item.is_live()) {
            return None;
        }
        let input = InputRoute {
            event: self,
            reads: None,
            root_visibility_overridden: false,
        };
        Some(property::with_input_path(|| {
            if self.follows_row(scene, path) {
                route(input)
            } else {
                property::watch_reads(|reads| {
                    route(InputRoute {
                        reads: Some(reads),
                        ..input
                    })
                })
            }
        }))
    }

    pub fn deliver_input(
        &self,
        ui: &mut (impl Component + ?Sized),
        scene: &Node,
        path: &[usize],
    ) -> bool {
        let original_path = path;
        self.with_input(scene, path, |input| {
            let mut relocated = false;
            let mut node = scene;
            let mut path = path;
            while let Some((&index, tail)) = path.split_first() {
                let Some(child) = node.child_at(index) else {
                    return false;
                };
                relocated |= child.metadata.services.layout_origin.is_some();
                if child.kind == ItemKind::Item2D
                    && let Some(delivered) = child.deliver_mounted_spatial_input(self, tail)
                {
                    return delivered;
                }
                if let Some(component) = &child.metadata.services.external_component {
                    return component
                        .with_mut(|ui| self.deliver_input(ui, child, tail))
                        .unwrap_or(false);
                }
                node = child;
                path = tail;
            }
            if let Self::Range(action) = self
                && let Some(range) = node.custom_range()
            {
                return range.apply(*action).is_some_and(|next| {
                    node.custom_item_event(CustomItemEvent::SetValue(next)) == EventResult::Accept
                });
            }
            let native = match self {
                Self::Pointer(event) => Some(CustomItemEvent::Pointer(event)),
                Self::Key(phase, event) => Some(CustomItemEvent::Key(*phase, event)),
                Self::Wheel(event) => Some(CustomItemEvent::Wheel(event)),
                Self::Focus(event) => Some(CustomItemEvent::Focus(*event)),
                Self::Dispatch("clicked") => Some(CustomItemEvent::Activate),
                _ => None,
            };
            let native_handled =
                native.is_some_and(|event| node.custom_item_event(event) == EventResult::Accept);
            if native_handled && matches!(self, Self::Key(..) | Self::Wheel(_)) {
                return true;
            }
            if relocated {
                return scene
                    .logical_input_path(original_path)
                    .is_some_and(|(logical, path)| ui.route_input(&logical, &path, input))
                    || native_handled;
            }
            ui.route_input(scene, original_path, input) || native_handled
        })
        .unwrap_or(false)
    }

    pub fn apply(&self, ui: &mut (impl Component + ?Sized), scene: &Node, path: &[usize]) -> bool {
        if let Self::Dispatch(event) = self {
            return scene
                .at_path(path)
                .and_then(Node::element_id)
                .is_some_and(|id| ui.dispatch(id, event));
        }
        if let Self::ReplayTable { redo } = self {
            return ui.replay_table_edit_at(scene, path, *redo);
        }
        let Some(handler) = ui.input_router() else {
            return matches!(self, Self::Control(ControlAction::ValidateTextSubmission))
                && scene
                    .interactive_at_path(path)
                    .is_some_and(Node::accepts_text_submission);
        };
        match self {
            Self::Dispatch(_) | Self::ReplayTable { .. } => false,
            Self::Edit(text) => handler.edit_at(scene, path, (*text).into()),
            Self::EditStyled(_) => false,
            Self::CommitCell { original, text } => {
                handler.commit_table_cell(scene, path, original, (*text).into())
            }
            Self::PasteTable(_) => false,
            Self::QueryTable(_) => false,
            Self::Range(action) => handler.adjust_range_at(scene, path, *action),
            Self::Control(action) => handler.control_at(scene, path, *action),
            Self::Drag(event) => handler.drag_event_at(scene, path, event),
            Self::Key(phase, event) => {
                handler.key_event_at(scene, path, *phase, event) == EventResult::Accept
            }
            Self::Wheel(event) => handler.wheel_event_at(scene, path, event) == EventResult::Accept,
            Self::Pointer(event) => handler.pointer_event_at(scene, path, event),
            Self::Focus(event) => handler.focus_event_at(scene, path, *event),
            Self::ResizeSplit(weights) => handler.resize_split_at(scene, path, weights),
            Self::ResizeSplitSizes(sizes) => handler.resize_split_sizes_at(scene, path, sizes),
        }
    }
}
