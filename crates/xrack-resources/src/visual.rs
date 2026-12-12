//! Describe the visual bindings and control storage shared by both backends.
use std::{borrow::Cow, path::Path};
use xrack_mlir::OperationKind;
use xrack_mlir::{OperationRef, ValueRef, scene_children};
use xrack_runtime::{ItemKind, MediaCommand, is_text_input, is_toggle};
use xrack_syntax::ast::Type;

/// The declaration file used for media paths in source modules.
pub fn asset_declaration_file<'a>(op: OperationRef<'a>, entry: &'a str) -> &'a str {
    // MLIR gives an unnamed parser buffer the filename "-".
    op.source_file()
        .filter(|file| !matches!(*file, "" | "-"))
        .unwrap_or(entry)
}

/// Resolve the media declaration in a source or file-backed MLIR module.
pub fn runtime_asset_source_file<'a>(op: OperationRef<'a>, entry: &'a str) -> Cow<'a, str> {
    if let Some(file) = op.exported_runtime_asset_source_file()
        && let Some(directory) = Path::new(entry).parent()
    {
        let path = directory.join(file);
        let path = std::path::absolute(&path).unwrap_or(path);
        return Cow::Owned(path.to_string_lossy().into_owned());
    }
    Cow::Borrowed(asset_declaration_file(op, entry))
}

/// File identity for generated runtime path lookups and a relocatable browser directory.
pub fn canvas_source_paths(op: OperationRef<'_>, entry: &str) -> (String, String, String) {
    let file = runtime_asset_source_file(op, entry);
    let absolute = |path: &str| {
        let path = Path::new(path);
        // Preserve a valid lexical path when the original source has been packaged.
        path.canonicalize()
            .or_else(|_| std::path::absolute(path))
            .unwrap_or_else(|_| path.to_owned())
    };
    let source = absolute(file.as_ref());
    let absolute_entry = absolute(entry);
    let (source_directory, entry_directory) = (source.parent(), absolute_entry.parent());
    let web = source_directory
        .zip(entry_directory)
        .and_then(|(source, entry)| {
            entry.ancestors().enumerate().find_map(|(depth, ancestor)| {
                let tail = source.strip_prefix(ancestor).ok()?;
                let parent: std::path::PathBuf = std::iter::repeat_n("..", depth).collect();
                Some(parent.join(tail).to_string_lossy().replace('\\', "/"))
            })
        })
        .unwrap_or_default();
    (
        file.into_owned(),
        source.to_string_lossy().into_owned(),
        web,
    )
}

/// A media effect whose seek position has yet to be evaluated.
#[derive(Clone)]
pub enum MediaEffect<Position> {
    Play,
    Pause,
    Stop,
    GoLive,
    Seek(Position),
}

impl<'m> MediaEffect<ValueRef<'m>> {
    pub fn from_operation(op: OperationRef<'m>) -> Result<Self, String> {
        match (op.attr("method")?, op.operand(0)) {
            ("play", None) => Ok(Self::Play),
            ("pause", None) => Ok(Self::Pause),
            ("stop", None) => Ok(Self::Stop),
            ("go-live", None) => Ok(Self::GoLive),
            ("seek", Some(position)) => Ok(Self::Seek(position)),
            _ => Err("requires play(), pause(), stop(), go-live(), or seek(float)".into()),
        }
    }
}

impl<Position> MediaEffect<Position> {
    pub fn try_map_position<T, E>(
        self,
        convert: impl FnOnce(Position) -> Result<T, E>,
    ) -> Result<MediaEffect<T>, E> {
        Ok(match self {
            Self::Play => MediaEffect::Play,
            Self::Pause => MediaEffect::Pause,
            Self::Stop => MediaEffect::Stop,
            Self::GoLive => MediaEffect::GoLive,
            Self::Seek(position) => MediaEffect::Seek(convert(position)?),
        })
    }

    pub fn try_evaluate<E>(
        &self,
        evaluate: impl FnOnce(&Position) -> Result<f64, E>,
    ) -> Result<MediaCommand, E> {
        Ok(match self {
            Self::Play => MediaCommand::Play,
            Self::Pause => MediaCommand::Pause,
            Self::Stop => MediaCommand::Stop,
            Self::GoLive => MediaCommand::GoLive,
            Self::Seek(position) => MediaCommand::Seek(evaluate(position)?),
        })
    }
}

