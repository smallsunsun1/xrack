use super::command::ControlAction;
use crate::{ItemKind, ListModel, Node, Property, PropertyId as Prop, RowKey};
use std::rc::Rc;
use std::sync::Arc;

/// Resolve an eligible option without giving each option independent selection state.
fn navigation_item_kind(kind: ItemKind) -> Option<ItemKind> {
    match kind {
        ItemKind::TabWidget => Some(ItemKind::Tab),
        ItemKind::TabBar => Some(ItemKind::TabButton),
        ItemKind::SwipeView => Some(ItemKind::SwipePage),
        _ => None,
    }
}

fn group_item_available(item: &Node, expected: ItemKind) -> bool {
    item.kind == expected && item.boolean(Prop::VISIBLE, true) && item.boolean(Prop::ENABLED, true)
}

pub fn group_item(node: &Node, index: usize) -> Option<&Node> {
    let expected = if node.kind == ItemKind::RadioGroup {
        ItemKind::RadioButton
    } else {
        navigation_item_kind(node.kind)?
    };
    node.children
        .get(index)
        .filter(|item| group_item_available(item, expected))
}

fn navigation_index(
    kind: ItemKind,
    requested: Option<&str>,
    index: Option<i64>,
    items: &[Node],
) -> Option<usize> {
    if kind == ItemKind::StackLayout {
        return match requested {
            Some(value) => {
                resolve_navigation_value(value, items.iter().map(|item| item.text(Prop::VALUE)))
            }
            None => usize::try_from(index.unwrap_or(0))
                .ok()
                .filter(|index| *index < items.len()),
        };
    }
    let expected = navigation_item_kind(kind)?;
    let eligible = |item: &Node| group_item_available(item, expected);
    if let Some(value) = requested {
        return resolve_navigation_value(
            value,
            items
                .iter()
                .map(|item| eligible(item).then(|| item.text(Prop::VALUE)).flatten()),
        );
    }
    if kind == ItemKind::TabWidget {
        let slot = usize::try_from(index.unwrap_or(0)).ok()?;
        return items.get(slot).filter(|item| eligible(item)).map(|_| slot);
    }
    resolve_swipe_index(index, items.iter().map(eligible))
}

