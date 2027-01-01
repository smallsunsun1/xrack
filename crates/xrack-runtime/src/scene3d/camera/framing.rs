//! Fit, navigate, and reflect authored or preview cameras.

use super::*;

impl SceneCamera {
    #[doc(hidden)]
    pub fn reflection_sections(
        node: &Node,
        position: [f32; 3],
        layers: u64,
    ) -> SceneSectionSnapshot {
        let model = match node.properties.get("model") {
            Some(crate::PropertyRef::SceneObjects(model)) => Some(model.as_ref()),
            _ => None,
        };
        if !node.properties.contains_key("section-normal")
            && !node.properties.contains_key("section-planes")
            && !model.is_some_and(SceneModel::has_spatial_sections)
        {
            return SceneSectionSnapshot::default();
        }
        let Some(camera) = Self::reflection_face(position, 0, layers) else {
            return SceneSectionSnapshot::default();
        };
        let camera = camera.with_view_section(node, model);
        if camera.sections.is_empty() {
            return SceneSectionSnapshot::default();
        }
        SceneSectionSnapshot {
            planes: camera.sections,
            cap: camera.section_cap_color,
        }
    }

    #[doc(hidden)]
    pub fn with_section_snapshot(mut self, sections: SceneSectionSnapshot) -> Self {
        self.sections = sections.planes;
        self.section_cap_color = sections.cap;
        self
    }

    #[doc(hidden)]
    pub fn for_view(node: &Node, viewport: [f64; 2]) -> Option<Self> {
        Self::authored_for_view(node, viewport).map(|camera| camera.with_preview_fit(node))
    }

    pub(in crate::scene3d) fn authored_for_view(node: &Node, viewport: [f64; 2]) -> Option<Self> {
        Self::resolve_view(node, viewport).map(|(camera, _)| camera)
    }

    pub(in crate::scene3d) fn with_preview_fit(self, node: &Node) -> Self {
        match node.properties.get(PREVIEW_CAMERA_FIT) {
            Some(crate::PropertyRef::Bounds3D(bounds)) => {
                let Some(fitted) = self.fit_named_lens(*bounds, 1.18) else {
                    return self;
                };
                let orbit = match node.properties.get(PREVIEW_CAMERA_ORBIT) {
                    Some(crate::PropertyRef::Vector3D(orbit)) => *orbit,
                    _ => Vector3D::default(),
                };
                let pan = match node.properties.get(PREVIEW_CAMERA_PAN) {
                    Some(crate::PropertyRef::Point2D(pan)) => *pan,
                    _ => Point2D::default(),
                };
                fitted
                    .navigate_preview(bounds.center(), PreviewCameraNavigation { orbit, pan })
                    .unwrap_or(fitted)
            }
            _ => self,
        }
    }

