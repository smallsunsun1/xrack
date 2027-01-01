//! Collect render scheduling, viewport statistics, and filtered node snapshots.

use super::*;

pub(super) fn viewport_statistics_json(
    report: &xrack_runtime::ViewportStatistics,
) -> serde_json::Value {
    use serde_json::json;
    let views = report
        .views
        .iter()
        .map(|view| {
            let mut result = json!({
                "path": view.path, "id": view.id, "work": view.work.name(),
                "outputSize": view.output_size, "rasterSize": view.raster_size,
                "samples": view.samples, "cpuRecordMicros": view.cpu_record_micros,
                "commandsComplete": view.commands.complete,
                "commandPassesTruncated": view.command_passes_truncated,
                "commandPasses": view.command_passes.iter().map(|pass| json!({
                    "name": pass.name, "kind": pass.kind.name(), "count": pass.count(),
                    "complete": pass.commands.complete,
                    "drawCalls": pass.commands.draw_calls,
                    "drawVertexReferences": pass.commands.draw_vertex_references,
                    "computeDispatches": pass.commands.compute_dispatches,
                })).collect::<Vec<_>>(),
                "assets": {
                    "truncated": view.assets.truncated,
                    "meshes": view.assets.meshes.iter().map(|mesh| json!({
                        "label": mesh.label, "vertexBytes": mesh.vertex_bytes,
                        "indexBytes": mesh.index_bytes, "draws": mesh.draws,
                    })).collect::<Vec<_>>(),
                    "textures": view.assets.textures.iter().map(|texture| json!({
                        "format": texture.format, "extent": texture.extent, "mipLevels": texture.mip_levels,
                        "bytes": texture.bytes, "bindings": texture.bindings,
                    })).collect::<Vec<_>>(),
                },
                "linkedWorkingBytes": view.linked_working_bytes,
                "particles": view.particles.as_ref().map(|work| json!({
                    "budget": work.budget, "candidates": work.candidates, "submitted": work.submitted,
                    "cpuPrepareMicros": work.cpu_prepare_micros,
                    "emitters": work.emitters.iter().map(|emitter| json!({
                        "id": emitter.id.as_ref(), "limit": emitter.limit, "candidates": emitter.candidates,
                    })).collect::<Vec<_>>(),
                })),
            });
            for (key, value) in view.counts() {
                result[key] = value.into();
            }
            result
        })
        .collect::<Vec<_>>();
    let gpu = report.gpu.as_ref().map(|frame| {
        json!({
            "frame": frame.frame,
            "truncated": frame.truncated,
            "views": frame.views.iter().map(|view| json!({
                "path": view.path, "id": view.id, "gpuNanos": view.gpu_nanos,
                "passes": view.passes.iter().map(|pass| json!({
                    "name": pass.name, "count": pass.count, "gpuNanos": pass.gpu_nanos,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    });
    let resources = report.resources.map(|stats| {
        let mut result = json!({
            "frame": stats.frame,
            "graphicsBackend": stats.graphics_backend,
            "deviceAllocator": stats.allocator.map(|memory| json!({
                "allocations": memory.allocations,
                "allocatedBytes": memory.allocated_bytes,
                "reservedBytes": memory.reserved_bytes,
            })),
        });
        for (key, value) in stats.counts() {
            result[key] = value.into();
        }
        result
    });
    let frame_timing = report.frame_timing.map(|timing| {
        let cadence = |sample: xrack_runtime::FrameCadenceSample| {
            json!({
                "frame": sample.frame,
                "framesPerSecond": sample.frames_per_second,
                "intervalMicros": sample.interval_micros,
                "maxIntervalMicros": sample.max_interval_micros,
                "truncated": sample.truncated,
            })
        };
        json!({
            "submitted": cadence(timing.submitted),
            "presented": timing.presented.map(cadence),
        })
    });
    json!({
        "frame": report.frame,
        "views": views,
        "truncated": report.truncated,
        "gpuTimingSupported": report.gpu_timing_supported,
        "gpu": gpu,
        "resources": resources,
        "frameTiming": frame_timing,
    })
}

impl SimulationSnapshot {
    pub(super) fn capture(instance: &Instance, windows: &Windows) -> Self {
        let paused = windows.paused();
        let scene = windows.selected();
        let clocks = if paused {
            scene
                .game_clocks()
                .take(16)
                .map(|(tick, rate, scale)| GameClockSample {
                    tick: tick.to_string(),
                    rate,
                    scale,
                })
                .collect()
        } else {
            Vec::new()
        };
        let values = if paused && windows.selection().is_none() {
            let include_text = scene
                .inspect_frame()
                .is_some_and(|(root, _, _)| !contains_password(root));
            instance.cached_preview_values(include_text)
        } else {
            Vec::new()
        };
        Self {
            paused,
            steps: windows.manual_steps(),
            timeline: None,
            clocks,
            values,
        }
    }
}

pub(super) fn contains_password(root: &xrack_runtime::Node) -> bool {
    root.is_password()
        || root
            .materialized_children()
            .any(|(_, child)| contains_password(child))
}

pub(super) fn render_schedule(module: &xrack_compiler::mlir::Module) -> RenderSchedule {
    use xrack_compiler::mlir::OperationKind;
    let mut schedule = BTreeMap::new();
    if !module.has_visual_cache_plan() {
        return schedule;
    }
    for component in module
        .operations()
        .filter(|op| op.kind() == OperationKind::Component && op.render_slot_count() > 0)
    {
        let Some(name) = component.attribute("sym_name") else {
            continue;
        };
        let mut remaining: Vec<_> = component.children_of(OperationKind::Element).collect();
        while let Some(element) = remaining.pop() {
            remaining.extend(element.children_of(OperationKind::Element));
            if let Some(slot) = element.render_slot()
                && let Some(range) = element.i64_array_attribute("xr.render_plan")
                && let Some(first) = range.first().and_then(|v| u32::try_from(*v).ok())
                && let Some(inputs) = element.string_array_attribute("xr.render_inputs")
            {
                schedule.insert(
                    first,
                    RenderBranch {
                        component: name.to_owned(),
                        slot,
                        inputs: inputs.into_iter().map(str::to_owned).collect(),
                    },
                );
            }
        }
    }
    schedule
}

pub(super) fn inspect(
    scene: &PreviewScene,
    schedule: &RenderSchedule,
) -> Result<Inspection, PreviewError> {
    let (scene, layout, focus) = scene
        .inspect_frame()
        .ok_or_else(|| failure("no preview frame"))?;
    Ok(inspect_nodes(scene, layout, focus, schedule))
}

pub(super) fn has_scene_viewport(scene: &PreviewScene) -> bool {
    scene.inspect_frame().is_some_and(|(root, _, _)| {
        root.contains_scene_feature(xrack_runtime::SceneFeature::SceneViewport)
    })
}

pub(super) fn inspect_nodes(
    scene: &xrack_runtime::Node,
    layout: &xrack_layout::LayoutNode,
    focus: Option<&[usize]>,
    schedule: &RenderSchedule,
) -> Inspection {
    let mut elements = Vec::new();
    let mut remaining = vec![(scene, layout, Vec::new())];
    while let Some((node, layout, path)) = remaining.pop() {
        let Some(bounds) = layout
            .tab_header
            .or_else(|| layout.visible.then_some(layout.bounds))
        else {
            continue;
        };
        if elements.len() == 512 {
            return Inspection {
                elements,
                truncated: true,
                properties: Vec::new(),
            };
        }
        let rect = layout.visible_window_bounds(bounds);
        elements.push(InspectedElement {
            render_branch: node
                .render_plan()
                .and_then(|plan| schedule.get(&plan.declarations().start))
                .cloned(),
            kind: node.kind.name(),
            id: node.element_id().map(str::to_owned),
            bounds: [rect.x, rect.y, rect.width, rect.height],
            tab_close_bounds: layout.tab_close.and_then(|close| {
                let rect = layout.visible_window_bounds(close);
                (rect.width > 0.0 && rect.height > 0.0).then_some([
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                ])
            }),
            enabled: layout.enabled,
            focused: focus == Some(path.as_slice()),
            label: (!node.is_password())
                .then(|| {
                    node.text("accessible-name")
                        .or_else(|| {
                            node.text(if node.kind == ItemKind::Tab {
                                "title"
                            } else {
                                "text"
                            })
                        })
                        .map(|text| text.chars().take(160).collect())
                })
                .flatten(),
            path: path.clone(),
        });
        for (index, child) in node.materialized_children().rev() {
            if let Some(item) = layout.child_at(index) {
                let mut path = path.clone();
                path.push(index);
                remaining.push((child, item, path));
            }
        }
    }
    Inspection {
        elements,
        truncated: false,
        properties: Vec::new(),
    }
}

pub(super) fn is_false(value: &bool) -> bool {
    !value
}
