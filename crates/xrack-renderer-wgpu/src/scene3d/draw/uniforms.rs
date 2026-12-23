//! The camera and sky share the same packed shader layout. Keep offsets with
//! the writer so changing a field cannot silently invalidate the sky patch.
use super::*;
use std::borrow::Cow;
use xrack_runtime::scene3d::FogVolume3D;

pub(super) struct CameraParameters<'a> {
    pub view: &'a View<'a>,
    pub node: &'a Node,
    pub fog: &'a Fog,
    pub scattering: &'a volumetric_fog::Scattering,
    pub volumes: &'a [Cow<'a, FogVolume3D>],
    pub background: [f64; 3],
    pub weight_scale: f32,
    pub specular_aa: f32,
    pub alpha: f32,
    pub skybox: bool,
    pub noisy: bool,
    pub ao: Option<OcclusionSettings>,
    pub augment: Option<&'a CaptureAugment>,
    pub diagnostic: MaterialDebug,
    pub flags: [u32; 4],
}

struct PackedCamera {
    bytes: Vec<u8>,
    lens: usize,
    inverse: usize,
}

impl CameraParameters<'_> {
    pub(super) fn upload(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        camera_uploads: &mut UniformUploads,
        uploads: &mut SceneUploads,
        background: bool,
    ) -> (wgpu::Buffer, Option<wgpu::Buffer>) {
        let mut packed = self.pack();
        let camera = camera_uploads
            .upload(
                ctx.device,
                ctx.encoder,
                uploads,
                "XRack 3D camera",
                &packed.bytes,
            )
            .0;
        let sky = (self.view.region.maps_viewport() && background).then(|| {
            packed.set_projection(self.view.culling_camera);
            camera_uploads
                .upload(
                    ctx.device,
                    ctx.encoder,
                    uploads,
                    "XRack 3D background camera",
                    &packed.bytes,
                )
                .0
        });
        (camera, sky)
    }

    fn pack(&self) -> PackedCamera {
        let camera = self.view.camera;
        let raster_camera = self.view.raster_camera;
        let fog = self.fog;
        let mut uniforms =
            Vec::with_capacity(336 + SECTION_UNIFORM_BYTES + volumetric_fog::VOLUME_UNIFORM_BYTES);
        append_floats(
            &mut uniforms,
            raster_camera.clip_rows().into_iter().flatten(),
        );
        let sections = raster_camera.sections();
        append_section_planes(&mut uniforms, sections, |plane| plane);
        let [x, y, z] = camera.eye_position();
        append_floats(
            &mut uniforms,
            [x, y, z, if camera.is_orthographic() { 1.0 } else { 0.0 }],
        );
        append_floats(&mut uniforms, camera.depth_row());
        append_floats(&mut uniforms, fog.color_density);
        append_floats(&mut uniforms, fog.depth);
        append_floats(&mut uniforms, fog.height);
        append_floats(
            &mut uniforms,
            [
                self.weight_scale,
                self.specular_aa,
                self.alpha,
                if raster_camera.has_custom_projection() {
                    2.0
                } else {
                    f32::from(u8::from(raster_camera.has_oblique_depth()))
                },
            ],
        );
        let [width, height] = self.view.raster_size.map(|v| v as f32);
        let [strength, radius] = self.ao.map_or([0.0, 0.0], |parameters| {
            [parameters.strength, parameters.radius]
        });
        append_floats(&mut uniforms, [strength, radius, width, height]);
        let lens_start = uniforms.len();
        append_floats(&mut uniforms, raster_camera.clip_lens());
        volumetric_fog::write(
            &mut uniforms,
            self.volumes,
            camera,
            self.background,
            self.skybox,
            self.scattering,
            if self.noisy {
                self.node
                    .int("fog-volume-density-samples")
                    .unwrap_or(32)
                    .clamp(8, 64) as u32
            } else {
                0
            },
        );
        let [[rx, ry, rz], [ux, uy, uz]] = raster_camera.lateral_axes();
        append_floats(
            &mut uniforms,
            [
                rx,
                ry,
                rz,
                f32::from(self.view.reverse_depth),
                ux,
                uy,
                uz,
                0.0,
            ],
        );
        append_floats(
            &mut uniforms,
            raster_camera.custom_world_viewer().unwrap_or([0.0; 4]),
        );
        let inverse = if raster_camera.has_custom_projection() {
            raster_camera.inverse_clip_rows()
        } else {
            None
        };
        let inverse_start = uniforms.len();
        append_floats(
            &mut uniforms,
            inverse.unwrap_or([[0.0; 4]; 4]).into_iter().flatten(),
        );
        let [x, y, z] = self.augment.map_or([0.0; 3], |augment| augment.parameters);
        append_floats(&mut uniforms, [x, y, z]);
        uniforms.extend_from_slice(&(self.diagnostic as u32).to_ne_bytes());
        uniforms.extend(self.flags.into_iter().flat_map(u32::to_ne_bytes));
        if let Some(augment) = self.augment {
            uniforms.extend(
                augment
                    .uniform_words
                    .iter()
                    .flatten()
                    .flat_map(|word| word.to_ne_bytes()),
            );
        }
        PackedCamera {
            bytes: uniforms,
            lens: lens_start,
            inverse: inverse_start,
        }
    }
}

impl PackedCamera {
    fn set_projection(&mut self, camera: &SceneCamera) {
        fn write(bytes: &mut [u8], values: &[f32]) {
            let (slots, _) = bytes.as_chunks_mut::<{ size_of::<f32>() }>();
            for (slot, value) in slots.iter_mut().zip(values) {
                *slot = value.to_ne_bytes();
            }
        }
        write(&mut self.bytes, camera.clip_rows().as_flattened());
        write(&mut self.bytes[self.lens..], &camera.clip_lens());
        if camera.has_custom_projection()
            && let Some(inverse) = camera.inverse_clip_rows()
        {
            write(&mut self.bytes[self.inverse..], inverse.as_flattened());
        }
    }
}

impl<'a> CameraParameters<'a> {
    pub(super) fn new(
        frame: &'a Frame<'_>,
        light: &'a surfaces::Illumination,
        output: ColorOutput<'_>,
        weight_scale: f32,
        ao: Option<OcclusionSettings>,
        textures: Option<&bindings::Augment>,
    ) -> Self {
        Self {
            view: &frame.view,
            node: frame.source.node,
            fog: &light.fog,
            scattering: &light.scattering,
            volumes: &frame.surroundings.fog_volumes,
            background: frame.surroundings.rgb,
            weight_scale,
            specular_aa: light.specular_aa,
            alpha: frame.surroundings.alpha as f32,
            skybox: frame.surroundings.sky.is_some(),
            noisy: output.fog.noisy(),
            ao,
            augment: frame.source.color_pass.and_then(|c| c.augment),
            diagnostic: frame.source.diagnostic,
            flags: textures.map_or([0; 4], |a| a.flags),
        }
    }
}
