//! GPU pixel transfers for managed compute filters. The row pitch is part
//! of both the shader ABI and the copy, including subresources smaller than
//! one copy-alignment block. No host map is needed during rendering.
use super::*;

/// One mip of one layer in a 2D image.
#[derive(Debug, Clone, Copy)]
pub struct ImagePlane {
    pub(super) image: Resource,
    pub(super) mip: u32,
    pub(super) layer: u32,
}
impl Resource {
    pub fn plane(self, mip: u32, layer: u32) -> ImagePlane {
        ImagePlane {
            image: self,
            mip,
            layer,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Layout {
    pub size: [u32; 2],
    pub format: wgpu::TextureFormat,
    row: u32,
    mip: u32,
    layer: u32,
}
// Decode byte/255 with a fixed binary32 result. Scaling an intermediate
// directly with floating division lets fast math reassociate the next
// filter's multiply across a quantization boundary. Since 2^24 = 255*65793+1,
// n*65793 fits exactly in binary32. The missing n/255 at this scale is
// strictly over half and at most one ULP for every nonzero byte. Advance
// one ULP and subtract 24 exponent steps together. Clamp zero separately.
const UNORM8: &str = r#"
fn xrack_unorm8(word:u32)->vec4f{
    let v=(vec4u(word)>>vec4u(0u,8u,16u,24u)) & vec4u(255u);
    let scaled=bitcast<vec4i>(vec4f(v*vec4u(65793u)));
    let adjust=(24i<<23u)-1i;
    return bitcast<vec4f>(max(scaled-vec4i(adjust),vec4i(0)));
}
"#;

impl Layout {
    fn from(graph: &FrameGraph, plane: ImagePlane, output: bool) -> Result<(Self, u64), String> {
        use wgpu::TextureFormat as T;
        let desc = graph
            .resources
            .get(plane.image.0)
            .filter(|v| v.id == plane.image)
            .ok_or("foreign filter image")?;
        let Kind::Image {
            size,
            format,
            mips,
            layers,
        } = desc.kind
        else {
            return Err("expected single-sample image".into());
        };
        if plane.mip >= mips
            || plane.layer >= layers
            || plane.mip >= 32
            || size.contains(&0)
            || mips > 32 - size[0].max(size[1]).leading_zeros()
        {
            return Err("filter mip or layer is out of range".into());
        }
        if !(matches!(
            format,
            T::Rgba8Unorm | T::Bgra8Unorm | T::Rgba16Float | T::Rg16Float | T::R32Float
        ) || (!output && format == T::Depth32Float))
        {
            return Err(format!("unsupported filter image format {format:?}"));
        }
        let size = size.map(|v| (v >> plane.mip).max(1));
        let row = size[0]
            .checked_mul(if format == T::Rgba16Float { 8 } else { 4 })
            .and_then(|v| v.checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT))
            .ok_or("filter row pitch overflow")?;
        row.checked_mul(size[1])
            .ok_or("image exceeds shader addressing limit")?;
        let unit = u64::from(plane.layer) * u64::from(mips) + u64::from(plane.mip);
        Ok((
            Self {
                size,
                format,
                row,
                mip: plane.mip,
                layer: plane.layer,
            },
            unit,
        ))
    }
    pub fn bytes(self) -> u64 {
        u64::from(self.row) * u64::from(self.size[1])
    }
    fn words(self) -> u32 {
        if self.format == wgpu::TextureFormat::Rgba16Float {
            2
        } else {
            1
        }
    }

    // Both materialized transfers and fused programs use these exact bit
    // conversions. Keeping a vec4f in registers would skip format rounding.
    fn decode(self, lo: &str, hi: &str) -> Result<String, String> {
        use wgpu::TextureFormat as T;
        Ok(match self.format {
            T::Rgba8Unorm => format!("xrack_unorm8({lo})"),
            T::Bgra8Unorm => format!("xrack_unorm8({lo}).bgra"),
            T::Rgba16Float => format!("vec4f(unpack2x16float({lo}),unpack2x16float({hi}))"),
            T::Rg16Float => format!("vec4f(unpack2x16float({lo}),0.,1.)"),
            T::R32Float | T::Depth32Float => format!("vec4f(bitcast<f32>({lo}),0.,0.,1.)"),
            _ => return Err("unsupported pixel input".into()),
        })
    }

    fn encode(self) -> Result<(&'static str, Option<&'static str>), String> {
        use wgpu::TextureFormat as T;
        Ok(match self.format {
            T::Rgba8Unorm => ("pack4x8unorm(value)", None),
            T::Bgra8Unorm => ("pack4x8unorm(value.bgra)", None),
            T::Rgba16Float => ("pack2x16float(value.xy)", Some("pack2x16float(value.zw)")),
            T::Rg16Float => ("pack2x16float(value.xy)", None),
            T::R32Float => ("bitcast<u32>(value.x)", None),
            _ => return Err("unsupported pixel output".into()),
        })
    }

    #[cfg(xrg_live)]
    pub(super) fn round_trip(self) -> Result<String, String> {
        let (lo, hi) = self.encode()?;
        match self.format {
            wgpu::TextureFormat::Rgba16Float => Ok(format!(
                "vec4f(xrack_half_pair({lo}),xrack_half_pair({}))",
                hi.ok_or("missing half-precision channels")?
            )),
            wgpu::TextureFormat::Rg16Float => Ok(format!("vec4f(xrack_half_pair({lo}),0.,1.)")),
            // Keep the producer's rounded binary32 value across the join.
            // A plain inverse bitcast is folded before reassociation. Split
            // and restore the sign explicitly, including negative zero.
            wgpu::TextureFormat::R32Float => Ok(
                "vec4f(select(abs(value.x),-abs(value.x),bitcast<u32>(value.x)>=0x80000000u),0.,0.,1.)".into()
            ),
            _ => self.decode(lo, hi.unwrap_or("")),
        }
    }

    pub(super) fn kernel(self, dst: Self, source: &str) -> Result<String, String> {
        let load = self.decode("xrack_input[i]", "xrack_input[i+1u]")?;
        let decoder = if load.contains("xrack_unorm8(") || source.contains("xrack_unorm8(") {
            UNORM8
        } else {
            ""
        };
        let (lo, hi) = dst.encode()?;
        let mut store = format!("xrack_output[i]={lo};");
        if let Some(hi) = hi {
            store.push_str(&format!(" xrack_output[i+1u]={hi};"));
        }
        let [w, h] = self.size;
        let [x, y] = dst.size;
        Ok(format!(
            r#"
@group(0) @binding(0) var<storage,read_write> xrack_output:array<u32>;
@group(0) @binding(1) var<storage,read> xrack_input:array<u32>;
const input_size=vec2u({w}u,{h}u);
const output_size=vec2u({x}u,{y}u);
{decoder}
fn load_pixel(p:vec2i)->vec4f{{
    if any(p<vec2i(0)) || any(vec2u(p)>=input_size){{return vec4f(0.);}}
    let i=u32(p.y)*{}u+u32(p.x)*{}u;
    return {load};
}}
{source}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u){{
    if any(id.xy>=output_size) {{return;}}
    let i=id.y*{}u+id.x*{}u;
    let value:vec4f=filter_pixel(id.xy);
    {store}
}}
"#,
            self.row / 4,
            self.words(),
            dst.row / 4,
            dst.words()
        ))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Copy {
    pub buffer: Resource,
    pub texture: Resource,
    pub layout: Layout,
    pub to_image: bool,
}
impl Copy {
    pub fn from(pass: &Scheduled, task: &Task) -> Option<Self> {
        let (layout, to_image) = match task.program.as_ref()? {
            Program::ReadImage(layout) => (*layout, false),
            Program::WriteImage(layout) => (*layout, true),
            _ => return None,
        };
        let (texture, buffer) = if to_image { (1, 0) } else { (0, 1) };
        Some(Self {
            buffer: pass.uses[buffer].resource,
            texture: pass.uses[texture].resource,
            layout,
            to_image,
        })
    }
    pub fn record(
        &self,
        arena: &Arena,
        enc: &mut wgpu::CommandEncoder,
        private: Option<&wgpu::Buffer>,
    ) -> Result<(), String> {
        let texture = arena.texture(self.texture)?;
        let buffer = match private {
            Some(b) => b,
            None => arena.buffer(self.buffer)?,
        };
        let offset = if private.is_some() {
            0
        } else {
            arena.offset(self.buffer)
        };
        if self.layout.bytes() > buffer.size().saturating_sub(offset)
            || (private.is_none() && arena.byte_count(self.buffer)? != self.layout.bytes())
        {
            return Err("incorrect pixel transfer size".into());
        }
        let mut image = texture.as_image_copy();
        image.mip_level = self.layout.mip;
        image.origin.z = self.layout.layer;
        if self.layout.format == wgpu::TextureFormat::Depth32Float {
            image.aspect = wgpu::TextureAspect::DepthOnly;
        }
        let data = wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset,
                bytes_per_row: Some(self.layout.row),
                rows_per_image: Some(self.layout.size[1]),
            },
        };
        let size = wgpu::Extent3d {
            width: self.layout.size[0],
            height: self.layout.size[1],
            depth_or_array_layers: 1,
        };
        if self.to_image {
            enc.copy_buffer_to_texture(data, image, size);
        } else {
            // The native queue cannot see wgpu's pending initialization
            // tracker. Never expose uninitialized padding to a storage read.
            if size.width * self.layout.words() * 4 != self.layout.row {
                enc.clear_buffer(buffer, offset, Some(self.layout.bytes()));
            }
            enc.copy_texture_to_buffer(image, data, size);
        }
        Ok(())
    }
}

impl FrameGraph {
    /// Register a pixel transform and its two GPU transfers. Supply WGSL
    /// defining `fn filter_pixel(p:vec2u)->vec4f` using `load_pixel(vec2i)`,
    /// `input_size` and `output_size`. Out-of-bounds reads yield zero.
    /// Returns the kernel declaration ID. Compilation removes redundant
    /// transfers between compatible privately linked stages.
    pub fn image_filter(
        &mut self,
        name: &str,
        input: ImagePlane,
        output: ImagePlane,
        source: &str,
    ) -> Result<usize, String> {
        if name.trim().is_empty() {
            return Err("missing image filter name".into());
        }
        let (src, from) = Layout::from(self, input, false)?;
        let (dst, to) = Layout::from(self, output, true)?;
        let wgsl = src.kernel(dst, source)?;
        let prior = (self.resources.len(), self.tasks.len());
        let raw = self.resource(
            format!("{name} input rows"),
            Kind::Buffer { bytes: src.bytes() },
            false,
        );
        let result = self.resource(
            format!("{name} output rows"),
            Kind::Buffer { bytes: dst.bytes() },
            false,
        );
        let upload = self.pass(
            format!("{name} read image"),
            Pipe::Copy,
            [
                input.image.at(from..from + 1, Access::CopySrc),
                raw.all(Access::CopyDst),
            ],
            false,
        );
        self.tasks[upload].program = Some(Program::ReadImage(src));
        let pass = match self.register_kernel(
            name,
            &wgsl,
            &[result, raw],
            [dst.size[0].div_ceil(8), dst.size[1].div_ceil(8), 1],
            Some(source),
        ) {
            Ok(id) => id,
            Err(error) => {
                self.resources.truncate(prior.0);
                self.tasks.truncate(prior.1);
                return Err(error);
            }
        };
        let publish = self.pass(
            format!("{name} write image"),
            Pipe::Copy,
            [
                result.all(Access::CopySrc),
                output.image.at(to..to + 1, Access::CopyDst),
            ],
            false,
        );
        self.tasks[publish].program = Some(Program::WriteImage(dst));
        Ok(pass)
    }

