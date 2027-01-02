//! Read back rendered pixels and manage synchronous and pending snapshots.

use super::*;

impl Renderer {
    /// Actual GPU rendering followed by bounded GPU→CPU readback for PNGs/tests.
    pub fn snapshot(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
    ) -> Result<Snapshot, String> {
        self.snapshot_with_transitions(
            scene,
            width,
            height,
            scale,
            input,
            &StackTransitions::default(),
        )
    }

    /// Capture a sampled frame, including frozen pages currently sliding out.
    pub fn snapshot_with_transitions(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<Snapshot, String> {
        self.snapshot_frame(
            scene,
            width,
            height,
            None,
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions: Some(transitions),
                indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    /// Sample the indicator animation at a specified elapsed time.
    pub fn snapshot_at(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
        elapsed: Duration,
    ) -> Result<Snapshot, String> {
        self.snapshot_frame(
            scene,
            width,
            height,
            None,
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions: None,
                indicator_phase: Some(indicator_phase(elapsed)),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    /// Capture a layout result with its original scene and checked change set.
    /// The snapshot owns its layout, as do snapshots made from separate parts.
    pub fn snapshot_prepared_frame(
        &mut self,
        prepared: &xrack_layout::PreparedFrame,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
    ) -> Result<Snapshot, String> {
        self.use_prepared_frame(prepared);
        self.snapshot_prepared(
            prepared.scene(),
            prepared.layout().as_ref().clone(),
            width,
            height,
            scale,
            input,
        )
    }

    /// Capture the same prepared scene and layout used for input hit testing.
    pub fn snapshot_prepared(
        &mut self,
        scene: &Node,
        layout: LayoutNode,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
    ) -> Result<Snapshot, String> {
        self.snapshot_prepared_parts(scene, layout, [width, height], scale, input, None)
    }

    /// Capture a prepared preview frame with its current stack slides.
    pub fn snapshot_prepared_with_transitions(
        &mut self,
        scene: &Node,
        layout: LayoutNode,
        size: [u32; 2],
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<Snapshot, String> {
        self.snapshot_prepared_parts(scene, layout, size, scale, input, Some(transitions))
    }

    fn snapshot_prepared_parts(
        &mut self,
        scene: &Node,
        layout: LayoutNode,
        [width, height]: [u32; 2],
        scale: f32,
        input: &Interaction,
        transitions: Option<&StackTransitions>,
    ) -> Result<Snapshot, String> {
        self.snapshot_frame(
            scene,
            width,
            height,
            Some(layout),
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions,
                indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    fn snapshot_frame(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        layout: Option<LayoutNode>,
        frame: PaintFrame<'_>,
    ) -> Result<Snapshot, String> {
        let (readback, layout) = rdg::requested(scene, || {
            self.begin_snapshot_frame(scene, width, height, layout, frame)
        })?;
        let rgba = readback.wait(&self.device)?;
        self.poll_viewport_gpu_timing();
        Ok(Snapshot {
            width,
            height,
            rgba,
            layout,
        })
    }

    pub(super) fn begin_snapshot_frame(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        layout: Option<LayoutNode>,
        frame: PaintFrame<'_>,
    ) -> Result<(PixelReadback, LayoutNode), String> {
        let scale = frame.scale;
        validate_extent(
            width,
            height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack snapshot"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let layout = layout.unwrap_or_else(|| {
            self.layout_with_input(
                scene,
                Size::new(width as f32 / scale, height as f32 / scale),
                frame.input,
            )
        });
        let readback = self.snapshot_into(scene, &layout, &texture, frame, None)?;
        Ok((readback, layout))
    }

    pub(super) fn snapshot_into(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        texture: &wgpu::Texture,
        frame: PaintFrame<'_>,
        buffer: Option<wgpu::Buffer>,
    ) -> Result<PixelReadback, String> {
        let mut captured = None;
        let output = self.paint_offscreen_output(
            scene,
            layout,
            texture,
            frame,
            Some(FrameOutput::Snapshot(&mut captured, buffer)),
        )?;
        let readback = match captured {
            Some(mut readback) => {
                readback.fence = self.offscreen_submission.take();
                readback
            }
            // A producer may elide the final canvas entirely.
            None => PixelReadback::begin(&self.device, &self.queue, output.texture()),
        };
        Ok(readback)
    }
}

impl PixelReadback {
    pub(super) fn layout(texture: &wgpu::Texture) -> (u32, u64) {
        let stride = (texture.width() * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        (stride, u64::from(stride) * u64::from(texture.height()))
    }
    pub(super) fn begin(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Self {
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut copy = Self::encode(device, &mut encoder, texture, None);
        copy.fence = Some(
            render_graph::Submission::default()
                .set(render_graph::Stage::Readback, Some(encoder.finish()))
                .submit_indexed(queue),
        );
        copy
    }

    pub(super) fn encode(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        reuse: Option<wgpu::Buffer>,
    ) -> Self {
        let width = texture.width();
        let height = texture.height();
        let (stride, size) = Self::layout(texture);
        let buffer = reuse.filter(|b| b.size() == size).unwrap_or_else(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRack readback"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |result| {
            let _ = tx.send(result);
        });
        Self {
            width,
            height,
            stride,
            buffer,
            ready: rx,
            fence: None,
        }
    }

    pub(super) fn try_pixels(&self) -> Result<Option<Vec<u8>>, String> {
        match self.ready.try_recv() {
            Ok(Ok(())) => self.pixels().map(Some),
            Ok(Err(error)) => Err(error.to_string()),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("GPU readback stopped".into()),
        }
    }

    pub(super) fn wait_pixels(&self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        match self.ready.recv_timeout(timeout) {
            Ok(Ok(())) => self.pixels().map(Some),
            Ok(Err(error)) => Err(error.to_string()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("GPU readback stopped".into())
            }
        }
    }

    pub(super) fn wait(&self, device: &wgpu::Device) -> Result<Vec<u8>, String> {
        // A queued screenshot can already be mapped by a later submit.
        if let Some(pixels) = self.try_pixels()? {
            return Ok(pixels);
        }
        let started = Instant::now();
        let mut budget = Duration::from_secs(15);
        let poll = |timeout| {
            device.poll(wgpu::PollType::Wait {
                submission_index: self.fence.clone(),
                timeout: Some(timeout),
            })
        };
        // Cold shader compilation on WARP or software Vulkan can outlast the
        // normal readback deadline. Keep the same submission and only query
        // adapter details on timeout. Explicit caller deadlines stay separate.
        if let Err(error) = poll(budget) {
            if !matches!(error, wgpu::PollError::Timeout) {
                return Err(error.to_string());
            }
            let info = device.adapter_info();
            if !gpu::extended_readback(info.backend, info.device_type) {
                return Err(error.to_string());
            }
            budget = Duration::from_secs(120);
            poll(budget.saturating_sub(started.elapsed())).map_err(|error| error.to_string())?;
        }
        self.wait_pixels(budget.saturating_sub(started.elapsed()))?
            .ok_or_else(|| "GPU readback timed out".to_owned())
    }

    pub(super) fn pixels(&self) -> Result<Vec<u8>, String> {
        let view = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| error.to_string())?;
        let row_size = self.width as usize * 4;
        let rgba = if row_size == self.stride as usize {
            view.to_vec()
        } else {
            let mut rgba = Vec::with_capacity(row_size * self.height as usize);
            for row in view.chunks_exact(self.stride as usize) {
                rgba.extend_from_slice(&row[..row_size]);
            }
            rgba
        };
        drop(view);
        self.buffer.unmap();
        Ok(rgba)
    }
}
