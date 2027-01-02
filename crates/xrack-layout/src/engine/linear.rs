use crate::{Rect, Size, TextMeasurer, dimension, flow, participates_in_flow};
use std::collections::{HashMap, hash_map::Entry};
use xrack_runtime::ItemKind;
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{
    ControlAction, CrossAxisAlignment, DialogCommand, DialogRole, LayoutAlignment, Node, RowKey,
    SharedNodeIdentity, dialog_button_action, is_modal_overlay, is_pane,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    pub(crate) fn other(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }

    pub(crate) fn extent(self, size: Size) -> f32 {
        match self {
            Self::Horizontal => size.width,
            Self::Vertical => size.height,
        }
    }

    pub(crate) fn rect(
        self,
        inner: Rect,
        main: f32,
        cross: f32,
        size: f32,
        cross_size: f32,
    ) -> Rect {
        match self {
            Self::Horizontal => Rect::new(inner.x + main, inner.y + cross, size, cross_size),
            Self::Vertical => Rect::new(inner.x + cross, inner.y + main, cross_size, size),
        }
    }

    fn properties(self) -> [Prop; 5] {
        match self {
            Self::Horizontal => [
                Prop::WIDTH,
                Prop::MIN_WIDTH,
                Prop::PREFERRED_WIDTH,
                Prop::MAX_WIDTH,
                Prop::HORIZONTAL_STRETCH,
            ],
            Self::Vertical => [
                Prop::HEIGHT,
                Prop::MIN_HEIGHT,
                Prop::PREFERRED_HEIGHT,
                Prop::MAX_HEIGHT,
                Prop::VERTICAL_STRETCH,
            ],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct AxisInfo {
    pub(crate) min: f32,
    pub(crate) preferred: f32,
    pub(crate) max: f32,
    pub(crate) stretch: f32,
}

impl AxisInfo {
    pub(crate) fn fixed(size: f32) -> Self {
        Self {
            min: size,
            preferred: size,
            max: size,
            stretch: 0.0,
        }
    }

    pub(crate) fn flexible(preferred: f32) -> Self {
        Self {
            min: 0.0,
            preferred,
            max: f32::INFINITY,
            stretch: 1.0,
        }
    }

    fn with_properties(self, node: &Node, axis: Axis, available: Size) -> Self {
        let reference = axis.extent(available);
        let dimension = |node: &Node, name| {
            node.relative_length(name, reference)
                .map(|value| value.max(0.0))
        };
        let [size, min_size, preferred_size, max_size, stretch] = axis.properties();
        if let Some(size) = dimension(node, size) {
            return Self::fixed(size);
        }
        let min = dimension(node, min_size).unwrap_or(self.min);
        let max = dimension(node, max_size).unwrap_or(self.max).max(min);
        Self {
            min,
            preferred: dimension(node, preferred_size)
                .unwrap_or(self.preferred)
                .clamp(min, max),
            max,
            stretch: node
                .float(stretch)
                .map(|value| value.max(0.0))
                .unwrap_or(self.stretch),
        }
    }

    pub(crate) fn clamp(self, size: f32) -> f32 {
        size.clamp(self.min, self.max)
    }
}

pub(crate) fn measure_replacement_content(
    content: &Node,
    available: Size,
    text: &mut impl TextMeasurer,
) -> Size {
    let mut size = Size::default();
    for child in &content.children {
        if participates_in_flow(child) {
            let child_metrics = measure(child, available, text);
            size.width = size
                .width
                .max(child_metrics.x.preferred + child.length(Prop::X).unwrap_or(0.0));
            size.height = size
                .height
                .max(child_metrics.y.preferred + child.length(Prop::Y).unwrap_or(0.0));
        }
    }
    size
}

fn legacy_box(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::HorizontalBox | ItemKind::VerticalBox)
}

pub(crate) struct Padding {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl Padding {
    pub(crate) fn read(node: &Node) -> Self {
        let default = match node.kind {
            ItemKind::ToolBar => 6.0,
            ItemKind::GroupBox | ItemKind::Expander => {
                dimension(node, "content-padding").unwrap_or(12.0)
            }
            ItemKind::PopupWindow => 12.0,
            ItemKind::Pane | ItemKind::ControlFrame => 12.0,
            kind if is_modal_overlay(kind) => 16.0,
            _ => 0.0,
        };
        Self::with_default(node, default)
    }

    pub(crate) const EDITOR_DEFAULT: f32 = 6.0;

    pub(crate) fn for_editor(node: &Node) -> Self {
        Self::with_default(node, Self::EDITOR_DEFAULT)
    }

    fn with_default(node: &Node, default: f32) -> Self {
        let uniform = dimension(node, "padding").unwrap_or(default);
        let side = |name| dimension(node, name).unwrap_or(uniform);
        Self {
            left: side("padding-left"),
            right: side("padding-right"),
            top: side("padding-top"),
            bottom: side("padding-bottom"),
        }
    }

    pub(crate) fn size(&self) -> Size {
        Size::new(self.left + self.right, self.top + self.bottom)
    }

    pub(crate) fn inner_size(&self, outer: Size) -> Size {
        let padding = self.size();
        Size::new(
            (outer.width - padding.width).max(0.0),
            (outer.height - padding.height).max(0.0),
        )
    }

    pub(crate) fn inner_rect(&self, bounds: Rect) -> Rect {
        let inner = self.inner_size(Size::new(bounds.width, bounds.height));
        Rect::new(
            bounds.x + self.left.min(bounds.width),
            bounds.y + self.top.min(bounds.height),
            inner.width,
            inner.height,
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Metrics {
    pub(crate) x: AxisInfo,
    pub(crate) y: AxisInfo,
}

#[derive(Clone, Copy, PartialEq)]
struct Constraints {
    reference: Size,
    width: Option<f32>,
}

struct RowMeasurements {
    scene: SharedNodeIdentity,
    sizes: Vec<(Constraints, Metrics)>,
    frame: u64,
    depends_on_height: bool,
}

impl RowMeasurements {
    fn new(node: &Node, frame: u64) -> Self {
        Self {
            scene: node.snapshot_identity(),
            sizes: Vec::new(),
            frame,
            depends_on_height: !node.intrinsic_height_independent(),
        }
    }

    fn constraints(&self, mut input: Constraints) -> Constraints {
        if !self.depends_on_height {
            input.reference.height = 0.0;
        }
        input
    }
}

const MAX_MEASURED_ROWS: usize = 4096;
const MAX_FRAME_MEASUREMENTS: usize = 4096;
const MAX_RETAINED_METRICS: usize = 32_768;

// A weak snapshot key changes on a write to the node or any descendant.
// The available size is separate from a width assigned by a parent track.
#[derive(PartialEq, Eq, Hash)]
struct RetainedKey {
    node: SharedNodeIdentity,
    width: u32,
    height: u32,
    assigned: Option<u32>,
}

#[derive(Default)]
struct RetainedMeasurements {
    typography: std::rc::Weak<()>,
    entries: HashMap<RetainedKey, (u64, Metrics)>,
}

impl RetainedMeasurements {
    fn begin(&mut self, revision: Option<std::rc::Rc<()>>, frame: u64) {
        let revision = revision
            .as_ref()
            .map_or_else(std::rc::Weak::new, std::rc::Rc::downgrade);
        if !self.typography.ptr_eq(&revision) {
            self.entries.clear();
            self.typography = revision;
        } else if self.entries.len() >= MAX_RETAINED_METRICS {
            self.entries
                .retain(|_, (last, _)| frame.wrapping_sub(*last) <= 1);
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct FrameMeasureKey {
    node: SharedNodeIdentity,
    reference_width: u32,
    width: u32,
}

struct FrameMeasurement {
    reference_height: u32,
    metrics: Metrics,
}

/// Intrinsic measurements of repeat rows and linear containers.
#[doc(hidden)]
#[derive(Default)]
pub struct IntrinsicMeasurements {
    rows: HashMap<RowKey, RowMeasurements>,
    frame_metrics: HashMap<FrameMeasureKey, FrameMeasurement>,
    retained: RetainedMeasurements,
    lines: Vec<LineSnapshot>,
    pub(super) grids: super::grid::GridCache,
    pub(super) anchors: Vec<super::anchors::AxisSnapshot>,
    pub(super) constraints: ConstraintStats,
    frame_fonts: [usize; 2],
    frame: u64,
    admission_limited: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConstraintStats {
    pub linear_reused: usize,
    pub linear_solved: usize,
    pub grid_reused: usize,
    pub grid_solved: usize,
    pub anchor_reused: usize,
    pub anchor_solved: usize,
}

impl IntrinsicMeasurements {
    pub fn constraint_stats(&self) -> ConstraintStats {
        self.constraints
    }

    pub(super) fn retains_constraints(&self) -> bool {
        self.retained.typography.strong_count() != 0
    }

    fn clear_constraints(&mut self) {
        self.lines.clear();
        self.grids = Default::default();
        self.anchors.clear();
    }

    pub(crate) fn start_layout(&mut self, revision: Option<std::rc::Rc<()>>) {
        self.begin_frame();
        if revision.as_ref().is_none_or(|rev| {
            !self
                .retained
                .typography
                .ptr_eq(&std::rc::Rc::downgrade(rev))
        }) {
            self.clear_constraints();
        }
        self.retained.begin(revision, self.frame);
    }
    pub(crate) fn begin_frame(&mut self) {
        self.frame_metrics.clear();
        if self.admission_limited {
            self.rows.retain(|_, row| row.frame == self.frame);
            self.admission_limited = false;
        }
        self.frame = self.frame.wrapping_add(1);
    }

    #[doc(hidden)]
    pub fn set_frame_fonts(&mut self, fonts: [usize; 2]) {
        if self.frame_fonts != fonts {
            self.frame_metrics.clear();
            self.retained.entries.clear();
            self.clear_constraints();
            self.frame_fonts = fonts;
        }
    }

    fn get(&mut self, key: RowKey, node: &Node, constraints: Constraints) -> Option<Metrics> {
        let row = self.rows.get_mut(&key)?;
        if !row.scene.matches(node) {
            return None;
        }
        row.frame = self.frame;
        let constraints = row.constraints(constraints);
        row.sizes
            .iter()
            .find_map(|&(last, metrics)| (last == constraints).then_some(metrics))
    }

    fn insert(&mut self, key: RowKey, node: &Node, constraints: Constraints, metrics: Metrics) {
        let may_admit = self.rows.len() < MAX_MEASURED_ROWS;
        let row = match self.rows.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) if may_admit => {
                entry.insert(RowMeasurements::new(node, self.frame))
            }
            Entry::Vacant(_) => {
                // Keep rows already measured in this working set. Evicting
                // on every miss turns a long sequential layout into all misses.
                self.admission_limited = true;
                return;
            }
        };
        if !row.scene.matches(node) {
            *row = RowMeasurements::new(node, self.frame);
        }
        row.frame = self.frame;
        let constraints = row.constraints(constraints);
        if row.sizes.len() == 8 {
            row.sizes.remove(0);
        }
        row.sizes.push((constraints, metrics));
    }
}

#[cfg(test)]
mod intrinsic_cache_tests {
    use super::*;
    use xrack_runtime::VecModel;

    #[derive(Default)]
    struct CountingText {
        measurements: usize,
        cache: IntrinsicMeasurements,
        fonts: [usize; 2],
        register_font: bool,
    }

    impl TextMeasurer for CountingText {
        fn measure(&mut self, text: &str, _font_size: f32, width: f32) -> Size {
            self.measurements += 1;
            let size = Size::new((text.len() as f32 * 8.0).min(width), 20.0);
            if std::mem::take(&mut self.register_font) {
                self.fonts[0] += 1;
            }
            size
        }

        fn frame_intrinsic_measurements(&mut self) -> Option<&mut IntrinsicMeasurements> {
            self.cache.set_frame_fonts(self.fonts);
            Some(&mut self.cache)
        }
    }

    fn measured_container() -> Node {
        let mut child = Node::new("Label", None);
        child.write_input(Prop::TEXT, "same child".to_owned());
        let mut container = Node::new("VerticalLayout", None);
        container.push_child(child);
        container
    }

    #[test]
    fn linear_measurements_reuse_a_snapshot_and_effective_width_within_a_frame() {
        let mut node = measured_container();
        let mut text = CountingText::default();
        let reference = Size::new(240.0, 160.0);
        let original = measure(&node, reference, &mut text);
        assert_eq!(text.measurements, 1);
        let same = measure_with_width(&node, reference, Some(240.0), &mut text);
        assert_eq!(same.x.preferred, original.x.preferred);
        assert_eq!(text.measurements, 1);
        let resized = measure_with_width(&node, reference, Some(40.0), &mut text);
        assert_eq!(resized.x.preferred, 40.0);
        assert_eq!(text.measurements, 2);

        node.children_mut()[0].write_input(Prop::TEXT, "edit".to_owned());
        let edited = measure(&node, reference, &mut text);
        assert_eq!(edited.x.preferred, 32.0);
        assert_eq!(text.measurements, 3);
        text.cache.begin_frame();
        measure(&node, reference, &mut text);
        assert_eq!(text.measurements, 4);
    }

    #[test]
    fn height_independent_metrics_reuse_across_reference_heights() {
        let mut node = measured_container();
        let mut text = CountingText::default();
        let compact = Size::new(240.0, 80.0);
        let tall = Size::new(240.0, 480.0);
        let fixed = measure(&node, compact, &mut text);
        let expanded = measure(&node, tall, &mut text);
        assert_eq!(fixed.y.preferred, expanded.y.preferred);
        assert_eq!(text.measurements, 1);

        node.children_mut()[0].write_input(Prop::HEIGHT, xrack_runtime::Percent(0.5));
        let fixed = measure(&node, compact, &mut text);
        let expanded = measure(&node, tall, &mut text);
        assert_eq!(fixed.y.preferred, 40.0);
        assert_eq!(expanded.y.preferred, 240.0);
        assert_eq!(text.measurements, 3);
    }

    #[test]
    fn a_font_loaded_during_measurement_retires_the_partial_metrics() {
        let node = measured_container();
        let mut text = CountingText {
            register_font: true,
            ..CountingText::default()
        };
        let reference = Size::new(240.0, 160.0);
        measure(&node, reference, &mut text);
        assert!(text.cache.frame_metrics.is_empty());
        measure(&node, reference, &mut text);
        assert_eq!(text.measurements, 2);
        measure(&node, reference, &mut text);
        assert_eq!(text.measurements, 2);
    }

    #[test]
    fn a_long_layout_scan_keeps_hot_rows_and_reclaims_unused_entries() {
        let model = VecModel::from(vec![0; MAX_MEASURED_ROWS + 1]);
        let row = Node::new("VerticalLayout", None).into_shared();
        let constraints = Constraints {
            reference: Size::new(160.0, 80.0),
            width: Some(160.0),
        };
        let metrics = Metrics {
            x: AxisInfo::fixed(160.0),
            y: AxisInfo::fixed(24.0),
        };
        let mut cache = IntrinsicMeasurements::default();
        cache.begin_frame();
        for index in 0..=MAX_MEASURED_ROWS {
            cache.insert(model.row_key(index).unwrap(), &row, constraints, metrics);
        }
        cache.begin_frame();
        for index in 0..MAX_MEASURED_ROWS {
            assert!(
                cache
                    .get(model.row_key(index).unwrap(), &row, constraints)
                    .is_some()
            );
        }
        let overflow = model.row_key(MAX_MEASURED_ROWS).unwrap();
        assert!(cache.get(overflow, &row, constraints).is_none());
        cache.insert(overflow, &row, constraints, metrics);

        cache.begin_frame();
        cache.insert(overflow, &row, constraints, metrics);
        cache.begin_frame();
        cache.insert(overflow, &row, constraints, metrics);
        assert!(cache.get(overflow, &row, constraints).is_some());
        assert!(
            cache
                .get(model.row_key(0).unwrap(), &row, constraints)
                .is_none()
        );
    }
}

impl Metrics {
    pub(crate) fn along(&self, axis: Axis) -> AxisInfo {
        match axis {
            Axis::Horizontal => self.x,
            Axis::Vertical => self.y,
        }
    }
}

pub(crate) fn measure(node: &Node, available: Size, text: &mut impl TextMeasurer) -> Metrics {
    measure_with_width(node, available, None, text)
}

pub(crate) fn reflows_at_width(node: &Node) -> bool {
    flow::uses_flow(node)
        || crate::label::reflows_at_width(node)
        || (is_pane(node.kind)
            || matches!(
                node.kind,
                ItemKind::Loader
                    | ItemKind::LoaderCandidate
                    | ItemKind::GridLayout
                    | ItemKind::VerticalLayout
                    | ItemKind::HorizontalLayout
            ))
            && (node.layout_dependencies().is_some_and(|hint| {
                hint.depends_on(xrack_runtime::LayoutDependencies::HEIGHT_FOR_WIDTH)
            }) || node.children.iter().any(reflows_at_width))
}

pub(crate) fn measurement_width(node: &Node, reference: Size) -> f32 {
    node.relative_length(Prop::WIDTH, reference.width)
        .map(|value| value.max(0.0))
        .unwrap_or_else(|| {
            reference.width.min(
                node.relative_length(Prop::MAX_WIDTH, reference.width)
                    .map_or(f32::INFINITY, |value| value.max(0.0)),
            )
        })
}

pub(crate) fn fixed_size(node: &Node, reference: Size) -> Option<Size> {
    let width = node.relative_length(Prop::WIDTH, reference.width)?.max(0.0);
    let height = node
        .relative_length(Prop::HEIGHT, reference.height)?
        .max(0.0);
    Some(Size::new(width, height))
}

pub(crate) fn fill_size_with_fixed_cross_axis(
    node: &Node,
    reference: Size,
    text: &mut impl TextMeasurer,
) -> Option<Size> {
    let axis = match node.kind {
        ItemKind::HorizontalLayout => Axis::Horizontal,
        ItemKind::VerticalLayout => Axis::Vertical,
        _ => return None,
    };
    let cross = axis.other();
    let fixed = node
        .relative_length(cross.properties()[0], cross.extent(reference))?
        .max(0.0);
    let main_properties = axis.properties();
    if main_properties
        .iter()
        .any(|&id| node.properties.contains_key(id))
    {
        return None;
    }

    let available = match axis {
        Axis::Horizontal => Size::new(measurement_width(node, reference), fixed),
        Axis::Vertical => Size::new(fixed, reference.height),
    };
    let projected = super::repeat_layout::project(node);
    let node = projected.as_ref().unwrap_or(node);
    let padding = Padding::read(node);
    let inner = padding.inner_size(available);
    let (mut minimum, mut maximum, mut count) = (0.0_f64, 0.0_f64, 0usize);
    for child in node
        .children
        .iter()
        .filter(|child| linear_child(node, child))
    {
        if geometry_primitive(child.kind)
            && !child
                .properties
                .entries()
                .any(|(key, _)| key.id().is_some_and(|id| main_properties.contains(&id)))
        {
            maximum += f64::INFINITY;
        } else {
            let main = measure(child, inner, text).along(axis);
            minimum += f64::from(main.min);
            maximum += f64::from(main.max);
        }
        count += 1;
    }

    // The explicit cross size overrides intrinsic sizing on that axis.
    // The other axis fills the available extent within its min and max.
    let gaps = f64::from(spacing(node)) * count.saturating_sub(1) as f64;
    let extra = gaps + f64::from(axis.extent(padding.size()));
    let min = (minimum + extra) as f32;
    let max = if layout_alignment(node) == LayoutAlignment::Stretch {
        ((maximum + extra) as f32).max(min)
    } else {
        f32::INFINITY
    };
    let main = axis.extent(reference).clamp(min, max);
    Some(match axis {
        Axis::Horizontal => Size::new(main, fixed),
        Axis::Vertical => Size::new(fixed, main),
    })
}

fn geometry_primitive(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Rectangle | ItemKind::Path | ItemKind::TouchArea
    )
}

pub(crate) fn measure_with_width(
    node: &Node,
    reference: Size,
    assigned_width: Option<f32>,
    text: &mut impl TextMeasurer,
) -> Metrics {
    let Some(key) = node.row_key.filter(|_| node.has_shared_storage()) else {
        return measure_snapshot(node, reference, assigned_width, text);
    };
    let constraints = Constraints {
        reference,
        width: assigned_width,
    };
    let Some(cache) = text.intrinsic_measurements() else {
        return compute_measurement(node, reference, assigned_width, text);
    };
    if let Some(metrics) = cache.get(key, node, constraints) {
        return metrics;
    }
    let metrics = compute_measurement(node, reference, assigned_width, text);
    if crate::row_layout::cacheable_shared_row(node)
        && let Some(cache) = text.intrinsic_measurements()
    {
        cache.insert(key, node, constraints, metrics);
    }
    metrics
}

pub(super) fn stable_measurement(node: &Node) -> bool {
    if node.row_key.is_some() || node.list_view().metrics.is_some() {
        return false;
    }
    match node.kind {
        ItemKind::Text | ItemKind::Label | ItemKind::Rectangle => node.children.is_empty(),
        ItemKind::Pane
        | ItemKind::GridLayout
        | ItemKind::Row
        | ItemKind::VerticalLayout
        | ItemKind::HorizontalLayout
        | ItemKind::FlexboxLayout
        | ItemKind::FlowLayout => node.children.iter().all(stable_measurement),
        _ => false,
    }
}

fn measure_snapshot(
    node: &Node,
    reference: Size,
    assigned_width: Option<f32>,
    text: &mut impl TextMeasurer,
) -> Metrics {
    // No measurements of live controls, lazy delegates or service-backed
    // widgets may outlive a frame. Fixed boxes are cheaper to resolve directly.
    if !matches!(
        node.kind,
        ItemKind::Text
            | ItemKind::Label
            | ItemKind::GridLayout
            | ItemKind::HorizontalLayout
            | ItemKind::VerticalLayout
            | ItemKind::FlexboxLayout
            | ItemKind::FlowLayout
            | ItemKind::Pane
    ) || node.properties.contains_key(Prop::WIDTH) && node.properties.contains_key(Prop::HEIGHT)
    {
        return measure_linear_container(node, reference, assigned_width, text);
    }
    let Some(cache) = text.frame_intrinsic_measurements() else {
        return measure_linear_container(node, reference, assigned_width, text);
    };
    if cache.retained.typography.strong_count() == 0 {
        return measure_linear_container(node, reference, assigned_width, text);
    }
    // Never trust a missing bit alone. Hand-built and patched subtrees can
    // differ from their static declaration, including percentage heights.
    use xrack_runtime::LayoutDependencies as Dep;
    let independent = node.layout_dependencies().is_some_and(|plan| {
        !plan.depends_on(Dep::PARENT_HEIGHT | Dep::DYNAMIC) && node.intrinsic_height_independent()
    });
    let key = RetainedKey {
        node: node.snapshot_identity(),
        width: reference.width.to_bits(),
        height: if independent {
            0
        } else {
            reference.height.to_bits()
        },
        assigned: assigned_width.map(f32::to_bits),
    };
    if let Some((last, value)) = cache.retained.entries.get_mut(&key) {
        *last = cache.frame;
        return *value;
    }
    let fonts = cache.frame_fonts;
    let frame = cache.frame;
    let metrics = measure_linear_container(node, reference, assigned_width, text);
    if let Some(cache) = text.frame_intrinsic_measurements()
        && cache.frame == frame
        && cache.frame_fonts == fonts
        && cache.retained.entries.len() < MAX_RETAINED_METRICS
        && stable_measurement(node)
    {
        cache.retained.entries.insert(key, (frame, metrics));
    }
    metrics
}

fn measure_linear_container(
    node: &Node,
    reference: Size,
    assigned_width: Option<f32>,
    text: &mut impl TextMeasurer,
) -> Metrics {
    if !matches!(
        node.kind,
        ItemKind::HorizontalLayout | ItemKind::VerticalLayout
    ) || node.children.is_empty()
    {
        return compute_measurement(node, reference, assigned_width, text);
    }
    let Some(cache) = text.frame_intrinsic_measurements() else {
        return compute_measurement(node, reference, assigned_width, text);
    };
    // For these containers the assigned width only chooses the inner width.
    // The reference remains part of the key for percentage constraints.
    let width = assigned_width.unwrap_or_else(|| measurement_width(node, reference));
    let key = FrameMeasureKey {
        node: node.snapshot_identity(),
        reference_width: reference.width.to_bits(),
        width: width.to_bits(),
    };
    let reference_height = reference.height.to_bits();
    let existing = cache.frame_metrics.get(&key);
    if let Some(entry) = existing
        && (reference_height == entry.reference_height || node.intrinsic_height_independent())
    {
        return entry.metrics;
    }
    let replace = existing.is_some();
    let fonts = cache.frame_fonts;
    let metrics = compute_measurement(node, reference, Some(width), text);
    if let Some(cache) = text.frame_intrinsic_measurements()
        && cache.frame_fonts == fonts
        && (replace || cache.frame_metrics.len() < MAX_FRAME_MEASUREMENTS)
    {
        cache.frame_metrics.insert(
            key,
            FrameMeasurement {
                reference_height,
                metrics,
            },
        );
    }
    metrics
}

fn compute_measurement(
    node: &Node,
    reference: Size,
    assigned_width: Option<f32>,
    text: &mut impl TextMeasurer,
) -> Metrics {
    // Explicit sizes replace both axes in with_properties. Children are
    // measured later, if their own placement depends on intrinsic sizes.
    if let Some(size) = fixed_size(node, reference) {
        return Metrics {
            x: AxisInfo::fixed(size.width),
            y: AxisInfo::fixed(size.height),
        };
    }
    if geometry_primitive(node.kind) {
        // These primitives fill allocated space. Their children and paint
        // properties do not contribute an intrinsic size.
        let axis = AxisInfo::flexible(0.0);
        let geometry = node.geometry();
        let has_size_properties = geometry.width != xrack_runtime::Dimension::Auto
            || geometry.height != xrack_runtime::Dimension::Auto
            || node.properties.entries().any(|(key, _)| {
                key.id().is_some_and(|id| {
                    Axis::Horizontal.properties()[1..].contains(&id)
                        || Axis::Vertical.properties()[1..].contains(&id)
                })
            });
        return if has_size_properties {
            Metrics {
                x: axis.with_properties(node, Axis::Horizontal, reference),
                y: axis.with_properties(node, Axis::Vertical, reference),
            }
        } else {
            Metrics { x: axis, y: axis }
        };
    }
    let available = Size::new(
        assigned_width.unwrap_or_else(|| measurement_width(node, reference)),
        node.relative_length(Prop::HEIGHT, reference.height)
            .map(|value| value.max(0.0))
            .unwrap_or(reference.height),
    );
    let item = crate::item::item(node.kind);
    let metrics = item.measure(&mut crate::item::MeasureContext {
        node,
        available,
        reference,
        assigned_width,
        size_policy: item.size_policy(node),
        layout: text,
    });
    Metrics {
        x: metrics.x.with_properties(node, Axis::Horizontal, reference),
        y: metrics.y.with_properties(node, Axis::Vertical, reference),
    }
}

pub(crate) fn measure_axis(
    node: &Node,
    available: Size,
    axis: Axis,
    text: &mut impl TextMeasurer,
) -> Metrics {
    let padding = Padding::read(node);
    let mut inner = padding.inner_size(available);
    let font_size = text.font_size(node);
    let group_title = crate::group_box::title_layout(
        node,
        available,
        node.layout_direction().unwrap_or_default(),
        text,
    )
    .map_or_else(
        || crate::group_box::title_height(node, font_size),
        |title| title.height,
    );
    let radio_title = crate::selection::radio_title_height(node, font_size);
    let title_height =
        radio_title + crate::modal::measured_title_height(node, available, text) + group_title;
    inner.height = (inner.height - title_height).max(0.0);
    let [
        mut main_min,
        mut main_preferred,
        mut main_max,
        mut main_stretch,
    ] = [0.0_f64; 4];
    let mut cross = AxisInfo::flexible(0.0);
    cross.stretch = f32::INFINITY;
    let mut count = 0usize;
    let children = node
        .children
        .iter()
        .filter(|child| linear_child(node, child));
    let remeasure = matches!(axis, Axis::Horizontal) && children.clone().any(reflows_at_width);
    let alignment = layout_alignment(node);
    let default_cross = cross_alignment(node, Prop::CROSS_AXIS_ALIGNMENT);
    let legacy = legacy_box(node.kind);
    let mut line_infos = Vec::new();
    let mut baseline_extents = [0.0_f32; 2];
    for child in children.clone() {
        let metrics = measure(child, inner, text);
        let child_main = metrics.along(axis);
        let child_cross = metrics.along(axis.other());
        if remeasure {
            line_infos.push(main_info(child, axis, alignment, legacy, child_main));
        }
        main_min += f64::from(child_main.min);
        main_preferred += f64::from(child_main.preferred);
        main_max += f64::from(child_main.max);
        main_stretch += f64::from(child_main.stretch);
        cross.min = cross.min.max(child_cross.min);
        cross.preferred = cross.preferred.max(child_cross.preferred);
        let child_alignment = match cross_alignment(child, Prop::CROSS_AXIS_SELF_ALIGNMENT) {
            CrossAxisAlignment::Auto => default_cross,
            value => value,
        };
        if axis == Axis::Horizontal && child_alignment == CrossAxisAlignment::Baseline {
            let offset = crate::item::baseline(
                child,
                Size::new(child_main.preferred, child_cross.preferred),
                text,
            );
            baseline_extents[0] = baseline_extents[0].max(offset);
            baseline_extents[1] = baseline_extents[1].max(child_cross.preferred - offset);
        }
        if matches!(
            child_alignment,
            CrossAxisAlignment::Auto | CrossAxisAlignment::Stretch
        ) {
            cross.max = cross.max.min(child_cross.max);
        }
        cross.stretch = cross.stretch.min(child_cross.stretch);
        count += 1;
    }
    cross.preferred = cross.preferred.max(baseline_extents.into_iter().sum());
    let gaps = f64::from(spacing(node)) * count.saturating_sub(1) as f64;
    let mut padding = padding.size();
    padding.height += title_height;
    let main_extra = gaps + f64::from(axis.extent(padding));
    let cross_extra = axis.other().extent(padding);
    let mut main = AxisInfo {
        min: (main_min + main_extra) as f32,
        preferred: (main_preferred + main_extra) as f32,
        max: (main_max + main_extra) as f32,
        stretch: main_stretch as f32,
    };
    cross.min += cross_extra;
    cross.preferred += cross_extra;
    cross.max += cross_extra;
    if group_title > 0.0 {
        let decoration = if node.group_checkable() || node.kind == ItemKind::Expander {
            31.0
        } else {
            0.0
        };
        let title_width = text
            .measure_node(
                node,
                node.text(Prop::TITLE).unwrap_or(""),
                (inner.width - decoration).max(0.0),
            )
            .width
            + decoration
            + cross_extra;
        cross.preferred = cross.preferred.max(title_width);
        cross.max = cross.max.max(cross.preferred);
    }
    if remeasure {
        // Wrapped items may need more height after their siblings take their widths.
        let (widths, _, _) = fit_padded_line(
            line_infos.into_iter(),
            available.width,
            padding.width,
            spacing(node),
            alignment,
        );
        let wrapped_height = children
            .zip(widths)
            .filter(|(child, _)| reflows_at_width(child))
            .map(|(child, width)| {
                measure_with_width(child, inner, Some(width), text)
                    .y
                    .preferred
            })
            .fold(0.0_f32, f32::max);
        cross.preferred = cross.preferred.max(wrapped_height + cross_extra);
        cross.max = cross.max.max(wrapped_height + cross_extra);
    }
    if alignment != LayoutAlignment::Stretch {
        main.max = f32::INFINITY;
    }
    if count == 0 {
        cross.stretch = 1.0;
    }
    if node.kind == ItemKind::MenuBar {
        cross = AxisInfo::fixed(cross.preferred.max(32.0));
    }
    if node.kind == ItemKind::ToolBar {
        cross.max = cross.preferred.max(cross.min);
        cross.stretch = 0.0;
    }
    if legacy {
        main.max = f32::INFINITY;
        cross.max = f32::INFINITY;
        main.stretch = 1.0;
        cross.stretch = 1.0;
    }
    let mut metrics = match axis {
        Axis::Horizontal => Metrics { x: main, y: cross },
        Axis::Vertical => Metrics { x: cross, y: main },
    };
    if radio_title > 0.0 {
        let title_width = text
            .measure_node(node, node.text(Prop::TITLE).unwrap_or(""), inner.width)
            .width
            + padding.width;
        metrics.x.preferred = metrics.x.preferred.max(title_width);
        metrics.x.max = metrics.x.max.max(metrics.x.preferred);
    }
    metrics
}

pub(crate) fn intrinsic_metrics(
    node: &Node,
    natural: Size,
    policy: crate::item::SizePolicy,
) -> Metrics {
    let info = |preferred| AxisInfo {
        min: if policy.preferred_minimum {
            preferred
        } else {
            0.0
        },
        stretch: if policy.intrinsic { 0.0 } else { 1.0 },
        ..AxisInfo::flexible(preferred)
    };
    let mut x = info(natural.width);
    if crate::label::flexible_width(node) {
        x.min = 0.0;
    }
    Metrics {
        x,
        y: info(natural.height),
    }
}

pub(crate) fn layout_alignment(node: &Node) -> LayoutAlignment {
    match node.properties.get(Prop::ALIGNMENT) {
        Some(xrack_runtime::PropertyRef::LayoutAlignment(value)) => *value,
        _ if node.kind == ItemKind::DialogButtonBox => LayoutAlignment::End,
        _ if matches!(
            node.kind,
            ItemKind::MenuBar | ItemKind::FlowLayout | ItemKind::FlexboxLayout | ItemKind::ToolBar
        ) =>
        {
            LayoutAlignment::Start
        }
        _ => LayoutAlignment::Stretch,
    }
}

pub(crate) fn cross_alignment(node: &Node, property: Prop) -> CrossAxisAlignment {
    match node.properties.get(property) {
        Some(xrack_runtime::PropertyRef::CrossAxisAlignment(value)) => *value,
        _ => CrossAxisAlignment::Auto,
    }
}

pub(crate) fn cross_geometry(
    info: AxisInfo,
    alignment: CrossAxisAlignment,
    available: f32,
) -> (f32, f32) {
    match alignment {
        CrossAxisAlignment::Auto | CrossAxisAlignment::Stretch => (0.0, info.clamp(available)),
        CrossAxisAlignment::Start | CrossAxisAlignment::Baseline => (0.0, info.preferred),
        CrossAxisAlignment::Center => ((available - info.preferred) * 0.5, info.preferred),
        CrossAxisAlignment::End => (available - info.preferred, info.preferred),
    }
}

#[derive(Clone, Copy)]
struct Item {
    index: usize,
    order: i64,
    main: AxisInfo,
    cross: AxisInfo,
    cross_alignment: CrossAxisAlignment,
}

// The fit and flow order are resolved every time. A stable sibling can
// keep its measured contribution, including the width used to wrap text.
struct LineSnapshot {
    axis: Axis,
    available: Size,
    alignment: LayoutAlignment,
    cross: CrossAxisAlignment,
    items: Vec<(SharedNodeIdentity, Option<Item>)>,
}

impl LineSnapshot {
    fn take(
        node: &Node,
        axis: Axis,
        available: Size,
        alignment: LayoutAlignment,
        cross: CrossAxisAlignment,
        text: &mut impl TextMeasurer,
    ) -> Option<Self> {
        let children = &node.children;
        if !matches!(
            node.kind,
            ItemKind::HorizontalLayout | ItemKind::VerticalLayout
        ) || !(8..=4096).contains(&children.len())
        {
            return None;
        }
        let cache = text.intrinsic_measurements()?;
        if !cache.retains_constraints() {
            return None;
        }
        let lines = &mut cache.lines;
        let prior = lines.iter().rposition(|entry| {
            entry.axis == axis
                && entry.available == available
                && entry.alignment == alignment
                && entry.cross == cross
                && entry.items.len() == children.len()
                && [0, children.len() / 2, children.len() - 1]
                    .into_iter()
                    .any(|i| entry.items[i].0.matches(&children[i]))
        });
        Some(match prior {
            Some(i) => lines.swap_remove(i),
            None => Self {
                axis,
                available,
                alignment,
                cross,
                items: Vec::with_capacity(children.len()),
            },
        })
    }

    fn store(self, text: &mut impl TextMeasurer, reused: usize) {
        let Some(cache) = text.intrinsic_measurements() else {
            return;
        };
        cache.constraints.linear_reused += reused;
        cache.constraints.linear_solved += self.items.len() - reused;
        let lines = &mut cache.lines;
        let mut count = lines.iter().map(|line| line.items.len()).sum::<usize>();
        while lines.len() >= 16 || count + self.items.len() > 4096 {
            count -= lines.remove(0).items.len();
        }
        lines.push(self);
    }
}

fn main_info(
    child: &Node,
    axis: Axis,
    alignment: LayoutAlignment,
    legacy: bool,
    info: AxisInfo,
) -> AxisInfo {
    if legacy
        && alignment == LayoutAlignment::Stretch
        && !axis
            .properties()
            .iter()
            .any(|&id| child.properties.contains_key(id))
    {
        if crate::item::item(child.kind).size_policy(child).intrinsic {
            AxisInfo::fixed(info.preferred)
        } else {
            AxisInfo::flexible(0.0)
        }
    } else {
        info
    }
}

pub(crate) fn fit_line(
    infos: impl ExactSizeIterator<Item = AxisInfo> + Clone,
    available: f32,
    gap: f32,
    alignment: LayoutAlignment,
) -> (Vec<f32>, f32, f32) {
    fit_padded_line(infos, available, 0.0, gap, alignment)
}

fn fit_padded_line(
    infos: impl ExactSizeIterator<Item = AxisInfo> + Clone,
    available: f32,
    padding: f32,
    gap: f32,
    alignment: LayoutAlignment,
) -> (Vec<f32>, f32, f32) {
    let count = infos.len() as f64;
    let preferred = infos
        .clone()
        .map(|item| f64::from(item.preferred))
        .sum::<f64>();
    let gaps = f64::from(gap) * (count - 1.0);
    // Measurement returns the natural extent rounded to f32. If that extent
    // fits, keep each preferred size instead of distributing the rounding
    // error to every child and invalidating their layouts.
    let padding = f64::from(padding);
    if available == (preferred + (gaps + padding)) as f32 {
        return (infos.map(|item| item.preferred).collect(), 0.0, gap);
    }
    let available = (f64::from(available) - padding).max(0.0);
    let slack = available - preferred;
    let free = slack - gaps;
    if alignment == LayoutAlignment::Stretch || free <= 0.0 {
        return (fit_axis(infos, (available - gaps) as f32), 0.0, gap);
    }
    let gap = f64::from(gap);
    let (offset, spacing) = match alignment {
        LayoutAlignment::Stretch | LayoutAlignment::Start => (0.0, gap),
        LayoutAlignment::Center => (free * 0.5, gap),
        LayoutAlignment::End => (free, gap),
        LayoutAlignment::SpaceBetween if count > 1.0 => (0.0, slack / (count - 1.0)),
        LayoutAlignment::SpaceBetween => (0.0, gap),
        LayoutAlignment::SpaceAround => (slack / (2.0 * count), slack / count),
        LayoutAlignment::SpaceEvenly => (slack / (count + 1.0), slack / (count + 1.0)),
    };
    (
        infos.map(|item| item.preferred).collect(),
        offset as f32,
        spacing as f32,
    )
}

pub(crate) fn fit_axis(infos: impl IntoIterator<Item = AxisInfo>, available: f32) -> Vec<f32> {
    let mut tracks: Vec<_> = infos
        .into_iter()
        .map(|info| (info, info.preferred))
        .collect();
    let preferred = tracks.iter().map(|item| f64::from(item.1)).sum::<f64>();
    let grow = preferred < f64::from(available);
    let mut remaining = (f64::from(available) - preferred).abs();
    let capacity = |item: &(AxisInfo, f32)| {
        if grow {
            f64::from(item.0.max) - f64::from(item.1)
        } else {
            f64::from(item.1) - f64::from(item.0.min)
        }
    };
    // Each pass either spends the remaining space or saturates at least one item.
    for _ in 0..=tracks.len() {
        if remaining <= 0.0 {
            break;
        }
        let active = tracks.iter().filter(|item| capacity(item) > 0.0);
        let total_stretch = active
            .clone()
            .map(|item| f64::from(item.0.stretch))
            .sum::<f64>();
        let weight = |item: &(AxisInfo, f32)| {
            if total_stretch > 0.0 {
                f64::from(item.0.stretch)
            } else {
                1.0
            }
        };
        let total_weight = if total_stretch > 0.0 {
            total_stretch
        } else {
            active.clone().count() as f64
        };
        if total_weight == 0.0 {
            break;
        }
        let step = active
            .filter(|item| weight(item) > 0.0)
            .fold(remaining / total_weight, |step, item| {
                step.min(capacity(item) / weight(item))
            });
        let mut spent = 0.0;
        for item in tracks.iter_mut().filter(|item| capacity(item) > 0.0) {
            let delta = (step * weight(item)).min(capacity(item)) as f32;
            let next = item
                .0
                .clamp(if grow { item.1 + delta } else { item.1 - delta });
            spent += f64::from((next - item.1).abs());
            item.1 = next;
        }
        if spent == 0.0 {
            break;
        }
        remaining -= spent;
    }
    tracks.into_iter().map(|(_, size)| size).collect()
}

pub(crate) fn children(
    node: &Node,
    axis: Axis,
    bounds: Rect,
    direction: xrack_runtime::LayoutDirection,
    text: &mut impl TextMeasurer,
) -> Vec<Rect> {
    let padding = Padding::read(node);
    let inner = padding.inner_rect(bounds);
    let available = Size::new(inner.width, inner.height);
    let cross_available = axis.other().extent(available);
    let gap = spacing(node);
    let alignment = layout_alignment(node);
    let default_cross = cross_alignment(node, Prop::CROSS_AXIS_ALIGNMENT);
    let legacy = legacy_box(node.kind);
    let cross_properties = axis.other().properties();

    let mut line = LineSnapshot::take(node, axis, available, alignment, default_cross, text);
    let mut reused = 0;
    let mut items = Vec::with_capacity(node.children.len());
    for (index, child) in node.children.iter().enumerate() {
        if let Some((source, item)) = line.as_ref().and_then(|cache| cache.items.get(index))
            && source.matches(child)
        {
            if let Some(item) = item {
                items.push(*item);
            }
            reused += 1;
            continue;
        }
        let item = (|| {
            if !linear_child(node, child) {
                return None;
            }
            let metrics = measure(child, available, text);
            let mut main = metrics.along(axis);
            let mut cross = metrics.along(axis.other());
            let cross_alignment = match cross_alignment(child, Prop::CROSS_AXIS_SELF_ALIGNMENT) {
                CrossAxisAlignment::Auto => default_cross,
                value => value,
            };
            if legacy
                && !cross_properties[..4]
                    .iter()
                    .any(|&id| child.properties.contains_key(id))
            {
                cross = AxisInfo::flexible(cross.preferred);
            }
            if matches!(axis, Axis::Vertical) {
                let (_, width) = cross_geometry(cross, cross_alignment, cross_available);
                if width != available.width {
                    main = measure_with_width(child, available, Some(width), text).along(axis);
                }
            }
            Some(Item {
                index,
                order: item_order(node, child),
                main: main_info(child, axis, alignment, legacy, main),
                cross,
                cross_alignment,
            })
        })();
        if let Some(cache) = &mut line {
            if stable_measurement(child) {
                let entry = (child.snapshot_identity(), item);
                if index == cache.items.len() {
                    cache.items.push(entry);
                } else {
                    cache.items[index] = entry;
                }
            } else {
                line = None;
            }
        }
        if let Some(item) = item {
            items.push(item);
        }
    }
    if let Some(cache) = line {
        cache.store(text, reused);
    }
    items.sort_by_key(|item| item.order);
    let mut result = vec![Rect::new(inner.x, inner.y, 0.0, 0.0); node.children.len()];
    if items.is_empty() {
        return result;
    }

    let (sizes, cursor, spacing) = fit_padded_line(
        items.iter().map(|item| item.main),
        axis.extent(Size::new(bounds.width, bounds.height)),
        axis.extent(padding.size()),
        gap,
        alignment,
    );
    let mut cursor = f64::from(cursor);
    let mut baselines = Vec::new();
    for (item, size) in items.into_iter().zip(sizes) {
        let child = &node.children[item.index];
        let cross = if matches!(axis, Axis::Horizontal)
            && (!matches!(
                item.cross_alignment,
                CrossAxisAlignment::Stretch | CrossAxisAlignment::Auto
            ) || (size != measurement_width(child, available) && reflows_at_width(child)))
        {
            measure_with_width(child, available, Some(size), text).along(axis.other())
        } else {
            item.cross
        };
        let (offset, extent) = cross_geometry(cross, item.cross_alignment, cross_available);
        let mut rect = crate::place_in_direction(
            axis.rect(inner, cursor as f32, offset, size, extent),
            inner,
            direction,
        );
        if legacy {
            rect.x += child.length(Prop::X).unwrap_or(0.0);
            rect.y += child.length(Prop::Y).unwrap_or(0.0);
        }
        if axis == Axis::Horizontal && item.cross_alignment == CrossAxisAlignment::Baseline {
            baselines.push((
                item.index,
                crate::item::baseline(child, Size::new(rect.width, rect.height), text),
            ));
        }
        result[item.index] = rect;
        cursor += f64::from(size) + f64::from(spacing);
    }
    let baseline = baselines
        .iter()
        .map(|(_, offset)| *offset)
        .fold(0.0, f32::max);
    for (index, offset) in baselines {
        result[index].y += baseline - offset;
    }
    result
}

pub(crate) fn spacing(node: &Node) -> f32 {
    dimension(node, "spacing").unwrap_or(match node.kind {
        ItemKind::ToolBar => 6.0,
        ItemKind::TimePicker | ItemKind::DialogButtonBox | ItemKind::PopupWindow => 8.0,
        ItemKind::GroupBox | ItemKind::Expander => 8.0,
        kind if is_modal_overlay(kind) => 8.0,
        _ => 0.0,
    })
}

pub(crate) fn item_order(parent: &Node, child: &Node) -> i64 {
    child.int(Prop::LAYOUT_ORDER).unwrap_or_else(|| {
        if parent.kind != ItemKind::DialogButtonBox {
            return 0;
        }
        match dialog_button_action(child) {
            Some(ControlAction::DialogCommand(DialogCommand::Help)) => 0,
            Some(ControlAction::DialogCommand(DialogCommand::Reset)) => 10,
            Some(ControlAction::DialogCommand(DialogCommand::Discard)) => 30,
            Some(ControlAction::DialogCommand(DialogCommand::Apply)) => 40,
            Some(ControlAction::Dialog(role)) => {
                let accept_first = cfg!(target_os = "windows");
                if (role == DialogRole::Accept) == accept_first {
                    50
                } else {
                    60
                }
            }
            _ => 20,
        }
    })
}

fn linear_child(parent: &Node, child: &Node) -> bool {
    if parent.expander_collapsed() {
        return false;
    }
    participates_in_flow(child)
        || (parent.kind == ItemKind::MenuBar && child.kind == ItemKind::Menu && child.is_visible())
}