pub fn table_option_configured(element: OperationRef<'_>, name: &str) -> bool {
    element.children().any(|binding| {
        matches!(
            binding.kind(),
            OperationKind::Bind | OperationKind::StateSet
        ) && binding.attribute("name") == Some(name)
    })
}

/// Editing history requires a writable string or record model.
pub fn table_history_item(table: OperationRef<'_>) -> Result<Option<Type>, String> {
    let kind = table.item_kind();
    if !matches!(
        kind,
        Some(ItemKind::TableView | ItemKind::StandardTableView)
    ) || !(table_option_configured(table, "undoable")
        || table_option_configured(table, "pasteable"))
    {
        return Ok(None);
    }
    let model = if kind == Some(ItemKind::StandardTableView) {
        table
            .children_of(OperationKind::Bind)
            .find(|op| op.attribute("name") == Some("model"))
    } else {
        scene_children(table).find_map(|row| row.children_of(OperationKind::Repeat).next())
    };
    let source = model
        .and_then(|op| op.operand(0))
        .ok_or("missing table model")?;
    Ok(match source.xr_type()? {
        Type::StringList => Some(Type::String),
        Type::RecordList(name) => Some(Type::Record(name)),
        _ => None,
    })
}

/// Visual bindings that can allocate cache slots in their scene scope.
pub fn indexed_visual_bindings(
    element: OperationRef<'_>,
) -> impl Iterator<Item = OperationRef<'_>> {
    element
        .children()
        .filter(move |binding| match binding.kind() {
            OperationKind::ShowIf | OperationKind::LayoutBind => true,
            OperationKind::Bind if element.kind() == OperationKind::Element => {
                !matches!(binding.attr("name"), Ok("content-x" | "content-y"))
                    && !controlled_properties(element)
                        .any(|(name, _)| binding.attr("name") == Ok(name))
            }
            _ => false,
        })
}

pub fn picker_value(kind: ItemKind) -> Option<(&'static str, Type)> {
    match kind {
        ItemKind::TimePickerPopup => Some(("time", Type::Time)),
        ItemKind::DatePickerPopup => Some(("date", Type::Date)),
        ItemKind::ColorPickerPopup => Some(("color", Type::Color)),
        ItemKind::FontPickerPopup => Some(("font", Type::Font)),
        _ => None,
    }
}

/// Return the scene node kind and whether it uses application window layout.
pub fn scene_element(kind: ItemKind) -> (ItemKind, bool) {
    match kind {
        ItemKind::ApplicationWindow => (ItemKind::Window, true),
        ItemKind::StandardTableView => (ItemKind::TableView, false),
        ItemKind::StandardButton => (ItemKind::Button, false),
        ItemKind::DayCell
        | ItemKind::SplitHandle
        | ItemKind::ComboOption
        | ItemKind::TumblerOption
        | ItemKind::PathViewOption => (ItemKind::Rectangle, false),
        ItemKind::TimePickerPopup
        | ItemKind::DatePickerPopup
        | ItemKind::ColorPickerPopup
        | ItemKind::FontPickerPopup => (ItemKind::Dialog, false),
        kind => (kind, false),
    }
}

pub fn text_item(element: OperationRef<'_>) -> bool {
    element.item_kind().is_some_and(is_text_input)
}

pub fn combo_editor(element: OperationRef<'_>) -> bool {
    element.require_item_kind() == Ok(ItemKind::ComboBox)
        && (element
            .children_of(OperationKind::Bind)
            .any(|binding| matches!(binding.attr("name"), Ok("editable" | "edit-text")))
            || control_link(element, "edit-text").is_some())
}

pub fn default_combo_edit_text(element: OperationRef<'_>) -> bool {
    control_link(element, "edit-text").is_none()
        && !element
            .children_of(OperationKind::Bind)
            .any(|binding| binding.attr("name") == Ok("edit-text"))
}

