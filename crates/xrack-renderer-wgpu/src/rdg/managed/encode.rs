//! A cached primary pipeline for each live program. All bind groups,
//! targets and draw ranges are resolved before any queue submission.
use super::*;
use crate::viewport_gpu_timing as timing;
use xrack_painter::renderer::programs::DevicePrograms;

fn checked<T>(device: &wgpu::Device, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    #[cfg(not(target_arch = "wasm32"))]
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = f();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(error.to_string());
    }
    #[cfg(target_arch = "wasm32")]
    let _ = device;
    result
}

enum Pipeline {
    Compute(wgpu::ComputePipeline),
    Raster(wgpu::RenderPipeline),
}
struct Bound {
    groups: Vec<wgpu::BindGroup>,
    colors: Vec<(wgpu::TextureView, Option<wgpu::TextureView>)>,
    depth: Option<wgpu::TextureView>,
}

#[derive(Default)]
struct Forwarded {
    sources: BTreeMap<usize, (Physical, u64)>,
    bound: Option<Bound>,
}

struct Prepared {
    forwarded: Option<Box<Forwarded>>,
    shader: Arc<Shader>,
    pipeline: Pipeline,
    bound: Option<Bound>,
}
impl Prepared {
    fn compile(device: &wgpu::Device, name: &str, shader: &Arc<Shader>) -> Result<Self, String> {
        checked(device, || {
            let module = || {
                device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(name),
                    source: crate::rdg::shader_values::source(
                        device,
                        wgpu::ShaderSource::Wgsl(shader.source.as_ref().into()),
                    ),
                })
            };
            let pipeline = match &shader.op {
                KindOfProgram::Dispatch { entry, count } => {
                    if let DispatchCount::Direct(groups) = count
                        && groups
                            .iter()
                            .any(|&v| v > device.limits().max_compute_workgroups_per_dimension)
                    {
                        return Err("dispatch exceeds device limit".into());
                    }
                    if shader.builtin {
                        let code = ComputeModule::new(
                            device,
                            wgpu::ShaderModuleDescriptor {
                                label: Some(name),
                                source: wgpu::ShaderSource::Wgsl(shader.source.as_ref().into()),
                            },
                        );
                        Pipeline::Compute(code.pipeline(device, entry))
                    } else {
                        let module = module();
                        Pipeline::Compute(device.cached_compute_pipeline(
                            &wgpu::ComputePipelineDescriptor {
                                label: Some(name),
                                module: &module,
                                entry_point: Some(entry),
                                layout: None,
                                cache: None,
                                compilation_options: Default::default(),
                            },
                        ))
                    }
                }
                KindOfProgram::Render(r) => {
                    let module = module();
                    let streams = r
                        .streams
                        .iter()
                        .map(|s| wgpu::VertexBufferLayout {
                            array_stride: s.stride,
                            step_mode: s.step,
                            attributes: &s.attrs,
                        })
                        .map(Some)
                        .collect::<Vec<_>>();
                    let targets = r
                        .colors
                        .iter()
                        .map(|c| Some(c.state.clone()))
                        .collect::<Vec<_>>();
                    let depth_stencil = r.depth.as_ref().map(|z| wgpu::DepthStencilState {
                        format: z.format,
                        depth_write_enabled: Some(z.write),
                        depth_compare: Some(z.compare),
                        stencil: Default::default(),
                        bias: Default::default(),
                    });
                    Pipeline::Raster(device.cached_render_pipeline(
                        &wgpu::RenderPipelineDescriptor {
                            label: Some(name),
                            layout: None,
                            cache: None,
                            multiview_mask: None,
                            vertex: wgpu::VertexState {
                                module: &module,
                                entry_point: Some(&r.vertex),
                                buffers: &streams,
                                compilation_options: Default::default(),
                            },
                            fragment: r.fragment.as_ref().map(|f| wgpu::FragmentState {
                                module: &module,
                                entry_point: Some(f),
                                targets: &targets,
                                compilation_options: Default::default(),
                            }),
                            primitive: r.primitive,
                            multisample: wgpu::MultisampleState {
                                count: r.samples,
                                ..Default::default()
                            },
                            depth_stencil,
                        },
                    ))
                }
            };
            Ok(Self {
                shader: shader.clone(),
                pipeline,
                bound: None,
                forwarded: None,
            })
        })
    }
    fn bind(&mut self, arena: &Arena, task: &Task, direct: bool) -> Result<(), String> {
        let (entry, sources) = match self.forwarded.as_deref_mut() {
            Some(f) if direct => (&mut f.bound, Some(&f.sources)),
            _ => (&mut self.bound, None),
        };
        if entry.is_some() {
            return Ok(());
        }
        *entry = Some(checked(&arena.device, || {
            let groups =
                layout::bind(
                    arena,
                    &task.uses,
                    &self.shader.bindings,
                    sources,
                    |i| match &self.pipeline {
                        Pipeline::Compute(p) => p.get_bind_group_layout(i),
                        Pipeline::Raster(p) => p.get_bind_group_layout(i),
                    },
                )?;
            let mut colors = Vec::new();
            let mut depth = None;
            if let KindOfProgram::Render(r) = &self.shader.op {
                let view =
                    |i: usize| layout::view(arena, &task.uses[i], wgpu::TextureViewDimension::D2);
                for c in &r.colors {
                    let resource = task.uses[c.target].resource;
                    let resolve = task
                        .resolves
                        .iter()
                        .find(|(id, _)| *id == resource)
                        .map(|(_, id)| {
                            layout::view(
                                arena,
                                &id.at(0..1, Access::Color),
                                wgpu::TextureViewDimension::D2,
                            )
                        })
                        .transpose()?;
                    colors.push((view(c.target)?, resolve));
                }
                depth = r.depth.as_ref().map(|z| view(z.target)).transpose()?;
            }
            Ok(Bound {
                groups,
                colors,
                depth,
            })
        })?);
        Ok(())
    }
    fn bound(&self, direct: bool) -> Result<&Bound, String> {
        match &self.forwarded {
            Some(f) if direct => f.bound.as_ref(),
            _ => self.bound.as_ref(),
        }
        .ok_or_else(|| "missing prepared bindings".into())
    }
    /// Geometry and indirect records can address disjoint subranges of
    /// one compute result. Only a private binding rebases the byte offset.
    fn input<'a>(
        &'a self,
        arena: &'a Arena,
        task: &Task,
        operand: usize,
        direct: bool,
    ) -> Result<(&'a wgpu::Buffer, Range<u64>), String> {
        let u = &task.uses[operand];
        if direct
            && let Some((value, start)) = self
                .forwarded
                .as_deref()
                .and_then(|v| v.sources.get(&operand))
        {
            let Physical::Buffer(buffer) = value else {
                return Err("expected a forwarded buffer".into());
            };
            let end = start
                .checked_add(u.range.end - u.range.start)
                .filter(|&end| end <= buffer.size())
                .ok_or("forwarded draw exceeds its private slice")?;
            return Ok((buffer, *start..end));
        }
        Ok((arena.buffer(u.resource)?, arena.subrange(u)))
    }
    fn raster(&self) -> Result<&raster::Pass, String> {
        match &self.shader.op {
            KindOfProgram::Render(p) => Ok(p),
            _ => Err("mixed raster and compute group".into()),
        }
    }
}

