//! Built-in meshes and preparation of generated mesh parts.

use std::sync::{Arc, OnceLock};

use super::{Mesh3D, MeshTangent, MeshVertex, materials::default_mesh_material};
use crate::scene3d::mesh::{
    material::{
        MeshAlphaMode, MeshCullMode, MeshDepthDraw, MeshMaterial, MeshMaterialSlot, MeshPart,
        MeshTopology,
    },
    primitives::{self, PrimitiveParts},
};
use crate::{Color, scene3d::lighting::linear_color};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene3d) enum Primitive {
    Box,
    Sphere,
    Rectangle,
    Cylinder,
    Cone,
    Capsule,
}

impl Mesh3D {
    pub fn resolve(key: &str, imported: impl FnOnce(&str) -> Option<Self>) -> Option<Self> {
        Self::builtin(key).or_else(|| imported(key))
    }

    pub(crate) fn builtin(key: &str) -> Option<Self> {
        static RECTANGLE: OnceLock<Option<Mesh3D>> = OnceLock::new();
        static CYLINDER: OnceLock<Option<Mesh3D>> = OnceLock::new();
        static CONE: OnceLock<Option<Mesh3D>> = OnceLock::new();

        match key {
            "primitive:box" => Some(Self::Box),
            "primitive:sphere" => Some(Self::Sphere),
            "primitive:rectangle" => RECTANGLE
                .get_or_init(|| {
                    Self::prepare_primitive(Primitive::Rectangle, primitives::rectangle())
                })
                .clone(),
            "primitive:cylinder" => CYLINDER
                .get_or_init(|| {
                    Self::prepare_primitive(Primitive::Cylinder, primitives::cylinder())
                })
                .clone(),
            "primitive:cone" => CONE
                .get_or_init(|| Self::prepare_primitive(Primitive::Cone, primitives::cone()))
                .clone(),
            _ => None,
        }
    }

    fn prepare_primitive(kind: Primitive, parts: PrimitiveParts) -> Option<Self> {
        Self::prepare_parts(
            Some(kind),
            MeshTopology::Triangles,
            parts,
            Vec::new(),
            surface_material,
        )
    }

    pub(crate) fn prepare_capsule(parts: PrimitiveParts) -> Option<Self> {
        Self::prepare_primitive(Primitive::Capsule, parts)
    }

    pub(crate) fn prepare_procedural(parts: PrimitiveParts) -> Option<Self> {
        Self::prepare_parts(
            None,
            MeshTopology::Triangles,
            parts,
            Vec::new(),
            surface_material,
        )
    }

    pub(in crate::scene3d) fn prepare_section_cap(vertices: Vec<MeshVertex>) -> Option<Self> {
        Self::prepare_parts(
            None,
            MeshTopology::Triangles,
            vec![("section", vertices)],
            Vec::new(),
            |name| MeshMaterial {
                pbr: None,
                ..surface_material(name)
            },
        )
    }

    pub(crate) fn prepare_authored_mesh(
        topology: MeshTopology,
        vertices: Vec<MeshVertex>,
        tangents: Vec<MeshTangent>,
    ) -> Option<Self> {
        Self::prepare_parts(
            None,
            topology,
            vec![("surface", vertices)],
            tangents,
            surface_material,
        )
    }

    pub(in crate::scene3d) fn prepare_decal(vertices: Vec<MeshVertex>) -> Option<Self> {
        Self::prepare_parts(
            None,
            MeshTopology::Triangles,
            vec![("decal", vertices)],
            Vec::new(),
            |name| MeshMaterial {
                pbr: None,
                alpha_mode: MeshAlphaMode::Blend,
                depth_draw_mode: MeshDepthDraw::Never,
                ..surface_material(name)
            },
        )
    }

    pub(in crate::scene3d) fn prepare_path_guide(
        vertices: Vec<MeshVertex>,
        color: Color,
    ) -> Option<Self> {
        let [r, g, b] = linear_color(color);
        let alpha = (color.0 & 0xff) as f32 / 255.0;
        Self::prepare_parts(
            None,
            MeshTopology::Lines,
            vec![("path", vertices)],
            Vec::new(),
            |name| MeshMaterial {
                pbr: None,
                base_color: [r, g, b, alpha],
                alpha_mode: if alpha < 1.0 {
                    MeshAlphaMode::Blend
                } else {
                    MeshAlphaMode::Opaque
                },
                ..surface_material(name)
            },
        )
    }

    pub(in crate::scene3d::mesh) fn prepare_axis_grid(parts: PrimitiveParts) -> Option<Self> {
        Self::prepare_parts(None, MeshTopology::Lines, parts, Vec::new(), |name| {
            let mut material = MeshMaterial {
                pbr: None,
                ..surface_material(name)
            };
            if name == "grid" {
                let [r, g, b] = linear_color(Color(0xccccccff));
                material.base_color = [r, g, b, 1.0];
                material.opacity = 0.5;
                material.alpha_mode = MeshAlphaMode::Blend;
                material.depth_draw_mode = MeshDepthDraw::Never;
            } else {
                material.line_width = 2.0;
            }
            material
        })
    }

    fn prepare_parts(
        kind: Option<Primitive>,
        topology: MeshTopology,
        parts: PrimitiveParts,
        tangents: Vec<MeshTangent>,
        material: impl Fn(&str) -> MeshMaterial,
    ) -> Option<Self> {
        let mut vertices = Vec::new();
        let mut ranges = Vec::new();
        let mut slots = Vec::new();
        let mut materials = Vec::new();
        for (index, (name, part)) in parts.into_iter().enumerate() {
            let start = vertices.len();
            vertices.extend(part);
            ranges.push(MeshPart {
                lighting: Default::default(),
                topology,
                vertices: start..vertices.len(),
                material: index,
                volume_inverse: None,
            });
            slots.push(MeshMaterialSlot {
                source_index: Some(index as u32),
                name: Some(name.into()),
            });
            materials.push(material(name));
        }
        let Self::Imported(mut mesh) = Self::imported(vertices, tangents, ranges, materials)
            .ok()?
            .with_material_slots(slots.into())?
        else {
            return None;
        };
        let geometry = Arc::get_mut(&mut Arc::get_mut(&mut mesh)?.geometry)?;
        geometry.primitive = kind;
        geometry.authored_tangents = !geometry.tangents.is_empty();
        Some(Self::Imported(mesh))
    }

    pub(in crate::scene3d) fn primitive(&self) -> Option<Primitive> {
        match self {
            Self::Box => Some(Primitive::Box),
            Self::Sphere => Some(Primitive::Sphere),
            Self::Imported(mesh) if mesh.model_blend.is_none() => mesh.primitive,
            Self::Imported(_) => None,
        }
    }

    /// Expanded vertices in model space, grouped by the topology of each part.
    pub fn vertices(&self) -> &[MeshVertex] {
        static BOX: OnceLock<Vec<MeshVertex>> = OnceLock::new();
        static SPHERE: OnceLock<Vec<MeshVertex>> = OnceLock::new();
        match self {
            Self::Box => BOX.get_or_init(primitives::box_vertices),
            Self::Sphere => SPHERE.get_or_init(primitives::sphere_vertices),
            Self::Imported(mesh) => &mesh.vertices,
        }
    }
}

fn surface_material(_name: &str) -> MeshMaterial {
    MeshMaterial {
        cull_mode: MeshCullMode::None,
        ..default_mesh_material()
    }
}
