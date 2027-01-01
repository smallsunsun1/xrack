//! Scene queries used by generated code, hosts and layout.
use crate::*;

pub fn editable_table_cell(node: &Node) -> bool {
    matches!(node.kind, ItemKind::TableCell | ItemKind::TreeCell)
        && node.boolean(PropertyId::EDITABLE, false)
        && !node.boolean("read-only", false)
}
impl Node {
    #[doc(hidden)]
    pub fn table_edit_history_enabled(&self) -> bool {
        self.boolean("undoable", false) || self.boolean("pasteable", false)
    }

    #[doc(hidden)]
    pub fn table_edit_history_model(&self, path: &[usize]) -> Option<u64> {
        let table = self.interactive_at_path(path)?;
        if !table.table_edit_history_enabled() {
            return None;
        }
        table.model_stamp().map(|(model, _)| model)
    }

    pub fn calendar_cells(&self) -> Option<&[Node]> {
        self.children
            .last()
            .filter(|child| child.kind == ItemKind::CalendarCells)
            .map(|child| child.children.as_slice())
    }

    pub fn is_item_delegate(&self) -> bool {
        self.boolean(crate::scene_key!("__item-delegate"), false)
    }

    #[doc(hidden)]
    pub fn enables_children(&self) -> bool {
        !self.input_requires_enabled(false) || self.common_properties().enabled
    }

    #[doc(hidden)]
    pub fn input_requires_enabled(&self, is_target: bool) -> bool {
        is_target
            || !(is_drag_area(self.kind)
                || matches!(
                    self.kind,
                    ItemKind::WindowMoveArea
                        | ItemKind::ScaleRotateGestureHandler
                        | ItemKind::SwipeGestureHandler
                        | ItemKind::WheelHandler
                        | ItemKind::HoverHandler
                        | ItemKind::TouchArea
                ))
    }
    pub fn check_state(&self) -> CheckState {
        match self.custom_role() {
            Some(CustomItemRole::CheckBox(state)) => return state,
            Some(CustomItemRole::Switch(checked)) => return checked.into(),
            _ => {}
        }
        match self.properties.get(PropertyId::CHECK_STATE) {
            Some(crate::PropertyRef::CheckState(state)) if self.kind == ItemKind::CheckBox => {
                *state
            }
            _ => self.boolean(PropertyId::CHECKED, false).into(),
        }
    }