#[derive(Default)]
pub(in crate::rdg) struct Programs {
    compiled: BTreeMap<usize, Prepared>,
    runs: BTreeMap<usize, Vec<usize>>,
    dispatches: usize,
    initial: initialize::Initial,
}
impl Programs {
    pub fn new(
        arena: &Arena,
        cuts: &BTreeSet<usize>,
        merge: bool,
        heap: &HeapReport,
    ) -> Result<Self, String> {
        let plan = arena.plan();
        let entries = plan
            .passes
            .iter()
            .filter_map(|p| {
                if let Some(Program::Shader(shader)) = &arena.tasks[p.index].program {
                    Some((p, shader))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            return Ok(Self::default());
        }
        #[cfg(not(target_family = "wasm"))]
        let trace = if capturing() {
            workers::Timeline::new(std::time::Instant::now(), entries.len())
        } else {
            None
        };
        let prepare = |i: usize| {
            #[cfg(not(target_family = "wasm"))]
            let _span = trace.as_ref().map(|t| t.begin(i));
            let (p, s) = entries[i];
            Ok((p.index, Prepared::compile(&arena.device, &p.name, s)?))
        };
        #[cfg(not(target_family = "wasm"))]
        let programs = workers::prepare_parallel(entries.len(), prepare)?;
        #[cfg(target_family = "wasm")]
        let programs = (0..entries.len())
            .map(prepare)
            .collect::<Result<Vec<_>, String>>()?;
        #[cfg(not(target_family = "wasm"))]
        if let Some(trace) = trace {
            let names = entries
                .iter()
                .map(|(p, _)| p.name.as_str())
                .collect::<Vec<_>>();
            trace
                .bind(arena.plan(), |i| vec![entries[i].0.index])
                .report("preparation", "shader pipelines", |i| [i, i + 1], &names);
        }
        let mut result = Self {
            compiled: programs.into_iter().collect(),
            initial: initialize::Initial::new(plan, heap, &entries),
            ..Default::default()
        };
        let defer = if merge {
            batch::joined_programs(arena, cuts)
        } else {
            BTreeSet::new()
        };
        let mut group = Vec::new();
        for (p, _) in entries {
            group.push(p.index);
            if !defer.contains(&p.index) {
                if p.pipe == Pipe::Compute {
                    result.dispatches += 1;
                }
                result.runs.insert(p.index, std::mem::take(&mut group));
            }
        }
        if !group.is_empty() {
            return Err("unterminated shader batch".into());
        }
        Ok(result)
    }
    #[cfg(not(target_family = "wasm"))]
    pub fn deferred(&self, id: usize) -> bool {
        self.has(id) && !self.runs.contains_key(&id)
    }
    pub fn group(&self, id: usize) -> Option<&[usize]> {
        self.runs.get(&id).map(Vec::as_slice)
    }
    pub fn has(&self, id: usize) -> bool {
        self.compiled.contains_key(&id)
    }
    pub fn individual_stats(&self) -> BatchStats {
        let compute = self
            .compiled
            .values()
            .filter(|p| matches!(p.pipeline, Pipeline::Compute(_)))
            .count();
        BatchStats {
            logical: self.compiled.len(),
            compute,
            raster: self.runs.len() - self.dispatches,
            copies: 0,
        }
    }
    pub fn stats(&self) -> BatchStats {
        BatchStats {
            logical: self.compiled.len(),
            compute: self.dispatches,
            raster: self.runs.len() - self.dispatches,
            copies: 0,
        }
    }
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub fn forward(
        &mut self,
        pass: usize,
        operand: usize,
        source: &Physical,
        offset: u64,
    ) -> Result<(), String> {
        let p = self
            .compiled
            .get_mut(&pass)
            .ok_or("missing shader consumer")?;
        p.forwarded
            .get_or_insert_default()
            .sources
            .insert(operand, (source.clone(), offset));
        Ok(())
    }
    pub fn invalidate(&mut self, arena: &Arena, id: Resource) {
        for (&i, p) in &mut self.compiled {
            if arena.tasks[i].uses.iter().any(|u| u.resource == id) {
                p.bound = None;
                if let Some(f) = &mut p.forwarded {
                    f.bound = None;
                }
            }
        }
    }
    pub fn bind(&mut self, arena: &Arena, direct: bool) -> Result<(), String> {
        for (&i, p) in &mut self.compiled {
            p.bind(arena, &arena.tasks[i], direct)?;
        }
        Ok(())
    }

    pub fn record(
        &self,
        arena: &Arena,
        stage: &Scheduled,
        direct: bool,
        individual: bool,
        io: &transfer::Transfers,
        e: &mut wgpu::CommandEncoder,
    ) -> Result<(), String> {
        let group = if individual && stage.pipe == Pipe::Compute {
            std::slice::from_ref(&stage.index)
        } else if let Some(ids) = self.runs.get(&stage.index) {
            ids.as_slice()
        } else {
            return Ok(());
        };
        if group.len() > 1 {
            event(
                || serde_json::json!({"type":"batch","logical":group.len(),"physical":1,"compute":usize::from(stage.pipe==Pipe::Compute),"raster":usize::from(stage.pipe==Pipe::Graphics),"copies":0,"passes":group.iter().map(|&i|&arena.tasks[i].name).collect::<Vec<_>>()}),
            );
        }
        if stage.pipe == Pipe::Compute {
            self.initial.record(arena, group, io, e)?;
            let mut pass = timing::compute_pass(
                e,
                &wgpu::ComputePassDescriptor {
                    label: Some(&arena.tasks[group[0]].name),
                    timestamp_writes: None,
                },
            );
            for &id in group {
                let p = &self.compiled[&id];
                let (Pipeline::Compute(pipeline), KindOfProgram::Dispatch { count, .. }) =
                    (&p.pipeline, &p.shader.op)
                else {
                    return Err("mixed compute and raster group".into());
                };
                pass.set_pipeline(pipeline);
                for (i, b) in p.bound(direct)?.groups.iter().enumerate() {
                    pass.set_bind_group(i as u32, b, &[]);
                }
                match *count {
                    DispatchCount::Direct([x, y, z]) => pass.dispatch_workgroups(x, y, z),
                    DispatchCount::Indirect(i) => {
                        let (buffer, range) = p.input(arena, &arena.tasks[id], i, direct)?;
                        pass.dispatch_workgroups_indirect(buffer, range.start);
                    }
                }
            }
            return Ok(());
        }
        let first = self.compiled[&group[0]].raster()?;
        let last = &self.compiled[&stage.index];
        let views = last.bound(direct)?;
        let end = last.raster()?;
        let store = |index: usize| {
            if stage.discard.contains(&stage.uses[index].resource) {
                wgpu::StoreOp::Discard
            } else {
                wgpu::StoreOp::Store
            }
        };
        let mut targets = Vec::new();
        for (i, c) in first.colors.iter().enumerate() {
            let (view, resolve) = &views.colors[i];
            let load = c.clear.map_or(wgpu::LoadOp::Load, |v| {
                let [r, g, b, a] = v.map(f64::from_bits);
                wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a })
            });
            targets.push(Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: resolve.as_ref(),
                ops: wgpu::Operations {
                    load,
                    store: store(end.colors[i].target),
                },
            }));
        }
        let depth = if let Some(z) = &first.depth {
            let target = end
                .depth
                .as_ref()
                .ok_or("missing merged depth attachment")?
                .target;
            Some(wgpu::RenderPassDepthStencilAttachment {
                view: views.depth.as_ref().ok_or("missing graph depth view")?,
                depth_ops: z.write.then(|| wgpu::Operations {
                    load: z.clear.map_or(wgpu::LoadOp::Load, |v| {
                        wgpu::LoadOp::Clear(f32::from_bits(v))
                    }),
                    store: store(target),
                }),
                stencil_ops: None,
            })
        } else {
            None
        };
        let mut pass = timing::render_pass(
            e,
            &wgpu::RenderPassDescriptor {
                label: Some(&arena.tasks[group[0]].name),
                color_attachments: &targets,
                depth_stencil_attachment: depth,
                ..Default::default()
            },
        );
        for &id in group {
            let p = &self.compiled[&id];
            let task = &arena.tasks[id];
            let Pipeline::Raster(pipeline) = &p.pipeline else {
                return Err("missing raster pipeline".into());
            };
            let r = p.raster()?;
            pass.set_pipeline(pipeline);
            for (i, b) in p.bound(direct)?.groups.iter().enumerate() {
                pass.set_bind_group(i as u32, b, &[]);
            }
            for (i, s) in r.streams.iter().enumerate() {
                let (buffer, range) = p.input(arena, task, s.index, direct)?;
                pass.set_vertex_buffer(i as u32, buffer.slice(range));
            }
            if let Some((i, format, _)) = r.indices {
                let (buffer, range) = p.input(arena, task, i, direct)?;
                pass.set_index_buffer(buffer.slice(range), format);
            }
            match &r.work {
                raster::Work::Direct(elements, instances) => {
                    if let Some((_, _, base)) = r.indices {
                        pass.draw_indexed(elements.clone(), base, instances.clone());
                    } else {
                        pass.draw(elements.clone(), instances.clone());
                    }
                }
                raster::Work::Indirect(i) => {
                    let (buffer, range) = p.input(arena, task, *i, direct)?;
                    pass.indirect(buffer, range.start, r.indices.is_some());
                }
            }
        }
        Ok(())
    }
}
