use super::{Bounds3D, Color, MeshNode3D, Point2D, Point3D, Vector3D};
use pyo3::prelude::*;
use xrack_runtime as rt;

owned_value!(InstanceTable3D, rt::InstanceTable3D);

#[pymethods]
impl InstanceTable3D {
    #[new]
    fn new() -> Self {
        Self(rt::InstanceTable3D::default())
    }

    #[getter]
    fn loaded(&self) -> bool {
        self.0.is_loaded()
    }

    #[getter]
    fn count(&self) -> usize {
        self.0.len()
    }

    fn __len__(&self) -> usize {
        self.0.len()
    }

    fn instance(&self, index: i64) -> Instance3D {
        Instance3D(self.0.instance(index))
    }
}

owned_value!(Instance3D, rt::Instance3D);

#[pymethods]
impl Instance3D {
    #[new]
    fn new() -> Self {
        Self(rt::Instance3D::default())
    }
    #[getter]
    fn valid(&self) -> bool {
        self.0.valid
    }
    #[getter]
    fn object_id(&self) -> String {
        self.0.object_id.clone()
    }
    #[getter]
    fn row_index(&self) -> i64 {
        self.0.row_index
    }
    #[getter]
    fn mesh_node_index(&self) -> i64 {
        self.0.mesh_node_index
    }
    #[getter]
    fn instance_index(&self) -> i64 {
        self.0.instance_index
    }
    #[getter]
    fn color(&self) -> Color {
        self.0.color.into()
    }
    #[getter]
    fn origin(&self) -> Point3D {
        self.0.origin.into()
    }
    #[getter]
    fn axis_x(&self) -> Vector3D {
        self.0.axis_x.into()
    }
    #[getter]
    fn axis_y(&self) -> Vector3D {
        self.0.axis_y.into()
    }
    #[getter]
    fn axis_z(&self) -> Vector3D {
        self.0.axis_z.into()
    }
    #[getter]
    fn data_x(&self) -> f64 {
        self.0.data_x
    }
    #[getter]
    fn data_y(&self) -> f64 {
        self.0.data_y
    }
    #[getter]
    fn data_z(&self) -> f64 {
        self.0.data_z
    }
    #[getter]
    fn data_w(&self) -> f64 {
        self.0.data_w
    }
}

owned_value!(Hit3D, rt::Hit3D);

#[pymethods]
impl Hit3D {
    #[new]
    #[pyo3(signature = (object_id, distance, position, normal, local_position, local_normal, uv, *, row_index = -1, mesh_node_index = -1, instance_index = -1))]
    fn new(
        object_id: String,
        distance: f64,
        position: Point3D,
        normal: Vector3D,
        local_position: Point3D,
        local_normal: Vector3D,
        uv: (f64, f64),
        row_index: i64,
        mesh_node_index: i64,
        instance_index: i64,
    ) -> Self {
        Self(rt::Hit3D::from_data(rt::scene3d::Hit3DData {
            valid: true,
            entering: false,
            object_id,
            row_index,
            mesh_node_index,
            instance_index,
            section_plane_index: -1,
            distance,
            position: position.0,
            normal: normal.0,
            local_position: local_position.0,
            local_normal: local_normal.0,
            item: None,
            u: uv.0,
            v: uv.1,
        }))
    }

