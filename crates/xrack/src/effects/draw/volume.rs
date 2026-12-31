use super::*;
fn inverse(input: [[f32; 4]; 4]) -> Result<[[f32; 4]; 4], String> {
    let mut rows = [[0f64; 8]; 4];
    for (i, row) in rows.iter_mut().enumerate() {
        row[..4].copy_from_slice(&input[i].map(f64::from));
        row[4 + i] = 1.;
    }
    for i in 0..4 {
        let mut best = i;
        for j in i + 1..4 {
            if rows[j][i].abs() > rows[best][i].abs() {
                best = j;
            }
        }
        rows.swap(i, best);
        let value = rows[i][i];
        if value.abs() < 1e-16 {
            return Err("Singular volume projection".into());
        }
        for x in &mut rows[i] {
            *x /= value;
        }
        let pivot = rows[i];
        for (j, row) in rows.iter_mut().enumerate() {
            if i == j {
                continue;
            }
            let weight = row[i];
            for (x, p) in row.iter_mut().zip(pivot) {
                *x -= weight * p;
            }
        }
    }
    Ok(std::array::from_fn(|i| {
        std::array::from_fn(|j| rows[i][4 + j] as f32)
    }))
}
fn uniforms(
    device: &w::Device,
    plan: &fx::FlowPlan,
    controls: &[fx::V4],
    size: [u32; 2],
    view: Projection,
    time: f32,
) -> Result<w::Buffer, String> {
    let m = &plan.medium;
    let mut clip = view.clip;
    let canvas = clip[2][..3] == [0.; 3];
    if canvas {
        clip[2] = [0., 0., 1., 0.5];
    }
    if view.scale.abs() < 1e-8 {
        return Err("Volume scale must be nonzero".into());
    }
    let mut values = Vec::new();
    for row in view.clip.into_iter().chain(inverse(clip)?) {
        values.extend(row.map(f32::to_bits));
    }
    let optics = m.optics;
    let grid = &m.grid;
    values.extend(grid.size);
    values.push(optics.steps);
    let row = |[x, y, z]: fx::V3, w: f32| [x, y, z, w].map(f32::to_bits);
    values.extend(
        [
            size[0] as f32,
            size[1] as f32,
            if view.reverse_depth { 1. } else { 0. },
            if canvas { 1. } else { 0. },
        ]
        .map(f32::to_bits),
    );
    values.extend(row(view.origin, view.scale));
    values.extend(row(grid.origin, 0.));
    values.extend(row(grid.step, 0.));
    values.extend(view.sun.map(f32::to_bits));
    values.extend(row(optics.smoke, optics.extinction));
    values.extend(row(optics.flame, optics.exposure));
    values.extend([optics.phase, optics.light_steps as f32, m.ignition, time].map(f32::to_bits));
    values.extend(row(optics.core, optics.core_heat));
    values.extend(
        [
            optics.flame_extinction,
            optics.detail,
            optics.detail_frequency,
            0.,
        ]
        .map(f32::to_bits),
    );
    let drift = std::array::from_fn(|i| m.wind[i] + 0.25 * m.buoyancy[i]);
    values.extend(row(drift, 0.));
    values.extend(
        [
            optics.secondary,
            optics.backward,
            optics.thermal,
            optics.jitter,
        ]
        .map(f32::to_bits),
    );
    values.extend(
        [
            optics.kelvin[0],
            optics.kelvin[1],
            m.lights.len() as f32,
            optics.feather,
        ]
        .map(f32::to_bits),
    );
    for i in 0..8 {
        let Some(light) = m.lights.get(i) else {
            values.extend([0; 12]);
            continue;
        };
        let driver = plan.light_drivers[i]
            .and_then(|n| controls.get(n))
            .copied()
            .unwrap_or([0., 0., 0., 1.]);
        let position = std::array::from_fn(|i| light.position[i] + driver[i]);
        let color = light
            .color
            .map(|v| (v * light.intensity * driver[3].clamp(0., 1000.)).min(65504.));
        values.extend(row(position, light.range));
        values.extend(row(color, if light.shadows { 1. } else { 0. }));
        values.extend(row(light.direction, light.cone_degrees.to_radians().cos()));
    }

    Ok(data(
        device,
        "Volume projection and optics",
        &values,
        Usage::UNIFORM,
    ))
}

fn pipeline(device: &w::Device, format: w::TextureFormat, samples: u32) -> w::RenderPipeline {
    let mut src = include_str!("../volume.wgsl").to_string();
    if samples != 0 {
        let depth = if samples > 1 {
            "texture_depth_multisampled_2d"
        } else {
            "texture_depth_2d"
        };
        src = src.replace(
            "// DEPTH",
            &format!("@group(0) @binding(2) var opaque:{depth};"),
        );
        let code = format!(
            r#"
            let world=vec4f(camera.transform.xyz+p*camera.transform.w,1.);
            let z=dot(camera.clip[2],world)/dot(camera.clip[3],world);
            let at=clamp(vec2i(coord),vec2i(0),vec2i(textureDimensions(opaque))-1);
            var vis=0.;
            for(var i=0i;i<{samples};i++){{
                let d=textureLoad(opaque,at,i);
                vis+=step(0.,select(d-z,z-d,camera.extent.z>0.));
            }}
            return vis/{samples}.0;"#
        );
        src = src.replace("return 1.; // VISIBILITY", &code);
    }
    let shader = device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("Smoke and combustion"),
        source: w::ShaderSource::Wgsl(src.into()),
    });
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("Volume ray march"),
        layout: None,
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("vertex_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("fragment_main"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format,
                blend: Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
impl Painter {
    pub(super) fn volume(
        &mut self,
        streams: &Streams<'_>,
        surface: &Surface<'_>,
        view: Projection,
    ) -> Result<Batch, String> {
        let plan = streams
            .program
            .flow
            .as_ref()
            .ok_or("Missing fluid program")?;
        let field = streams.volume.ok_or("Missing fluid state")?;
        if field.size() != plan.cells as u64 * 32 {
            return Err("Invalid fluid storage".into());
        }
        let time = streams.tick as f32 * streams.program.step();
        let uniform = uniforms(&self.device, plan, streams.values, surface.size, view, time)?;
        let samples = surface.depth.map_or(0, |s| s.sample_count);
        let pipe = self
            .volumes
            .entry((surface.format, samples))
            .or_insert_with(|| pipeline(&self.device, surface.format, samples))
            .clone();
        let mut entries = vec![
            w::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            w::BindGroupEntry {
                binding: 1,
                resource: field.as_entire_binding(),
            },
        ];
        if let Some(d) = surface.depth {
            entries.push(w::BindGroupEntry {
                binding: 2,
                resource: w::BindingResource::TextureView(d.view),
            });
        }
        let bind = self.device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Resolved volume"),
            layout: &pipe.get_bind_group_layout(0),
            entries: &entries,
        });
        Ok(Batch {
            pipeline: pipe,
            bind,
            instances: 0..1,
            vertices: 3,
        })
    }
}