    pub(super) fn navigate_preview(
        mut self,
        center: Point3D,
        navigation: PreviewCameraNavigation,
    ) -> Option<Self> {
        if navigation == PreviewCameraNavigation::default() {
            return Some(self);
        }
        let orbit = navigation.orbit;
        let scale = orbit.z.exp();
        let pivot = Vector3::new(center.x, center.y, center.z);
        let yaw = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), orbit.x);
        let pitch =
            UnitQuaternion::from_axis_angle(&Unit::new_normalize(self.right.cast()), orbit.y);
        let rotation = yaw * pitch;
        let eye = pivot + rotation * (self.eye.cast() - pivot) * scale;
        self.right = (rotation * self.right.cast()).cast();
        self.up = (rotation * self.up.cast()).cast();
        self.forward = (rotation * self.forward.cast()).cast();
        self = self.place_scaled_lens(eye, scale)?;
        if navigation.pan != Point2D::default() {
            let [right, down] = self.panel_pixel_axes(Vector3::from(center.narrow()?))?;
            self.eye -= right * navigation.pan.x.0 as f32 + down * navigation.pan.y.0 as f32;
        }
        self.eye
            .iter()
            .all(|value| value.is_finite())
            .then_some(self)
    }

    pub(super) fn resolve_view(
        node: &Node,
        viewport: [f64; 2],
    ) -> Option<(Self, Option<SelectedCamera<'_>>)> {
        let camera_id = node.text("camera").unwrap_or_default();
        let model = match node.properties.get("model") {
            Some(crate::PropertyRef::SceneObjects(model)) => Some(model.as_ref()),
            _ => None,
        };
        let (camera, selection) = if !camera_id.is_empty() || node.boolean("auto-camera", false) {
            let model = model?;
            let selected = if camera_id.is_empty() {
                model.automatic_camera()
            } else {
                model.named_camera(camera_id)
            }?;
            let camera = Self::from_node(&selected.entry.pose, viewport)?;
            let camera = match node.properties.get("camera-fit") {
                Some(crate::PropertyRef::Bounds3D(bounds)) if bounds.valid() => camera
                    .fit_named_lens(*bounds, node.number("camera-fit-margin").unwrap_or(1.12))
                    .unwrap_or(camera),
                _ => camera,
            };
            (camera, Some(selected))
        } else {
            (Self::orbit_view(node, viewport)?, None)
        };
        Some((
            camera
                .with_layer_mask(node.int("layer-mask"))
                .with_view_section(node, model),
            selection,
        ))
    }

    fn orbit_view(node: &Node, viewport: [f64; 2]) -> Option<Self> {
        let yaw = node.number("camera-yaw").unwrap_or(25.0);
        let pitch = node.number("camera-pitch").unwrap_or(24.0);
        let distance = node.number("camera-distance").unwrap_or(10.0);
        let margin = node.number("camera-fit-margin").unwrap_or(1.12);
        let fitted = match node.properties.get("camera-fit") {
            Some(crate::PropertyRef::Bounds3D(bounds)) if bounds.valid() => Some(*bounds),
            _ => None,
        };
        if let Some(height) = node.number("camera-orthographic-height") {
            let zoom = node.number("camera-orthographic-zoom").unwrap_or(1.0);
            if ![height, zoom]
                .into_iter()
                .all(|value| value.is_finite() && value > 0.0)
            {
                return None;
            }
            let mut camera = Self::new(yaw, pitch, distance, viewport)?;
            let pitch = pitch.clamp(-90.0, 90.0);
            let radial = if pitch.abs() == 90.0 {
                Vector3::y() * pitch.signum() as f32
            } else {
                Vector3::from(direction(yaw, pitch))
            };
            camera.forward = -radial;
            camera.right = Vector3::y().cross(&Vector3::from(direction(yaw, 0.0)));
            camera.up = camera.right.cross(&camera.forward);
            camera.eye = radial * distance.clamp(2.0, 60.0) as f32;
            return camera.with_orthographic_frame(fitted, height, zoom, margin, viewport);
        }
        fitted
            .and_then(|bounds| Self::fitted(bounds, yaw, pitch, margin, viewport))
            .or_else(|| Self::new(yaw, pitch, distance, viewport))
    }

    /// Frame a box with the active lens using a similarity of its view volume.
    pub(super) fn fit_named_lens(self, bounds: crate::Bounds3D, margin: f64) -> Option<Self> {
        if !bounds.valid() || !margin.is_finite() {
            return None;
        }
        let basis = Matrix3::from_columns(&[self.right, self.up, self.forward]).cast::<f64>();
        let local = Self {
            eye: Vector3::zeros(),
            right: Vector3::x(),
            up: Vector3::y(),
            forward: Vector3::z(),
            ..self
        };
        let [x, y, z, w] = local
            .clip_rows()
            .map(|row| Vector4::from(row.map(f64::from)));
        let inverse =
            Matrix4::from_rows(&[x.transpose(), y.transpose(), z.transpose(), w.transpose()])
                .try_inverse()?;
        // Interior points give a finite center ray even when the far clip is infinite.
        let sample = |depth| {
            let p = inverse * Vector4::new(0.0, 0.0, depth, 1.0);
            (p.w > 0.0).then(|| p.xyz() / p.w)
        };
        let (front, back) = (sample(0.05)?, sample(0.95)?);
        let middle =
            if !self.is_orthographic() && front.z > 0.0 && back.z > 0.0 && front.z != back.z {
                let depth = front.z.sqrt() * back.z.sqrt();
                let t = ((depth - front.z) / (back.z - front.z)).clamp(0.0, 1.0);
                front.lerp(&back, t)
            } else {
                (front + back) * 0.5
            };
        let center = bounds.center();
        let center = Vector3::new(center.x, center.y, center.z);
        let size = bounds.size();
        let half = Vector3::new(size.x, size.y, size.z) * (0.5 * margin.clamp(1.0, 10.0));
        let padding = center.amax().max(half.amax()).max(1e-6) * f64::from(16.0 * f32::EPSILON);
        let half = half.add_scalar(padding);
        // Each half-space contributes a minimum scale for all eight box corners.
        // The support distance is measured around the center ray sample.
        let mut scale = 0.0_f64;
        for plane in [w + x, w - x, w + y, w - y, z, w - z] {
            let distance = plane.xyz().dot(&middle) + plane.w;
            if !distance.is_finite() || distance <= 0.0 {
                return None;
            }
            let extent = (basis * plane.xyz()).abs().dot(&half);
            scale = scale.max(extent / distance);
        }
        self.place_scaled_lens(center - basis * middle * scale, scale)
    }

    fn place_scaled_lens(mut self, eye: Vector3<f64>, scale: f64) -> Option<Self> {
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let eye = eye.cast::<f32>();
        let scale_depth = |depth| (f64::from(depth) * scale) as f32;
        let [min, max] = self.depth_range.map(scale_depth);
        let near = scale_depth(self.settings.near);
        let far = scale_depth(self.settings.far);
        if !eye.iter().copied().all(f32::is_finite)
            || !min.is_finite()
            || !(0.0 < min && min < max)
            || (self.depth_range[1].is_finite() && !max.is_finite())
            || !(0.0 < near && near < far)
            || (self.settings.far.is_finite() && !far.is_finite())
        {
            return None;
        }
        self.eye = eye;
        self.depth_range = [min, max];
        self.settings.near = near;
        self.settings.far = far;
        let rescale = |value| (f64::from(value) / scale) as f32;
        if let Projection::Custom {
            rows,
            reverse_row,
            viewer,
            ..
        } = &mut self.settings.projection
        {
            for row in rows.iter_mut().chain(std::iter::once(reverse_row)) {
                for coefficient in &mut row[..3] {
                    *coefficient = rescale(*coefficient);
                }
                if !row.iter().all(|value| value.is_finite()) {
                    return None;
                }
            }
            if viewer[3] != 0.0 {
                for coordinate in &mut viewer[..3] {
                    *coordinate = (f64::from(*coordinate) * scale) as f32;
                }
                if !viewer.iter().all(|value| value.is_finite()) {
                    return None;
                }
            }
            self.lens[0] = rescale(self.lens[0]);
            self.lens[1] = rescale(self.lens[1]);
        } else if self.is_orthographic() {
            self.lens[0] = rescale(self.lens[0]);
            self.lens[1] = rescale(self.lens[1]);
        }
        if !self.lens[..2].iter().all(|v| v.is_finite() && *v > 0.0) {
            return None;
        }
        Some(self)
    }

    fn with_orthographic_frame(
        mut self,
        bounds: Option<crate::Bounds3D>,
        mut height: f64,
        zoom: f64,
        margin: f64,
        viewport: [f64; 2],
    ) -> Option<Self> {
        if let Some(bounds) = bounds {
            let center = bounds.center();
            let center = Vector3::new(center.x, center.y, center.z);
            let size = bounds.size();
            let size = Vector3::new(size.x, size.y, size.z);
            let extent = |axis: Vector3<f32>| axis.cast::<f64>().abs().dot(&size);
            let width = extent(self.right) * viewport[1] / viewport[0];
            let margin = if margin.is_finite() {
                margin.clamp(1.0, 10.0)
            } else {
                1.12
            };
            height = height.max(extent(self.up).max(width)) * margin;

            let depth = extent(self.forward);
            let padding = (depth * 0.05)
                .max(center.amax() * f64::from(32.0 * f32::EPSILON))
                .max(1.0e-4);
            let eye = center - self.forward.cast::<f64>() * (depth * 0.5 + padding);
            self.eye = eye.cast::<f32>();
            self.settings.near = (padding * 0.5) as f32;
            self.settings.far = (depth + padding * 2.0) as f32;
        }
        let focal = (2.0 * zoom / height) as f32;
        if !self.eye.iter().copied().all(f32::is_finite)
            || !self.settings.far.is_finite()
            || !(0.0 < self.settings.near && self.settings.near < self.settings.far)
            || !focal.is_finite()
            || focal <= 0.0
        {
            return None;
        }
        self.settings.projection = Projection::Orthographic(focal);
        (self.lens, self.content) = camera_frame(self.settings, viewport)?;
        self.depth_range = [self.settings.near, self.settings.far];
        Some(self)
    }

    /// A cube face follows the GPU's cubemap orientation. It reverses raster winding.
    #[doc(hidden)]
    pub fn reflection_face(origin: [f32; 3], face: usize, layers: u64) -> Option<Self> {
        let axes = [
            [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
            [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
            [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        ];
        let [forward, right, up] = axes.get(face)?.map(Vector3::from);
        Some(Self {
            eye: Vector3::from(origin),
            forward,
            right,
            up,
            lens: [1.0, 1.0, 0.0, 0.0],
            content: [0.0, 0.0, 1.0, 1.0],
            // Keep original meshes across cube faces while selecting branches by probe distance.
            lod_bias: 0.0,
            subtree_lod_bias: 1.0,
            layers,
            clip_offset: [0.0; 2],
            clip_viewport: None,
            sections: crate::scene3d::SectionPlanes::default(),
            section_cap_color: None,
            reflected_view: false,
            depth_range: [0.05, FAR],
            settings: SceneCameraSettings {
                projection: Projection::Perspective(1.0),
                aspect: None,
                near: 0.05,
                far: FAR,
                depth_tilt: [0.0; 2],
                reverse_depth: false,
                frustum_culling: None,
            },
        })
    }

    /// The orbit camera also used when a view has an empty `camera` binding.
    pub fn new(yaw: f64, pitch: f64, distance: f64, viewport: [f64; 2]) -> Option<Self> {
        if ![yaw, pitch, distance].into_iter().all(f64::is_finite) {
            return None;
        }
        let radial = Vector3::from(direction(yaw, pitch.clamp(-80.0, 80.0)));
        let forward = -radial;
        let right = forward.cross(&Vector3::y()).normalize();
        let up = right.cross(&forward);
        let settings = SceneCameraSettings {
            projection: Projection::Perspective(ORBIT_FOCAL),
            aspect: None,
            near: NEAR,
            far: FAR,
            depth_tilt: [0.0; 2],
            reverse_depth: false,
            frustum_culling: None,
        };
        Some(Self {
            eye: radial * distance.clamp(2.0, 60.0) as f32,
            forward,
            right,
            up,
            lens: camera_frame(settings, viewport)?.0,
            content: [0.0, 0.0, viewport[0], viewport[1]],
            lod_bias: 1.0,
            subtree_lod_bias: 1.0,
            layers: crate::scene3d::MAIN_LAYER,
            settings,
            depth_range: [NEAR, FAR],
            clip_offset: [0.0; 2],
            clip_viewport: None,
            sections: crate::scene3d::SectionPlanes::default(),
            section_cap_color: None,
            reflected_view: false,
        })
    }

    /// Frame an axis-aligned box using the view's 45-degree orbit lens.
    pub fn fitted(
        bounds: crate::Bounds3D,
        yaw: f64,
        pitch: f64,
        margin: f64,
        viewport: [f64; 2],
    ) -> Option<Self> {
        if !bounds.valid() || !margin.is_finite() {
            return None;
        }
        let mut camera = Self::new(yaw, pitch, 10.0, viewport)?;
        let margin = margin.clamp(1.0, 10.0);
        let center = bounds.center();
        let target = Vector3::new(center.x, center.y, center.z);
        let size = bounds.size();
        let half = Vector3::new(size.x, size.y, size.z) * 0.5;
        let forward = camera.forward.cast::<f64>();
        let right = camera.right.cast::<f64>();
        let up = camera.up.cast::<f64>();
        let [focal_x, focal_y, _, _] = camera.lens;
        let mut required: f64 = 0.0;
        let mut depth_extent: f64 = 0.0;
        for corner in 0..8 {
            let offset = Vector3::from(std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    -half[axis]
                } else {
                    half[axis]
                }
            }));
            let depth = forward.dot(&offset);
            let horizontal = right.dot(&offset).abs() * f64::from(focal_x);
            let vertical = up.dot(&offset).abs() * f64::from(focal_y);
            required = required.max(margin * horizontal.max(vertical) - depth);
            depth_extent = depth_extent.max(depth.abs());
        }
        let world_scale = target.amax().max(half.amax());
        let gap = (half.amax() * 0.02)
            .max(world_scale * f64::from(32.0 * f32::EPSILON))
            .max(1.0e-6);
        let distance = required.max(depth_extent) + gap;
        let near = ((distance - depth_extent) * 0.6) as f32;
        let far = ((distance + depth_extent) * 1.15) as f32;
        let eye = (target - forward * distance).cast::<f32>();
        if !eye.iter().copied().all(f32::is_finite)
            || !far.is_finite()
            || !(0.0 < near && near < far)
        {
            return None;
        }
        camera.eye = eye;
        camera.settings.near = near;
        camera.settings.far = far;
        camera.depth_range = [near, far];
        Some(camera)
    }

    pub(crate) fn from_node(node: &CameraNode, viewport: [f64; 2]) -> Option<Self> {
        let (lens, content) = camera_frame(node.settings, viewport)?;
        let depth_range = depth_range(node.settings, lens)?;
        Some(Self {
            eye: node.eye,
            right: node.rotation * Vector3::x(),
            up: node.rotation * Vector3::y(),
            forward: node.rotation * -Vector3::z(),
            lens,
            content,
            lod_bias: node.lod_bias,
            subtree_lod_bias: node.lod_bias,
            layers: node.layers,
            settings: node.settings,
            depth_range,
            clip_offset: [0.0; 2],
            clip_viewport: None,
            sections: crate::scene3d::SectionPlanes::default(),
            section_cap_color: None,
            reflected_view: false,
        })
    }

    /// Select the camera's matching objects using a viewport-specific mask.
    pub fn with_layer_mask(mut self, layers: Option<i64>) -> Self {
        if let Some(layers) = layers {
            self.layers = layers as u64;
        }
        self
    }

    pub const fn layer_mask(&self) -> u64 {
        self.layers
    }

    /// Reflect the current frustum across a posed XY plane and retain the
    /// viewer's side of that plane as the reflection's visible half-space.
    pub(crate) fn reflected(
        mut self,
        (origin, normal, bias): (Vector3<f32>, Vector3<f32>, f32),
    ) -> Option<Self> {
        let distance = normal.dot(&(self.eye - origin));
        if !distance.is_finite() || distance.abs() <= 1e-6 {
            return None;
        }
        let reflect = |direction: Vector3<f32>| direction - 2.0 * normal.dot(&direction) * normal;
        self.eye -= 2.0 * distance * normal;
        self.right = reflect(self.right);
        self.up = reflect(self.up);
        self.forward = reflect(self.forward);
        self.reflected_view = !self.reflected_view;
        let facing = if distance > 0.0 { normal } else { -normal };
        self.sections = self.sections.with_projection_clip([
            facing.x,
            facing.y,
            facing.z,
            -facing.dot(&origin) - bias,
        ]);
        Some(self)
    }

    #[doc(hidden)]
    pub fn with_section(mut self, equation: [f32; 4]) -> Self {
        self.sections = crate::scene3d::SectionPlanes::default();
        self.sections.push(equation);
        self
    }

    pub(in crate::scene3d) fn with_view_section(
        mut self,
        node: &Node,
        model: Option<&SceneModel>,
    ) -> Self {
        self.sections = crate::scene3d::SectionPlanes::default();
        if let Some(crate::PropertyRef::Vector3D(normal)) = node.properties.get("section-normal") {
            let point = match node.properties.get("section-point") {
                Some(crate::PropertyRef::Point3D(point)) => *point,
                _ => Point3D::default(),
            };
            self.sections
                .push(crate::scene3d::section::equation(point, *normal));
        }
        if let Some(crate::PropertyRef::SceneSectionPlanes(planes)) =
            node.properties.get("section-planes")
        {
            for (index, &row) in planes.active().iter().enumerate() {
                self.sections
                    .push_with_source(row, planes.cap_color(index), planes.source(index));
            }
        }
        if let Some(model) = model.filter(|model| model.has_spatial_sections())
            && self.sections.active().len() < crate::scene3d::MAX_SECTION_PLANES
        {
            let selection = model.has_subtree_lods().then(|| model.base_geometry(&self));
            self.sections
                .extend_spatial(model, self.layers, selection.as_deref());
        }
        self.section_cap_color = node
            .color("section-cap-color")
            .filter(|color| color.0 as u8 != 0)
            .map(|color| crate::Color(color.0 | 0xff));
        self
    }

    pub(in crate::scene3d) fn section_cap_color(&self) -> Option<crate::Color> {
        self.section_cap_color
    }

    #[doc(hidden)]
    pub fn sections(&self) -> &crate::scene3d::SectionPlanes {
        &self.sections
    }

    pub(crate) fn section_interval(&self, ray: Ray3D, interval: [f32; 2]) -> Option<[f32; 2]> {
        self.sections.ray_interval(ray, interval, 0)
    }
}