pub fn check_state_control(element: OperationRef<'_>) -> bool {
    element.require_item_kind() == Ok(ItemKind::CheckBox)
        && element.children().any(|binding| {
            matches!(
                binding.kind(),
                OperationKind::Bind | OperationKind::ControlLink
            ) && matches!(binding.attr("name"), Ok("check-state" | "tristate"))
        })
}

pub fn check_state_binding(element: OperationRef<'_>) -> Option<OperationRef<'_>> {
    element
        .children_of(OperationKind::Bind)
        .find(|binding| binding.attr("name") == Ok("check-state"))
}

pub fn controlled_property(element: OperationRef<'_>) -> Option<(&'static str, Type)> {
    if element.require_item_kind() == Ok(ItemKind::ActionGroup) {
        return (!non_exclusive_group(element)).then_some(("current-value", Type::String));
    }
    if element.children_of(OperationKind::RowLink).next().is_some()
        || action_ref(element).is_some()
        || non_exclusive_button_group(element)
    {
        None
    } else if text_item(element) {
        Some(("text", Type::String))
    } else if element.require_item_kind() == Ok(ItemKind::SecondaryWindow) {
        Some(("visible", Type::Bool))
    } else if check_state_control(element) {
        check_state_binding(element)
            .is_none()
            .then_some(("check-state", Type::CheckState))
    } else if element.item_kind().is_some_and(is_toggle)
        || xrack_mlir::has_button_check_state(element)
        || matches!(
            element.require_item_kind(),
            Ok(ItemKind::MenuItem | ItemKind::Action | ItemKind::DelayButton | ItemKind::GroupBox)
        )
    {
        Some(("checked", Type::Bool))
    } else if matches!(
        element.require_item_kind(),
        Ok(ItemKind::Dialog | ItemKind::Drawer | ItemKind::PopupWindow)
    ) || element.item_kind().and_then(picker_value).is_some()
    {
        Some(("open", Type::Bool))
    } else if element.require_item_kind() == Ok(ItemKind::Expander) {
        Some(("expanded", Type::Bool))
    } else if element.require_item_kind() == Ok(ItemKind::TimePicker) {
        Some(("time", Type::Time))
    } else if element.item_kind().is_some_and(ItemKind::is_timer) {
        Some(("running", Type::Bool))
    } else if matches!(
        element.require_item_kind(),
        Ok(ItemKind::Slider | ItemKind::Dial | ItemKind::DoubleSpinBox)
    ) {
        Some(("value", Type::Float))
    } else if element.require_item_kind() == Ok(ItemKind::ScrollBar)
        && element
            .children_of(OperationKind::ScrollTarget)
            .next()
            .is_none()
    {
        Some(("position", Type::Float))
    } else if element.require_item_kind() == Ok(ItemKind::SpinBox) {
        Some(("value", Type::Int))
    } else if element.require_item_kind() == Ok(ItemKind::SwipeDelegate) {
        Some(("open-side", Type::SwipeSide))
    } else if matches!(
        element.require_item_kind(),
        Ok(ItemKind::TableView | ItemKind::StandardTableView)
    ) {
        Some(("current-row", Type::Int))
    } else if element.require_item_kind() == Ok(ItemKind::TreeView) || keyed_list(element) {
        Some(("current-key", Type::Int))
    } else if element.require_item_kind() == Ok(ItemKind::PageIndicator) {
        Some(("current-index", Type::Int))
    } else if matches!(
        element.require_item_kind(),
        Ok(ItemKind::Calendar | ItemKind::MonthGrid)
    ) {
        Some(("date", Type::Date))
    } else if matches!(
        element.require_item_kind(),
        Ok(ItemKind::ComboBox
            | ItemKind::Tumbler
            | ItemKind::PathView
            | ItemKind::RadioGroup
            | ItemKind::ButtonGroup
            | ItemKind::TabWidget
            | ItemKind::TabBar
            | ItemKind::SwipeView
            | ItemKind::StackLayout
            | ItemKind::ListView
            | ItemKind::GridView
            | ItemKind::StandardListView)
    ) {
        if let Some(binding) = element.children().find(|binding| {
            matches!(
                binding.kind(),
                OperationKind::Bind | OperationKind::ControlLink
            ) && binding.attr("name") == Ok("current-value")
        }) {
            Some(("current-value", operand_type(binding)?))
        } else {
            Some(("current-index", Type::Int))
        }
    } else {
        None
    }
}

pub fn keyed_list(element: OperationRef<'_>) -> bool {
    matches!(
        element.item_kind(),
        Some(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
    ) && element
        .children_of(OperationKind::Bind)
        .any(|binding| binding.attribute("name") == Some("row-key-field"))
}

pub fn controlled_properties(
    element: OperationRef<'_>,
) -> impl Iterator<Item = (&'static str, Type)> {
    let properties = if element.require_item_kind() == Ok(ItemKind::RangeSlider) {
        [
            Some(("lower-value", Type::Float)),
            Some(("upper-value", Type::Float)),
        ]
    } else if let Some(value) = element.item_kind().and_then(picker_value) {
        [controlled_property(element), Some(value)]
    } else if matches!(
        element.require_item_kind(),
        Ok(ItemKind::Calendar | ItemKind::MonthGrid)
    ) {
        [
            controlled_property(element),
            Some(("display-month", Type::Date)),
        ]
    } else if combo_editor(element) {
        [
            controlled_property(element),
            Some(("edit-text", Type::String)),
        ]
    } else {
        [controlled_property(element), None]
    };
    properties.into_iter().flatten()
}

pub enum ControlDefault<T> {
    Value(T),
    Binding(&'static str, T),
    Control(&'static str),
}

pub enum ControlLiteral {
    TypeDefault,
    Literal(&'static str),
}

/// Describe the initial value of control storage without evaluating its bindings.
pub fn control_default(
    kind: ItemKind,
    property: &str,
    ty: &Type,
) -> Option<ControlDefault<ControlLiteral>> {
    use ControlDefault::{Binding, Control, Value};
    use ControlLiteral::{Literal, TypeDefault};

    Some(match ty {
        Type::Date if property == "display-month" => Control("date"),
        Type::Date | Type::Time | Type::Font => Value(TypeDefault),
        Type::Color => Value(Literal("#ffffffff")),
        Type::CheckState => Value(Literal("unchecked")),
        Type::SwipeSide => Value(Literal("closed")),
        Type::String => Value(Literal("\"\"")),
        Type::Bool => Value(Literal(if kind == ItemKind::GroupBox {
            "true"
        } else {
            "false"
        })),
        Type::Float if property == "position" => Value(Literal("0")),
        Type::Float if property == "upper-value" => Binding("maximum", Literal("100")),
        Type::Float => Binding("minimum", Literal("0")),
        Type::Int
            if matches!(
                kind,
                ItemKind::RadioGroup
                    | ItemKind::ButtonGroup
                    | ItemKind::ListView
                    | ItemKind::GridView
                    | ItemKind::StandardListView
                    | ItemKind::TableView
                    | ItemKind::StandardTableView
                    | ItemKind::TreeView
            ) =>
        {
            Value(Literal("-1"))
        }
        Type::Int => Binding("minimum", Literal("0")),
        _ => return None,
    })
}

pub fn operand_type(binding: OperationRef<'_>) -> Option<Type> {
    binding.operand(0)?.xr_type().ok()
}

pub fn control_link<'a>(element: OperationRef<'a>, property: &str) -> Option<OperationRef<'a>> {
    element
        .children_of(OperationKind::ControlLink)
        .find(|link| link.attr("name") == Ok(property))
}

pub fn action_ref(element: OperationRef<'_>) -> Option<&str> {
    element
        .children_of(OperationKind::ActionRef)
        .next()?
        .attribute("owner")
}

pub fn non_exclusive_button_group(element: OperationRef<'_>) -> bool {
    element.require_item_kind() == Ok(ItemKind::ButtonGroup) && non_exclusive_group(element)
}

pub fn non_exclusive_group(element: OperationRef<'_>) -> bool {
    element
        .children_of(OperationKind::Bind)
        .find(|bind| bind.attr("name") == Ok("exclusive"))
        .and_then(|bind| bind.operand(0)?.defining_operation())
        .is_some_and(|literal| {
            literal.kind() == OperationKind::Literal && literal.attr("value") == Ok("false")
        })
}
