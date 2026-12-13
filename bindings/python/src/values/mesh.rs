use super::{Bounds3D, Color, Point3D, Record, Transform2D, Vector3D};
use pyo3::prelude::*;
use pyo3::{exceptions::PyValueError, types::PyBytes};
use std::path::PathBuf;
use xrack_runtime as rt;

owned_value!(MeshNode3D, std::sync::Arc<rt::MeshNode3D>);

impl From<rt::MeshNode3D> for MeshNode3D {
    fn from(value: rt::MeshNode3D) -> Self {
        Self(value.into())
    }
}

#[pymethods]
impl MeshNode3D {
    #[new]
    fn new() -> Self {
        Self(Default::default())
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid()
    }

    #[getter]
    fn source_index(&self) -> i64 {
        self.0.source_index
    }

    #[getter]
    fn parent_index(&self) -> i64 {
        self.0.parent_index
    }

    #[getter]
    fn name(&self) -> String {
        self.0.name.clone()
    }

    #[getter]
    fn path(&self) -> String {
        self.0.path.clone()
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
    fn has_mesh(&self) -> bool {
        self.0.has_mesh
    }

    #[getter]
    fn has_camera(&self) -> bool {
        self.0.has_camera
    }

    #[getter]
    fn has_light(&self) -> bool {
        self.0.has_light
    }
}

impl Record {
    fn material_style(&self) -> PyResult<Option<rt::scene3d::SceneMaterial>> {
        let unresolved = std::cell::Cell::new(false);
        let record_key = |key: &str| {
            if !key.is_empty() {
                unresolved.set(true);
            }
        };
        let style = rt::scene3d::SceneMaterial::from_record(
            &self.0,
            &|key| {
                record_key(key);
                None
            },
            &|key| {
                record_key(key);
                None
            },
            &|key| {
                record_key(key);
                None
            },
        );
        if unresolved.get() {
            return Err(PyValueError::new_err(
                "named material resources require a compiled .xr component; pass texturedata2d for in-memory image data",
            ));
        }
        Ok(style)
    }
}

owned_value!(MeshMaterial3D, rt::MeshMaterial3D);

#[pymethods]
impl MeshMaterial3D {
    #[staticmethod]
    fn from_record(properties: &Record) -> PyResult<Self> {
        Ok(rt::MeshMaterial3D::from_style(properties.material_style()?).into())
    }

    fn with_record(&self, overrides: &Record) -> PyResult<Self> {
        Ok(self.0.with_style(overrides.material_style()?).into())
    }

    fn map_names(&self) -> Vec<String> {
        self.0.map_names().into_snapshot()
    }

    fn map(&self, role: &str) -> TextureData2D {
        self.0.map(role).into()
    }

    fn with_map(&self, role: &str, texture: &TextureData2D) -> Self {
        self.0.with_map(role, &texture.0).into()
    }

    fn without_map(&self, role: &str) -> Self {
        self.0.without_map(role).into()
    }

    #[new]
    fn new() -> Self {
        Self(rt::MeshMaterial3D::default())
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid
    }

    #[getter]
    fn source_index(&self) -> i64 {
        self.0.source_index
    }

    #[getter]
    fn slot(&self) -> String {
        self.0.slot.clone()
    }

    #[getter]
    fn name(&self) -> String {
        self.0.name.clone()
    }

    #[getter]
    fn workflow(&self) -> String {
        self.0.workflow.clone()
    }

    #[getter]
    fn base_color(&self) -> Color {
        self.0.base_color.into()
    }

    #[getter]
    fn base_color_map(&self) -> TextureData2D {
        self.0.base_color_map.clone().into()
    }

    #[getter]
    fn opacity(&self) -> f64 {
        self.0.opacity
    }

    #[getter]
    fn alpha_mode(&self) -> String {
        self.0.alpha_mode.clone()
    }

    #[getter]
    fn alpha_cutoff(&self) -> f64 {
        self.0.alpha_cutoff
    }