#[doc(hidden)]
pub fn tab_is_closable(group: &Node, item: &Node) -> bool {
    matches!(
        (group.kind, item.kind),
        (ItemKind::TabBar, ItemKind::TabButton) | (ItemKind::TabWidget, ItemKind::Tab)
    ) && item.boolean(Prop::CLOSABLE, group.boolean("tabs-closable", false))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabClose {
    pub index: usize,
    row: Option<crate::RowKey>,
    stamp: Option<(u64, u64)>,
}

impl Node {
    #[doc(hidden)]
    pub fn tab_close(&self, index: usize) -> Option<TabClose> {
        let item = group_item(self, index)?;
        tab_is_closable(self, item).then_some(TabClose {
            index,
            row: item.row_key,
            stamp: self.model_stamp(),
        })
    }
}

/// Validate an offered close target against the current model and its live bindings.
#[doc(hidden)]
pub fn try_prepare_tab_close<M, E>(
    node: &Node,
    request: TabClose,
    route: crate::InputRoute<'_>,
    model: impl FnOnce() -> Result<Option<M>, E>,
    read: impl FnOnce(&M, usize) -> Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    if node.tab_close(request.index) != Some(request) {
        return Ok(None);
    }
    let expected = node
        .child_at(request.index)
        .and_then(|item| item.text(Prop::VALUE))
        .unwrap_or("");
    let mut label = None;
    let sample = || {
        if let Some(model) = model()? {
            label = read(&model, request.index)?.filter(|current| current == expected);
        }
        Ok(label.is_some())
    };
    let accepted = if route.checks_availability() {
        route.try_available(sample)?
    } else {
        sample()?
    };
    Ok(label.filter(|_| accepted && route.is_current()))
}

#[doc(hidden)]
pub fn prepare_tab_close<M>(
    node: &Node,
    request: TabClose,
    route: crate::InputRoute<'_>,
    model: impl FnOnce() -> Option<M>,
    read: impl FnOnce(&M, usize, bool) -> Option<String>,
) -> Option<String> {
    try_prepare_tab_close(
        node,
        request,
        route,
        || Ok::<_, std::convert::Infallible>(model()),
        |model, slot| Ok(read(model, slot, true)),
    )
    .unwrap_or_else(|error| match error {})
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabMove {
    pub from: usize,
    pub to: usize,
    source: crate::RowKey,
    destination: crate::RowKey,
    stamp: (u64, u64),
}

#[doc(hidden)]
pub fn moved_navigation_index(from: usize, to: usize, index: i64) -> i64 {
    let Ok(slot) = usize::try_from(index) else {
        return index;
    };
    if slot == from {
        to as i64
    } else if from < slot && slot <= to {
        index - 1
    } else if to <= slot && slot < from {
        index + 1
    } else {
        index
    }
}

impl TabMove {
    pub fn moved_index(self, index: i64) -> i64 {
        moved_navigation_index(self.from, self.to, index)
    }

    #[doc(hidden)]
    pub fn matches_model(self, model: &impl ListModel) -> bool {
        self.stamp == model.contents_stamp()
            && model.key_at(self.from) == Some(self.source)
            && model.key_at(self.to) == Some(self.destination)
    }
}

impl Node {
    #[doc(hidden)]
    pub fn tab_move(&self, from: usize, to: usize) -> Option<TabMove> {
        if !matches!(self.kind.behavior(), crate::ControlBehavior::TabGroup)
            || !self.boolean(Prop::REORDERABLE, false)
            || from == to
        {
            return None;
        }
        Some(TabMove {
            from,
            to,
            source: group_item(self, from)?.row_key?,
            destination: group_item(self, to)?.row_key?,
            stamp: self.model_stamp()?,
        })
    }
}

#[doc(hidden)]
pub fn try_prepare_tab_move<E>(
    node: &Node,
    movement: TabMove,
    input: crate::InputRoute<'_>,
    model: &impl ListModel,
    enabled: impl FnOnce() -> Result<bool, E>,
    mut available: impl FnMut(usize) -> Result<bool, E>,
) -> Result<bool, E> {
    if node.tab_move(movement.from, movement.to) != Some(movement) {
        return Ok(false);
    }
    Ok(input.try_available(|| {
        Ok(enabled()?
            && movement.matches_model(model)
            && available(movement.from)?
            && available(movement.to)?)
    })? && input.is_current()
        && movement.matches_model(model))
}

#[doc(hidden)]
pub fn prepare_tab_move<M: ListModel>(
    node: &Node,
    movement: TabMove,
    input: crate::InputRoute<'_>,
    model: &Rc<M>,
    enabled: impl FnOnce() -> bool,
    mut option: impl FnMut(&Rc<M>, usize, bool) -> Option<String>,
) -> bool {
    try_prepare_tab_move(
        node,
        movement,
        input,
        model.as_ref(),
        || Ok::<_, std::convert::Infallible>(enabled()),
        |index| Ok(option(model, index, false).is_some()),
    )
    .unwrap_or_else(|error| match error {})
}

/// Resolve a selectable option that is distinct from the scene's selected option.
#[doc(hidden)]
pub fn group_selection_item(node: &Node, index: usize) -> Option<&Node> {
    let item = group_item(node, index)?;
    (group_index(node) != Some(index)).then_some(item)
}

/// The flattened range and model stamp for a single declaration in a RadioGroup.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RadioOptionBlock {
    end: usize,
    stamp: Option<(u64, u64)>,
}

impl Node {
    #[doc(hidden)]
    pub fn record_radio_option_block(&mut self) {
        self.push_radio_option_block(None);
    }

    fn push_radio_option_block(&mut self, stamp: Option<(u64, u64)>) {
        let end = self.children.len();
        let blocks = self.radio_view_mut().blocks.get_or_insert_with(Rc::default);
        let start = blocks.last().map_or(0, |block| block.end);
        let scope = blocks.len() as u64 + 1;
        Rc::make_mut(blocks).push(RadioOptionBlock { end, stamp });
        for (row, option) in self.children_mut()[start..end].iter_mut().enumerate() {
            if option.kind == ItemKind::RadioButton {
                // Keep both anonymous fixed options and repeat rows identifiable after a reflow.
                if option.row_key.is_none() {
                    option.set_row_key(Some(crate::RowKey {
                        model: 0,
                        row: row as u64,
                        scope: 0,
                    }));
                }
                option.set_row_scope(scope);
            }
        }
    }

    /// Resolve the flattened scene position to a declaration and its local row.
    #[doc(hidden)]
    pub fn radio_option_location(&self, slot: usize) -> Option<(usize, usize)> {
        if slot >= self.children.len() {
            return None;
        }
        let Some(blocks) = &self.radio_view().blocks else {
            return Some((slot, 0));
        };
        let declaration = blocks.partition_point(|block| block.end <= slot);
        blocks.get(declaration)?;
        let start = declaration
            .checked_sub(1)
            .map_or(0, |previous| blocks[previous].end);
        Some((declaration, slot - start))
    }

    #[doc(hidden)]
    pub fn radio_option_model_is_current(
        &self,
        declaration: usize,
        model: &impl ListModel,
    ) -> bool {
        self.radio_view()
            .blocks
            .as_ref()
            .and_then(|blocks| blocks.get(declaration))
            .and_then(|block| block.stamp)
            == Some(model.contents_stamp())
    }
}

/// Validate the displayed option against the live group before committing a selection.
#[doc(hidden)]
pub fn try_prepare_group_selection<E>(
    node: &Node,
    index: usize,
    route: crate::InputRoute<'_>,
    model_current: impl FnOnce() -> Result<bool, E>,
    current: impl FnOnce() -> Result<crate::ButtonGroupSelection, E>,
    mut option: impl FnMut(usize, bool) -> Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    try_prepare_group_selection_with_model(
        node,
        index,
        route,
        || Ok((!route.checks_availability() || model_current()?).then_some(())),
        current,
        |_, slot, label| option(slot, label),
    )
}

/// Validate the model once and use that sample for every option read.
#[doc(hidden)]
pub fn try_prepare_group_selection_with_model<M, E>(
    node: &Node,
    index: usize,
    route: crate::InputRoute<'_>,
    model: impl FnOnce() -> Result<Option<M>, E>,
    current: impl FnOnce() -> Result<crate::ButtonGroupSelection, E>,
    mut option: impl FnMut(&M, usize, bool) -> Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    let Some(shown) = group_item(node, index) else {
        return Ok(None);
    };
    let by_navigation_value = matches!(
        node.kind,
        ItemKind::TabBar | ItemKind::TabWidget | ItemKind::SwipeView
    ) && node.text(Prop::CURRENT_VALUE).is_some();
    let read_value = node.kind == ItemKind::RadioGroup || by_navigation_value;
    let mut sample = None;
    if !route.checks_availability() {
        sample = model()?;
    } else if !route.try_available(|| {
        sample = model()?;
        Ok(sample.is_some())
    })? {
        return Ok(None);
    }
    let Some(sample) = sample else {
        return Ok(None);
    };
    let mut option = |slot, label| option(&sample, slot, label);
    let Some(label) = option(index, read_value)? else {
        return Ok(None);
    };
    if !route.is_current() || (read_value && label != crate::radio_value(shown)) {
        return Ok(None);
    }
    if by_navigation_value {
        // A value addresses the first eligible option carrying it.
        for preceding in 0..index {
            if option(preceding, true)?.as_ref() == Some(&label) || !route.is_current() {
                return Ok(None);
            }
        }
    }
    let current = current()?;
    if !route.is_current() {
        return Ok(None);
    }
    let unchanged = match current {
        crate::ButtonGroupSelection::Value(value) => value == label,
        crate::ButtonGroupSelection::Index(current) => {
            let current = usize::try_from(current).ok();
            if current == Some(index) {
                true
            } else if matches!(node.kind, ItemKind::TabBar | ItemKind::SwipeView) {
                let mut selected = false;
                let valid_current = if let Some(current) = current {
                    option(current, false)?.is_some()
                } else {
                    false
                };
                if !valid_current && route.is_current() {
                    selected = true;
                    for preceding in 0..index {
                        if option(preceding, false)?.is_some() || !route.is_current() {
                            selected = false;
                            break;
                        }
                    }
                }
                selected
            } else {
                false
            }
        }
    };
    // Both the painted header and the live binding must still identify the
    // same tab. A stale click cannot turn into a new selection or vice versa.
    let reselect = matches!(
        route.event(),
        crate::RoutedEvent::Control(ControlAction::ReselectTab(slot)) if *slot == index
    );
    if reselect
        && (!matches!(node.kind.behavior(), crate::ControlBehavior::TabGroup)
            || group_index(node) != Some(index))
    {
        return Ok(None);
    }
    Ok((unchanged == reselect && route.is_current()).then_some(label))
}

#[doc(hidden)]
pub fn prepare_group_selection_with_model<M>(
    node: &Node,
    index: usize,
    route: crate::InputRoute<'_>,
    model: impl FnOnce() -> Option<M>,
    current: impl FnOnce() -> crate::ButtonGroupSelection,
    mut option: impl FnMut(&M, usize, bool) -> Option<String>,
) -> Option<String> {
    try_prepare_group_selection_with_model(
        node,
        index,
        route,
        || Ok::<_, std::convert::Infallible>(model()),
        || Ok(current()),
        |model, slot, label| Ok(option(model, slot, label)),
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub fn prepare_group_selection(
    node: &Node,
    index: usize,
    route: crate::InputRoute<'_>,
    model_current: impl FnOnce() -> bool,
    current: impl FnOnce() -> crate::ButtonGroupSelection,
    mut option: impl FnMut(usize, bool) -> Option<String>,
) -> Option<String> {
    try_prepare_group_selection(
        node,
        index,
        route,
        || Ok::<_, std::convert::Infallible>(model_current()),
        || Ok(current()),
        |index, label| Ok(option(index, label)),
    )
    .unwrap_or_else(|error| match error {})
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[doc(hidden)]
pub enum PageIdentity {
    Row(RowKey),
    Named(Arc<str>),
    Slot(usize, ItemKind),
}

impl PageIdentity {
    pub fn of(page: &Node, slot: usize) -> Self {
        if let Some(key) = page.routing_row_key() {
            Self::Row(key)
        } else if let Some(id) = page.shared_element_id() {
            Self::Named(id)
        } else if let Some(id) = page.static_element_id() {
            Self::Named(Arc::from(id))
        } else {
            Self::Slot(slot, page.kind)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SwipePreviewRequest {
    Neighbor {
        from: (usize, PageIdentity),
        to: (usize, PageIdentity),
    },
    Back(u64),
}

/// The host requests one page for painting without activating it.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct SwipePreviewHandle(
    Rc<Property<Option<SwipePreviewRequest>>>,
    std::rc::Weak<Property<Arc<crate::StackSnapshot>>>,
);

impl std::fmt::Debug for SwipePreviewHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SwipePreviewHandle")
            .field(&Rc::as_ptr(&self.0))
            .finish()
    }
}

impl PartialEq for SwipePreviewHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl SwipePreviewHandle {
    pub(crate) fn for_stack(&self, snapshot: &Rc<Property<Arc<crate::StackSnapshot>>>) -> Self {
        Self(self.0.clone(), Rc::downgrade(snapshot))
    }

    pub fn request(&self, from: (usize, PageIdentity), to: (usize, PageIdentity)) {
        self.0
            .set_if_changed(Some(SwipePreviewRequest::Neighbor { from, to }));
    }

    pub fn request_back(&self, revision: u64) {
        self.0
            .set_if_changed(Some(SwipePreviewRequest::Back(revision)));
    }

    pub fn clear(&self) {
        self.0.set_if_changed(None);
    }

    fn slot(&self, active: Option<usize>, pages: &[Node]) -> Option<usize> {
        let SwipePreviewRequest::Neighbor { from, to } = self.0.get(|| None)? else {
            return None;
        };
        let available = |(slot, id): &(usize, PageIdentity)| {
            pages.get(*slot).is_some_and(|page| {
                group_item_available(page, ItemKind::SwipePage)
                    && PageIdentity::of(page, *slot) == *id
            })
        };
        (active == Some(from.0) && from.0 != to.0 && available(&from) && available(&to))
            .then_some(to.0)
    }

    fn back_slot(&self, node: &Node) -> Option<usize> {
        let SwipePreviewRequest::Back(revision) = self.0.get(|| None)? else {
            return None;
        };
        let stack = node
            .stack_view()
            .snapshot
            .as_ref()
            .filter(|stack| stack.revision() == revision)?;
        let route = stack.routes().get(stack.depth().checked_sub(2)?)?;
        node.stack_route_index(route)
    }
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SwipePreview {
    pub page: Option<(usize, Node)>,
}

impl Node {
    #[doc(hidden)]
    pub fn enable_swipe_preview(&mut self, handle: SwipePreviewHandle) {
        self.set_swipe_preview_handle(Some(handle));
        self.stack_view_mut().swipe_preview = Some(Box::new(SwipePreview { page: None }));
    }
}

impl Node {
    #[doc(hidden)]
    pub fn try_append_group_options<M: ListModel, E>(
        &mut self,
        source: impl FnOnce() -> Result<Rc<M>, E>,
        render: impl FnOnce(&Rc<M>) -> Result<Vec<Node>, E>,
    ) -> Result<(), E> {
        let radio = self.kind == ItemKind::RadioGroup;
        let mut stamp = None;
        let options = crate::try_render_rows_from_source(
            || {
                let model = source()?;
                if radio {
                    stamp = Some(model.contents_stamp());
                } else {
                    self.snapshot_group_options(&*model);
                }
                Ok(model)
            },
            |model| render(&model),
        )?;
        self.extend_children(options);
        if radio {
            self.push_radio_option_block(stamp);
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn append_group_options<M: ListModel>(
        &mut self,
        source: impl FnOnce() -> Rc<M>,
        render: impl FnOnce(&Rc<M>) -> Vec<Node>,
    ) {
        self.try_append_group_options(
            || Ok::<_, std::convert::Infallible>(source()),
            |model| Ok(render(model)),
        )
        .unwrap_or_else(|error| match error {});
    }

    #[doc(hidden)]
    pub fn try_append_navigation_pages<M: ListModel, E>(
        &mut self,
        source: impl FnOnce() -> Result<Rc<M>, E>,
        describe: impl FnMut(&Rc<M>, usize) -> Result<Node, E>,
        mount: impl FnOnce(&Rc<M>, Option<usize>) -> Result<Vec<Node>, E>,
    ) -> Result<(), E> {
        self.try_append_navigation_pages_with_preview(source, describe, |model, [active, _]| {
            mount(model, active)
        })
    }

    #[doc(hidden)]
    pub fn append_navigation_pages<M: ListModel>(
        &mut self,
        source: impl FnOnce() -> Rc<M>,
        mut describe: impl FnMut(&Rc<M>, usize) -> Node,
        mount: impl FnOnce(&Rc<M>, Option<usize>) -> Vec<Node>,
    ) {
        self.try_append_navigation_pages(
            || Ok::<_, std::convert::Infallible>(source()),
            |model, slot| Ok(describe(model, slot)),
            |model, slot| Ok(mount(model, slot)),
        )
        .unwrap_or_else(|error| match error {});
    }

    /// Project navigation metadata for every page and mount the selected row and any paint-only swipe preview.
    #[doc(hidden)]
    pub fn try_append_navigation_pages_with_preview<M: ListModel, E>(
        &mut self,
        source: impl FnOnce() -> Result<Rc<M>, E>,
        mut describe: impl FnMut(&Rc<M>, usize) -> Result<Node, E>,
        mount: impl FnOnce(&Rc<M>, [Option<usize>; 2]) -> Result<Vec<Node>, E>,
    ) -> Result<(), E> {
        let requested = self.text(Prop::CURRENT_VALUE).map(str::to_owned);
        let index = self.int(Prop::CURRENT_INDEX);
        let visible = self.is_visible();
        let kind = self.kind;
        let mut stamp = None;
        let preview_handle = self.swipe_preview_handle();
        let mut painted = None;
        let pages = crate::try_render_rows_from_source(
            || {
                let model = source()?;
                stamp = Some(model.contents_stamp());
                Ok(model)
            },
            |model| {
                let stamp = model.contents_stamp();
                let mut pages = crate::list::try_render_stable_rows(
                    model.as_ref(),
                    model.structure_stamp(),
                    0..model.row_count().min(4096),
                    |slot| {
                        let mut page = describe(&model, slot)?;
                        page.set_row_key(Some(model.row_key(slot)));
                        Ok(page)
                    },
                )?;
                let active = visible
                    .then(|| navigation_index(kind, requested.as_deref(), index, &pages))
                    .flatten();
                let preview_slot = preview_handle
                    .as_ref()
                    .and_then(|handle| handle.slot(active, &pages));
                let mut mounted = mount(&model, [active, preview_slot])?.into_iter();
                if model.contents_stamp() != stamp {
                    return Ok(Vec::new());
                }
                if let Some(slot) = active {
                    let Some(page) = mounted.next() else {
                        return Ok(Vec::new());
                    };
                    if page.row_key != pages[slot].row_key {
                        return Ok(Vec::new());
                    }
                    pages[slot] = page;
                }
                if let Some(slot) = preview_slot
                    && let Some(page) = mounted.next()
                    && page.row_key == pages[slot].row_key
                {
                    painted = Some((slot, page));
                }
                Ok(pages)
            },
        )?;
        if let Some(preview) = self.swipe_preview_mut() {
            preview.page = if pages.is_empty() { None } else { painted };
        }
        self.set_model_stamp(stamp);
        self.extend_children(pages);
        Ok(())
    }

    #[doc(hidden)]
    pub fn append_navigation_pages_with_preview<M: ListModel>(
        &mut self,
        source: impl FnOnce() -> Rc<M>,
        mut describe: impl FnMut(&Rc<M>, usize) -> Node,
        mount: impl FnOnce(&Rc<M>, [Option<usize>; 2]) -> Vec<Node>,
    ) {
        self.try_append_navigation_pages_with_preview(
            || Ok::<_, std::convert::Infallible>(source()),
            |model, slot| Ok(describe(model, slot)),
            |model, slot| Ok(mount(model, slot)),
        )
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn snapshot_group_options(&mut self, model: &impl ListModel) {
        self.set_model_stamp(Some(model.contents_stamp()));
    }

    #[doc(hidden)]
    pub fn group_options_are_current(&self, model: &impl ListModel) -> bool {
        self.model_stamp() == Some(model.contents_stamp())
    }
}

pub fn group_index(node: &Node) -> Option<usize> {
    if node.kind == ItemKind::StackLayout || navigation_item_kind(node.kind).is_some() {
        return navigation_index(
            node.kind,
            node.text(Prop::CURRENT_VALUE),
            node.int(Prop::CURRENT_INDEX),
            &node.children,
        );
    }
    if node.kind == ItemKind::RadioGroup {
        let mut selection = node.text(Prop::CURRENT_VALUE).map_or_else(
            || crate::ButtonGroupSelection::Index(node.int(Prop::CURRENT_INDEX).unwrap_or(-1)),
            |value| crate::ButtonGroupSelection::Value(value.to_owned()),
        );
        return selection.select_radio_option(node.children.len(), |index, label| {
            group_item(node, index).map(|item| if label { crate::radio_value(item) } else { "" })
        });
    }
    let index = usize::try_from(node.int(Prop::CURRENT_INDEX).unwrap_or(0)).ok()?;
    group_item(node, index).map(|_| index)
}

impl Node {
    /// Mount the same SwipePage that layout will select from the rendered page properties.
    #[doc(hidden)]
    pub fn mount_active_swipe_page<T>(
        &mut self,
        mount: impl FnOnce(usize, &mut Node) -> T,
    ) -> Option<T> {
        if self.kind != ItemKind::SwipeView || !self.is_visible() {
            return None;
        }
        let index = group_index(self)?;
        Some(mount(index, &mut self.children_mut()[index]))
    }

    /// Populate the adjacent page outside the live scene while a swipe is in progress.
    #[doc(hidden)]
    pub fn try_mount_swipe_pages<E>(
        &mut self,
        mut mount: impl FnMut(usize, &mut Node) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.kind == ItemKind::StackView {
            self.stack_view_mut().swipe_preview = None;
            if !self.is_visible() {
                return Ok(());
            }
            let eligible = |page: &Node| page.is_visible() && page.boolean(Prop::ENABLED, true);
            // Two adjacent entries can mount the same declaration. Start the
            // preview from its empty shell before adding the current children.
            let preview = self.swipe_preview_handle().and_then(|handle| {
                let index = handle.back_slot(self)?;
                let page = self
                    .children
                    .get(index)
                    .filter(|page| eligible(page))?
                    .clone();
                Some((handle, index, page))
            });
            if let Some(index) = self.stack_page_index()
                && eligible(&self.children[index])
            {
                mount(index, &mut self.children_mut()[index])?;
            }
            if let Some((handle, index, mut page)) = preview {
                if let (Some(stack), Some(property)) =
                    (self.stack_view().snapshot.as_ref(), handle.1.upgrade())
                {
                    stack.with_entry(&property, stack.depth() - 2, || mount(index, &mut page))?;
                } else {
                    mount(index, &mut page)?;
                }
                self.stack_view_mut().swipe_preview = Some(Box::new(SwipePreview {
                    page: Some((index, page)),
                }));
            }
            return Ok(());
        }
        self.mount_active_swipe_page(&mut mount).transpose()?;
        let active = self.is_visible().then(|| group_index(self)).flatten();
        let mut painted = None;
        if let Some(slot) = self
            .swipe_preview_handle()
            .and_then(|handle| handle.slot(active, &self.children))
            && let Some(mut page) = self.children.get(slot).cloned()
        {
            mount(slot, &mut page)?;
            painted = Some((slot, page));
        }
        if let Some(preview) = self.swipe_preview_mut() {
            preview.page = painted;
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn mount_swipe_pages(&mut self, mut mount: impl FnMut(usize, &mut Node)) {
        self.try_mount_swipe_pages(|slot, node| {
            mount(slot, node);
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap_or_else(|error| match error {});
    }
}

/// Find the first eligible option addressed by a navigation value.
#[doc(hidden)]
pub fn resolve_navigation_value<V: AsRef<str>>(
    requested: &str,
    options: impl IntoIterator<Item = Option<V>>,
) -> Option<usize> {
    try_resolve_navigation_value(
        requested,
        options.into_iter().map(Ok::<_, std::convert::Infallible>),
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub fn try_resolve_navigation_value<V: AsRef<str>, E>(
    requested: &str,
    options: impl IntoIterator<Item = Result<Option<V>, E>>,
) -> Result<Option<usize>, E> {
    for (index, option) in options.into_iter().enumerate() {
        if option?.is_some_and(|value| value.as_ref() == requested) {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

/// Preserve declared page indexes while falling back to the first available page.
#[doc(hidden)]
pub fn resolve_swipe_index(
    requested: Option<i64>,
    available: impl IntoIterator<Item = bool>,
) -> Option<usize> {
    try_resolve_swipe_index(
        requested,
        available.into_iter().map(Ok::<_, std::convert::Infallible>),
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub fn try_resolve_swipe_index<E>(
    requested: Option<i64>,
    available: impl IntoIterator<Item = Result<bool, E>>,
) -> Result<Option<usize>, E> {
    let requested = requested.and_then(|index| usize::try_from(index).ok());
    let mut first = None;
    for (index, available) in available.into_iter().enumerate() {
        if available? {
            if requested == Some(index) {
                return Ok(Some(index));
            }
            first.get_or_insert(index);
        }
    }
    Ok(first)
}