fn camera_frame(
    settings: SceneCameraSettings,
    [width, height]: [f64; 2],
) -> Option<([f32; 4], [f64; 4])> {
    if ![width, height]
        .into_iter()
        .all(|size| size.is_finite() && size > 0.0)
    {
        return None;
    }
    let aspect = settings.aspect.unwrap_or(width / height);
    let (frame_width, frame_height) = match settings.aspect {
        Some(_) => (width.min(height * aspect), height.min(width / aspect)),
        None => (width, height),
    };
    let lens = match settings.projection {
        Projection::FixedLens { lens, .. } => lens,
        Projection::Custom { rows, .. } => [
            rows[0][0].hypot(rows[0][1]),
            rows[1][0].hypot(rows[1][1]),
            0.0,
            0.0,
        ],
        Projection::Perspective(sy) | Projection::Orthographic(sy) => {
            let sx = if settings.aspect.is_some() {
                (f64::from(sy) / aspect) as f32
            } else {
                sy * (height / width) as f32
            };
            [sx, sy, 0.0, 0.0]
        }
        Projection::HorizontalPerspective(sx) => [sx, (f64::from(sx) * aspect) as f32, 0.0, 0.0],
        Projection::OrthographicWindow {
            horizontal: [left, right],
            vertical: [sy, dy],
        } => {
            // Match the resolved vertical span when the author leaves an edge open.
            let half_width = (width / height) / f64::from(sy);
            let [sx, dx] = lens_axis(
                left.unwrap_or(-half_width),
                right.unwrap_or(half_width),
                1.0,
                1.0,
            )?;
            [sx, sy, dx, dy]
        }
    };
    (frame_width > 0.0
        && frame_height > 0.0
        && lens[..2]
            .iter()
            .all(|scale| scale.is_finite() && *scale > 0.0))
    .then_some((
        lens,
        [
            (width - frame_width) * 0.5,
            (height - frame_height) * 0.5,
            frame_width,
            frame_height,
        ],
    ))
}