    #[getter]
    fn metalness(&self) -> f64 {
        self.0.metalness
    }

    #[getter]
    fn roughness(&self) -> f64 {
        self.0.roughness
    }

    #[getter]
    fn glossiness(&self) -> f64 {
        self.0.glossiness
    }

    #[getter]
    fn emissive_factor(&self) -> Vector3D {
        self.0.emissive_factor.into()
    }

    #[getter]
    fn double_sided(&self) -> bool {
        self.0.double_sided
    }

    #[getter]
    fn normal_strength(&self) -> f64 {
        self.0.normal_strength()
    }

    #[getter]
    fn clearcoat_normal_strength(&self) -> f64 {
        self.0.clearcoat_normal_strength()
    }

    #[getter]
    fn occlusion_amount(&self) -> f64 {
        self.0.occlusion_amount()
    }

    #[getter]
    fn specular_amount(&self) -> f64 {
        self.0.specular_amount()
    }

    #[getter]
    fn specular_tint(&self) -> f64 {
        self.0.specular_tint()
    }

    #[getter]
    fn specular_color(&self) -> Color {
        self.0.specular_color().into()
    }

    #[getter]
    fn clearcoat(&self) -> f64 {
        self.0.clearcoat()
    }

    #[getter]
    fn clearcoat_roughness(&self) -> f64 {
        self.0.clearcoat_roughness()
    }

    #[getter]
    fn transmission(&self) -> f64 {
        self.0.transmission()
    }

    #[getter]
    fn index_of_refraction(&self) -> f64 {
        self.0.index_of_refraction()
    }

    #[getter]
    fn thickness(&self) -> f64 {
        self.0.thickness()
    }

    #[getter]
    fn attenuation_distance(&self) -> f64 {
        self.0.attenuation_distance()
    }

    #[getter]
    fn attenuation_color(&self) -> Color {
        self.0.attenuation_color().into()
    }

    #[getter]
    fn dispersion(&self) -> f64 {
        self.0.dispersion()
    }

    #[getter]
    fn anisotropy_strength(&self) -> f64 {
        self.0.anisotropy_strength()
    }

    #[getter]
    fn anisotropy_rotation(&self) -> f64 {
        self.0.anisotropy_rotation()
    }

    #[getter]
    fn sheen_color(&self) -> Color {
        self.0.sheen_color().into()
    }

    #[getter]
    fn sheen_roughness(&self) -> f64 {
        self.0.sheen_roughness()
    }

    #[getter]
    fn diffuse_transmission(&self) -> f64 {
        self.0.diffuse_transmission()
    }

    #[getter]
    fn diffuse_transmission_color(&self) -> Color {
        self.0.diffuse_transmission_color().into()
    }

    #[getter]
    fn iridescence_factor(&self) -> f64 {
        self.0.iridescence_factor()
    }

    #[getter]
    fn iridescence_index_of_refraction(&self) -> f64 {
        self.0.iridescence_index_of_refraction()
    }

    #[getter]
    fn iridescence_thickness_minimum(&self) -> f64 {
        self.0.iridescence_thickness_minimum()
    }

    #[getter]
    fn iridescence_thickness_maximum(&self) -> f64 {
        self.0.iridescence_thickness_maximum()
    }
}

owned_value!(MeshAsset3D, rt::MeshAsset3D);

#[pymethods]
impl MeshAsset3D {
    fn texture_selectors(&self) -> Vec<String> {
        self.0.texture_selectors().into_snapshot()
    }

    fn texture(&self, selector: &str) -> TextureData2D {
        TextureData2D(self.0.texture(selector))
    }

    #[pyo3(signature = (variant = ""))]
    fn material_slots(&self, variant: &str) -> Vec<String> {
        self.0.material_slot_selectors(variant).into_snapshot()
    }

    #[pyo3(signature = (slot, variant = ""))]
    fn material(&self, slot: &str, variant: &str) -> MeshMaterial3D {
        self.0.material(slot, variant).into()
    }

    fn material_variants(&self) -> Vec<String> {
        self.0.material_variant_selectors().into_snapshot()
    }

