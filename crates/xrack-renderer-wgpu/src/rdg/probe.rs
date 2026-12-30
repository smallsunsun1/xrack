//! Opt-in version probes. The instrumented copy keeps resource IDs and
//! remaps all pass IDs, including explicit edges. The source is immutable.
use super::*;

/// Which version to copy after a declaration. The planner retains this
/// version even when a later pass overwrites the same physical resource.
#[derive(Clone, Debug)]
pub enum Probe {
    Image {
        after: usize,
        plane: ImagePlane,
    },
    Buffer {
        after: usize,
        buffer: Resource,
        range: Range<u64>,
    },
}
#[derive(Default, Clone, Copy)]
pub struct DebugOptions {
    /// Use disjoint allocations for all private resources.
    pub isolate: bool,
    /// Fill private write-only buffers and single storage planes before a
    /// dispatch. Imports and load-preserving bindings are untouched.
    pub clobber: Option<u8>,
}

struct Point {
    data: usize,
    original: usize,
    desc: Probe,
}
/// Only an explicit diagnostic request adds GPU copies or CPU pixel data.
pub struct InstrumentedGraph {
    graph: FrameGraph,
    mapping: Vec<usize>,
    points: Vec<Point>,
    options: DebugOptions,
    fills: usize,
}

impl FrameGraph {
    pub fn instrument(
        &self,
        probes: &[Probe],
        options: DebugOptions,
    ) -> Result<InstrumentedGraph, String> {
        // Instrumentation must never mask a read of undefined content.
        self.compile(false)?;
        let mut graph = FrameGraph {
            tasks: Vec::new(),
            resources: self.resources.clone(),
        };
        if options.isolate {
            for r in &mut graph.resources {
                if !r.imported {
                    r.dedicated = true;
                }
            }
        }
        let mut requested = BTreeMap::new();
        for (request, probe) in probes.iter().enumerate() {
            let (after, id) = match probe {
                Probe::Image { after, plane } => (*after, plane.image),
                Probe::Buffer { after, buffer, .. } => (*after, *buffer),
            };
            self.binding_kind(id)?;
            let task = self.tasks.get(after).ok_or("unknown probe pass")?;
            if !task.uses.iter().any(|u| u.resource == id) {
                return Err("probe resource is absent from this pass".into());
            }
            requested
                .entry(after)
                .or_insert_with(Vec::new)
                .push((request, probe));
        }
        let mut mapping = Vec::with_capacity(self.tasks.len());
        let mut points = Vec::new();
        let mut fills = 0;
        for (i, t) in self.tasks.iter().enumerate() {
            let mut task = t.clone();
            for dep in &mut task.dependencies {
                *dep = mapping[*dep];
            }
            if let Some(byte) = options.clobber {
                for u in &mut task.uses {
                    if u.access != Access::StorageWrite {
                        continue;
                    }
                    if let Some(fill) = graph.poison(u, byte)? {
                        task.dependencies.push(fill);
                        fills += 1;
                        // The native producer normally clears its destination.
                        // Preserve the debug initializer on this dispatch.
                        if matches!(task.program, Some(Program::Compute { .. })) {
                            u.access = Access::StorageReadWrite;
                        } else {
                            // A fresh private snapshot would mask the diagnostic fill.
                            task.async_eligible = false;
                        }
                    }
                }
            }
            let index = graph.tasks.len();
            mapping.push(index);
            graph.tasks.push(task);
            if let Some(sites) = requested.get(&i) {
                for &(request, probe) in sites {
                    let label = format!("Inspect {request} after {}", t.name);
                    let copy = match probe {
                        Probe::Image { plane, .. } => graph.read_image(label, *plane)?,
                        Probe::Buffer { buffer, range, .. } => {
                            graph.read_buffer(label, *buffer, range.clone())?
                        }
                    };
                    let read = &graph.tasks[copy].uses[0];
                    if !t.uses.iter().any(|u| {
                        u.resource == read.resource
                            && u.range.start <= read.range.start
                            && u.range.end >= read.range.end
                    }) {
                        return Err("probe exceeds the declared resource range".into());
                    }
                    graph.depends_on(copy, index)?;
                    points.push(Point {
                        data: copy,
                        original: request,
                        desc: probe.clone(),
                    });
                }
            }
        }
        points.sort_by_key(|p| p.original);
        graph.compile(false)?;
        Ok(InstrumentedGraph {
            graph,
            mapping,
            points,
            options,
            fills,
        })
    }
}

