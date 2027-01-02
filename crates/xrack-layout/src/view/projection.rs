//! Keep projected rows separate from the authored frame. An unrelated
//! change can reattach a view, but never a delegate from a different model.
use crate::LayoutNode;
use std::rc::Rc;
use xrack_runtime::{ListRowSource, Node, SceneFeature};

struct View {
    path: Vec<usize>,
    provider: ListRowSource,
}

/// Only entire virtual frontiers can be transplanted. This excludes font
/// population, previews and other transformations of the authored scene.
pub(crate) struct VirtualProjection {
    views: Vec<View>,
    pub(crate) scene: Rc<Node>,
}

impl VirtualProjection {
    pub(crate) fn capture(base: &Node, scene: &Rc<Node>, layout: &LayoutNode) -> Option<Self> {
        if layout.has_missing_list_rows() || !base.contains_scene_feature(SceneFeature::VirtualList)
        {
            return None;
        }
        let mut views = Vec::new();
        if !capture(base, scene, &mut Vec::new(), &mut views) || views.is_empty() {
            return None;
        }
        Some(Self {
            views,
            scene: scene.clone(),
        })
    }

    /// Called only for unchanged viewport inputs and a clean layout binding.
    /// Row and cell reads remain subscribed to the original evaluation.
    pub(crate) fn rebase(&mut self, previous: &Node, base: &Rc<Node>) -> bool {
        let mut next = base.clone();
        for view in &self.views {
            let Some(owner) = base.at_path(&view.path) else {
                return false;
            };
            let Some(old) = previous.at_path(&view.path) else {
                return false;
            };
            if !(old.shares_storage_with(owner)
                || (old.children.is_empty()
                    && owner.children.is_empty()
                    && old.same_item_data(owner)
                    && old.same_render_inputs(owner)))
                || owner
                    .list_row_renderer()
                    .is_none_or(|r| r.downgrade() != view.provider)
            {
                return false;
            }
            let Some(rows) = self.scene.at_path(&view.path) else {
                return false;
            };
            let Some(output) = view
                .path
                .iter()
                .try_fold(Rc::make_mut(&mut next), |node, &i| node.child_at_mut(i))
            else {
                return false;
            };
            if old.shares_storage_with(owner) {
                *output = rows.clone();
            } else {
                // Preserve new action and input handles when a host has
                // rebuilt an equivalent table declaration.
                let Some(metrics) = rows.list_view().metrics else {
                    return false;
                };
                output.set_children(rows.children.iter().cloned().collect());
                output.set_visible_rows(metrics, rows.list_view().frozen_row_count);
            }
        }
        self.scene = next;
        true
    }
}

fn capture(base: &Node, output: &Node, path: &mut Vec<usize>, views: &mut Vec<View>) -> bool {
    if base.shares_storage_with(output) {
        return true;
    }
    if base.stack_view().swipe_preview.is_some() || base.list_section_renderer().is_some() {
        return false;
    }
    if base.list_view().metrics.is_some() {
        let Some(provider) = base.list_row_renderer() else {
            return false;
        };
        if !provider.tracks_row_inputs()
            || output.kind != base.kind
            || output.list_row_renderer().as_ref() != Some(&provider)
            || output.model_stamp() != base.model_stamp()
        {
            return false;
        }
        views.push(View {
            path: path.clone(),
            provider: provider.downgrade(),
        });
        return true;
    }
    if !base.same_projection_parent(output) {
        return false;
    }
    base.changed_children_match(output, |slot, a, b| {
        let Some(index) = base.table_columns().window.logical_index(slot) else {
            return false;
        };
        path.push(index);
        let valid = capture(a, b, path, views);
        path.pop();
        valid
    })
}

/// One subscription per viewport. A sibling table can invalidate the frame
/// without executing the other table's row provider. Wrappers still resolve
/// current selection, scrolling, offsets and row-local placement every time.
pub(super) struct TableProjection {
    // Selection and focus live on the wrappers. A new table declaration
    // need not replace the source rows when only those marks changed.
    model: Option<(u64, u64)>,
    metrics: Option<xrack_runtime::ListMetrics>,
    provider: ListRowSource,
    rows: xrack_runtime::ViewRowWindow,
    columns: xrack_runtime::TableColumnWindow,
    data: Option<xrack_runtime::Property<Vec<Node>>>,
    settling: bool,
    pub(super) used: u64,
}

impl TableProjection {
    pub(super) fn new(
        owner: &Node,
        provider: &xrack_runtime::ListRowRenderer,
        rows: &xrack_runtime::ViewRowWindow,
        columns: &xrack_runtime::TableColumnWindow,
    ) -> Self {
        Self {
            model: owner.model_stamp(),
            metrics: owner.list_view().metrics,
            provider: provider.downgrade(),
            rows: rows.clone(),
            columns: columns.clone(),
            data: None,
            settling: false,
            used: 0,
        }
    }

    pub(super) fn read(
        &mut self,
        owner: &Node,
        provider: &xrack_runtime::ListRowRenderer,
        rows: xrack_runtime::ViewRowWindow,
        columns: &xrack_runtime::TableColumnWindow,
        frame: u64,
        reused: &mut u64,
    ) -> Vec<Node> {
        if self.model != owner.model_stamp()
            || self.metrics != owner.list_view().metrics
            || self.rows != rows
            || &self.columns != columns
            || self.provider != provider.downgrade()
        {
            *self = Self::new(owner, provider, &rows, columns);
            self.used = frame;
            // Scrolling and editing often prepare twice per tick. Wait
            // through that second call before allocating a new subscription.
            self.settling = true;
            return provider.render_window_in_scene(owner, rows, columns);
        }
        self.used = frame;
        if std::mem::take(&mut self.settling) {
            return provider.render_window_in_scene(owner, rows, columns);
        }
        let mut hit = true;
        let result = self.data.get_or_insert_with(Default::default).try_get(|| {
            hit = false;
            let expected = rows.requested_count();
            let result = provider.render_window_in_scene(owner, rows, columns);
            // Incomplete requests include a write detected by the source
            // watch. Never cache an empty result in place of visible rows.
            if result.len() == expected {
                Ok(result)
            } else {
                Err(result)
            }
        });
        *reused += u64::from(hit);
        match result {
            Ok(nodes) | Err(nodes) => nodes,
        }
    }
}