    fn animation_clips(&self) -> Vec<String> {
        self.0.animation_clip_selectors().into_snapshot()
    }

    fn animation_duration(&self, selector: &str) -> f64 {
        self.0.animation_duration(selector)
    }

    fn node(&self, selector: &str) -> MeshNode3D {
        self.0.node(selector).into()
    }

    fn node_at(&self, source_index: i64) -> MeshNode3D {
        self.0.node_at(source_index).into()
    }

    #[pyo3(signature = (kind = "all"))]
    fn nodes(&self, kind: &str) -> Vec<MeshNode3D> {
        self.0
            .mesh_nodes(kind)
            .into_iter()
            .map(MeshNode3D::from)
            .collect()
    }

    #[new]
    fn new() -> Self {
        Self(rt::MeshAsset3D::default())
    }

    #[getter]
    fn loaded(&self) -> bool {
        self.0.is_loaded()
    }

    #[getter]
    fn bounds(&self) -> Bounds3D {
        self.0.bounds().into()
    }
}

owned_value!(TextureData2D, rt::TextureData2D);

#[pymethods]
impl TextureData2D {
    #[new]
    fn new() -> Self {
        Self(Default::default())
    }

    #[staticmethod]
    fn rgba8(width: i64, height: i64, pixels: &Bound<'_, PyBytes>) -> Self {
        rt::TextureData2D::from_rgba8(width, height, pixels.as_bytes().to_vec()).into()
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.is_valid()
    }

    #[getter]
    fn width(&self) -> i64 {
        self.0.width()
    }

    #[getter]
    fn height(&self) -> i64 {
        self.0.height()
    }

    #[getter]
    fn wrap_u(&self) -> String {
        self.0.wrap_u()
    }

    #[getter]
    fn wrap_v(&self) -> String {
        self.0.wrap_v()
    }

    #[getter]
    fn min_filter(&self) -> String {
        self.0.min_filter()
    }

    #[getter]
    fn mag_filter(&self) -> String {
        self.0.mag_filter()
    }

    #[getter]
    fn mip_filter(&self) -> String {
        self.0.mip_filter()
    }

    #[getter]
    fn max_anisotropy(&self) -> i64 {
        self.0.max_anisotropy()
    }

    #[getter]
    fn uv_set(&self) -> i64 {
        self.0.uv_set()
    }

    #[getter]
    fn uv_transform(&self) -> Transform2D {
        self.0.uv_transform().into()
    }
}

owned_value!(TextureData3D, rt::TextureData3D);

#[pymethods]
impl TextureData3D {
    #[new]
    fn new() -> Self {
        Self(Default::default())
    }

    #[staticmethod]
    fn rgba8(width: i64, height: i64, depth: i64, voxels: &Bound<'_, PyBytes>) -> Self {
        rt::TextureData3D::from_rgba8(width, height, depth, voxels.as_bytes().to_vec()).into()
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.is_valid()
    }

    #[getter]
    fn width(&self) -> i64 {
        self.0.width()
    }

    #[getter]
    fn height(&self) -> i64 {
        self.0.height()
    }

    #[getter]
    fn depth(&self) -> i64 {
        self.0.depth()
    }
}

/// Prepare a local OBJ, glTF, or grayscale PNG mesh for a scene row.
#[pyfunction]
#[pyo3(signature = (path, *, auto_lod = false, lightmap_uv = false))]
pub(super) fn load_mesh_file(
    py: Python<'_>,
    path: PathBuf,
    auto_lod: bool,
    lightmap_uv: bool,
) -> PyResult<MeshAsset3D> {
    use xrack_scene_import::MeshImportOptions;
    py.detach(move || {
        xrack_scene_import::load_mesh_file(
            path,
            MeshImportOptions {
                automatic_lod: auto_lod,
                lightmap_uv,
            },
        )
        .map(|loaded| MeshAsset3D(loaded.asset))
        .map_err(PyValueError::new_err)
    })
}