    #[staticmethod]
    fn miss() -> Self {
        Self(rt::Hit3D::default())
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid
    }
    #[getter]
    fn entering(&self) -> bool {
        self.0.entering
    }
    #[getter]
    fn object_id(&self) -> String {
        self.0.object_id.clone()
    }
    #[getter]
    fn row_index(&self) -> i64 {
        self.0.row_index
    }
    #[getter]
    fn mesh_node_index(&self) -> i64 {
        self.0.mesh_node_index
    }
    #[getter]
    fn instance_index(&self) -> i64 {
        self.0.instance_index
    }
    #[getter]
    fn section_plane_index(&self) -> i64 {
        self.0.section_plane_index
    }
    #[getter]
    fn distance(&self) -> f64 {
        self.0.distance
    }
    #[getter]
    fn position(&self) -> Point3D {
        self.0.position.into()
    }
    #[getter]
    fn normal(&self) -> Vector3D {
        self.0.normal.into()
    }
    #[getter]
    fn local_position(&self) -> Point3D {
        self.0.local_position.into()
    }
    #[getter]
    fn local_normal(&self) -> Vector3D {
        self.0.local_normal.into()
    }
    #[getter]
    fn item_source(&self) -> String {
        self.0.item_source().to_owned()
    }
    #[getter]
    fn hit_kind(&self) -> String {
        self.0.hit_kind().to_owned()
    }
    #[getter]
    fn item_position(&self) -> Point2D {
        self.0.item_position().into()
    }
    #[getter]
    fn item_input(&self) -> bool {
        self.0.item_input()
    }
    #[getter]
    fn item_child_id(&self) -> String {
        self.0.item_child_id().to_owned()
    }
    #[getter]
    fn item_child_kind(&self) -> String {
        self.0.item_child_kind().to_owned()
    }
    #[getter]
    fn item_child_position(&self) -> Point2D {
        self.0.item_child_position().into()
    }
    #[getter]
    fn u(&self) -> f64 {
        self.0.u
    }
    #[getter]
    fn v(&self) -> f64 {
        self.0.v
    }
}

owned_value!(SceneModel3D, std::sync::Arc<rt::scene3d::SceneModel>);

#[pymethods]
impl SceneModel3D {
    fn node(&self, object: &str, selector: &str) -> MeshNode3D {
        self.0.scene_node(object, selector).into()
    }

    fn node_at(&self, object: &str, source_index: i64) -> MeshNode3D {
        self.0.scene_node_at(object, source_index).into()
    }

    #[pyo3(signature = (layer_mask = None))]
    fn bounds(&self, layer_mask: Option<i64>) -> Bounds3D {
        self.0.bounds(layer_mask).into()
    }

    #[pyo3(signature = (target, layer_mask = None))]
    fn subtree_bounds(&self, target: &str, layer_mask: Option<i64>) -> Bounds3D {
        self.0.subtree_bounds(target, layer_mask).into()
    }

    #[new]
    fn new() -> Self {
        Self(Default::default())
    }

    fn __len__(&self) -> usize {
        self.0.len()
    }

    fn instance(&self, row_index: i64, mesh_node_index: i64, instance_index: i64) -> Instance3D {
        self.0
            .instance([row_index, mesh_node_index, instance_index])
            .into()
    }

    fn instance_camera(
        &self,
        camera: &str,
        viewport: Point2D,
        row_index: i64,
        mesh_node_index: i64,
        instance_index: i64,
    ) -> Instance3D {
        self.0
            .instance_camera(
                camera,
                viewport.into(),
                [row_index, mesh_node_index, instance_index],
            )
            .into()
    }

    fn instance_orbit(
        &self,
        yaw: f64,
        pitch: f64,
        distance: f64,
        viewport: Point2D,
        row_index: i64,
        mesh_node_index: i64,
        instance_index: i64,
    ) -> Instance3D {
        self.0
            .instance_orbit(
                [yaw, pitch, distance],
                viewport.into(),
                [row_index, mesh_node_index, instance_index],
            )
            .into()
    }

    fn map_position(&self, from_node: &str, to_node: &str, point: Point3D) -> Option<Point3D> {
        self.0
            .map_position(from_node, to_node, point.into())
            .map(Into::into)
    }
}

owned_value!(ViewRay3D, rt::ViewRay3D);

#[pymethods]
impl ViewRay3D {
    #[new]
    fn new() -> Self {
        Self(rt::ViewRay3D::default())
    }