    // Version the physical planes first. Only the XRG result can redirect
    // a shader input. A surviving texture consumer keeps its original store.
    pub(super) fn apply_row_plan(&mut self) -> Result<usize, String> {
        if !self
            .tasks
            .iter()
            .any(|p| matches!(p.program, Some(Program::ReadImage(_))))
        {
            return Ok(0);
        }
        let mut versions = BTreeMap::<(Resource, u64), Stored>::new();
        let mut reads = Vec::new();
        for (i, task) in self.tasks.iter().enumerate() {
            let ordered = task.keep || !task.dependencies.is_empty();
            if let Some(Program::ReadImage(layout)) = &task.program
                && let [source, rows] = task.uses.as_slice()
                && let Some(store) = versions.get(&(source.resource, source.range.start))
                && let Some(kernel) = self.tasks.get(i + 1)
                && matches!(kernel.program, Some(Program::Compute { .. }))
                && let Some(binding) = kernel
                    .uses
                    .iter()
                    .position(|u| u.access == Access::StorageRead && u.resource == rows.resource)
            {
                let src = &self.resources[source.resource.0];
                reads.push(UseRows {
                    shader: i + 1,
                    binding,
                    buffer: store.rows,
                    writer: store.pass,
                    facts: Facts {
                        imported: src.imported,
                        exported: src.exported,
                        dedicated: src.dedicated,
                        writer_ordered: store.ordered,
                        reader_ordered: ordered,
                        compatible: store.layout == *layout,
                    },
                });
            }
            for write in task.uses.iter().filter(|u| u.access.writes()) {
                // A later write to either representation creates a new
                // version. An unrelated mip or layer keeps the old version.
                versions.retain(|&(image, k), v| {
                    v.rows != write.resource
                        && (image != write.resource || !write.range.contains(&k))
                });
            }
            if let Some(Program::WriteImage(layout)) = &task.program
                && let [rows, target] = task.uses.as_slice()
            {
                versions.insert(
                    (target.resource, target.range.start),
                    Stored {
                        layout: *layout,
                        rows: rows.resource,
                        pass: u32::try_from(i).map_err(|_| "too many graph tasks")?,
                        ordered,
                    },
                );
            }
        }
        if reads.is_empty() {
            return Ok(0);
        }
        let decisions = compile_rows(&reads)?;
        let mut count = 0;
        for (read, forward) in reads.iter().zip(decisions) {
            if forward {
                self.tasks[read.shader].uses[read.binding].resource = read.buffer;
                count += 1;
            }
        }
        event(|| {
            serde_json::json!({"type":"xrg_rows", "candidates":reads.len(), "forwarded":count,
            "live":crate::RenderOptimizer::live_available(), "versions":reads.iter().map(|r|r.writer).collect::<Vec<_>>()})
        });
        Ok(count)
    }
}

struct Stored {
    pass: u32,
    layout: Layout,
    rows: Resource,
    ordered: bool,
}

struct UseRows {
    shader: usize,
    binding: usize,
    buffer: Resource,
    writer: u32,
    facts: Facts,
}

// Normalized edge facts. Only equality of the encoded row layouts matters.
// The host checks byte pitch, extent, mip, layer and format as a single key.
#[derive(Clone, Copy)]
struct Facts {
    imported: bool,
    exported: bool,
    dedicated: bool,
    writer_ordered: bool,
    reader_ordered: bool,
    compatible: bool,
}

impl Facts {
    fn key(self) -> usize {
        [
            self.imported,
            self.exported,
            self.dedicated,
            self.writer_ordered,
            self.reader_ordered,
            self.compatible,
        ]
        .into_iter()
        .enumerate()
        .fold(0, |v, (i, flag)| v | (usize::from(flag) << i))
    }

