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
            Self::Fresnel => Some(0),
            Self::Invert | Self::Emission | Self::PackedOrm => Some(1),
            Self::Finish { .. } => Some(4),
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
    /// One-based lines of emitted expressions, independent of pipeline cache keys.
    pub node_lines: std::collections::BTreeMap<u32, usize>,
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
                    .filter(|&&n| {
                        !matches!(
                            plan.nodes[n].kind,
                            NodeKind::NormalMap { .. } | NodeKind::PackedOrm | NodeKind::Emission
                        )
                    })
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
                NodeKind::Fresnel => [0; 3],
                NodeKind::Invert => a.map(|c| 255 - c),
                NodeKind::PackedOrm
                | NodeKind::Emission
                | NodeKind::Checker(_)
                | NodeKind::Stripes(_)
                | NodeKind::Finish { .. } => a,
                _ => return Err("Invalid material node"),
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
        let mut node_lines = std::collections::BTreeMap::new();
        let mut names = [0; 64];
        let mut count = 0;
        for &i in plan.order.iter().rev().filter(|i| used.contains(*i)) {
            let arg = |k: usize| {
                plan.next[i]
                    .iter()
                    .filter(|&&n| {
                        !matches!(
                            plan.nodes[n].kind,
                            NodeKind::NormalMap { .. } | NodeKind::PackedOrm | NodeKind::Emission
                        )
                    })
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
                NodeKind::Invert=>format!("vec3<f32>(1.0) - {a}"),
                NodeKind::Fresnel=>"vec3<f32>(pow(1.0 - clamp(abs(dot(surface.normal, input.view_direction)), 0.0, 1.0), 5.0))".into(),
                NodeKind::Emission|NodeKind::PackedOrm|NodeKind::Finish { .. } => a,
                _ => return Err("Invalid material node"),
            };
            node_lines.insert(plan.nodes[i].id, source.lines().count() + 1);
            names[i] = count;
            writeln!(source, "    let v{count} = {expr};").map_err(|_| "Cannot build material")?;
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
        writeln!(source,"    let rgb = v{out};\n    result.base_color = select(rgb / 12.92, pow((rgb + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), rgb > vec3<f32>(0.04045));\n    result.roughness = max(0.04, {roughness}.0 / 255.0);\n    result.metallic = {metal}.0 / 255.0;\n    result.emissive = result.base_color * ({glow}.0 / 255.0);").map_err(|_|"Cannot build material")?;
        for &i in &plan.next[plan.root] {
            let n = names[i];
            match plan.nodes[i].kind{
                NodeKind::PackedOrm=>write!(source,"\n    xr_set_graph_occlusion(v{n}.r);\n    result.roughness = clamp(v{n}.g, 0.04, 1.0);\n    result.metallic = clamp(v{n}.b, 0.0, 1.0);"),
                NodeKind::Emission=>write!(source,"\n    result.emissive = v{n};"),
                _=>continue,
            }.map_err(|_|"Cannot write surface channel")?;
        }
        source.push_str("\n    return result;\n}");
        Ok(SurfaceProgram {
            source: source.into(),
            active_nodes: used.len(),
            node_lines,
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

impl super::Graph {
    /// Dependency closure of a material expression, including the requested output.
    pub fn dependencies(&self, output: u32) -> BTreeSet<u32> {
        let mut stack = vec![output];
        let mut used = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if used.insert(id) {
                stack.extend(self.wires.iter().filter(|e| e.from == id).map(|e| e.to));
            }
        }
        used
    }
}

impl MaterialGraph {
    /// Extract only reachable dependencies. The first two distinct constant
    /// colors in stable ID order are optional parameters A and B.
    pub fn function(&self, output: u32) -> Result<Self, &'static str> {
        self.graph.validate(Domain::Material)?;
        let node = self.graph.node(output).ok_or("Function output not found")?;
        if matches!(
            node.kind,
            NodeKind::NormalMap { .. }
                | NodeKind::Finish { .. }
                | NodeKind::PackedOrm
                | NodeKind::Emission
        ) {
            return Err("Function output must be a color expression");
        }
        let used = self.graph.dependencies(output);
        let mut body = self.clone();
        body.graph.entry = output;
        body.graph.nodes.retain(|n| used.contains(&n.id));
        body.graph.wires.retain(|w| used.contains(&w.from));
        body.surface_program()?;
        Ok(body)
    }
    pub fn parameters(&self) -> Vec<u32> {
        let mut inputs = self
            .graph
            .nodes
            .iter()
            .filter_map(|n| matches!(n.kind, NodeKind::Color(_)).then_some(n.id))
            .collect::<Vec<_>>();
        inputs.sort_unstable();
        inputs.truncate(2);
        inputs
    }
    /// Specialize an expression with existing caller nodes. Rewrite only
    /// pre-existing consumers when wrapping. No library is required at runtime.
    pub fn inline_function(
        &mut self,
        body: &Self,
        arguments: [Option<u32>; 2],
        replace: Option<u32>,
    ) -> Result<u32, &'static str> {
        self.specialize(body, arguments, replace)
            .map(|(output, _)| output)
    }
    pub fn specialize(
        &mut self,
        body: &Self,
        arguments: [Option<u32>; 2],
        replace: Option<u32>,
    ) -> Result<(u32, std::collections::BTreeMap<u32, u32>), &'static str> {
        let body = body.function(body.graph.entry)?;
        let mut next = self.clone();
        let g = &mut next.graph;
        let color = |id| {
            g.node(id).is_some_and(|n| {
                !matches!(n.kind, NodeKind::NormalMap { .. } | NodeKind::Finish { .. })
            })
        };
        let mut ids = std::collections::BTreeMap::new();
        let inputs = body.parameters();
        for (i, arg) in arguments.into_iter().enumerate() {
            if let Some(id) = arg {
                if !color(id) {
                    return Err("Bind the parameter to an existing color node");
                }
                ids.insert(*inputs.get(i).ok_or("Unknown function parameter")?, id);
            }
        }
        if replace.is_some_and(|id| !color(id)) {
            return Err("Select the color node to replace");
        }
        for node in &body.graph.nodes {
            if ids.contains_key(&node.id) {
                continue;
            }
            let (x, y) = (0..256)
                .map(|k| (24 + (k / 16) * 158, 22 + (k % 16) * 78))
                .find(|&(x, y)| {
                    g.nodes
                        .iter()
                        .all(|n| n.x.abs_diff(x) >= 120 || n.y.abs_diff(y) >= 57)
                })
                .ok_or("No free node slots")?;
            ids.insert(node.id, g.add(node.kind.clone(), x, y)?);
        }
        let result = ids[&body.graph.entry];
        if let Some(old) = replace {
            if old == g.entry {
                g.entry = result;
            }
            for w in &mut g.wires {
                if w.to == old {
                    w.to = result;
                }
            }
        }
        for w in &body.graph.wires {
            let mut wire = w.clone();
            wire.from = ids[&w.from];
            wire.to = ids[&w.to];
            g.wires.push(wire);
        }
        next.surface_program()?;
        *self = next;
        Ok((result, ids))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialCall {
    pub name: String,
    pub version: u32,
    pub arguments: [Option<u32>; 2],
    pub nodes: std::collections::BTreeMap<u32, u32>,
}

impl MaterialCall {
    /// Publish only over an intact expansion. Preserve caller slots and layout.
    /// Replacing a function with an incompatible signature is a separate edit.
    pub fn update(
        &self,
        caller: &mut MaterialGraph,
        old: &MaterialGraph,
        new: &MaterialGraph,
    ) -> Result<(), &'static str> {
        let mut draft = caller.clone();
        let g = &mut draft.graph;
        if old.graph.entry != new.graph.entry
            || old.parameters() != new.parameters()
            || old.graph.nodes.len() != new.graph.nodes.len()
            || self.nodes.len() != old.graph.nodes.len()
        {
            return Err(
                "Function signature changed, detach the old reference or save a new function",
            );
        }
        let map = |id: &u32| {
            self.nodes
                .get(id)
                .copied()
                .ok_or("Material function mapping is stale")
        };
        let inputs = old.parameters();
        let mut owned = BTreeSet::new();
        for node in &old.graph.nodes {
            let key = map(&node.id)?;
            let next = new
                .graph
                .node(node.id)
                .ok_or("Function topology changed, detach the reference first")?;
            if let Some(slot) = inputs.iter().position(|&k| k == node.id)
                && let Some(bound) = self.arguments[slot]
            {
                if bound != key || g.node(bound).is_none() {
                    return Err("Parameter binding changed");
                }
                continue;
            }
            if !owned.insert(key) || self.arguments.contains(&Some(key)) {
                return Err("Node mapping conflict");
            }
            let actual = g
                .nodes
                .iter_mut()
                .find(|n| n.id == key)
                .ok_or("Referenced node was deleted, detach and retry")?;
            if actual.kind != node.kind {
                return Err("Referenced node has local changes, detach or revert first");
            }
            let wanted = old
                .graph
                .wires
                .iter()
                .filter(|w| w.from == node.id)
                .map(|w| map(&w.to))
                .collect::<Result<Vec<_>, _>>()?;
            if g.wires
                .iter()
                .filter(|w| w.from == key)
                .map(|w| w.to)
                .ne(wanted)
            {
                return Err("Referenced link has local changes");
            }
            actual.kind = next.kind.clone();
        }
        g.wires.retain(|w| !owned.contains(&w.from));
        for w in &new.graph.wires {
            let mut edge = w.clone();
            edge.from = map(&edge.from)?;
            edge.to = map(&edge.to)?;
            g.wires.push(edge);
        }
        draft.surface_program()?;
        *caller = draft;
        Ok(())
    }
}

#[test]
fn reusable_expression_inlines_without_caller_id_collisions_and_rejects_cycles()
-> Result<(), &'static str> {
    use super::Wire;
    let mut m = MaterialGraph::default();
    for i in 0..2 {
        let to = m.graph.add(NodeKind::Color([100 + i, 15, 0]), 100, 0)?;
        m.graph.wires.push(Wire {
            from: 1,
            to,
            ..Default::default()
        });
    }
    let f = m.function(1)?;
    assert_eq!(f.parameters(), [2, 3]);
    let mut dst = m.clone();
    let n = dst.inline_function(&f, [Some(2), None], Some(2))?;
    assert_eq!(dst.graph.nodes.len(), 5);
    assert_eq!(dst.graph.wires[0].to, n);
    assert_eq!(dst.graph.wires[2].to, 2);
    let before = dst.clone();
    assert!(dst.inline_function(&f, [Some(1), None], Some(n)).is_err());
    assert_eq!(dst, before);
    assert!(dst.inline_function(&f, [Some(999), None], None).is_err());
    Ok(())
}
