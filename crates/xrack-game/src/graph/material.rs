//! Static, typed graph lowering. Only bounded numeric parameters enter WGSL.
//! The graph's dependency order is independent of the editor layout.
use super::{Domain, MaterialGraph, NodeKind};
use std::{collections::BTreeSet, fmt::Write, sync::Arc};
use xrack_runtime::{
    MeshMaterial3D, TextureData2D,
    scene_effect::{BufferInputDefinition, BufferSampling, ShaderInputData},
    scene3d::{
        MeshTexture, SceneMaterial, SceneMaterialMaps, TextureFilter, TextureSampling,
        TextureTransform, TextureWrap, Vector3D,
    },
};

impl NodeKind {
    pub fn material_inputs(&self) -> Option<usize> {
        match self {
            Self::Color(_) | Self::Texture { .. } | Self::NormalMap { .. } => Some(0),
            Self::Finish { .. } => Some(2),
            Self::Mix(_) | Self::Multiply | Self::Add | Self::Checker(_) | Self::Stripes(_) => {
                Some(2)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SurfaceProgram {
    pub source: Arc<str>,
    pub active_nodes: usize,
    pub roughness: u8,
    pub metal: u8,
    pub glow: u8,
    pub textures: Vec<String>,
    pub normal: Option<(String, u8)>,
    pub normal_uv: TextureTransform,
}

impl SurfaceProgram {
    /// Both the editor and exported players consume this immutable snapshot.
    pub fn material(&self, tint: [u8; 3]) -> MeshMaterial3D {
        self.bind(tint, |_| None)
    }
    pub fn bind(
        &self,
        tint: [u8; 3],
        resolve: impl Fn(&str) -> Option<TextureData2D>,
    ) -> MeshMaterial3D {
        let inputs = self
            .textures
            .iter()
            .map(|name| {
                let image = resolve(name);
                BufferInputDefinition {
                    name: String::new(),
                    previous_frame: false,
                    texture: "",
                    item: "",
                    capture: "",
                    data: image.as_ref().map(ShaderInputData::Plane),
                    attachment: Default::default(),
                    color_space: "linear",
                    enabled: image.is_some(),
                    sampling: BufferSampling::new("linear", "repeat", "repeat"),
                }
                .prepare(|_| None)
            })
            .collect::<Vec<_>>();
        let [r, g, b] = tint.map(|v| f64::from(v) / 255.);
        let mut style = SceneMaterial {
            shader_textures: Some(inputs.into()),
            material_shader: Some(Some(
                xrack_runtime::material_shader::MaterialHooks {
                    surface: true,
                    ..Default::default()
                }
                .prepare(&self.source)
                .into(),
            )),
            shader_parameters: Some(Vector3D::new(r, g, b)),
            ..Default::default()
        };
        if let Some((key, strength)) = &self.normal
            && let Some(image) = resolve(key).and_then(|v| v.image())
        {
            let texture = MeshTexture {
                image,
                uv_slot: 0,
                transform: self.normal_uv,
                sampling: TextureSampling {
                    wrap: [TextureWrap::Repeat; 2],
                    min_filter: TextureFilter::Linear,
                    mag_filter: TextureFilter::Linear,
                    mip_filter: Some(TextureFilter::Linear),
                    max_anisotropy: 4,
                },
            };
            style.maps = Some(Arc::new(SceneMaterialMaps {
                normal_map: Some(Some(texture)),
                ..Default::default()
            }));
            style.normal_strength = Some(f64::from(*strength) / 128.);
        }
        MeshMaterial3D::from_style(Some(style))
    }
}

impl MaterialGraph {
    /// The legacy swatch corresponds to the first texel of procedural patterns.
    /// This is also useful for inspectors where there is no view or UV.
    pub fn tint(&self, base: [u8; 3]) -> Result<[u8; 3], &'static str> {
        let plan = self.graph.compile(Domain::Material)?;
        let mut values = [base; 64];
        for &i in plan.order.iter().rev() {
            let arg = |k: usize| {
                plan.next[i]
                    .iter()
                    .filter(|&&n| !matches!(plan.nodes[n].kind, NodeKind::NormalMap { .. }))
                    .nth(k)
                    .map_or(base, |&n| values[n])
            };
            let (a, b) = (arg(0), arg(1));
            values[i] = match plan.nodes[i].kind {
                NodeKind::Color(rgb) => rgb,
                NodeKind::Texture { .. } | NodeKind::NormalMap { .. } => base,
                NodeKind::Mix(w) => std::array::from_fn(|c| {
                    let w = u32::from(w);
                    ((u32::from(a[c]) * (255 - w) + u32::from(b[c]) * w + 127) / 255) as u8
                }),
                NodeKind::Multiply => {
                    std::array::from_fn(|c| ((u32::from(a[c]) * u32::from(b[c]) + 127) / 255) as u8)
                }
                NodeKind::Add => std::array::from_fn(|c| a[c].saturating_add(b[c])),
                NodeKind::Checker(_) | NodeKind::Stripes(_) | NodeKind::Finish { .. } => a,
                _ => return Err("材质节点无效"),
            };
        }
        Ok(values[plan.root])
    }

    pub fn surface_program(&self) -> Result<SurfaceProgram, &'static str> {
        let plan = self.graph.compile(Domain::Material)?;
        let mut used = BTreeSet::from([plan.root]);
        for &i in &plan.order {
            if used.contains(&i) {
                used.extend(plan.next[i].iter().copied());
            }
        }
        let mut source = String::from(
            "fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {\n    var result = surface;\n",
        );
        if used.iter().any(|&i| {
            matches!(
                plan.nodes[i].kind,
                NodeKind::Checker(_) | NodeKind::Stripes(_) | NodeKind::Texture { .. }
            )
        }) {
            // Imported meshes may have no texture coordinates. A projected
            // world-space pattern is preferable to sampling a single texel.
            source.push_str("    let has_uv = dot(input.uv0_dx, input.uv0_dx) + dot(input.uv0_dy, input.uv0_dy) > 1e-14;\n    let projected = vec2<f32>(input.world_position.x + input.world_position.y * 0.35, input.world_position.z + input.world_position.y) * 0.20;\n    let uv = select(projected, input.uv0, has_uv);\n");
        }
        // Give temporaries compact names so relabeling or moving nodes does
        // not generate additional pipelines. Shared inputs emit once.
        let mut textures = Vec::<String>::new();
        let mut normal = None;
        let mut normal_uv = TextureTransform::IDENTITY;
        let mut names = [0; 64];
        let mut count = 0;
        for &i in plan.order.iter().rev().filter(|i| used.contains(*i)) {
            let arg = |k: usize| {
                plan.next[i]
                    .iter()
                    .filter(|&&n| !matches!(plan.nodes[n].kind, NodeKind::NormalMap { .. }))
                    .nth(k)
                    .map_or_else(
                        || "input.parameters".to_owned(),
                        |&n| format!("v{}", names[n]),
                    )
            };
            let (a, b) = (arg(0), arg(1));
            let expr = match plan.nodes[i].kind {
                NodeKind::Color([r, g, b]) => format!("vec3<f32>({r}.0, {g}.0, {b}.0) / 255.0"),
                NodeKind::Texture {
                    ref image,
                    u,
                    v,
                    turn,
                } => {
                    if let Some(key) = image.key() {
                        let slot = if let Some(i) = textures.iter().position(|k| k == key) {
                            i
                        } else {
                            textures.push(key.to_owned());
                            textures.len() - 1
                        };
                        let st = match turn % 4 {
                            0 => "uv",
                            1 => "vec2<f32>(1.0-uv.y,uv.x)",
                            2 => "vec2<f32>(1.0)-uv",
                            _ => "vec2<f32>(uv.y,1.0-uv.x)",
                        };
                        let (u, v) = (u.max(1), v.max(1));
                        if slot == 0 {
                            let (a, b) = (f32::from(u), f32::from(v));
                            normal_uv = TextureTransform {
                                rows: match turn % 4 {
                                    0 => [[a, 0., 0.], [0., b, 0.]],
                                    1 => [[0., -a, a], [b, 0., 0.]],
                                    2 => [[-a, 0., a], [0., -b, b]],
                                    _ => [[0., a, 0.], [-b, 0., b]],
                                },
                            };
                        }
                        format!(
                            "select(input.parameters, material_texture({slot}u, fract({st} * vec2<f32>({u}.0, {v}.0))).rgb, material_has_texture({slot}u))"
                        )
                    } else {
                        "input.parameters".to_owned()
                    }
                }
                NodeKind::NormalMap {
                    ref image,
                    strength,
                } => {
                    normal = image.key().map(|name| (name.to_owned(), strength));
                    continue;
                }
                NodeKind::Mix(w) => format!("mix({a}, {b}, {w}.0 / 255.0)"),
                NodeKind::Multiply => format!("{a} * {b}"),
                NodeKind::Add => format!("min({a} + {b}, vec3<f32>(1.0))"),
                NodeKind::Checker(k) => {
                    let k = k.max(1);
                    format!(
                        "select({a}, {b}, fract((floor(uv.x * {k}.0) + floor(uv.y * {k}.0)) * 0.5) >= 0.5)"
                    )
                }
                NodeKind::Stripes(k) => {
                    format!("select({a}, {b}, fract(uv.x * {}.0) >= 0.5)", k.max(1))
                }
                NodeKind::Finish { .. } => a,
                _ => return Err("材质节点无效"),
            };
            names[i] = count;
            writeln!(source, "    let v{count} = {expr};").map_err(|_| "无法生成材质")?;
            count += 1;
        }
        let (roughness, metal, glow) = match plan.nodes[plan.root].kind {
            NodeKind::Finish {
                roughness,
                metal,
                glow,
            } => (roughness, metal, glow),
            _ => (148, 0, 0),
        };
        let out = names[plan.root];
        writeln!(source,"    let rgb = v{out};\n    result.base_color = select(rgb / 12.92, pow((rgb + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), rgb > vec3<f32>(0.04045));\n    result.roughness = max(0.04, {roughness}.0 / 255.0);\n    result.metallic = {metal}.0 / 255.0;\n    result.emissive = result.base_color * ({glow}.0 / 255.0);\n    return result;\n}}").map_err(|_|"无法生成材质")?;
        Ok(SurfaceProgram {
            source: source.into(),
            active_nodes: used.len(),
            textures,
            normal,
            normal_uv,
            roughness,
            metal,
            glow,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Wire;
    #[test]
    fn surface_graph_shares_inputs_filters_unused_nodes_and_rejects_invalid_links()
    -> Result<(), &'static str> {
        let mut m = MaterialGraph::default();
        let g = &mut m.graph;
        let a = g.add(NodeKind::Color([20, 80, 150]), 0, 0)?;
        let b = g.add(NodeKind::Multiply, 0, 0)?;
        let c = g.add(NodeKind::Checker(10), 0, 0)?;
        let out = g.add(
            NodeKind::Finish {
                roughness: 48,
                metal: 33,
                glow: 9,
            },
            0,
            0,
        )?;
        g.entry = out;
        let edge = |from, to| Wire {
            from,
            to,
            ..Default::default()
        };
        for (from, to) in [(1, a), (1, b), (b, a), (c, 1), (c, b), (out, c)] {
            g.connect(Domain::Material, edge(from, to))?;
        }
        for (from, to) in [(out, a), (b, c), (b, out), (a, b)] {
            assert!(g.connect(Domain::Material, edge(from, to)).is_err());
        }
        let first = m.surface_program()?;
        assert!(first.material([255; 3]).valid);
        assert_eq!(first.active_nodes, 5);
        assert_eq!(first.source.matches("20.0, 80.0").count(), 1);
        assert_eq!(m.tint([255; 3])?, [20, 80, 150]);
        m.graph.add(NodeKind::Stripes(47), 14, 35)?;
        m.graph.arrange();
        assert_eq!(first.source, m.surface_program()?.source);
        Ok(())
    }
}

#[test]
fn texture_graph_limits_and_normal_inputs_are_checked() -> Result<(), &'static str> {
    use crate::graph::Wire;
    let mut m = MaterialGraph::default();
    let g = &mut m.graph;
    let edge = |from, to| Wire {
        from,
        to,
        ..Default::default()
    };
    let out = g.add(
        NodeKind::Finish {
            roughness: 88,
            metal: 0,
            glow: 0,
        },
        0,
        0,
    )?;
    let n = g.add(
        NodeKind::NormalMap {
            image: Default::default(),
            strength: 128,
        },
        0,
        0,
    )?;
    g.entry = out;
    assert!(g.connect(Domain::Material, edge(1, n)).is_err());
    g.connect(Domain::Material, edge(out, n))?;
    g.connect(Domain::Material, edge(out, 1))?;
    let mut last = 1;
    for i in 0..5 {
        let image = xrack_ecs::AssetRef::new(&format!("tile{i}")).unwrap();
        let leaf = g.add(
            NodeKind::Texture {
                image,
                u: 3,
                v: 2,
                turn: 1,
            },
            0,
            0,
        )?;
        if i == 4 {
            assert!(g.connect(Domain::Material, edge(last, leaf)).is_err());
            break;
        }
        g.connect(Domain::Material, edge(last, leaf))?;
        let next = g.add(NodeKind::Multiply, 0, 0)?;
        g.connect(Domain::Material, edge(last, next))?;
        last = next;
    }
    let p = m.surface_program()?;
    assert_eq!(p.textures.len(), 4);
    assert_eq!(p.normal_uv.rows, [[0., -3., 3.], [2., 0., 0.]]);
    Ok(())
}