// Hex is decoded by the embedded offline viewer, without a browser API,
// image codec or external file. Limit each preview to a sampled 256² grid.
fn hex(data: impl Iterator<Item = u8>) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut out = String::new();
    for b in data {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

impl InstrumentedGraph {
    pub fn graph(&self) -> &FrameGraph {
        &self.graph
    }
    pub fn pass(&self, original: usize) -> Option<usize> {
        self.mapping.get(original).copied()
    }
    pub fn download(&self, probe: usize) -> Option<usize> {
        self.points.get(probe).map(|p| p.data)
    }
    /// Attach sampled previews only. Downloads retain the original full
    /// values and can be inspected independently of the viewer.
    pub fn attach(&self, data: &Downloads, report: &mut Insights) -> Result<(), String> {
        let mut previews = Vec::new();
        for p in &self.points {
            let bytes = data.get(&p.data).ok_or("missing probe readback")?;
            let (after, id, mut preview) = match &p.desc {
                Probe::Buffer {
                    after,
                    buffer,
                    range,
                } => {
                    if bytes.len() as u64 != range.end - range.start {
                        return Err("probe buffer size changed".into());
                    }
                    (
                        *after,
                        *buffer,
                        serde_json::json!({"kind":"buffer","offset":range.start,"bytes":bytes.len(),
                        "hex":hex(bytes.iter().copied().take(4096))}),
                    )
                }
                Probe::Image { after, plane } => {
                    let (size, format) = match self.graph.binding_kind(plane.image)? {
                        Kind::Image { size, format, .. }
                        | Kind::Attachment { size, format, .. } => (size, format),
                        _ => return Err("invalid probe image".into()),
                    };
                    let [w, h] = size.map(|v| (v >> plane.mip).max(1) as usize);
                    let px = format
                        .block_copy_size(Some(if format.is_depth_stencil_format() {
                            wgpu::TextureAspect::DepthOnly
                        } else {
                            wgpu::TextureAspect::All
                        }))
                        .ok_or("unknown preview texel")? as usize;
                    if w.checked_mul(h).and_then(|n| n.checked_mul(px)) != Some(bytes.len()) {
                        return Err("probe image size changed".into());
                    }
                    let step = w.max(h).div_ceil(256);
                    let texels = (0..h).step_by(step).flat_map(|y| {
                        (0..w).step_by(step).flat_map(move |x| {
                            let pos = (y * w + x) * px;
                            bytes[pos..pos + px].iter().copied()
                        })
                    });
                    (
                        *after,
                        plane.image,
                        serde_json::json!({"kind":"image","width":w,"height":h,"step":step,"texel":px,
                        "format":format!("{format:?}"),"mip":plane.mip,"layer":plane.layer,"hex":hex(texels)}),
                    )
                }
            };
            preview["resource"] = serde_json::json!(id.0);
            preview["label"] = serde_json::json!(self.graph.resources[id.0].name);
            preview["after"] = serde_json::json!(self.mapping[after]);
            preview["pass"] = serde_json::json!(self.graph.tasks[self.mapping[after]].name);
            preview["download"] = serde_json::json!(p.data);
            previews.push(preview);
        }
        report.previews.extend(previews);
        report.events.push(
            serde_json::json!({"type":"inspection","copies":self.points.len(),
            "fills":self.fills,"clobber":self.options.clobber,"isolated":self.options.isolate}),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn build() -> Result<(FrameGraph, Resource, Resource, [usize; 3]), String> {
        let mut g = FrameGraph::default();
        let data = g.resource("classification", Kind::Buffer { bytes: 64 }, false);
        let color = g.resource(
            "composite",
            Kind::Image {
                size: [192, 112],
                format: wgpu::TextureFormat::Rgba8Unorm,
                mips: 1,
                layers: 1,
            },
            false,
        );
        let a = g.storage_kernel(
            "classify",
            "@group(0) @binding(0) var<storage,read_write> data:array<u32>;
            @compute @workgroup_size(1) fn main(){data[0]=0x11223344u;}",
            &[data],
            [1; 3],
        )?;
        let shader = r#"
        @vertex fn v(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
            return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
        }
        @fragment fn normals(@builtin(position) p:vec4f)->@location(0)vec4f{
            let st=fract(p.xy/vec2f(48.,56.))*2.-1.;
            let n=vec3f(st,sqrt(max(0.,1.-dot(st,st))));
            return vec4f(select(vec3f(0.1),0.5+n*0.5,dot(st,st)<0.7),1.);
        }
        @fragment fn light(@builtin(position) p:vec4f)->@location(0)vec4f{
            let st=fract(p.xy/vec2f(48.,56.))*2.-1.;
            let n=vec3f(st,sqrt(max(0.,1.-dot(st,st))));
            let intensity=pow(max(0.,dot(n,normalize(vec3f(-0.4,-0.65,1.)))),2.);
            let albedo=mix(vec3f(0.08,0.58,0.98),vec3f(1.,0.36,0.1),p.x/192.);
            return vec4f(select(vec3f(0.025,0.05,0.1),albedo*(0.25+intensity),dot(st,st)<0.7),1.);
        }"#;
        let output = [ColorOutput {
            plane: color.plane(0, 0),
            blend: None,
            clear: Some(wgpu::Color::BLACK),
            resolve: None,
        }];
        let b = g.raster(
            "normals",
            Raster::fullscreen(shader, "v", "normals", &output),
        )?;
        let c = g.raster(
            "lighting",
            Raster::fullscreen(shader, "v", "light", &output),
        )?;
        g.depends_on(c, a)?;
        g.export(color)?;
        Ok((g, data, color, [a, b, c]))
    }
    #[test]
    fn rdg_probe_only_extends_the_selected_resource_version() -> Result<(), String> {
        let (g, b, t, [a, first, last]) = build()?;
        let before = g.compile(false)?;
        assert_eq!(before.culled.len(), 1);
        let probe = g.instrument(
            &[Probe::Image {
                after: first,
                plane: t.plane(0, 0),
            }],
            DebugOptions::default(),
        )?;
        let plan = probe.graph().compile(false)?;
        assert!(plan.culled.is_empty());
        let end = plan
            .passes
            .iter()
            .find(|p| Some(p.index) == probe.pass(last))
            .ok_or("lost consumer")?;
        assert!(end.dependencies.contains(&probe.pass(a).unwrap()));
        assert!(end.dependencies.contains(&probe.download(0).unwrap()));
        assert_eq!(g.compile(false)?.culled, before.culled);
        assert!(
            g.instrument(
                &[Probe::Buffer {
                    after: first,
                    buffer: b,
                    range: 0..4
                }],
                Default::default()
            )
            .is_err()
        );
        assert!(
            g.instrument(
                &[Probe::Image {
                    after: last,
                    plane: t.plane(1, 0)
                }],
                Default::default()
            )
            .is_err()
        );
        Ok(())
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    #[ignore = "requires a GPU"]
    fn rdg_checkpoint_pixels_and_unwritten_storage_are_inspectable() -> Result<(), String> {
        let r = crate::rdg::tests::renderer()?;
        let (g, data, color, [a, b, c]) = build()?;
        let probes = [
            Probe::Image {
                after: c,
                plane: color.plane(0, 0),
            },
            Probe::Buffer {
                after: a,
                buffer: data,
                range: 0..64,
            },
            Probe::Image {
                after: b,
                plane: color.plane(0, 0),
            },
        ];
        let mut expected = None;
        for fill in [None, Some(0xcd)] {
            let dbg = g.instrument(
                &probes,
                DebugOptions {
                    isolate: fill.is_some(),
                    clobber: fill,
                },
            )?;
            let (submission, mut report) = capture(|| {
                r.submit_graph(
                    dbg.graph(),
                    &[],
                    GraphBudget::default(),
                    QueuePolicy::Serial,
                )
            });
            let pixels = submission?.readback.ok_or("missing probe data")?.wait()?;
            let lookup = |i| &pixels[&dbg.download(i).unwrap()];
            assert_eq!(&lookup(1)[..4], 0x11223344u32.to_le_bytes());
            assert!(lookup(1)[4..].iter().all(|&v| v == fill.unwrap_or(0)));
            assert_ne!(lookup(0), lookup(2));
            assert_eq!(lookup(2).len(), 192 * 112 * 4);
            if let Some(last) = &expected {
                assert!(lookup(0) == last);
            }
            expected = Some(lookup(0).clone());
            dbg.attach(&pixels, &mut report)?;
            assert_eq!(report.previews.len(), 3);
            assert_eq!(report.previews[0]["pass"], "lighting");
            assert_eq!(report.previews[2]["pass"], "normals");
            assert_eq!(report.previews[1]["offset"], 0);
            if fill.is_some() {
                report.save_test("resource-versions")?;
            }
        }
        Ok(())
    }
}
