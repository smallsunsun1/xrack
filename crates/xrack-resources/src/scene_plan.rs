use xrack_mlir::OperationKind;
use xrack_mlir::{OperationRef, scene_children};
use xrack_runtime::{GridCellSlot, GridPlanner, GridTrackInput};
use xrack_syntax::builtins::ItemKind;

/// Component-local static paths. Both backends decode the same placement
/// graph before any input or binding is evaluated.
#[derive(Debug)]
pub struct LayoutSlot {
    pub source: Vec<usize>,
    pub destination: Vec<usize>,
}

#[derive(Default)]
pub struct ScenePlan {
    pub grid: Option<Vec<GridCellSlot>>,
    pub dependencies: Option<xrack_runtime::LayoutDependencies>,
    pub paint_order: Option<Vec<usize>>,
}

impl ScenePlan {
    pub fn layout_slots(root: OperationRef<'_>) -> Result<Vec<LayoutSlot>, String> {
        fn walk<'a>(
            node: OperationRef<'a>,
            path: &mut Vec<usize>,
            slots: &mut Vec<(&'a str, Vec<usize>)>,
            targets: &mut std::collections::BTreeMap<&'a str, Vec<usize>>,
        ) -> Result<(), String> {
            if node.item_kind() == Some(ItemKind::LayoutItemProxy) {
                let name = node.attr("layout_target")?;
                if name.is_empty() || path.is_empty() || scene_children(node).next().is_some() {
                    return Err("invalid LayoutItemProxy placement".into());
                }
                slots.push((name, path.clone()));
                return Ok(());
            }
            if let Some(id) = node.attribute("id").filter(|id| !id.is_empty()) {
                targets.insert(id, path.clone());
            }
            for (index, child) in scene_children(node).enumerate() {
                path.push(index);
                walk(child, path, slots, targets)?;
                path.pop();
            }
            Ok(())
        }
        let mut slots = Vec::new();
        let mut targets = std::collections::BTreeMap::new();
        walk(root, &mut Vec::new(), &mut slots, &mut targets)?;
        let mut plans = Vec::with_capacity(slots.len());
        for (name, destination) in slots {
            let source = targets
                .get(name)
                .ok_or_else(|| format!("missing layout target `{name}`"))?
                .clone();
            if source.is_empty() || destination.starts_with(&source) {
                return Err(format!("cyclic layout placement of `{name}`"));
            }
            plans.push(LayoutSlot {
                source,
                destination,
            });
        }
        for a in &plans {
            if plans.iter().any(|b| {
                a.destination.starts_with(&b.source)
                    || a.source != b.source && a.source.starts_with(&b.source)
            }) {
                return Err("nested layout proxy targets must use a separate component".into());
            }
        }
        Ok(plans)
    }

    pub fn render(element: OperationRef<'_>) -> Result<Option<xrack_runtime::RenderPlan>, String> {
        let Some(data) = element.i64_array_attribute("xr.render_plan") else {
            return Ok(None);
        };
        let invalid = "invalid render declaration span or dependency mask";
        let &[first, end, local, subtree] = data.as_slice() else {
            return Err(invalid.into());
        };
        xrack_runtime::RenderPlan::new(
            u32::try_from(first).map_err(|_| invalid)?,
            u32::try_from(end).map_err(|_| invalid)?,
            u8::try_from(local).map_err(|_| invalid)?,
            u8::try_from(subtree).map_err(|_| invalid)?,
        )
        .map(Some)
        .ok_or_else(|| invalid.into())
    }

    /// Read the layout and paint plans attached by the XR optimization pipeline.
    pub fn from_operation(element: OperationRef<'_>) -> Result<Self, String> {
        let grid = (element.attribute("xr.static_grid") == Some("true"))
            .then(|| grid(element))
            .transpose()?;
        let paint_order = element
            .i64_array_attribute("xr.static_z_order")
            .map(|indices| paint_order(element, indices))
            .transpose()?;
        let dependencies = element
            .i64_array_attribute("xr.layout_dependencies")
            .map(|bits| {
                let error = "invalid layout dependency mask";
                let &[local, subtree] = bits.as_slice() else {
                    return Err(error);
                };
                xrack_runtime::LayoutDependencies::new(
                    local.try_into().map_err(|_| error)?,
                    subtree.try_into().map_err(|_| error)?,
                )
                .ok_or(error)
            })
            .transpose()?;
        Ok(Self {
            grid,
            paint_order,
            dependencies,
        })
    }
}

fn paint_order(element: OperationRef<'_>, indices: Vec<i64>) -> Result<Vec<usize>, String> {
    if indices.is_empty() {
        return Ok(Vec::new());
    }
    let count = scene_children(element).count();
    if indices.len() != count {
        return Err("static paint order must cover all scene children".into());
    }
    let mut seen = vec![false; count];
    indices
        .into_iter()
        .map(|index| {
            let index = usize::try_from(index).map_err(|_| "negative static paint index")?;
            let slot = seen
                .get_mut(index)
                .ok_or("static paint index out of range")?;
            if std::mem::replace(slot, true) {
                return Err("duplicate static paint index".into());
            }
            Ok(index)
        })
        .collect()
}

fn literal_binding<'a>(element: OperationRef<'a>, name: &str) -> Result<Option<&'a str>, String> {
    element
        .children()
        .filter(|op| op.kind() == OperationKind::Bind && op.attribute("name") == Some(name))
        .last()
        .map(|binding| {
            binding
                .operand(0)
                .and_then(|value| value.defining_operation())
                .filter(|definition| definition.kind() == OperationKind::Literal)
                .ok_or_else(|| format!("static grid requires a literal {name} binding"))?
                .attr("value")
        })
        .transpose()
}

fn grid(element: OperationRef<'_>) -> Result<Vec<GridCellSlot>, String> {
    let mut planner = GridPlanner::default();
    let mut slots = Vec::new();
    let mut add = |planner: &mut GridPlanner, cell, index, child_index| -> Result<(), String> {
        if literal_binding(cell, "visible")? == Some("false") {
            return Ok(());
        }
        let track = |name| {
            literal_binding(cell, name)?
                .map(|text| {
                    text.parse::<i64>()
                        .map_err(|error| format!("invalid static grid {name}: {error}"))
                })
                .transpose()
        };
        let input = GridTrackInput {
            row: track("row")?,
            col: track("col")?,
            rowspan: track("rowspan")?,
            colspan: track("colspan")?,
        };
        if let Some(position) = planner.place(input) {
            slots.push(GridCellSlot {
                index,
                child_index,
                position,
            });
        }
        Ok(())
    };
    for (index, child) in scene_children(element).enumerate() {
        if child.require_item_kind()? == ItemKind::Row {
            if literal_binding(child, "visible")? == Some("false") {
                continue;
            }
            planner.begin_row();
            for (child_index, cell) in scene_children(child).enumerate() {
                add(&mut planner, cell, index, Some(child_index))?;
            }
            planner.end_row();
        } else {
            add(&mut planner, child, index, None)?;
        }
    }
    Ok(slots)
}