    #[cfg(xrg_live)]
    fn read(self, producer: u32) -> xrg_plans::graph::rows::Read {
        use xrg_plans::graph::rows::{Read, Store};
        Read {
            store: Store {
                producer,
                layout: 1,
                imported: self.imported,
                exported: self.exported,
                dedicated: self.dedicated,
                ordered: self.writer_ordered,
            },
            layout: u32::from(self.compatible),
            ordered: self.reader_ordered,
        }
    }
}

#[cfg(xrg_live)]
fn compile_rows(reads: &[UseRows]) -> Result<Vec<bool>, String> {
    let edges = reads
        .iter()
        .map(|r| r.facts.read(r.writer))
        .collect::<Vec<_>>();
    Ok(xrg_plans::graph::rows::forward(&edges)?
        .iter()
        .map(Option::is_some)
        .collect())
}

#[cfg(not(xrg_live))]
fn compile_rows(reads: &[UseRows]) -> Result<Vec<bool>, String> {
    Ok(reads
        .iter()
        .map(|r| tables::FORWARD_ROWS & (1u64 << r.facts.key()) != 0)
        .collect())
}

#[cfg(xrg_live)]
pub(super) fn portable_row_plan() -> Result<u64, String> {
    let mut edges = Vec::with_capacity(64);
    for index in 0u32..64 {
        let facts = Facts {
            imported: index & 1 != 0,
            exported: index & 2 != 0,
            dedicated: index & 4 != 0,
            writer_ordered: index & 8 != 0,
            reader_ordered: index & 16 != 0,
            compatible: index & 32 != 0,
        };
        if facts.key() != index as usize {
            return Err("invalid row key".into());
        }
        edges.push(facts.read(index));
    }
    let mut mask = 0u64;
    for id in xrg_plans::graph::rows::forward(&edges)?
        .into_iter()
        .flatten()
    {
        mask |= 1u64 << id;
    }
    Ok(mask)
}

#[test]
fn rdg_unorm_decoder_matches_every_binary32_channel() {
    for n in 0u32..=255 {
        let scaled = ((n * 65793) as f32).to_bits();
        let bits = scaled.saturating_sub((24 << 23) - 1);
        assert_eq!(bits, (n as f32 / 255.).to_bits(), "{n}");
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires GPU readback"]
fn rdg_unorm_decoder_preserves_all_rgba_and_bgra_bits() -> Result<(), String> {
    use wgpu::TextureFormat as T;
    let renderer = super::tests::renderer()?;
    let kind = |format| Kind::Image {
        size: [256, 4],
        mips: 1,
        layers: 1,
        format,
    };
    for format in [T::Rgba8Unorm, T::Bgra8Unorm] {
        let mut graph = FrameGraph::default();
        let src = graph
            .resource("packed channels", kind(format), false)
            .plane(0, 0);
        let dst = graph
            .resource("unpacked value", kind(T::R32Float), false)
            .plane(0, 0);
        let mut bytes = Vec::new();
        let mut reference = Vec::new();
        for row in 0..4 {
            for n in 0..=u8::MAX {
                let mut rgba = [0u8; 4];
                rgba[row] = n;
                if format == T::Bgra8Unorm {
                    rgba.swap(0, 2);
                }
                bytes.extend(rgba);
                reference.extend((f32::from(n) / 255.).to_le_bytes());
            }
        }
        graph.upload_image("ramp", src, bytes)?;
        graph.image_filter(
            "channel",
            src,
            dst,
            "fn filter_pixel(p:vec2u)->vec4f{return vec4f(load_pixel(vec2i(p))[p.y]);}",
        )?;
        let index = graph.read_image("float bits", dst)?;
        let submission =
            renderer.submit_graph(&graph, &[], GraphBudget::default(), QueuePolicy::Serial)?;
        let data = submission
            .readback
            .ok_or("missing channel readback")?
            .wait()?;
        for (i, (a, b)) in data[&index]
            .chunks_exact(4)
            .zip(reference.chunks_exact(4))
            .enumerate()
        {
            assert_eq!(a, b, "{format:?} channel {} byte {}", i / 256, i % 256);
        }
        assert_eq!(data[&index].len(), reference.len());
    }
    Ok(())
}