    #[getter]
    fn origin(&self) -> Point3D {
        self.0.origin.into()
    }

    #[getter]
    fn direction(&self) -> Vector3D {
        self.0.direction.into()
    }

    #[getter]
    fn near_distance(&self) -> f64 {
        self.0.near_distance
    }

    #[getter]
    fn far_distance(&self) -> f64 {
        self.0.far_distance
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid
    }

    fn plane_hit(&self, plane_point: Point3D, normal: Vector3D) -> Hit3D {
        self.0.plane_hit(plane_point.into(), normal.into()).into()
    }
}

struct_value!(ProjectedPoint3D {
    point: Point2D,
    depth: f64,
    valid: bool,
    inside: bool
});
owned_value!(SurfaceAnchor3D, rt::SurfaceAnchor3D);
#[pymethods]
impl SurfaceAnchor3D {
    #[new]
    fn new() -> Self {
        Self(rt::SurfaceAnchor3D::default())
    }

    #[getter]
    fn position(&self) -> Point3D {
        self.0.position.into()
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid
    }
}

owned_value!(RenderStats3D, rt::RenderStats3D);
#[pymethods]
impl RenderStats3D {
    #[new]
    fn new() -> Self {
        Self(rt::RenderStats3D::default())
    }
    #[getter]
    fn valid(&self) -> bool {
        self.0.valid
    }
    #[getter]
    fn revision(&self) -> i64 {
        self.0.revision
    }
    #[getter]
    fn frame(&self) -> i64 {
        self.0.frame
    }
    #[getter]
    fn work(&self) -> String {
        self.0.work.clone()
    }
    #[getter]
    fn output_width(&self) -> i64 {
        self.0.output_width
    }
    #[getter]
    fn output_height(&self) -> i64 {
        self.0.output_height
    }
    #[getter]
    fn raster_width(&self) -> i64 {
        self.0.raster_width
    }
    #[getter]
    fn raster_height(&self) -> i64 {
        self.0.raster_height
    }
    #[getter]
    fn samples(&self) -> i64 {
        self.0.samples
    }
    #[getter]
    fn cpu_micros(&self) -> i64 {
        self.0.cpu_micros
    }
    #[getter]
    fn commands_complete(&self) -> bool {
        self.0.commands_complete
    }
    #[getter]
    fn render_passes(&self) -> i64 {
        self.0.render_passes
    }
    #[getter]
    fn compute_passes(&self) -> i64 {
        self.0.compute_passes
    }
    #[getter]
    fn compute_dispatches(&self) -> i64 {
        self.0.compute_dispatches
    }
    #[getter]
    fn draw_calls(&self) -> i64 {
        self.0.draw_calls
    }
    #[getter]
    fn draw_vertex_references(&self) -> i64 {
        self.0.draw_vertex_references
    }
    #[getter]
    fn mesh_draws(&self) -> i64 {
        self.0.mesh_draws
    }
    #[getter]
    fn mesh_vertices(&self) -> i64 {
        self.0.mesh_vertices
    }
    #[getter]
    fn sprite_draws(&self) -> i64 {
        self.0.sprite_draws
    }
    #[getter]
    fn sprites(&self) -> i64 {
        self.0.sprites
    }
    #[getter]
    fn particle_budget(&self) -> i64 {
        self.0.particle_budget
    }
    #[getter]
    fn particle_candidates(&self) -> i64 {
        self.0.particle_candidates
    }
    #[getter]
    fn particle_submitted(&self) -> i64 {
        self.0.particle_submitted
    }
    #[getter]
    fn particle_prepare_micros(&self) -> i64 {
        self.0.particle_prepare_micros
    }
    #[getter]
    fn shadow_passes(&self) -> i64 {
        self.0.shadow_passes
    }
    #[getter]
    fn reflection_faces(&self) -> i64 {
        self.0.reflection_faces
    }
    #[getter]
    fn capture_passes(&self) -> i64 {
        self.0.capture_passes
    }
    #[getter]
    fn depth_prepass_draws(&self) -> i64 {
        self.0.depth_prepass_draws
    }
    #[getter]
    fn mesh_upload_bytes(&self) -> i64 {
        self.0.mesh_upload_bytes
    }
    #[getter]
    fn frame_timing_valid(&self) -> bool {
        self.0.frame_timing_valid
    }
    #[getter]
    fn frame_interval_micros(&self) -> i64 {
        self.0.frame_interval_micros
    }
    #[getter]
    fn max_frame_interval_micros(&self) -> i64 {
        self.0.max_frame_interval_micros
    }
    #[getter]
    fn frames_per_second(&self) -> i64 {
        self.0.frames_per_second
    }
    #[getter]
    fn frame_timing_truncated(&self) -> bool {
        self.0.frame_timing_truncated
    }
    #[getter]
    fn presentation_frame(&self) -> i64 {
        self.0.presentation_frame
    }
    #[getter]
    fn presentation_timing_valid(&self) -> bool {
        self.0.presentation_timing_valid
    }
    #[getter]
    fn presentation_interval_micros(&self) -> i64 {
        self.0.presentation_interval_micros
    }
    #[getter]
    fn max_presentation_interval_micros(&self) -> i64 {
        self.0.max_presentation_interval_micros
    }
    #[getter]
    fn presentations_per_second(&self) -> i64 {
        self.0.presentations_per_second
    }
    #[getter]
    fn presentation_timing_truncated(&self) -> bool {
        self.0.presentation_timing_truncated
    }
    #[getter]
    fn resource_frame(&self) -> i64 {
        self.0.resource_frame
    }
    #[getter]
    fn graphics_backend(&self) -> String {
        self.0.graphics_backend.clone()
    }
    #[getter]
    fn cached_mesh_buffers(&self) -> i64 {
        self.0.cached_mesh_buffers
    }
    #[getter]
    fn cached_mesh_bytes(&self) -> i64 {
        self.0.cached_mesh_bytes
    }
    #[getter]
    fn cached_textures(&self) -> i64 {
        self.0.cached_textures
    }
    #[getter]
    fn cached_texture_bytes(&self) -> i64 {
        self.0.cached_texture_bytes
    }
    #[getter]
    fn packed_texture_bytes(&self) -> i64 {
        self.0.packed_texture_bytes
    }
    #[getter]
    fn viewport_cache_bytes(&self) -> i64 {
        self.0.viewport_cache_bytes
    }
    #[getter]
    fn scene_draw_pipelines(&self) -> i64 {
        self.0.scene_draw_pipelines
    }
    #[getter]
    fn effect_pipelines(&self) -> i64 {
        self.0.effect_pipelines
    }
    #[getter]
    fn sky_compute_pipelines(&self) -> i64 {
        self.0.sky_compute_pipelines
    }
    #[getter]
    fn allocator_available(&self) -> bool {
        self.0.allocator_available
    }
    #[getter]
    fn device_allocations(&self) -> i64 {
        self.0.device_allocations
    }
    #[getter]
    fn device_allocated_bytes(&self) -> i64 {
        self.0.device_allocated_bytes
    }
    #[getter]
    fn device_reserved_bytes(&self) -> i64 {
        self.0.device_reserved_bytes
    }
    #[getter]
    fn gpu_supported(&self) -> bool {
        self.0.gpu_supported
    }
    #[getter]
    fn gpu_valid(&self) -> bool {
        self.0.gpu_valid
    }
    #[getter]
    fn gpu_nanos(&self) -> i64 {
        self.0.gpu_nanos
    }
    #[getter]
    fn gpu_passes(&self) -> i64 {
        self.0.gpu_passes
    }
    #[getter]
    fn gpu_truncated(&self) -> bool {
        self.0.gpu_truncated
    }
}