    pub fn date(&self, name: &str) -> Option<Date> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Date(date)) => Some(*date),
            _ => None,
        }
    }

    pub fn time(&self, name: &str) -> Option<Time> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Time(time)) => Some(*time),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn set_loaded_fonts(&mut self, fonts: Option<LoadedFonts>) {
        if self.common.loaded_fonts != fonts {
            self.view_mut().loaded_fonts = fonts;
        }
    }

    #[doc(hidden)]
    pub fn set_embedded_fonts(&mut self, fonts: Option<&'static EmbeddedFonts>) {
        if self.common.fonts != fonts {
            self.view_mut().fonts = fonts;
        }
    }

    #[doc(hidden)]
    pub fn observe_custom_item_updates(&mut self) {
        if let Some(handle) = self.geometry_handle() {
            let [paint, layout] = handle.custom_item_revisions();
            self.write_inputs([
                ("__custom-paint-revision", crate::PropertyValue::Int(paint)),
                (
                    "__custom-layout-revision",
                    crate::PropertyValue::Int(layout),
                ),
            ]);
        }
    }

    pub fn find(&self, id: &str) -> Option<&Node> {
        if self.element_id() == Some(id) {
            Some(self)
        } else {
            self.children.iter().find_map(|n| n.find(id))
        }
    }

    #[inline]
    fn dimension(&self, key: PropertyKey<'_>) -> Dimension {
        match key.id() {
            Some(PropertyId::X) => self.geometry().x,
            Some(PropertyId::Y) => self.geometry().y,
            Some(PropertyId::WIDTH) => self.geometry().width,
            Some(PropertyId::HEIGHT) => self.geometry().height,
            _ => match self.properties.get(key) {
                Some(PropertyRef::Length(px)) => Dimension::Absolute(px),
                Some(PropertyRef::Percent(fraction)) => Dimension::Relative(fraction),
                _ => Dimension::Auto,
            },
        }
    }

    #[inline]
    pub fn length<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<f32> {
        let name = name.into();
        match self.dimension(name) {
            Dimension::Absolute(Length(value)) if value.is_finite() => {
                self.layout_length(name, value)
            }
            _ => None,
        }
    }

    #[inline]
    fn layout_length(&self, name: PropertyKey<'_>, value: f64) -> Option<f32> {
        if value.abs() > 1_000_000.0
            && (matches!(
                name.name(),
                "canvas-content-w" | "canvas-content-h" | "canvas-offset-x" | "canvas-offset-y"
            ) || matches!(
                name.id(),
                Some(PropertyId::X | PropertyId::Y | PropertyId::WIDTH | PropertyId::HEIGHT)
            ) && self.boolean(PropertyId::CANVAS_LAYOUT, false))
        {
            let value = value as f32;
            value.is_finite().then_some(value)
        } else {
            Some(value.clamp(-1_000_000.0, 1_000_000.0) as f32)
        }
    }

    #[inline]
    pub fn relative_length<'a>(
        &self,
        name: impl Into<PropertyKey<'a>>,
        reference: f32,
    ) -> Option<f32> {
        let name = name.into();
        match self.dimension(name) {
            Dimension::Relative(Percent(factor)) if factor.is_finite() => {
                Some((factor * f64::from(reference)).clamp(-1_000_000.0, 1_000_000.0) as f32)
            }
            Dimension::Absolute(Length(value)) if value.is_finite() => {
                self.layout_length(name, value)
            }
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn can_pull_to_refresh(&self) -> bool {
        self.boolean(PropertyId::PULL_TO_REFRESH, false) && !self.boolean("refreshing", false)
    }

    #[doc(hidden)]
    pub fn scene_texture_source(&self) -> Option<&str> {
        if matches!(self.kind, ItemKind::Rectangle | ItemKind::SceneView3D) {
            self.text("texture-source").filter(|name| !name.is_empty())
        } else {
            None
        }
    }

    #[doc(hidden)]
    pub fn image_texture_input(&self) -> Option<&str> {
        if self.kind == ItemKind::Image {
            self.sampled_texture_inputs().next()
        } else {
            None
        }
    }

    #[doc(hidden)]
    pub fn sampled_texture_slots(&self) -> impl Iterator<Item = &str> {
        let (textures, single) = match self.kind {
            ItemKind::CustomRender => (self.strings("texture-inputs"), self.text("texture-input")),
            ItemKind::Image => (&[][..], self.text("texture-input")),
            _ => (&[][..], None),
        };
        textures
            .iter()
            .map(String::as_str)
            .chain(single.filter(|_| textures.is_empty()))
    }

    #[doc(hidden)]
    pub fn sampled_texture_inputs(&self) -> impl Iterator<Item = &str> {
        self.sampled_texture_slots()
            .take(xrack_syntax::builtins::SHADER_EFFECT_TEXTURE_LIMIT)
            .filter(|name| !name.is_empty())
    }

    /// Keep this named source in its texture instead of the 2D window.
    #[doc(hidden)]
    #[inline]
    pub fn scene_texture_only(&self) -> bool {
        self.kind.is_spatial()
            || matches!(self.kind, ItemKind::Rectangle | ItemKind::SceneView3D)
                && self.boolean(PropertyId::TEXTURE_ONLY, false)
                && self.scene_texture_source().is_some()
    }

    pub fn boolean<'a>(&self, name: impl Into<PropertyKey<'a>>, default: bool) -> bool {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Bool(value)) => value,
            _ => default,
        }
    }

    pub fn text<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<&str> {
        let name = name.into();
        if name.id() == Some(PropertyId::TEXT)
            && let Some(text) = self.text_properties()
        {
            return text.text.as_str();
        }
        match self.properties.get(name) {
            Some(crate::PropertyRef::String(value)) => Some(value),
            Some(crate::PropertyRef::StyledText(value)) => Some(value.text()),
            _ => None,
        }
    }

    pub fn font<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<&Font> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Font(font)) => Some(font),
            _ => None,
        }
    }

    pub fn font_size(&self) -> Option<f32> {
        self.length(PropertyId::FONT_SIZE).or_else(|| {
            self.font(crate::scene_key!("font"))
                .and_then(Font::finite_size)
        })
    }

    #[doc(hidden)]
    pub fn selectable_styled_text(&self) -> bool {
        self.kind == ItemKind::StyledText && self.boolean("selectable", false)
    }

    #[doc(hidden)]
    pub fn text_read_only(&self) -> bool {
        self.kind == ItemKind::StyledText || self.boolean("read-only", false)
    }

    pub fn styled_text<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<&StyledText> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::StyledText(value)) => Some(value),
            _ => None,
        }
    }

    /// Only generated or interpreted two-way styled bindings own the text.
    /// A highlight overlay must never turn an ordinary editor into a rich one.
    #[doc(hidden)]
    pub fn set_editable_styled_text(&mut self, value: StyledText) {
        self.editor_view_mut().editable_styled_text = true;
        self.write_input("text", String::from(value.text()));
        self.write_input("styled-content", value);
    }

    #[doc(hidden)]
    pub fn editable_styled_text(&self) -> Option<&StyledText> {
        self.editor_view()
            .editable_styled_text
            .then(|| self.matching_styled_text())
            .flatten()
    }

    /// A syntax highlighter can lag behind an edit. Its old offsets cannot
    /// name links in the current document, even if an offset is still valid.
    #[doc(hidden)]
    pub fn link_document(&self) -> Option<&StyledText> {
        self.matching_styled_text()
            .filter(|document| !document.links().is_empty())
    }

    fn matching_styled_text(&self) -> Option<&StyledText> {
        let document = match self.kind {
            ItemKind::StyledText => self.styled_text(PropertyId::TEXT)?,
            ItemKind::TextArea | ItemKind::TextEdit => {
                let styled = self.styled_text(PropertyId::STYLED_CONTENT)?;
                if self.is_password() || styled.text() != text_input_value(self) {
                    return None;
                }
                styled
            }
            _ => return None,
        };
        Some(document)
    }

    #[doc(hidden)]
    pub fn matches_editor_link_source(&self, value: &str, revision: i64) -> bool {
        self.text_document_revision() == revision
            && !self.is_password()
            && text_input_value(self) == value
    }

    /// Resolve a link only while the displayed document matches the live binding.
    #[doc(hidden)]
    pub fn try_prepare_text_link<E>(
        &self,
        index: impl Into<Option<usize>>,
        input: InputRoute<'_>,
        live: impl FnOnce() -> Result<StyledText, E>,
    ) -> Result<Option<&str>, E> {
        let href = match index.into() {
            None => "",
            Some(i) => {
                let Some(document) = self.link_document() else {
                    return Ok(None);
                };
                let Some(link) = document.links().get(i) else {
                    return Ok(None);
                };
                link.href.as_ref()
            }
        };
        let property = if self.kind == ItemKind::StyledText {
            "text"
        } else {
            "styled-content"
        };
        input.try_prepare(
            || Ok(true),
            || Ok((self.styled_text(property) == Some(&live()?)).then_some(href)),
        )
    }

    #[doc(hidden)]
    pub fn prepare_text_link(
        &self,
        index: impl Into<Option<usize>>,
        input: InputRoute<'_>,
        live: impl FnOnce() -> StyledText,
    ) -> Option<&str> {
        self.try_prepare_text_link(index, input, || Ok::<_, std::convert::Infallible>(live()))
            .unwrap_or_else(|error| match error {})
    }

    pub fn strings<'a>(&self, name: impl Into<PropertyKey<'a>>) -> &[String] {
        match self.properties.get(name) {
            Some(crate::PropertyRef::StringList(values)) => values,
            Some(crate::PropertyRef::Choice(list)) => list.string_labels().unwrap_or_default(),
            _ => &[],
        }
    }

    pub fn float<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<f32> {
        self.number(name)
            .map(|value| value.clamp(-1_000_000.0, 1_000_000.0) as f32)
    }

    pub fn number<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<f64> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Float(value)) if value.is_finite() => Some(value),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn scene_view_render_mode(&self) -> SceneViewRenderMode {
        if self.kind != ItemKind::SceneView3D {
            return SceneViewRenderMode::Offscreen;
        }
        match self.text("render-mode") {
            Some("inline") => SceneViewRenderMode::Inline,
            Some("underlay") => SceneViewRenderMode::Underlay,
            Some("overlay") => SceneViewRenderMode::Overlay,
            _ => SceneViewRenderMode::Offscreen,
        }
    }

    #[doc(hidden)]
    pub fn scene_internal_passes_disabled(&self) -> bool {
        self.kind == ItemKind::SceneView3D
            && self.text("render-overrides") == Some("disable-internal-passes")
    }

    #[inline]
    pub fn layout_direction(&self) -> Option<LayoutDirection> {
        match self.properties.get(PropertyId::LAYOUT_DIRECTION) {
            Some(crate::PropertyRef::LayoutDirection(direction)) => Some(*direction),
            _ => None,
        }
    }

    pub fn orientation(&self) -> Orientation {
        match self.properties.get(PropertyId::ORIENTATION) {
            Some(crate::PropertyRef::Orientation(value)) => *value,
            _ if matches!(
                self.kind,
                ItemKind::ScrollBar | ItemKind::ScrollIndicator | ItemKind::ToolSeparator
            ) =>
            {
                Orientation::Vertical
            }
            _ => Orientation::Horizontal,
        }
    }

    pub fn dial_input_mode(&self) -> DialInputMode {
        match self.properties.get("input-mode") {
            Some(crate::PropertyRef::DialInputMode(value)) => *value,
            _ => DialInputMode::Circular,
        }
    }

    pub fn scroll_bar_policy(&self, orientation: Orientation) -> ScrollBarPolicy {
        let property = match orientation {
            Orientation::Horizontal => "horizontal-scroll-bar-policy",
            Orientation::Vertical => "vertical-scroll-bar-policy",
        };
        match self.properties.get(property) {
            Some(crate::PropertyRef::ScrollBarPolicy(policy)) => *policy,
            _ => ScrollBarPolicy::AsNeeded,
        }
    }

    #[doc(hidden)]
    pub fn mouse_selection_mode(&self) -> MouseSelectionMode {
        match self.properties.get("mouse-selection-mode") {
            Some(crate::PropertyRef::MouseSelectionMode(mode)) => *mode,
            _ => MouseSelectionMode::default(),
        }
    }

    pub fn text_wrap(&self) -> TextWrap {
        match self.properties.get(PropertyId::WRAP) {
            Some(crate::PropertyRef::TextWrap(wrap)) => *wrap,
            _ => TextWrap::default(),
        }
    }

    pub fn is_password(&self) -> bool {
        self.input_type() == InputType::Password
    }

    /// Logical stroke shared by painting, input methods and caret queries.
    pub fn text_cursor_width(&self) -> f32 {
        self.length("cursor-width")
            .filter(|n| n.is_finite())
            .unwrap_or(1.)
            .clamp(1., 16.)
    }

    /// Application-assigned document generation. Change it when reusing an
    /// editor for another document, even if the displayed bytes are identical.
    #[doc(hidden)]
    pub fn text_document_revision(&self) -> i64 {
        if is_text_input(self.kind)
            || matches!(self.kind, ItemKind::ComboBox | ItemKind::StyledText)
        {
            self.int(PropertyId::DOCUMENT_REVISION).unwrap_or_default()
        } else {
            0
        }
    }

    pub fn password_masked(&self) -> bool {
        self.is_password() && !self.boolean("password-visible", false)
    }

    pub fn dialog_role(&self) -> DialogRole {
        match self.properties.get("role") {
            Some(crate::PropertyRef::DialogRole(role)) => *role,
            _ => DialogRole::default(),
        }
    }

    pub fn standard_button_kind(&self) -> Option<StandardButtonKind> {
        match (self.kind, self.properties.get("kind")) {
            (ItemKind::Button, Some(crate::PropertyRef::StandardButtonKind(kind))) => Some(*kind),
            _ => None,
        }
    }

    pub fn swipe_side(&self) -> SwipeSide {
        match self.properties.get("open-side") {
            Some(crate::PropertyRef::SwipeSide(side)) => *side,
            _ => SwipeSide::Closed,
        }
    }

    #[doc(hidden)]
    pub fn accepts_swipe_side(&self, current: SwipeSide, side: SwipeSide) -> bool {
        self.swipe_side() == current
            && current != side
            && (side == SwipeSide::Closed || self.swipe_panel(side).is_some())
    }

    pub fn swipe_panel(&self, side: SwipeSide) -> Option<&Node> {
        let kind = side.panel()?;
        self.children
            .iter()
            .find(|child| child.kind == kind && child.is_visible())
    }

    #[doc(hidden)]
    pub fn allows_full_swipe(&self, side: SwipeSide) -> bool {
        side.full_swipe_property()
            .is_some_and(|name| self.boolean(name, false))
            && self
                .swipe_panel(side)
                .is_some_and(|panel| panel.boolean(PropertyId::ENABLED, true))
    }

    pub fn drawer_edge(&self) -> DrawerEdge {
        match self.properties.get("edge") {
            Some(crate::PropertyRef::DrawerEdge(edge)) => *edge,
            _ => DrawerEdge::Left,
        }
    }

    pub fn selection_gesture(&self) -> SelectionGesture {
        match self.properties.get("selection-gesture") {
            Some(crate::PropertyRef::SelectionGesture(gesture)) => *gesture,
            _ => SelectionGesture::Auto,
        }
    }

    pub fn selection_hold_interval(&self) -> u64 {
        self.int("selection-hold-interval")
            .unwrap_or(500)
            .clamp(100, 5000) as u64
    }

    pub fn selection_target(&self) -> SelectionTarget {
        match self.properties.get("selection-target") {
            Some(crate::PropertyRef::SelectionTarget(target)) => *target,
            _ => SelectionTarget::Rows,
        }
    }

    #[doc(hidden)]
    pub fn handles_wheel(&self) -> bool {
        self.kind == ItemKind::WheelHandler
            || matches!(self.kind, ItemKind::TouchArea | ItemKind::CustomItem)
                && self.scroll_event_handler()
    }

    #[doc(hidden)]
    pub fn accepts_pointer_button(&self, button: PointerButton) -> bool {
        match self.properties.get("accepted-buttons") {
            Some(crate::PropertyRef::PointerButtons(buttons)) => buttons.contains(button),
            _ => true,
        }
    }

    pub fn cursor_shape(&self) -> CursorShape {
        match self.properties.get("cursor-shape") {
            Some(crate::PropertyRef::CursorShape(shape)) => *shape,
            _ => CursorShape::Auto,
        }
    }

    pub fn is_modal(&self) -> bool {
        is_modal_overlay(self.kind)
            || self.kind == ItemKind::PopupWindow && self.boolean("modal", false)
    }

    pub fn stack_page_index(&self) -> Option<usize> {
        self.stack_route_index(self.stack_view().snapshot.as_ref()?.current()?)
    }

    #[doc(hidden)]
    pub fn stack_route_index(&self, page: &str) -> Option<usize> {
        self.children
            .iter()
            .position(|node| node.text("__stack-route").or_else(|| node.element_id()) == Some(page))
    }

    pub fn int<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<i64> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Int(value)) => Some(value),
            _ => None,
        }
    }

    pub fn image<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<Image> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Image(value)) => Some(value.clone()),
            _ => None,
        }
    }

    pub fn image_asset<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<ImageAsset> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Image(value)) => Some(value.clone().into()),
            Some(crate::PropertyRef::ImageAsset(value)) => Some(value.clone()),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn image_size<'a>(&self, name: impl Into<PropertyKey<'a>>) -> [u32; 2] {
        match self.properties.get(name) {
            Some(crate::PropertyRef::Image(image)) => image.size(),
            Some(crate::PropertyRef::ImageAsset(asset)) => asset.size(),
            _ => [0, 0],
        }
    }

    pub fn image_fit<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<ImageFit> {
        match self.properties.get(name) {
            Some(crate::PropertyRef::ImageFit(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn image_tile_mode<'a>(&self, name: impl Into<PropertyKey<'a>>) -> ImageTileMode {
        match self.properties.get(name) {
            Some(crate::PropertyRef::ImageTileMode(value)) => *value,
            _ => ImageTileMode::default(),
        }
    }

    pub fn color<'a>(&self, name: impl Into<PropertyKey<'a>>) -> Option<Color> {
        let name = name.into();
        if name.id() == Some(PropertyId::COLOR)
            && let Some(text) = self.text_properties()
        {
            return text.color;
        }
        if name.id() == Some(PropertyId::BACKGROUND)
            && let Some(rect) = self.rectangle_properties()
        {
            return rect.background.as_ref()?.color();
        }
        match self.properties.get(name) {
            Some(crate::PropertyRef::Color(value)) => Some(value),
            Some(crate::PropertyRef::Brush(Brush::Solid(value))) => Some(*value),
            _ => None,
        }
    }

    pub fn color_scheme(&self) -> Option<ColorScheme> {
        match self.properties.get("color-scheme") {
            Some(crate::PropertyRef::ColorScheme(scheme)) => Some(*scheme),
            _ => None,
        }
    }

    /// Look up a child by the logical index used in scene paths.
    pub fn child_at(&self, index: usize) -> Option<&Self> {
        self.children.get(self.child_slot(index)?)
    }

    #[doc(hidden)]
    pub fn child_at_mut(&mut self, index: usize) -> Option<&mut Self> {
        let index = self.child_slot(index)?;
        self.children.get(index)?;
        self.children_mut().get_mut(index)
    }

    /// Iterate stored children with their logical indices.
    pub fn materialized_children(
        &self,
    ) -> impl DoubleEndedIterator<Item = (usize, &Self)> + ExactSizeIterator {
        self.table_columns()
            .window
            .materialized_indices(self.children.len())
            .zip(&self.children)
    }

    #[doc(hidden)]
    pub fn control_part(&self, kind: impl Into<ItemKind>) -> Option<&Self> {
        self.control_part_entry(kind.into()).map(|(_, part)| part)
    }

    #[doc(hidden)]
    pub fn control_part_entry(&self, kind: ItemKind) -> Option<(usize, &Self)> {
        self.children
            .iter()
            .enumerate()
            .find(|(_, child)| child.kind == kind)
    }

    #[doc(hidden)]
    pub fn combo_content(&self) -> Option<&Self> {
        if combo_editable(self) {
            return None;
        }
        self.control_part(ItemKind::ComboContent)
            .filter(|part| part.is_visible())
    }

    #[doc(hidden)]
    pub fn is_control_part(&self) -> bool {
        self.kind.control_part().is_some_and(|part| part.artwork)
    }

    #[doc(hidden)]
    pub const PROGRESS_PARTS: [ItemKind; 2] = [ItemKind::ProgressTrack, ItemKind::ProgressFill];

    #[doc(hidden)]
    pub const SCROLL_PARTS: [ItemKind; 2] = [ItemKind::ScrollTrack, ItemKind::ScrollThumb];

    #[doc(hidden)]
    pub fn has_scroll_parts(&self) -> bool {
        matches!(self.kind, ItemKind::ScrollBar | ItemKind::ScrollIndicator)
            && self
                .children
                .iter()
                .any(|child| Self::SCROLL_PARTS.contains(&child.kind))
    }

    #[doc(hidden)]
    pub fn has_progress_parts(&self) -> bool {
        self.kind == ItemKind::ProgressIndicator
            && self
                .children
                .iter()
                .any(|child| Self::PROGRESS_PARTS.contains(&child.kind))
    }

    pub fn at_path(&self, path: &[usize]) -> Option<&Self> {
        let mut node = self;
        for &index in path {
            node = node.child_at(index)?;
        }
        Some(node)
    }

    /// Check the state that controls which descendants may receive input.
    #[doc(hidden)]
    pub fn try_input_scope_available<E>(
        &self,
        child: Option<&Self>,
        open: impl FnOnce() -> Result<bool, E>,
        checkable: impl FnOnce() -> Result<bool, E>,
        checked: impl FnOnce() -> Result<bool, E>,
        swipe_side: impl FnOnce() -> Result<SwipeSide, E>,
    ) -> Result<bool, E> {
        if is_window_overlay(self.kind) {
            // A ComboPopup with content is presented as a PopupWindow but its
            // open state belongs to the ComboBox, not a writable popup binding.
            let active = match self.combo_popup_handle() {
                Some(surface) => {
                    surface.is_current_surface() && self.boolean(PropertyId::OPEN, false)
                }
                None => open()?,
            };
            if !active {
                return Ok(false);
            }
        }
        let Some(child) = child else {
            return Ok(true);
        };
        if self.kind == ItemKind::GroupBox && checkable()? && !checked()? {
            return Ok(false);
        }
        if self.kind == ItemKind::SwipeDelegate
            && matches!(child.kind, ItemKind::SwipeLeft | ItemKind::SwipeRight)
        {
            return Ok(swipe_side()?.panel() == Some(child.kind));
        }
        Ok(true)
    }

    #[doc(hidden)]
    pub fn input_scope_available(
        &self,
        child: Option<&Self>,
        open: impl FnOnce() -> bool,
        checkable: impl FnOnce() -> bool,
        checked: impl FnOnce() -> bool,
        swipe_side: impl FnOnce() -> SwipeSide,
    ) -> bool {
        self.try_input_scope_available(
            child,
            || Ok::<_, std::convert::Infallible>(open()),
            || Ok(checkable()),
            || Ok(checked()),
            || Ok(swipe_side()),
        )
        .unwrap_or_else(|error| match error {})
    }

    fn scene_input_scope_available(&self, child: Option<&Self>) -> bool {
        if child.is_some() && self.expander_collapsed() {
            return false;
        }
        self.input_scope_available(
            child,
            || self.boolean(PropertyId::OPEN, false),
            || self.group_checkable(),
            || self.boolean(PropertyId::CHECKED, true),
            || self.swipe_side(),
        )
    }

    pub fn interactive_at_path(&self, path: &[usize]) -> Option<&Self> {
        let mut node = self;
        for (depth, index) in path.iter().enumerate() {
            if !node.boolean(PropertyId::VISIBLE, true) || !node.enables_children() {
                return None;
            }
            let child = node.child_at(*index)?;
            if !node.scene_input_scope_available(Some(child)) {
                return None;
            }
            let has_page_content = depth + 1 < path.len() || node.kind != ItemKind::TabWidget;
            if has_page_content {
                let active = match node.kind {
                    ItemKind::TabWidget | ItemKind::SwipeView | ItemKind::StackLayout => {
                        group_index(node)
                    }
                    ItemKind::StackView => node.stack_page_index(),
                    _ => Some(*index),
                };
                if active != Some(*index) {
                    return None;
                }
            }
            node = child;
        }
        (node.boolean(PropertyId::VISIBLE, true)
            && node.boolean(PropertyId::ENABLED, true)
            && node.scene_input_scope_available(None))
        .then_some(node)
    }

    /// Resolve the editable cell that displayed the draft's original text.
    #[doc(hidden)]
    pub fn table_cell_commit_target(&self, path: &[usize], original: &str) -> Option<&Self> {
        self.interactive_at_path(path).filter(|node| {
            editable_table_cell(node) && node.text(PropertyId::TEXT).unwrap_or_default() == original
        })
    }

    /// Resolve a scene target for an event without an explicit payload.
    #[doc(hidden)]
    pub fn dispatch_target(&self, path: &[usize], event: &str) -> Option<&Self> {
        let node = self.at_path(path)?;
        let target = if node.terminal_dispatch(event) {
            node
        } else {
            self.interactive_at_path(path)?
        };
        (event != "accepted" || !is_text_input(target.kind) || target.accepts_text_submission())
            .then_some(target)
    }

    pub(crate) fn terminal_dispatch(&self, event: &str) -> bool {
        matches!(
            (self.kind, event),
            (ItemKind::ScaleRotateGestureHandler, "ended" | "cancelled")
                | (ItemKind::SwipeGestureHandler, "swiped" | "cancelled")
                | (ItemKind::HoverHandler, "exited")
                | (ItemKind::Loader, "loaded" | "unloaded")
                | (
                    ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton,
                    "canceled"
                )
        )
    }

    #[doc(hidden)]
    pub fn focus_event_target(&self, path: &[usize], event: FocusEvent) -> Option<&Self> {
        let node = if event.is_loss() {
            self.at_path(path)
        } else {
            self.interactive_at_path(path)
        };
        node.filter(|node| {
            matches!(node.kind, ItemKind::FocusScope | ItemKind::CustomItem)
                || matches!(event, FocusEvent::Lost(_))
                    && (is_text_input(node.kind) || node.kind == ItemKind::ComboBox)
                    && node
                        .focus_handle()
                        .is_some_and(|handle| handle.has_editor_changes())
        })
    }

    #[doc(hidden)]
    pub fn handles_key_phase(&self, phase: KeyPhase) -> bool {
        (matches!(self.kind, ItemKind::FocusScope | ItemKind::CustomItem)
            && self.key_handlers() & phase.mask() != 0)
            || (self.kind == ItemKind::CustomItem
                && matches!(phase, KeyPhase::Pressed | KeyPhase::Released)
                && self.text_client().is_some())
    }

    #[doc(hidden)]
    pub fn key_event_target(&self, path: &[usize], phase: KeyPhase) -> Option<&Self> {
        self.interactive_at_path(path)
            .filter(|node| node.handles_key_phase(phase))
    }

    pub fn group_checkable(&self) -> bool {
        self.kind == ItemKind::GroupBox && self.boolean(PropertyId::CHECKABLE, false)
    }

    pub fn expander_collapsed(&self) -> bool {
        self.kind == ItemKind::Expander && !self.boolean("expanded", false)
    }

    pub fn group_content_enabled(&self) -> bool {
        !self.expander_collapsed()
            && (!self.group_checkable() || self.boolean(PropertyId::CHECKED, true))
    }

    #[doc(hidden)]
    pub fn control_target(&self, path: &[usize], action: ControlAction) -> Option<&Self> {
        if action != ControlAction::Drawer(true) {
            return self.interactive_at_path(path).filter(|node| {
                !matches!(action, ControlAction::SetSwitch(_)) || node.kind == ItemKind::Switch
            });
        }
        let node = match path.split_last() {
            Some((&index, parent)) => {
                let parent = self.interactive_at_path(parent)?;
                if !parent.group_content_enabled() {
                    return None;
                }
                parent.child_at(index)?
            }
            None => self,
        };
        (node.kind == ItemKind::Drawer
            && node.boolean(PropertyId::VISIBLE, true)
            && node.boolean(PropertyId::ENABLED, true))
        .then_some(node)
    }

    /// Identity of the materialized row in its view, for routing and focus.
    pub fn routing_row_key(&self) -> Option<RowKey> {
        self.row_key.map(|key| key.in_view(self.row_scope))
    }

    /// Identity of this mounted component.
    pub fn dynamic_mount_key(&self) -> Option<RowKey> {
        self.metadata.services.external_component.as_ref()?;
        self.metadata
            .services
            .loader_mount
            .as_ref()
            .map(|mount| mount.id.row_key())
    }

    /// Identity of the virtual row or mounted component containing this scene path.
    pub fn row_key_at(&self, path: &[usize]) -> Option<RowKey> {
        let mut node = self;
        let mut key = None;
        let mut mount_key = self
            .metadata
            .services
            .loader_mount
            .as_ref()
            .map(|mount| mount.id.row_key());
        for &index in path {
            node = node.child_at(index)?;
            if let Some(mount) = &node.metadata.services.loader_mount {
                mount_key = Some(mount.id.row_key());
            }
            if node.kind == ItemKind::ListRow
                || matches!(
                    node.kind,
                    ItemKind::TabButton | ItemKind::Tab | ItemKind::StackItem | ItemKind::SwipePage
                ) && node.row_key.is_some()
            {
                key = node.routing_row_key();
            }
        }
        key.or(mount_key)
    }

    /// Find the displayed index of a source row identity. The source index is a lookup hint.
    pub fn displayed_row_for_key(&self, key: RowKey, source_index: usize) -> Option<usize> {
        if let Some(tree) = &self.tree_view().snapshot {
            tree.position_of_source_key(key, source_index)
        } else {
            self.row_locator()?
                .position_of_source_key(key, source_index)
        }
    }
}
