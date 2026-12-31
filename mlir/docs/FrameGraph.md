# XRack render dependency graphs

Start with the [architecture overview](../../docs/architecture.md#render-dependency-graphs) or the [illustrated walkthrough in Chinese](../../docs/rdg.zh-CN.md) to follow a frame from declaration to submission. See the [coverage matrix and measured results](FrameGraphValidation.md) for reproducible checks and backend limits.

Use `xrack::renderer::rdg` for resource declarations, execution, and frame inspection. The [submission planner](../../crates/xrack-renderer-wgpu/src/rdg/submit.rs) and [native plugin layout](../../crates/xrack-renderer-wgpu/src/feature_graph.rs) use the same [graph](../../crates/xrack-renderer-wgpu/src/rdg/mod.rs). The forward, world and postprocessing stages bind their own declarations before the window combines their producer and consumer edges.

## Resource versions

```rust
use xrack::renderer::rdg::{Access, FrameGraph, Kind, Pipe};

let mut g = FrameGraph::default();
let input = g.resource("imported", Kind::Buffer { bytes: 4096 }, true);
let output = g.resource("filtered", Kind::Buffer { bytes: 4096 }, false);
g.pass("copy", Pipe::Copy, [
    input.all(Access::CopySrc),
    output.all(Access::CopyDst),
], false);
g.export(output)?;
let plan = g.compile(false)?;
```

A pass declares resources before recording. An entry with `keep = true`, an imported write or an exported version keeps its producers alive. Use `depends_on` for extra ordering edges. Each write replaces the version of its range. The compiler removes unused versions first, then orders live reads and writes and assigns reusable slots in execution order. Two live ranges that overlap in the same pass cannot alias.

Buffer ranges are in bytes. Single-sample color images use half-open ranges of `layer * mips + mip`. Use a separate declaration for each disjoint range or an entire resource with `all`. A read of an uninitialized region, a conflicting use in one pass, a foreign handle or a missing export fails compilation. Byte counts estimate payload size before driver alignment. They exclude imported objects and driver allocations.

## Submit a managed graph

Use [`Renderer::submit_graph`](../../crates/xrack-renderer-wgpu/src/rdg/external.rs) when the graph declares every command. The renderer lowers the declarations, tries eligible queue placements, allocates the live resources, creates bind groups and records the commands. The returned submission owns the extracted outputs and an optional asynchronous readback.

```rust
use xrack::renderer::rdg::{Access, FrameGraph, GraphBudget, Kind, QueuePolicy};

let mut graph = FrameGraph::default();
let data = graph.resource("values", Kind::Buffer { bytes: 256 }, false);
let result = graph.resource("doubled", Kind::Buffer { bytes: 256 }, false);
graph.upload_buffer("seed", data, 0, 3u32.to_le_bytes().repeat(64))?;
graph.storage_kernel(
    "double",
    "@group(0) @binding(0) var<storage,read_write> dst: array<u32>;
     @group(0) @binding(1) var<storage,read> src: array<u32>;
     @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) i: vec3u) {
         dst[i.x] = 2u * src[i.x];
     }",
    &[result, data],
    [1, 1, 1],
)?;
let check = graph.read_buffer("first word", result, 0..4)?;
graph.export_as(result, Access::StorageRead)?;

let frame = renderer.submit_graph(&graph, &[], GraphBudget::default(), QueuePolicy::Auto)?;
let buffer = frame.outputs.buffer(result).ok_or("missing output")?;
assert_eq!(buffer.size(), 256);
// Native test only. In an application, keep the readback and call poll().
let values = frame.readback.ok_or("missing readback")?.wait()?;
assert_eq!(values[&check], 6u32.to_le_bytes());
```

- [Transfers](../../crates/xrack-renderer-wgpu/src/rdg/transfer.rs) include buffer uploads, clears, copies and reads, and full-plane image uploads, copies and reads. Declare a plane with `image.plane(mip, layer)`. Image payloads use tight rows on the caller side. The executor handles GPU row alignment, batches live uploads and uses one map request for all downloads. Readback keys are declaration indices. A terminal `export_as` records the external access and forbids subsequent uses in this graph.
- [Shader inputs](../../crates/xrack-renderer-wgpu/src/rdg/managed/mod.rs) associate each reflected `(group, binding)` with a resource, byte range, image plane or sampler descriptor. `dispatch_shader` accepts direct and indirect work. `raster` accepts vertex streams, indices, indirect arguments, color outputs, depth and resolve targets. Encoder preparation and pass merging use the same declared resources. A manual callback cannot be part of a sealed submission.
- `GraphBudget::transient` bounds placed heaps plus ordinary slots, `compute` bounds additional private queue storage and `transfer` bounds aligned upload and download storage. The latter two count payload bytes. An unconstrained graph can spend more primary storage to shorten a queue dependency. A zero compute budget keeps the graph on the primary queue. `total` bounds the sum for a submission. The planner reserves the padded transfer ranges and the selected private scratch before it places transient resources. If the selected set exceeds the total, it computes the remaining budget under the primary plan and retries a narrower set when possible. `exec.allocation()` and `submission.allocation` report all four components. This is an active payload limit. It excludes imports, idle heap blocks, opaque driver overhead and other in-flight submissions.
- For repeated rendering, retain `renderer.prepare_graph(&graph, budget)?`, bind imports and call `submit_managed`. Change an upload with `update_upload` and take its completion with `take_readback`. Consume the executor with `submit_and_extract` to retain its exported handles. `submit` accepts the callbacks of a partially managed graph.
- The [schedule cache](../../crates/xrack-renderer-wgpu/src/rdg/overlap/routes.rs) compares the full lowered topology, including ranges, access modes, dependencies, ownership, terminal states, capabilities and limits. It retains at most 32 schedules per device lane. It rebinds resource generations, transition aliases, debug labels, programs, grids and payloads on every hit. A change in shader cost can keep the same legal order but gets a separate GPU trial.

### Preparing a graph off the calling thread

On native targets, `renderer.prepare_graph_async(graph, budget)?` starts preparation on the shared setup pool. Await the returned `GraphSetup` or call `try_take()` once per frame while the previous graph remains active. An empty result means work is pending. A successful result is consumed once. Dropping the request discards a late result. Work already executing inside a driver may finish. Imports, upload edits and queue submission remain under the caller's control. The synchronous and asynchronous methods invoke the same graph compiler.

## Whole-frame XRG

The [frame pass](../lib/Dialect/XRG/Transforms/PlanFrame.cc) operates on [typed SSA declarations](../include/xrack/Dialect/XRG/IR/XRG.td). The [range validator](../../crates/xrack-renderer-wgpu/src/rdg/compiler.rs) lowers one consistent set of versions for the compiler and the device executor.

| Operation | Contract |
| --- | --- |
| `xrg.resource`, `xrg.view`, `xrg.access` | Descriptor identity, half-open range, payload and read/write mode |
| `xrg.history` | Imported or exported resource and its final writer set |
| `xrg.barrier` | Order-only constraint between live tasks. It cannot make a dead write observable. |
| `xrg.profile` | Retired task duration in nanoseconds. A full latency profile is required to change the critical-path ranking. |
| `xrg.queue` | Issue order, eligible lane, earliest ready time, downstream cost and optional fusion source |
| `xrg.alias` | Two owners in the same storage class whose complete queue clocks allow reuse |
| `xrg.variant` | Candidate span, logical read and write coverage, allocation and wait counts |

Use `graph.frame_ir(async_compute, costs)?` in a live build to inspect the input and scheduled MLIR. The host interns disjoint views split at every access boundary. XRG checks each export against the final writer of each such view, rejects overlaps and requires complete coverage unless the missing range was imported. A candidate with no profile uses unit costs. Only submitted captures show the actual queue selection. The executor validates dependency levels, pinned boundaries and physical slot retirement. A replayed placement still needs the current device's binding and transfer checks.

The window, screen lighting, bound forward and resident world layouts run the pass on a cache miss. Completed commands keep their recorded position. The window exposes pending whole-target draws and complete screen-lighting regions for motion. Physical slot ownership adds ordering edges before these regions are linked. Display jobs, upload/draw pairs and stage markers stay fixed. Compatible resources use the compiler's slot predecessor chain. Mask-only 2D submissions can still use the precompiled table. Portable builds use the exported policies and schedules without loading the desktop compiler.

## Scene and window submissions

[Resident world plans](../../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resources.rs) supply the ordered compute and copy work, then contribute their raster buffer bindings to the actual forward pass. A view resize invalidates dependent Hi-Z layouts. The reduction writes the active byte range of the interval pyramid and culling reads that range. Animation, visibility, light grids, voxel injection, probe propagation and indirect arguments appear when present in the selected world program. Previously encoded commands keep their order.

The [window planner](../../crates/xrack-renderer-wgpu/src/rdg/window.rs) links each view to its actual HDR and glow inputs. [Owned scene packets](../../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/deferred.rs) carry render and compute state, descriptor bindings, draw and dispatch arguments, bundles and timestamp indices. The renderer reserves timestamps in the originating scope. The [scene recorder](../../crates/xrack-renderer-wgpu/src/rdg/scene.rs) applies the compiler permutation to complete, movable regions and records weighted batches. Every raw encoder prefix stays in its original position. Native reconstruction, foreign callbacks and occlusion queries preserve their boundaries. A raw escape materializes that open pass once.

The depth prepass, AO, shadow passes, forward raster, triangle preparation, light clustering and screen lighting can defer their pass bodies. A redrawn retained viewport also uses this path. An unchanged viewport returns its existing image. The built-in world producer supplies the compiled positions of its visibility, depth pyramid, skinned geometry, particles and radiance commands. One CPU packet can implement several logical passes. Raw pre-color callbacks remain explicit boundaries. Only a completely matched sequence that declares its inputs, outputs and physical reuse edges can move. Native copies, partial matches and timed probe boundaries stay ordered. An earlier view seals its pending [Bloom](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/mod.rs) and display before its scratch can be reused. The final view can supply a separate Bloom suffix and display job. Each suffix validates its image handles, roles and extents. The worker may finish batches out of order and always submits them in the verified order. The synchronous capture path can consume the same plan.

`renderer.pending_window_graph()` returns the plan between window preparation and dispatch. `recorded` marks already encoded work. A pending pass can still have a fixed position. `XRACK_RDG_SCENE=0` disables scene transcription for comparisons. `XRACK_RDG_PARALLEL=0` forces serial recording, while `XRACK_RDG_PARALLEL=1` requests two recording batches. Leave the variables unset for normal scheduling. The planner preserves branches and joins live exits before a later consumer.

Repeated whole-attachment writes use [XRG scheduling](../lib/Dialect/XRG/Transforms/Schedule.cc) in a live build. Precompiled builds walk the same versions backwards from the final physical targets and their sampled inputs. Each full deferred clear starts a new version. A read keeps the version it sampled alive. The last version of every target escapes to the window or a cache. Only unused intermediate versions disappear. The worker maps retained jobs back to their original payloads. Recorded prefixes, partial writes, array views and native diagnostic mode retain their declared draws.

For unprofiled recording on a host without a live compiler,
[`@recording_key`](../lib/Dialect/XRG/Transforms/Policy.mlir) ranks ready
work by bytes retired, bytes claimed and depth within a recording region.
Depth breaks ties when both byte counts are zero. The runtime uses the same
hazards, fixed commands, region boundaries and packet checks as the live
planner. `xrg_recording.planner` reports `live` or `precompiled`. Only the
live path produces a separate `xrg_variant` and proposed slot predecessors.
The precompiled path verifies physical lifetimes locally.

When screen-space lighting is disabled, an ordinary forward view still contributes its color and depth bindings. A direct output connects to Canvas without a synthetic display draw. If the tone map samples the forward output, that transform owns the next version. The synchronous offscreen path uses the same identity map. When capturing a snapshot, its readback names the actual texture and the padded destination byte count.

The [painter packet](../../crates/xrack-painter/src/renderer/wgpu/worker.rs) describes logical groups of uploads, target draws, clips, image and glyph sampling, filters and blur intermediates. Repeated uploads to one texture share a declaration within a packet. A later submission stage retains its own write. The catalog matches textures by handle across views, masks, layer draws and Canvas. It records the active byte ranges of layer geometry. A group can expand into multiple physical commands, and independent draws can share a hardware pass. External image handles and unregistered extensions keep explicit boundaries. Empty submission stages can carry ordering edges without issuing draws. A 2D light table is a transfer followed by a sample in the same draw job. Rejected draws allocate no table. The worker shares the verified slots across draws, keeps at most 2 MiB of tables per cached layout and borrows larger tables for one recording.

### Mapping a recorded command to its passes

The [forward binder](../../crates/xrack-renderer-wgpu/src/scene3d/draw/lighting.rs) can leave the position of a full AO refresh to the window compiler. Depth, evaluation, filtering and a single shadow writer form two branches with a common forward consumer. Cached AO, incremental history, atlas updates that require a copy, world callbacks and timing resolves keep the corresponding boundaries. The grid clear, classification and copy to the light uniform have distinct logical IDs. A triangle batch also retains its mask clear and the three dispatch IDs.

The recorder matches typed producers to unique declarations and checks their actual operations. The window compiler ranks logical passes. Within each contiguous run, the first dispatch sets the rank of a combined packet. Its remaining dispatches keep their relative order. The executor rechecks every hazard after grouping and recalculates slot ownership when the proposal changes. An invalid grouping keeps the declared order. Compare the `xrg_variant` proposal, the `xrg_recording` order with its `packet_adjustment` flag and the `scene_recording` swaps. An eligible pass may have only one legal position.

[Compute chains](../../crates/xrack-renderer-wgpu/src/rdg/kernels.rs) retain the pipeline layout, launch grid and reflected arguments through recording. AO parameters are immutable for a view. The first materialized group creates the uniform once, including when two recording workers consume it. An abandoned view needs no uniform allocation. An inspection that tracks physical handles can materialize the uniform earlier.

Each resident AO entry can retain one immutable parameter block and the
last binding for each of the two dispatches. A hit requires the same device,
identical parameter bytes, a matching layout and identical views at every
binding. A change creates a new binding, leaving any previously recorded
packet intact. Recycling an entry for another view reuses the filtered
buffer only on a full overwrite at the same resolution. The renderer holds
at most three such entries. Discarding the resident maps drops their cache.
The frame still includes the logical parameter size in its storage charge.

Each movable region starts at a packet boundary. The recorder checks that the region is complete, indexes its packet positions once and applies the same permutation to the CPU trace. Multiple logical passes may refer to the same packet. A missing packet, a duplicate, a gap or a move across an encoder boundary fails validation.

The [Bloom tile compiler](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/tiles/mod.rs) can replace extraction and one or more reductions with a single dispatch. A split kernel produces separate packets. Both arrangements keep the original logical pass IDs. The window checks the sequence against the portion of the pyramid preceding the display job's raster suffix. A timestamp resolve ends the current batch. It does not make the entire pyramid ineligible for deferred recording.

### Scheduling scene producers on two queues

`Renderer::set_scene_queue_policy` applies to subsequently prepared windows and snapshots. `Auto` observes a repeated shape before preparing the candidate. It compares the complete GPU interval, including the input snapshot, primary work, synchronization and publication. A retained primary decision can skip the split until the next probe. A missing device capability, incomplete packet, load of prior depth contents or unknown encoder boundary keeps the original commands. The `Serial`, `Overlap` and `GraphicsFirst` policies are useful for comparisons. Read `scene_queue_stats()` after the submission callback. A positive count of independent submissions does not establish simultaneous GPU work.

| Work on a private queue | Independent primary work | First consumer |
| --- | --- | --- |
| Full AO evaluation | One shadow depth pass | The selected AO filter, including a specialized window |
| Forward+ mask classification | A depth pass | Copy into the light uniform |
| Resident triangle classification | A depth pass | Ordered prefix scans, then index emission |

The [scene executor](../../crates/xrack-renderer-wgpu/src/rdg/scene_queue/mod.rs) carries immutable bindings through the window handoff. Every original encoder prefix precedes the corresponding snapshot. A full AO writer defines the header, padding and every sample. Only its depth and parameters need an initial copy. Incremental history and partial dispatches keep their normal preservation rules. Mask aggregation uses bounded workgroup storage. Independent DX12 compilation uses a dynamic DXC library already loaded on the process for DXC configurations and keeps FXC available for installations without DXC.

The original recording proposal remains visible under `planned submission`. Inspect `submission` for the final logical queue assignments and cross-queue dependencies, and `queue submission` for each independent interval's private storage and physical commands. An original compute timestamp pair that spans a split brackets the fork and join on the primary queue. Use the calibrated queue samples for individual durations and overlap.

## Executable regions and shader reflection

The [forward region](../../crates/xrack-renderer-wgpu/src/scene3d/screen_lighting/forward.rs) checks the final XRG or GPU-selected order before recording geometry, occlusion and shadows. Clean AO data enters as a read-only import. Its depth and visibility buffers, the opaque view's five surface bindings, and the reflected screen-lighting readers share resource IDs. The shadow cache reports the depth layers and packed buffer byte ranges it actually changed. These bind before the forward draw without moving any already recorded work. A cached shadow layer has no new write. Host work that exposes only ordering constraints keeps control edges. Split AO reads and writes the raw map explicitly. A softness-only update reads the prior raw map. The grid packet includes the mask clear, classification and a copy to the uniform tail only on a rebuild. Matching positions, range, count and grid transform let a lighting edit preserve the masks. Eligible GPU grids can compare their order relative to late AO. The existing light grid policy still controls whether classification runs on the GPU. Set `XRACK_LIGHT_GRID=gpu` to request it on a supported device for eligible animated light sets.

The [resident geometry layout](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/indices.rs) names mesh data, remaps, depth intervals, masks, index streams and indirect arguments. Reused packets only contribute their draw inputs. Checked independent rebuilds share a compute pass, dispatching the classification for all packets, then prefix scans and index emission.

The [screen lighting region](../../crates/xrack-renderer-wgpu/src/scene3d/screen_lighting/frame.rs) consumes this prefix and adds the concrete SSR and GI program, including shared traces, denoising and attachment versions. It either records the selected layout or uses independent imported targets when a view lacks a checked prefix. The cache reuses the physical layout across changes to weights and receiver specialization when the attachment descriptors, selected order and dependency structure are unchanged.

The [display graph](../../crates/xrack-renderer-wgpu/src/scene3d/display_graph.rs) declares the compatible Bloom pyramid, display transform and FXAA input before recording the first screen-lighting draw. Its slot assignment drives the actual textures borrowed by the two consumers. An editable display retains its Bloom head. After its last lighting read, the private single-sample opaque radiance attachment can hold the tone-mapped FXAA input of the same format and size. This works even with a half-resolution SSR and GI trace. The display draw writes a new version before FXAA reads it. Focus, image plugins, temporal or progressive samples, reconstruction, incompatible sample counts and a changed source keep their own storage. The renderer verifies the actual HDR view and outstanding display leases before lending any slot.

Compile a [`ShaderInterface`](../../crates/xrack-renderer-wgpu/src/rdg/reflection/mod.rs) from WGSL or from a validated Naga module. Use `entry(name)` to select one entry point, including accesses in called functions. `FrameGraph::reflected` takes a mapping from reflected group/binding pairs to declared versions and a list of color outputs with their load flags. It handles compute and fullscreen fragment stages with resource-free vertex shaders. Binding formats and detailed pipeline compatibility remain subject to device validation. Samplers carry no storage. Use `FrameGraph::reflected_ranges` to map each binding to a resource and a half-open range. Buffer offsets count bytes. Images use the same layer and mip numbering as `Resource::at`. The shader supplies the access mode, and compilation checks bounds. The caller must prove the range covers every address in the dispatch. Vertex buffers, copies and external side effects still need explicit declarations.

[GpuWorld visibility](../../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/visibility.rs) uses the complete shader source for both pipeline creation and reflection. Actor bin counts occupy the tail of the visible index buffer. Meshlet marks and prefixes update separate counter words. The compiled subgraphs specify the bindings and dispatch order for parallel compaction. World-owned storage remains imported. The controller compares a single compute pass with separate passes, keeping a dispatch boundary between dependent kernels in either case. Native mode keeps separate passes. The ignored GPU test `benchmark_visibility_passes` compares both paths with the serial reference and reports GPU timestamps for repeated dispatches.

Use `Kind::Attachment` for private or imported single-view depth and color targets with an explicit sample count. A loaded attachment or a read-modify-write storage binding requires initialized contents. Use `resolve_color` for the same-pass write into a single-sample output. Adjacent intervals on the same resource with equal before/after states are coalesced.

The [compute chain](../../crates/xrack-renderer-wgpu/src/rdg/kernels.rs) maps each kernel binding to one resource. It drives reflection, immutable schedule creation, actual bind groups and physical capture from that mapping. The cache holds up to eight descriptor shapes per chain and retains no GPU resources. Full AO, incremental AO and GPU directional shadow fitting share this implementation.

Use `RenderFeatureGraph::dispatch_wgsl` to declare a storage-only compute kernel with group-zero binding names, a dispatch grid and a scheduling weight. Reflection checks binding kinds, payload sizes and reachable reads and writes. The renderer owns pipeline preparation and dispatch. Each output is cleared before the first use. Consecutive kernels share one compute pass if every clear can be hoisted without clobbering earlier bindings. A native callback or overlapping allocation ends that batch. For an application-owned callback use `prepare` and declare its inputs and outputs explicitly. `storage_slice` permits reusing a larger allocation while the shader sees exactly the logical length. Access slices with `storage_binding`.

A full renderer cache trim releases motion state, ray histories, acceleration structures and queued work buffers tied to a view. Compiled ray programs remain available. The ray history key tracks live item texture versions, selected native extension registrations, the authored extension revision and the captures they read.

The [managed plugin regression](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/dispatch.rs) demonstrates three live kernels, a dead kernel, a 512-byte scratch limit, a mandatory alias cut and GPU readback.

### Declaring a viewport feature with the RDG API

Inside `RenderFeaturePlugin::declare`, obtain a normal `rdg::FrameGraph` with
`feature.passes()`. Declare texture planes, buffer ranges, transfers, registered
shaders and raw callbacks on this graph. In the [viewport example](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/mod.rs),
`feature_graph_executes_registered_views_and_scoped_native_callbacks` samples
mip 1, writes bytes 256 through 271 and uses that exact range in a callback.
The registered dispatch runs in the viewport encoder. A raw pass calls
`prepare` with the declared views, and forms an ordering boundary.

Declare all these operations before any `color_pass`. These final callbacks
run in order, consume viewport color and expose their declared read-only
bindings to `execute`. For a viewport capture, list the attachment in
`captures()` and import it with `capture_texture`. The descriptor must
match the supplied single-sample texture. Use `FeatureResources::texture_view`
and `storage_binding` inside a callback to retrieve just its declared views.
Use `plan()` to inspect the producer schedule and `scratch_limit` to bound it.
Registration checks the capture list and binding declarations. A plugin
chooses one declaration API per registration. The original named-storage
and built-in feature APIs remain supported.

The plugin returns its result through viewport color. Standalone submissions
own exports, readbacks and independent queue policy. Explicit scene callbacks
remain ordering boundaries in the enclosing frame.

## Linking regions and retaining outputs

Use `FrameGraph::link(scope, &child, &[(local_import, parent_version)])` to assemble a frame from feature declarations. It remaps explicit dependencies, exact ranges and discards. Unbound imports stay external. A child export is an available result. Export only the required final outputs from the assembled graph, so unused intermediate branches can be culled. A discard invalidates the written attachment ranges. Each affected layer and mip must be written before its next read. Other subresources keep their prior versions. `dedicate` excludes a private allocation from aliasing.

`Handoff::build` preserves the command order and the predecessor's physical slots. It rejects a layout that would require rebinding a live local slot. For distinct Bloom and lens-flare pyramids, the [highlight planner](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/paired/mod.rs) prepares the legal extraction and paired-mip layouts alongside the lighting layout. The GPU controller can then select a prepared variant without moving its measurement outside the actual highlight passes. The host checks the source, dimensions, mode and retention at use. Capture includes overlapping region and combined layouts. Do not add their byte counts.

### Cross-frame resources

Use `FrameGraph::history` to import retained data and `frame_input` for an input that the caller allocated for the current frame. A child history cannot be bound to a transient parent slot. `HistoryResources::advance` validates and publishes one complete generation of private, exported textures and buffers. Duplicate names, a borrowed handle, a failed export or a generation over the supplied byte limit leave the prior generation intact. `import` adds a history binding only on the original device and with the requested descriptor. Seed a new result after a resize or a device change. Queued readers can finish using their prior handles.

The scene graph classifies cached AO data, shadow atlas storage and resident geometry separately from per-frame inputs such as a projection or AO uniform. `Plan::memory()` describes a logical graph. Several declarations can identify the same retained data in different views. The sums for history and external resources are logical sizes and are excluded from the scene scratch target.

### Frame memory policy

`Renderer::set_scene_budget(GraphBudget { .. })` affects subsequent scene submissions. `Renderer::scene_memory()` returns the last submitted view group's accounting. Read it after the completion callback for worker submissions. The default uses normal slot reuse. Setting a transient or total target lets the [view allocator](../../crates/xrack-renderer-wgpu/src/rdg/heap/scene.rs) consider physical heap placement under pressure. Use `set_scene_budget(GraphBudget::default())` to restore ordinary placement.

* The mandatory charge includes ordinary image and buffer slots and frame inputs. Placed images replace their slot estimates with actual driver heap sizes. A block lent to another view in this submission is counted once. The transfer counter measures bytes copied.
* The transient and total limits are targets for mandatory work. When a lossless plan cannot meet a target, the primary renderer still produces the frame, reports `over_target` and suppresses extra compute storage. The independent queue is admitted only within the remaining total, compute and transfer allowances across all branches. The explicit `submit_graph` API retains hard allocation limits.
* The lighting composite ends the first image lifetime. Only private pyramid levels can then reuse its bytes. The retained head, externally visible results, histories, unsupported formats and already shared logical slots stay out of this placement. A subsequent view can borrow an identical allocation from the preceding sealed view. Each activation has fresh wrappers, explicit ownership barriers and defined initial contents. The last queue submission, including the display tail, owns the leases until retirement.

## Native placed images

`HeapArena::new` checks actual Vulkan or DX12 allocation requirements for private textures, mip chains, arrays and multisampled attachments. The [native format table](../../crates/xrack-renderer-wgpu/src/rdg/heap/formats.rs) covers 44 device-dependent color and depth formats. Depth formats include `Depth16Unorm` and `Depth32Float`. A first partial clear or whole-plane upload defines only the selected planes. The [activation stream](../../crates/xrack-renderer-wgpu/src/rdg/heap/stream.rs) initializes remaining planes after the ownership barrier. A first storage write or MSAA resolve requires initialization of the whole new owner. `PlacedSlot::initialize` reports these extra clears. A resolve target is reserved from the earliest start of the merged render pass. A native compute snapshot can read an already active image when a later primary use retains ownership through the interval.

Dedicated resources, exports, incompatible formats and independently produced images without a primary activation stay outside that placement. Vulkan checks memory type intersection, dedicated allocation requirements and alias support. DX12 uses placed render targets. `HeapReport` separates driver heap sizes from ordinary wgpu payload estimates. The allocator compares lifetime chains with aligned suballocation inside the largest image. Live images can use disjoint byte ranges in one heap. A byte-range owner map introduces dependencies when ownership changes.

Use `HeapArena::submit_images` for color and depth clears, fullscreen draws with sampled inputs, depth testing, a declared final resolve and padded single-sample readback. For a texture with `m` mip levels, `image.at(layer * m + mip..layer * m + mip + 1, access)` selects one plane. A clear can span several planes. Draw targets and readbacks select one plane. A sampled binding may select consecutive mips in one layer or complete consecutive layers. The executor rejects a range that cannot be represented by a single view. Commands are indexed by the original graph. The executor checks the task's read and write set before submission, owns all temporary views and never gives an application direct access to aliased storage. The unsafe `submit` entry is only for custom command recording that can prove the invariants in its safety contract.

Adjacent typed draws use the same attachment and load rules as `BatchPlan`. They can fold a clear into the first draw, retain read-only depth, switch sampled bindings and finish with a resolve. The first load operations and final store operations apply to the entire run. The allocator can delay a split release to the end of a draw group. The first activation of the next owner is fixed. The capture reports last use, scheduled release and acquisition separately. Physical owner changes, scheduled split releases and explicit `heap.cut_before(pass)?` calls preserve boundaries. The unsafe recorder always receives one callback per logical task.

The arena is consumed on submission. It splits the command stream at owner changes and retains native objects through GPU retirement. Independent intervening work enables a Vulkan event pair or a DX12 BEGIN_ONLY/END_ONLY transition. Consecutive owners use an immediate handoff. Imported resources and external lifetimes are never assumed to be temporary.

Use `renderer.submit_image_graph(&graph, &inputs, &commands, budget)` for a typed image submission. The renderer automatically chooses eligible native heaps, validates the entire packet, places split transitions and groups compatible draws. The result contains a submission index and a `HeapReport`. Declare external objects with `rdg::ImageInput::Texture(id, texture)`, `Buffer(id, buffer)` or `Frame(id, &frame)`. A frame import must be read-only and retains its viewport lease through retirement. Duplicate or missing live bindings, storage overflow and inconsistent commands fail before submission. The diagnostic `native` optimizer mode uses ordinary slots and keeps draw boundaries. General wgpu resources outside this executor still use wgpu synchronization.

Both `submit_graph` and fully managed retained layouts can combine native image placement, [buffer suballocation](../../crates/xrack-renderer-wgpu/src/rdg/heap/buffers.rs), merged draws and multiple compute intervals. Buffer views preserve alignment, binding length and the byte offsets of copies, vertex, index and indirect commands. Co-bound resources within one usage scope remain distinct. The report includes per-range offsets and alignment, the backing allocation and first and last uses. It distinguishes buffer savings from driver-reported image heap requirements. Imports, dedicated allocations and extracted outputs retain separate ownership.

The [device pool](../../crates/xrack-renderer-wgpu/src/rdg/heap/pool.rs) keeps at most 32 idle native blocks with a default limit of 64 MiB. `device.compute_lane().set_heap_cache_limit(bytes)` changes that limit. Zero trims the idle pool and disables retention. `heap_cache_stats()` reports leased and idle bytes, hits, misses and evictions. `HeapReport::recycled_bytes` measures reuse for this submission. A reserved block cannot return before every submitted fragment has retired. Vulkan leases match allocation size and memory type. DX12 leases match size and alignment in a render-target/depth-only heap. Each recording creates fresh placed resources, initial transitions and synchronization objects. The [Vulkan memory aliasing rules](https://docs.vulkan.org/spec/latest/chapters/resources.html#resources-memory-aliasing) and [DX12 alias activation rules](https://learn.microsoft.com/en-us/windows/win32/direct3d12/memory-aliasing-and-data-inheritance) apply even when no previous contents are needed.

A retained arena with native aliasing or suballocated buffers rejects raw callback encoding through `arena()`. Use the managed submit methods so every heap cut, binding offset and retirement callback runs. Opaque callbacks retain ordinary storage and cannot be captured for GPU replay.

## Shared immutable expressions

Use [`rdg::CommonGraph<K, D>`](../../crates/xrack-renderer-wgpu/src/rdg/common.rs) when independent features describe pure computations on the same immutable versions. Every call to `import` creates a new version. Reuse that ID for readers of the same snapshot. Create a fresh ID after a write, a resolve or a different viewport. The kernel key includes all parameters, sampler state and shader semantics. The descriptor key includes result format, extent, sample count and usage.

```rust
let mut values = rdg::CommonGraph::default();
let depth = values.import(("depth", size));
let a = values.pure("unproject", ("xyz", size), &[depth])?;
let b = values.pure("unproject", ("xyz", size), &[depth])?;
let plan = values.compile(&[a, b])?;
assert!(plan.shared(a, b));
```

[The XRG compiler](../lib/Dialect/XRG/Transforms/Images.cc) folds equal expressions and preserves ordered operands. The runtime-only path loads an exact [precompiled graph](../../crates/xrack-renderer-wgpu/src/rdg/tables.rs) or executes the declared inputs individually. `producer(id)` returns the surviving value and `order()` lists operations in dependency order. `used_mlir()` includes both live and precompiled results.

### Generating a multi-target fragment shader

[`rdg::FragmentGraph`](../../crates/xrack-renderer-wgpu/src/rdg/fusion.rs) takes a common WGSL helper library and ordered calls from the same pixel position. Declare a boolean guard and a terminal shading call for each output. The compiler canonicalizes reachable expressions, emits shared values once, preserves guards around terminal calls and flattens named result structures into color locations. A terminal may return one `vec4f` directly or a structure of `vec4f` fields. Use `uv()` to request the vertex shader’s `@location(0) vec2f` interpolation alongside `position()`. A false guard returns zero. The compiler rejects writes, atomics, discard, unsupported uniformity requirements and excess targets. The caller must prove that the sample grids and immutable inputs match and that intermediate helpers can be evaluated eagerly.

[Bloom and flare](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/paired/mod.rs) can use different thresholds, channel modes, gain and knee parameters while sharing the same four HDR samples. The generated shader retains the exact texel loads at even extents and the original interpolated UVs at odd extents. The device must support two RGBA16F attachments. Matching extraction settings retain the existing shared-prefix policy.

The compiler pairs compatible reductions and reconstructions on equal grids. Quality, load mode, format and sample count must agree. For five Bloom levels and three flare levels, shared extraction needs 13 passes. Pairing the outer rung takes 11 passes. Pairing both common rungs takes 9. At 1920×1080 these require 9,672,000, 10,708,800 and 10,968,000 bytes of isolated texture payload respectively. `XRACK_RDG_HIGHLIGHT_EXTRA_BYTES` limits the extra live mips over shared extraction. The default is 8 MiB. The controller times the whole candidate chain and checks the surrounding frame. Explicit XRS tile settings retain control of eligible prefixes.

`FragmentGraph::pair_filter` links a pure two-argument texture and UV function for two outputs. `FusedFragment::cost` reports static expression counts, texture sites and peak live values in 32-bit words. These estimates rank candidates before timing. Driver register allocation and loop trip counts still require device measurements.

SSR and SSGI use this generator with a four-target budget. If generation fails the two independent entries remain available. Use `Renderer::screen_pipeline_coverage()` for screen lighting draw requests, hits, first-use creation, prewarmed hits and late variants. The optional XRS worker prepares alternate trace pipelines. These counters cover the lighting pipeline cache, excluding other passes and driver-internal caching.

## Scheduling to a memory budget

Use `g.compile_packed(false, Some(bytes))` to inspect a single-queue schedule or `rdg::Arena::packed(device, &g, Some(bytes))` to allocate it. A limit of `None` still enables scheduling. The ordinary `compile` and `Arena::new` methods retain declaration order. Native plugin registration uses packing after XRG or the declared dependencies supply a legal starting order, unless `XRACK_RENDER_OPTIMIZER=native` is selected.

[Policy.mlir](../lib/Dialect/XRG/Transforms/Policy.mlir) determines the search strategy, ranking of partial schedules and comparison of verified allocations. The [host implementation](../../crates/xrack-renderer-wgpu/src/rdg/packing.rs) enumerates legal successors, binds physical storage and enforces queue retirement. The same compiled policy applies to live and precompiled graphs.

For up to 64 live passes and 256 declared resources, the beam search retains at most 12 partial schedules. Live builds try the [XRG ready list](../lib/Dialect/XRG/Transforms/PlanFrame.cc) before expanding that search. Reaching the storage bound lets the compiler skip the remaining search when there is no timing or pass-merging objective.

On wider graphs both builds can use the precompiled XRG release ranking from `@order_search` and `@release_key`. The policy favors reductions in live bytes and then the amount of private storage that can retire. The host estimates these values in the initial order and verifies the actual placement. A live build can accept this first result directly for an unprofiled single queue if the plan proves minimum storage and has no outstanding merge comparison. The viewer reports the savings as `xrg_storage_bound`. Otherwise the live compiler evaluates the typed frame IR. A GPU profile, an independent lane or a merge comparison keeps the full scoring path.

Every candidate goes through exact lifetime placement. Color callbacks, explicit side effects and writes to imports remain at their original boundaries. The single-queue planner also tries to bring loaded attachments back to their preceding writers, even when the original order already meets the storage floor. It checks command boundaries again on the new assignment. [XRG](../lib/Dialect/XRG/Transforms/Policy.mlir) ranks estimated completion time, physical bytes, compatible recording groups and live byte-nanoseconds in that order. Exact ties preserve the original order. Dynamic cuts and native ownership transitions can still split a group. A budget rejection happens before creating GPU resources.

When more than 64 resources have live intervals, placement indexes retired slots by exact descriptor or by buffer size for explicitly sized storage slices. The smallest sufficient slice wins. If no slot is large enough, the largest free slice can grow. Cross-queue reuse still requires the previous owner's retirement clock to precede the new lifetime. Dedicated slots and exports never enter the free lists.

Each descriptor class needs enough slots for the largest set used in one pass, and for all resources exported together. There is a third bound for a fixed queue assignment. If waits run in only one direction, the signaling queue cannot observe retirement on the receiving queue. No two resources used by both queues can then share a slot. The planner takes the largest applicable count per class and separately accounts for explicitly sized buffer slices. A return edge allows the usual retirement check. Changing the queue assignment requires a new proof. The sum gives `lower_bound_bytes`. When `minimum_storage_proven()` returns true, the assignment meets that lower bound for whole-resource reuse with these fixed pass declarations and exact descriptor compatibility. Changing formats, tiling, suballocation or rewriting the shaders can change the bound. A gap means that optimality is unknown. Insights also shows `baseline_bytes` and `schedules_tested`.

The four-branch copy regression moves each extraction next to its producer. Four 1 MiB scratch buffers and four 4-byte outputs originally needed 4,194,320 bytes. The packed order needs 1,048,592 bytes and reproduces every output word. These figures count buffer payload only.

The [wide graph regression](../../crates/xrack-renderer-wgpu/src/rdg/compiler.rs) illustrates the difference between a budget and a lower bound. Its initial order needs 796 bytes. Reading the smaller seed first frees a slot that the next dispatch can reuse, bringing the plan to 668 bytes. Pairwise readers keep three other buffers alive even though the bound only counts two of them. The scheduler still scores this candidate and accepts a 668-byte cap. A 667-byte cap fails. The planner cannot certify optimality because the layout exceeds the 660-byte lower bound.

### Learning pass costs on the GPU

Use [`rdg::TimedArena`](../../crates/xrack-renderer-wgpu/src/rdg/feedback/mod.rs) for repeated execution of the same graph. Create it once with `TimedArena::new(device, queue, &graph, limit)?`, import resources, then call `encode` using the normal arena callback. Submit encoders in order. Inspect `arena().plan()` and reacquire any exported buffer or texture after encoding because a rewrite may change its backing. Imported resources survive a rewrite.

Given encoder timestamps and at least two live passes, the executor discards one warm-up and takes five complete per-pass GPU measurements. Longest-path scheduling uses the same dependency-ready queue as large-graph packing. [Query pages](../../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/queries.rs) keep each timestamp pair in a single set, resolve the pages to aligned offsets and map one contiguous buffer. The total readback must fit the device buffer limit. It considers declaration order, memory-oriented orders and a schedule prioritizing the longest downstream paths. Each candidate goes through hazard, barrier, wait and slot placement again. A caller-supplied budget limits each allocation plan. The original plan sets the ceiling by default. In-flight resources and query storage are outside this payload count.

The executor validates a proposed order after another warm-up and five GPU spans. It restores the original order if at least four spans exceed the previous median and the median loss exceeds both 5% and 2 µs. It also rejects repeated slow frames if at least two spans exceed the reference median and the second largest span increased by more than both 12.5% and 50 µs. This upper sample ignores a single spike. It does not estimate P95. The same [compiled policy](../lib/Dialect/XRG/Transforms/Policy.mlir) checks whole-frame regressions for shader and queue trials with their own paired measurements and a 3% median threshold. Four consecutive invalid readings stop calibration. Inspect `medians_ns()`, `upper_ns()`, `settled()` and `reverted()`.

Call `arena.set_workload((scene_key, kernel_revision))?` before the first `TimedArena::encode` to [reuse measured costs](../../crates/xrack-renderer-wgpu/src/rdg/feedback/profile.rs). Include all cost-relevant inputs of opaque callbacks in the key. The cache binds the graph, limits, driver, device and profile tag to the measured durations. It stores them in one atomic group of the existing XRS cache. Its 64 records hold one header and up to 378 live pass costs. Larger graphs still learn locally. By default reuse is scoped to the current thread. A writable `XRACK_XRG_PROFILE_CACHE` enables cross-process reuse. A partial or stale entry is a miss. An accepted hint rebuilds the legal order and placement, then checks five fresh GPU spans. `restored()` indicates a matching hint and `settled()` indicates completion. A regression restarts learning from the original plan. Unsupported timestamp queries retain the legal initial order.

`schedule(false)` returns the current execution plan, including a rollback. A backend with a separate compute lane can request `schedule(true)` to rank orders by estimated completion across both queues using measured pass durations and explicit dependencies. Queue retirement clocks guard aliasing. Ordinary `encode` remains single queue. For an eligible compute root, [`into_overlap`](#automatic-placement-of-compute-kernels) can execute the split and time it.

## Recording and barriers

`rdg::Arena::new(device, &g)` compiles a single-queue plan, combines usage flags per physical slot and allocates transient resources. Bind external handles from the same device with `import_buffer` or `import_texture`. Access only declared resources and ranges in recording callbacks. Finish every declared write, including pixels outside a scissor if another pass will read them. Avoid retaining a transient handle or modifying its contents with out-of-band queue writes.

```rust
let mut arena = xrack::renderer::rdg::Arena::new(device, &g)?;
arena.import_buffer(input, source)?;
arena.encode(encoder, |_, bindings, cmd| {
    cmd.copy_buffer_to_buffer(bindings.buffer(input)?, 0, bindings.buffer(output)?, 0, 4096);
    Ok(())
})?;
```

The executor batches transitions and uses mip and layer selectors on textures. The wgpu tracker owns the final backend barriers for ordinary resources. For a typed schedule, call `graph.recording_plan(&plan, &cuts)` once. Commands use declaration indices. `BatchPlan::encode` combines adjacent compute dispatches and draws on matching color and depth views. Subsequent draws must load the same attachments. Color resolves and discards are legal on the last draw. Writes to other storage, different views, changing depth access, repeated clears, alias transitions and explicit cuts split the run. Use the full encoder for queries or arbitrary stateful callbacks. The regression `rdg_batch_depth_and_final_resolve_match_split_draws` exercises multisampled color and depth with a terminal resolve.

Native hosts can call `Arena::record_parallel(workers, callback)`. Private encoders run in a shared bounded pool and return in submission order. A nonzero count caps the number of recording ranges. Zero starts serially and chooses weighted ranges from smoothed CPU costs. A warm-up records one parallel sample before the four alternating pairs. The trials include encoder finalization and worker synchronization. The chosen path runs for 120 calls before the next check. `recording_ranges` exposes the planned cuts. `prepare_parallel` prepares independent PSOs and bindings in order with the same pool. Callbacks must be thread-safe and side-effect free outside their declared work.

Automatic recording divides the managed graph at complete command groups or compute intervals. Per-device shader caches retain immutable pipelines. A range may contain dependent work since submission always follows verified order. A [fixed scene prefix](../../crates/xrack-renderer-wgpu/src/rdg/window.rs) stays in the first window command stream. Execution reports show the selected ranges in command order and the elapsed CPU time, including the join.

All nine submission stages share the [logical edges and weights](../../crates/xrack-painter/src/renderer/graph.rs). The [exporter](../tools/xrg-runtime/main.rs) runs XRG for all 512 occupancy masks. The renderer selects the order before encoding the canvas. Both window and offscreen paths can declare the coverage atlas, the source image, the populated byte range of the instance buffer and the canvas output. The window worker can also bind the opacity source, deferred display and a simple copy or fullscreen transfer. Patches, solid updates and opaque work retain their stage edges. Up to 16 layouts per renderer keep descriptors and orders without keeping GPU handles. Empty packets trigger a check against the final submission mask.

Eligible coverage recording starts serially. Measured CPU work and encoder finalization select a candidate width. Four interleaved comparisons of total CPU time include the worker join. Parallel recording must win three of four pairs with a median gain over 5%. Use `XRACK_RDG_PARALLEL=0` to force inline recording or `1` to request the worker for eligible packets. Busy or nested workers can still record inline. The optimizer mode `native` uses the original stage order. A single compute interval with several independent primary groups can divide its graphics work before the first join. Splits occur only between complete recording groups. Several disjoint intervals are assigned as whole units.

## Independent compute producers

With automatic scheduling enabled, `RenderDevice::request` and `request_with_selection` negotiate an independent queue where supported. The same request preserves the ray-query feature chain and the available Vulkan upscaler extensions. Inspect `device.compute_lane().independent()`. Set `XRACK_RDG_ASYNC=0` to keep the ordinary request on one queue. `request_with_compute` explicitly asks for a lane regardless of the automatic setting. A second queue makes overlap possible. The scheduler still validates every fork and can select serial execution.

On Windows and Linux x86-64, Vulkan prefers a separate compute family with valid timestamps and can use a second queue in the graphics family. Set `XRACK_RDG_QUEUE_FAMILY=graphics` to prefer that family. `vulkan_families()` returns the graphics and compute indices. Across distinct families, only renderer-owned snapshots use concurrent sharing. The caller's imported resources stay on the primary queue. DX12 on Windows x86-64 creates a compute queue on the same device. Unsupported adapters use the serial path. Build a plan with `g.compile(lane.independent())`. The one-shot `lane.launch` accepts a dependency-free producer with one complete private `StorageWrite` buffer. Its WGSL entry is `main`, with one writable storage binding at group zero, binding zero. Submit independent work and call `job.join()` before consuming its result. Vulkan orders a same-family initialization clear with a binary semaphore. Distinct families use an initialized concurrent buffer. DX12 uses a queue fence. The join registers a [wgpu transition](https://docs.rs/wgpu/latest/wgpu/struct.CommandEncoder.html#method.transition_resources) on the primary queue and returns the original output buffer without copying it. No host wait is needed to initialize a submitted producer.

Vulkan queue comparisons require calibrated timestamps on the logical device, full-width counters on both families and a positive timestamp period. The [Vulkan query rules](https://docs.vulkan.org/spec/latest/chapters/queries.html#queries-timestamps) define the cross-submission guarantee. The executor converts each endpoint once relative to the earliest submission stamp. Without a shared time domain the renderer can still run an explicit placement but does not rank unrelated clocks. DX12 calibrates both queue clocks after completion and rejects inconsistent samples.

Multi-queue planning uses a two-component clock. Queue order advances one component. Dependencies import prior completions from the other queue. A physical slot can be reused only when all accesses to the old owner precede every access to the new owner, including disjoint ranges. The planner never adds a queue wait just to save storage. This applies to plans compiled with the compute lane enabled. The graph executor owns a separate private compute allocation. Managed transfers and shaders can use that allocation directly when the lifetime and view match.

Across Vulkan queue families, the renderer requires the synchronization2 feature, through Vulkan 1.3 or `VK_KHR_synchronization2`. It checks the feature before opening the device. This covers the [queue-family index rules](https://docs.vulkan.org/spec/latest/chapters/synchronization.html#VUID-VkImageMemoryBarrier-None-09053) for wgpu's transitions on concurrent snapshots. A second queue in the graphics family uses ordinary exclusive resources. A sparse image replacement carries transfer writes through the handoff barrier, including the matching event stages of a split transition.

### Automatic placement of compute kernels

Use `graph.storage_kernel(label, source, &[output, input_a, input_b], groups)?` for a compute entry named `main`. The return value is a declaration index. The graph owns its WGSL and dispatch grid. `FrameGraph::link` remaps the declarations and bindings together. Enumerate them with `graph.kernels()` when explicit placement is necessary.

```rust
let mut exec = renderer.prepare_graph(&graph, GraphBudget {
    transient: Some(graph_budget),
    compute: private_budget,
    ..Default::default()
})?;
exec.import_buffer(input, &current_input)?;
exec.import_buffer(output, &readback)?;
exec.set_workload(("lighting v3", light_count, cascade_count));
let index = exec.submit(rdg::QueuePolicy::Auto, |pass, bindings, encoder| {
    record_unmanaged_work(pass, bindings, encoder)
})?;
```

The [selector](../../crates/xrack-renderer-wgpu/src/rdg/overlap/automatic.rs) checks a complete region, individual kernels, independent roots and connected predecessors. It examines at most 128 distinct sets at registration. The combined plan is considered first. Every candidate in a search shares one immutable analysis of subresource boundaries and reaching definitions. The [placement check](../../crates/xrack-renderer-wgpu/src/rdg/overlap/schedule.rs) verifies a permutation of the live passes and all original dependency edges. Each worker rebuilds the queue clocks, storage assignments and wait points for its candidate. It simulates the overlap window using available GPU durations or unit weights, then breaks ties by transfer bytes, private storage and primary allocation. Every candidate goes back through resource placement. Only the selected kernels run on the compute lane. `Scheduled::pipe` describes the type of work and `on_compute` gives the lane assignment. Inspect `compute_candidates()`, `primary_kernels()` and the actual `used_independent()` after submission.

The [XRG policy](../lib/Dialect/XRG/Transforms/Policy.mlir) `@queue_setup_width` selects up to eight workers from the number of live passes and candidates. Each worker evaluates a contiguous range in declaration order and keeps its best legal plan. The final reduction preserves the earliest candidate on ties, so worker completion order cannot affect placement. Small graphs, WebAssembly, an unavailable worker pool or `XRACK_RDG_PARALLEL=0` select one range. See [CPU measurements](FrameGraphValidation.md#first-queue-placement) for the cost of the initial search.

`storage_kernel` accepts a writable storage buffer at group zero binding zero followed by read-only storage buffers. Structured elements and arrays are supported. A fresh writer clears the destination before dispatch. An in-place writer preserves existing contents. Shared inputs are snapshotted once. A private result can feed the next dispatch or another region without visiting the primary queue. The allocator can reuse storage after the final read, subject to shape, lifetime and synchronization checks. It retains published outputs through the primary handoff. A missing copy-source usage on an imported buffer prevents offloading that submission.

`dispatch_shader` can offload multiple storage buffers, sized slices, color images, uniforms and sampler bindings. The [binding pass](../../crates/xrack-renderer-wgpu/src/rdg/managed/native.rs) supplies the selected entry and its descriptor map to the [compute compiler](../../crates/xrack-renderer-wgpu/src/rdg/compute.rs). Naga removes unused entries and remaps reachable descriptors. Identical reads share one snapshot. Overlapping reads with different bounds retain separate binding lengths. Partially overlapping writes require separate intervals or primary execution. Imported outputs copy their contents into the interval, then publish the changed slice. Missing copy permissions select the primary path. `terminal_producers()` reports work published at submission end when the first consumer is outside the graph.

On each replay the [primary encoder](../../crates/xrack-renderer-wgpu/src/rdg/managed/initialize.rs) initializes fresh transient storage ranges before a potentially partial dispatch. A zero-sized or rejected indirect grid therefore exposes zero in unwritten bytes. The encoder follows first-use transitions, preserves imports and earlier uploads, and skips image planes already initialized at heap activation or covered by a proven full store. Renderable formats use an attachment clear. For storage-only formats the upload buffer reserves one zero row shared across layers and mips. This prefix counts toward both transfer and total budgets.

Use `ShaderInput::ImageView { image, mips: 1..3, layers: 2..5 }` for a rectangular view. The declaration contains one interval per selected layer when the mip selection is partial. One native descriptor binds those intervals, with the first selected mip and layer at zero. Sampled views include single-sample 2D, 2D arrays, cubes and cube arrays on capable adapters. Storage views support read, write and read-write access to one mip across selected layers. Samplers retain comparison, border and anisotropic filtering state subject to device limits.

Use `Grid::Direct` for explicit workgroup counts or `Grid::Indirect { buffer, offset }` for three GPU-produced counts. The latter declares exactly twelve bytes. The [native fork](../../crates/xrack-renderer-wgpu/src/rdg/overlap/lanes.rs) takes a private copy and runs a bounds check before signaling the compute lane. A count above the device limit suppresses that dispatch. The original parameters are unchanged. An interval cannot also write its own checked argument storage. A producer can run before the fork or in a prior interval. The compiler preserves the primary dispatch if these requirements cannot be met.

A [compute group](../../crates/xrack-renderer-wgpu/src/rdg/overlap/image.rs) acquires and returns its private textures in the transfer destination state. The [XRG policy](../lib/Dialect/XRG/Transforms/Policy.mlir) distinguishes sampled and storage read layouts, retains compatible reads, orders same-state writes, transitions adjacent uses immediately and permits a split change when independent dispatches intervene. Vulkan uses a set/wait event with an image barrier. DX12 uses matching begin and end transitions. Each edge remains within its own submission group. Within one join group, a compatible private image can change logical owners after its final read. The new owner normally clears on the compute queue after this read and before its first store. For a direct two-dimensional launch, [Naga reflection](../../crates/xrack-renderer-wgpu/src/rdg/managed/coverage.rs) identifies an unconditional store at the global invocation's XY coordinates. The only accepted early return rejects out-of-bounds invocations using the destination dimensions. The compiled XRG policy checks the selected mip's extent against the grid. Only a proven full overwrite can omit the extra clear on a reused private image. First activation, data-dependent coverage, indirect grids, sparse writes and native heap initialization retain their own initialization rules. The trace identifies physical slots, selected subresource ranges and dispatches in `private_views`.

Use `TimedArena::into_overlap` for a single explicit kernel, or `into_producers` with `ProducerSpec` entries for a specific region. All other compute tasks stay on the primary queue. The automatic entry owns all registered kernels, including those it leaves on the primary queue. It also owns registered image transfers and fullscreen draws. The callback handles only remaining live commands.

A fused dispatch keeps the final pass ID. The WGSL in `FrameGraph::kernels()` describes declarations and may be stale after compilation. An explicit producer for a registered kernel must match the compiled WGSL and dispatch grid. Keep an explicit edge between stages to preserve a manual boundary, or use `into_automatic` to submit the compiled programs. For manual recording, `Bindings::kernel()` returns the active WGSL and `Grid` for the current pass. Unregistered commands still supply their own shader.

The [scheduler](../../crates/xrack-renderer-wgpu/src/rdg/overlap/schedule.rs) selects one or more disjoint compute intervals with independent graphics work. It checks the combined staging budget and reuses matching private slots only after all earlier consumers have joined. It groups dependent jobs by the first primary task that needs their results. At each such boundary one native submission signals the primary queue. Work with a later first use retains its own synchronization. A component can only recycle its buffers after the consuming commands retire. Vulkan uses binary semaphores and explicit memory dependencies between kernels. DX12 uses queue fences, bounded descriptors and explicit resource transitions. If a later fork would reuse private storage before an earlier consumer, the planner can advance that join to the next fork boundary and publish the surviving outputs there. It accounts for those copies and preserves earlier waits. A fork must still cover independent graphics work.

`QueuePolicy::Auto` compares the complete GPU interval including input snapshots, work on both queues and all joins. A busy slot, insufficient staging budget or unavailable native backend selects serial execution. `Serial`, `Overlap` and `GraphicsFirst` request diagnostic schedules. `private_bytes()` counts additional compute storage. `transfer_bytes()` returns input snapshot bytes and bytes copied back to the primary queue. A host upload or download still transfers its own payload. It is counted separately in `transfer_storage()`. `poll()` returns a completed timing sample. A rejected clock carries its timing ID and a diagnostic, such as a zero-duration graphics interval. Only valid samples influence the winner. Timestamp overlap includes stalls and does not establish a speedup.

A measured `GraphSubmission` returns its own `timing` receipt. A reusable executor exposes the most recent one with `submitted_timing()`. After normal device progress, `QueueTiming::poll()` returns a pending result, a shared `QueueMeasurement` or an error for a rejected clock. Its summary and separate intervals can be read repeatedly. The optimizer advances only when its owner retires the ticket. `previous_sample` describes an earlier retired submission.

The same buffer can hold both a dispatch grid and metadata. A 12-byte argument block and a wider read-only view beginning at the same offset use distinct snapshots. Both native backends resolve those descriptors by operand, including the view length. The bounds check can suppress an invalid dispatch without changing the original metadata. An overlapping writer still requires a different interval or the primary queue.

### Queue decisions across frames and processes

The [compute set study](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tuning.rs) applies to fully registered graphs with multiple eligible kernels, a legal initial split, timestamp support and `QueuePolicy::Auto`. The device holds one study per active program in a cached layout. The initial serial sweep discards a warm-up, then takes five valid command profiles. It measures kernels separately and counts a merged raster scope once. Transfer intervals below the clock resolution retain zero measured duration. A partial profile can rank sets using command coverage but cannot supply the full pointwise latency profile for instruction reordering.

A worker compiles additional valid compute sets. The normal paired controller compares the seed and at most two alternatives using whole GPU submissions with ordinary draw merging. If a challenger wins, both offload orders for that set compete against the original primary schedule. A serial decision restores the original order. An asynchronous winner retains its own verified producer set. `schedule_feedback()` and `GraphSubmission::schedule` identify candidates, the preferred offload set, the current set, medians, rejected samples and the current search epoch. `winner` is the offload comparison result and `active` is the particular plan in this executor. After 480 steady selections the study can resample the graph. Changing a shader or grid starts a new study. No measurements are shared between candidate ordinals and queue policy ordinals. If private placements change, the executor rebuilds them before switching, preserves the bound imports, and checks the complete usage flags required by every exported slot. A conflicting external binding rejects the replacement.

For fully managed graphs the execution plan identifies the workload. When callbacks record work, call `set_workload` with a stable key that includes their revision and relevant cost drivers. Without a key, the executor learns locally and avoids reusing guesses about opaque code. The signature also includes live resource descriptors, binding ranges, WGSL, dispatch sizes, dependencies and queue placement. A key change retires outstanding measurements from the previous workload.

Automatic one-shot submissions share a bounded per-lane history of retired timings and pending timestamp tickets. They cache no live resource handles. Retired native blocks have a separate device budget. A concurrent caller may run the current winner while another instance owns the trial. A stable primary winner can skip independent storage and command preparation on frames with no probe due. Failed submissions do not consume this reuse opportunity. The full trial still runs on a scheduled probe or drift confirmation.

`feedback()` uses the renderer's specialization record. `medians_ns()` lists serial, compute-first and graphics-first in that order. Missing measurements stay absent. Use `XRACK_XRG_PROFILE_CACHE` for cross-process reuse and `XRACK_XRG_PROFILE_TAG` to isolate experiments. Without a directory, reuse is limited to the thread's device profile. A complete matching record can skip initial trials. Periodic probes still retest sustained drift. The [queue tests](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/queue.rs) cover invalid choices, missing candidates, inconsistent timings and drift.

The [profile reader](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_profile.rs) checks the storage worker without blocking. The renderer can submit the initial plan during the first 50 ms of an outstanding read. A result that arrives within this window can restore a decision even after many short offscreen frames. When that window expires, calibration can proceed without waiting. A later read can still supply records for other keys. New local observations take precedence.

### Managed image filters

Use `Resource::plane(mip, layer)` to select a 2D subresource. A [filter](../../crates/xrack-renderer-wgpu/src/rdg/pixels.rs) supplies `fn filter_pixel(p: vec2u) -> vec4f`. The generated entry provides `input_size`, `output_size` and `load_pixel(vec2i)`. Integer coordinates outside the selected plane yield zero. Each invocation writes a single output pixel.

```rust
graph.image_filter("red and blue", source.plane(0, 0), intermediate.plane(0, 0), r#"
    fn filter_pixel(p: vec2u) -> vec4f {
        return load_pixel(vec2i(p)).bgra;
    }
"#)?;
graph.image_filter("grade", intermediate.plane(0, 0), result.plane(0, 0), r#"
    fn filter_pixel(p: vec2u) -> vec4f {
        let c = load_pixel(vec2i(p));
        return vec4f(1. - c.r, c.gba);
    }
"#)?;
graph.export(result)?;
```

The [linked image tests](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tests/pixels.rs) cover RGBA8Unorm, BGRA8Unorm, RG16Float, RGBA16Float and R32Float. Depth32Float is input-only. Its GPU test clears mip 1 of array layer 1 to a different depth on each frame, reads the 35 × 17 plane and validates the shifted R32Float output, including its zero border. The filter uses pitched GPU storage with zeroed row padding. At arena creation, the renderer supplies immutable row versions to [XRG](../bindings/rust/graph/rows.rs). The [forwarding pass](../lib/Dialect/XRG/Transforms/Images.cc) replaces a matching load with its source buffer. Other readers can keep the original image alive. Portable targets use the compiled table of all 64 combinations of import, export, dedication, write and read barriers, and compatible layout. A write to the row buffer also ends the version. The original format conversion still takes place. Pinned, imported and exported images keep their materialized storage. An intervening write invalidates only the affected ranges.

For live MLIR builds the [kernel composer](../../crates/xrack-renderer-wgpu/src/rdg/filter_fusion.rs) follows XRG's single-consumer edges after row forwarding. Separate features may interleave their declarations. The compiler can fuse both chains across independent work, while retaining explicit ordering and observable outputs. A pure stencil can begin a run. Its successor must read the same pixel exactly once on the same grid. The compiler checks the parsed WGSL, explicit edges, surviving consumers and row lifetimes. [XRG program partitioning](../lib/Dialect/XRG/Transforms/Images.cc) limits fused widths using the stage costs and device budget. Each eliminated dispatch preserves the intermediate format conversion. The row loader multiplies each byte by 65,793, an integer product represented exactly in binary32, then adjusts the exponent and rounding bit. The GPU test checks all 256 inputs for every RGBA and BGRA channel. A fused R32Float join restores the sign of its rounded magnitude, and binary16 subnormals use the explicit half decoder. The combined shader is validated again. Up to eight compiled runs per thread can reuse shader code based on the full source, descriptors and budget. Each graph proves liveness again. Opaque helpers, side effects, additional readers or an unproved coordinate keep the dispatch boundary.

`import_frame(id, &frame)` binds an output of `Renderer::draw_offscreen` for one successful submission. The import must be live and read-only. The executor retains an aliased viewport's reader through GPU retirement and clears the binding on success. Keep a caller-owned fallback texture unchanged until the graph is queued. The [camera regression](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/frame_graph.rs) renders another view after dropping the source frame and checks every filtered pixel.

### Direct storage draws

Declare a fullscreen consumer before compilation. Its input can be linked from an upstream subgraph.

```rust
graph.storage_draw("display", state, color, r#"
    fn shade(pixel: vec2u) -> vec4f {
        let value = state[pixel.x % arrayLength(&state)];
        return vec4f(f32(value & 255u) / 255.0, 0., 0., 1.);
    }
"#)?;
```

A private buffer can feed multiple registered draws or image stores directly. Exporting it, adding an opaque reader or overwriting it retains the ordinary bridge for that buffer alone. The executor seals encoders touching private queue storage before invoking a callback. `used_direct()` reports whether any result took this path. See the [linked producer and draw tests](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tests/chain.rs) for mutable imports, budget limits, multiple readers and simultaneous direct and copied outputs. Imported resources are never handed to a foreign queue family.

### Direct shader and transfer bindings

A [managed tail](../../crates/xrack-renderer-wgpu/src/rdg/overlap/schedule.rs) can sample the selected image plane or bind the same buffer interval as a uniform or read-only storage input. The executor keeps separate bind groups for serial and independent submission. Replacing an import invalidates both. A download or copy can read the plane or a contained byte interval directly. An adjacent upload of a complete input can populate the private slot without a second GPU copy. The payload still travels from the host.

The same path handles [generated geometry](../../crates/xrack-renderer-wgpu/src/rdg/managed/encode.rs). Vertex streams, indices and indirect arguments can use disjoint ranges of a private output. Each input starts at its declared offset relative to the producer slice. The backing buffer receives the union of all required usage flags, including those from subsequent intervals that reuse it. The primary renderer still validates and encodes the draw. An input that extends outside the generated slice requires the primary version.

The decision is per resource and original binding. A separate mip or layer can continue to read the primary image. An export, dedicated allocation, incompatible overlapping use, later interval that needs the same version, or opaque observer can force publication to the primary queue. The GPU waits no later than the first consumer. The queue event's `boundary_joins` counts publications advanced for scratch reuse. In the queue event, `staged_direct_bytes` counts bytes uploaded straight to private storage and `direct_bytes` counts results that skip publication copies. `direct_results` lists the corresponding logical resources. The [GPU measurements](FrameGraphValidation.md#sampled-compute-and-output-copies) compare identical shader inputs with and without this step.

## Inspect a frame

Frame inspection labels each graph by phase. `planned` describes work known before the corresponding recording, `submitted` describes a submitted batch, and `observed` identifies reconstructed commands. `region` identifies a local feature graph. Potential recording groups do not include late cuts. The viewer exposes planned and realized reuse, compiled shader groups, coverage CPU times and GPU schedule revalidation separately.

The `frame submissions` graph joins observed renderer commands and completed graph submissions by their actual imported and exported handles. It inherits the chosen lanes and replaces partial recording inside a batch with the validated command list. Private storage remains local to each batch. The graph has no artificial per-command GPU durations.

The `frame attachments` graph follows concrete image and buffer handles through the instrumented commands. It captures color, depth, final resolves, vertex and index buffers, indirect arguments, AO, shadow and forward bindings, plus declared postprocessing reads. Opaque callbacks and bind groups without registrations stay opaque. Resources observed after allocation are imports. Their sizes must not be added to the per-feature scratch estimates. Directional shadow atlas layers share the full-array identity with forward sampling. Known transient views retain the same parent ID and the selected mip and layer ranges across color, depth and sampling operations. Packed shadows use their exact buffer ranges. Separate views with unknown layer or mip coverage remain distinct. Inspect `issues` if a frame graph is missing.

`FrameHistory::new(24)` keeps a bounded ring of up to 256 frames. Use `history.record(&mut renderer, |r| ...)` around a draw and `history.poll(&mut renderer)` during normal device progress. The recording ring starts with 512 pass pairs per active slot. Additional pages are allocated as scene and UI passes arrive. A slot resolves only the occupied prefix and refuses late writes after the final resolve. `history.compare(a, b)` matches repeated GPU pass labels by domain and occurrence. Missing timings remain absent. The map groups passes by dependency level. Selecting a pass highlights its direct edges, binding ranges, waits and transitions. A complete ordered timeline matching every frame pass enables duration-weighted path selection. The path weight sums pass durations and can include overlap. A partial or reordered capture uses pass count and leaves the time blank. `Insights::gpu_span` unions overlapping intervals, identifies uncovered intervals and reports the largest gap. An uncovered span can include uninstrumented work. The interactive `html()` view includes the frame distribution, comparisons, dependencies, culled work, resource lifetimes, memory owners, pipeline activity and controller decisions. JSON schemas are `xrack.history.v4` and `xrack.rdg.v4`.

### Studio frame inspector

Open **ECS diagnostics → Render graph → Inspect frame**. The initial stage
diagram remains available under **Stages**. Each capture requests the next
GPU draw of that Studio window. The UI polls its receipt without blocking
the render worker. **Live** samples at most four times per second and keeps
eight captures in the panel. Browsing older frames pauses capture. Leaving
the inspector cancels pending work and releases this history.

The first graph is the actual submission when available. Use the graph
arrows to inspect the plan, queue batches, viewport heaps and local graphs
independently. A pass row shows its actual lane and incoming waits. Select it
to see the recording constraint, policy or fallback reason and follow a
dependency or binding. Preferred queue policy can differ from the lane used
by a sampling frame. Resource rows span the inclusive first and last pass
positions. They show schedule order, independent of GPU duration. Select a
resource to follow a reader, writer, slot peer or native heap handoff.
The summary uses the frame memory event when available. Per-graph totals
are local and may reference resources also visible in the parent graph.

The application API is `rdg::CaptureRequest::next(element_id)` on the thread
that prepares the window. Keep it alive through the matching draw. Call
`take()` to retrieve the completed `Insights` once. GPU timing samples can
still be pending. Dropping the request cancels it.

### Trace explorer

Open a saved HTML report locally. Choose a graph and switch between GPU time, CPU time, pass order and memory. A missing clock disables its track. Drag to select a range, Shift-drag to pan, and Ctrl-scroll to zoom. Keyboard controls include plus, minus, arrows, Home and Escape. Click a bar to follow dependency edges, queue waits, split barriers or resource uses. The memory chart tracks live logical bytes and labels native heap and private queue ownership separately. The live total excludes imported resources and does not double-count physical backing allocations.

**Open JSON** appends a frame or history and keeps the previously selected frame as a baseline. Matching uses graph scope, label and occurrence. A merged GPU group contributes one interval. No individual duration is assigned to its members. CPU and GPU views have distinct clocks. Selection coverage unions measured intervals. Gaps can include uninstrumented work. Bookmarks retain the view in the open report. Export a selection as JSON or save the visible chart as SVG.

Select a texture or buffer in **Memory** to follow its size, slot and lifetime across frames. A striped bar marks a missing graph or resource. Select a populated bar to jump to that frame. The selection JSON includes `resource_history`. Matching uses the occurrence of the graph scope and the occurrence of the resource name within it. A numeric ID or slot is local to one plan. Matching names across captures do not imply that the physical allocation survived.

```rust
use xrack::renderer::{GpuPassCapture, rdg};

let samples = GpuPassCapture::default();
samples.sample(&mut renderer, 1, 1);
let (image, mut report) = rdg::capture(|| renderer.snapshot(&root, 640, 360, 1., &input));
// After the submission has retired, poll on the renderer thread.
renderer.poll_viewport_gpu_timing();
report.attach_gpu(&samples, 1);
let html = report.html();
let json = report.json();
```

The HTML and JSON reports show dependency edges, passes, resource lifetimes, slot assignments, queue waits and transitions. Timings use GPU timestamps when available. A missing or truncated timeline stays empty. Each scope has its own slot namespace. The window plan exposes logical jobs inside the scene stage. A submission-only capture can still contain a single node for an opaque command buffer. A captured window carries a single receipt to its recording thread. `pending_workers()` counts outstanding receipts without waiting. Export the same report after handoff to include the completed worker events. The JSON and HTML aggregate those events without retaining the device handles. `offset_ns` relates each CPU setup or recording group to the start of its capture, including a window handoff. `thread_id` identifies an actual thread. A matching `plan_key` lets a physical CPU span identify all its logical `tasks`. The number of command ranges can be greater than the number of threads. The original frame owns a copy of each timestamp receipt. It can report `pending_timings` until device progress delivers the values. `timing_id` matches each result to the corresponding queue plan, including the prelude, compute producers, graphics work, joins and tail of each interval. Inspecting a later frame never transfers the earlier frame's costs to it.

A captured queue submission can report [actual GPU command groups](../../crates/xrack-renderer-wgpu/src/rdg/overlap/commands.rs). Select a pass in the queue table to open its dependencies. Each merged raster or compute pass has one measured duration and a list of logical IDs. Individual native dispatches use their own query pairs, even when they retire at the same join. The primary encoder writes extra pairs only for diagnostic recordings. Initial calibration and periodic probes continue to measure only the original submission. A matching `timing_id` links the command groups to the exact submitted graph, including repeated submissions with the same labels.

The [weighted dependency path](../../crates/xrack-renderer-wgpu/src/rdg/inspect/analysis.rs) contracts each measured group into one node. It adds the group's duration once and follows dependencies between groups. The result is a sum of measured work and can include overlapping execution. Unknown callback boundaries, missing groups and zero-duration command pairs leave the pass-count path in place. A recorded group can still be inspected individually.

### Inspect an overwritten resource

[`FrameGraph::instrument`](../../crates/xrack-renderer-wgpu/src/rdg/probe.rs) validates the original graph, then constructs a separate diagnostic graph. A probe copies exactly the version after the named declaration. It keeps that version live even when the ordinary graph could remove it.

```rust
use xrack::renderer::rdg::{self, DebugOptions, GraphBudget, Probe, QueuePolicy};

let inspected = graph.instrument(
    &[Probe::Image { after: lighting, plane: color.plane(0, 0) }],
    DebugOptions { isolate: true, clobber: Some(0xcd) },
)?;
let (frame, mut report) = rdg::capture(|| {
    renderer.submit_graph(inspected.graph(), &[], GraphBudget::default(), QueuePolicy::Serial)
});
let values = frame?.readback.ok_or("missing probes")?.wait()?;
inspected.attach(&values, &mut report)?;
let html = report.html();
```

Use `Probe::Buffer { after, buffer, range }` for a byte interval. `pass(i)` remaps an original declaration and `download(i)` gives the readback index of the requested probe. The viewer exposes up to 4 KiB of a buffer or a sampled image grid up to 256 × 256 texels. It retains the original sampled bytes for channel, exposure and value inspection. The original download keeps all pixels.

Isolation gives private resources disjoint allocations. Clobbering fills eligible private write-only storage before dispatch so untouched values are visible. Imports and load-preserving accesses keep their contents. These diagnostics change resource lifetimes, work and memory costs. Exclude them from performance runs.

### Replay and regression checks

`let saved = exec.snapshot()?;` captures a fully managed graph in memory, including edited upload payloads, lowered programs, schedule and budget. Call `saved.submit(&renderer, &inputs, QueuePolicy::Serial)?` and replay with an explicit independent policy. Supply equivalent imports from the replay device. A missing second queue is an error for an independent replay. Call `saved.compare(&reference, &candidate)?` on the two completed `Downloads` maps. The checker requires all declared readbacks with correct lengths and identifies the first differing byte. GPU handles, output pixels, leases and automatic timing state are outside the snapshot.

A JSON report carries scheduling evidence, without executable shaders or upload data. [Offline replay](../../tools/profiling/rdg_replay.py) checks the live declarations, hazard edges, queue clocks, ownership, ranges and budget counters. It reconstructs transitions over disjoint intervals, including the old slot owner, and rejects missing or duplicate transitions even when the aggregate count looks valid. The viewer lists each pass's dependency causes, including layout and alias changes. Read and write bytes count the union of the declared ranges in each direction per task. They are logical traffic estimates. Actual memory traffic depends on the GPU and caches.

```sh
python3 tools/profiling/rdg_replay.py window-plan.json --scope "planned submission"
python3 tools/profiling/rdg_replay.py current.json --baseline previous.json --max-allocated-bytes 8388608
```

Match frame IDs, scope names and occurrence indices when comparing captures. Use a scope filter to avoid aggregating overlapping graph projections. The tool exits with an error on incomplete recording, an invalid plan or an exceeded limit.

### Inspect dependencies in Perfetto

Save `history.json()` or `report.json()` to disk and run [the trace exporter](../../tools/profiling/rdg_trace.py) from the repository root. Use `--frame` with a recorded ID to extract one frame.

```text
python tools/profiling/rdg_trace.py history.json -o history.perfetto.json
python tools/profiling/rdg_trace.py history.json --frame 7 -o frame-7.perfetto.json
```

Open the [JSON trace](https://perfetto.dev/docs/getting-started/other-formats) in Perfetto. Each frame and each queue sample has its own process with time relative to that capture. The exporter puts CPU groups with verified offsets on one frame-relative clock, preserving thread identities and grouped pass IDs. Other CPU groups retain independent origins. Never infer inter-frame gaps or cross-process synchronization from these tracks. A queue join window includes intervening work, copies and synchronization. The metadata marker at zero contains recording and optimizer diagnostics. Each queue submission carries individual fork intervals on a common clock. The viewer and exporter leave gaps between them. The exporter rejects overlapping intervals, contradictory totals and ranges outside the measured submission.

For fully timed frame graphs, select a GPU slice to see its pass ID, resource ranges, transitions, predecessors and membership in the heaviest path. Arrows connect the starts of dependent timed passes in increasing timestamp order. They express graph dependencies. They do not measure a wait. Ambiguous or incomplete frame graphs retain recorded intervals without pass assignments or arrows.

The trace uses `xrack.command` for measured physical groups and `xrack.resource` for spans from a resource's first observed group to its last. Those spans include gaps. They do not measure allocation time or assert that every command in between used the resource. A group links all participating pass IDs. Input ranges and dependencies are taken from the submitted plan. The exporter rejects mismatched names, queues, pass IDs, group membership, duration sums and timing receipts.

## Offline and live optimization

### Compiler and device responsibilities

[XRG](../lib/Dialect/XRG/Transforms/PlanFrame.cc) schedules frame work, checks resource versions and computes placement. [XRS](../lib/Dialect/XRS/Transforms/TileFilters.cc) specializes shader computations such as the shape of a tiled reduction. The [Naga IR builder](../bindings/rust/graph/naga_ir/mod.rs) can compile those choices together with authored WGSL. A graph dependency alone does not encode a shader body. See [neighborhood sampling](Neighborhood.md) for one complete path.

The renderer uses the released Naga and wgpu packages in both Cargo and Bazel. No downstream crate patches are needed for shader compilation. A standard Cargo consumer gets the portable policies. A desktop Bazel build links the live MLIR compiler by default. Check `RenderOptimizer::live_available()` separately from `RenderOptimizer::configured()`.

On supported x86-64 Windows and Linux Vulkan devices, [built-in compute](../../crates/xrack-renderer-wgpu/src/rdg/builtin/vulkan.rs) validates the selected entry and overrides with wgpu-core, derives the bind-group layouts and maps sparse bindings to the backend's sorted descriptor indices. The [SPIR-V layout pass](../../crates/xrack-renderer-wgpu/src/rdg/builtin/layout.rs) removes explicit strides and member offsets only on shader-local types. It preserves the ABI of nested buffers, descriptor decorations and executable instructions. The same pass handles the independent Vulkan lane. Public shader modules still use wgpu validation. DX12 uses [Naga's HLSL writer](../../crates/xrack-renderer-wgpu/src/rdg/directx/compiler.rs) on the independent lane.

The Vulkan renderer lowers small array value reads to indexed selections in [Naga IR](../../crates/xrack-renderer-wgpu/src/rdg/shader_values/mod.rs). It [splits mutable local records](../../crates/xrack-renderer-wgpu/src/rdg/shader_values/records.rs) into fields, retaining the original types at function and buffer boundaries. Each read stays in its original branch or loop. Whole-record assignments evaluate the source before writing any field. The renderer validates the transformed module before handing it to wgpu. The [fog integrator](../../crates/xrack-renderer-wgpu/src/scene3d/volumetric_fog.rs) uses channel matrices for its Vulkan sample cache and a local array on other backends. Both use the same sorted intervals and sample positions. These changes keep the handling of [upstream issue 7696](https://github.com/gfx-rs/wgpu/issues/7696) inside XRack.

The built-in Vulkan capture entries retain the [sample ID read](https://docs.vulkan.org/spec/latest/chapters/primsrast.html#primsrast-sampleshading) for per-sample shading and omit the redundant scalar [sample mask output](https://docs.vulkan.org/spec/latest/chapters/interfaces.html#VUID-SampleMask-SampleMask-04359). The mesh test inspects the generated SPIR-V after specialization. See [where lowering stops](Naga.md#where-lowering-stops) for the distinction between a scheduled graph and a device kernel.

### Effect packages

The feature compiler specializes stages whose blend strength is known to be one. It removes redundant mixing and allows the shared-memory filter to reuse straight color conversions. Each compiled range must explicitly declare `unit_strength: true`. Regenerate packages that lack this proof. The renderer checks strength and sampling offsets before executing the range. Live compilation also uses the strength bit in the verified grid key, so different strengths of the same source have distinct specializations.

To compare a prior package with a newly built one, set `XRACK_RDG_BASE_PACKAGE` and `XRACK_RDG_BENCH_PACKAGE` to the two four-stage files when running `benchmark_adaptive_scene`. Both arms then use adaptive selection. Without the baseline package, the original static versus adaptive comparison is preserved.

### Shared specialization

Use [`specialization::Family<T>`](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/mod.rs) inside a renderer viewport to select between two or three equivalent implementations. The first choice is the fallback. The caller owns eligibility, resource lifetimes and output equivalence. Never offer a choice that changes quality, exceeds the current budget or requires an unsupported pipeline.

```rust
use xrack_renderer_wgpu::specialization::Family;

let blur = Family::new("app/blur", 1, ("direct", Blur::Direct), ("tiled", Blur::Tiled));
blur.record_region(ctx.frame.size, (ctx.color_format, radius), |path| {
    encode_blur(ctx, path)
})?;
```

`record_region` calls the encoder once. Use one to sixteen contiguous XRack-tracked passes, including passes opened by `SceneExtensionRender::begin_color_pass`. The controller measures the region and the surrounding frame. It excludes the candidate's own labels from the layout check so different pass counts can compete. An error, empty region or truncated capture cannot train the selector. For a choice that spans several stages or uses raw wgpu commands, call `choose_frame(size, workload)` once, execute the returned choice, and expect only a frame median. Whole-frame training requires one viewport.

Give each family a stable, unique name. Bump the revision when the programs change. Include relevant view, format and workload classes in the key. Exclude per-frame counters. The controller also keys on value type, resolution, candidate labels and measurement mode. Outside a supported renderer scope, both APIs use the default. Calls with the same key must represent the same work.

The renderer keeps up to 64 active workload entries. Offline effects, eligible shadow receivers, incremental versus full AO, XRS probe material evaluation and plugin choices share one round-robin measurement per frame. Geometry thresholds participate with triangle calibration enabled. Combined versus split depth reduction requires `XRACK_HIZ_REDUCTION=auto`. Explicit AO overrides remain available through `XRACK_INCREMENTAL_AO`. Probe GI compares recomputation only when the existing plan allows material storage and a multi-step solve is required. Temporal replay and the number of bounces remain under the original plan.

The [background compiler](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_compile.rs) has one bounded worker for kernel variants and one for generic shadow receiver batches. The [selector](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/compiled.rs) marks a pending implementation as temporarily unavailable without changing the workload key. An already requested AO kernel can publish while a material batch is pending. When the active receiver remains unchanged, ready local families can compare their combined plans without waiting for the generic batch. The joint profile includes the receiver choice. Measurements are discarded when the actual pipeline fails to match the proposed one.

Read `renderer.specialization_feedback()` for all families and filter by `specialization::OFFLINE` for offline packages. `report.attach_feedback(&renderer)` adds family names, timing medians and decisions to the JSON and HTML reports. A whole-frame choice leaves `kernel_ns` empty. The ignored test `specialization_unifies_ao_and_plugin_without_inspector` exercises both plugin APIs alongside AO. `benchmark_common_ao` alternates fixed incremental and adaptive AO on the same device with identical motion.

### GPU feedback for offline packages

Eligible [effect packages](ImageGraph.md) provide up to three implementations of the same range. The shared controller uses timestamps for the effect and the surrounding frame. [Live MLIR candidates and joint comparisons](AdaptiveRendering.md#shared-runtime-feedback) participate in the same rotation. The renderer alternates paired measurements after warming each program. If a timestamp is missing, truncated or belongs to a different surrounding pass layout, the controller discards the unfinished pair. It keeps completed pairs from the same workload and checks their scene signature before accepting another observation. Only a complete matching pair resets the failure counter. Four failures without a complete pair still pause the trial. When incremental AO has to rebuild its history, the next comparison starts with the arm selected by the updated trial state. A deferred build or a fallback draw cannot supply the challenger's measurement.

A candidate needs at least five wins across six pairs and a median improvement of at least 5%. A kernel win is vetoed if at least four frames slow down and the median frame loss exceeds both 3% and 2 μs. The repeated slow-frame check described under [GPU pass costs](#learning-pass-costs-on-the-gpu) can also veto the candidate. A 5% frame improvement with five frame wins may break a tie when kernel time does not increase. A local slowdown up to 10% is allowed only if all six frame pairs improve and the median frame saving reaches 8%, 2 μs and twice the additional local cost. Separate screen-space traces can also compare SSR-first and GI-first schedules on whole frames, outside the local trace comparison.

The controller holds the result for 240 draws, checking approximately once every 16 draws. At least eight consecutive valid confirmations can extend a hold for another 240 draws, at most twice. Skipped probes do not count. A failed sample resets the confirmation count. A different frame layout prompts immediate confirmation. When the layout matches, a kernel time deviation over 35% must coincide with a relative change of at least 18% in its fraction of total frame time. This prevents uniform changes in GPU clock rate from continually reopening selection. Three consecutive deviations reopen selection early. The thresholds compare GPU times and do not estimate presentation latency.

Whole-frame comparisons can stop once two losses mathematically preclude the required five wins. They retain at least three complete pairs to establish a drift baseline. Kernel comparisons continue to use all six pairs.

Stable results are shared by matching renderers on the same thread. Set `XRACK_XRG_PROFILE_CACHE` to a writable application cache directory before device creation for reuse across launches. Optional `XRACK_XRG_PROFILE_TAG` separates application revisions. Cached records hold numeric hints only. The identity includes the adapter, backend, driver, shader family, target dimensions and view identity. The renderer checks eligibility before using a hint. Programs are still created on the device. Use `renderer.prewarm_render_feature(&feature)?` to start pipeline creation ahead of the first draw.

Inspect `renderer.specialization_feedback()` or call `report.attach_feedback(&renderer)` before exporting an RDG capture. `Renderer::gpu_report()` includes the same `feedback` array. To inspect the end state of an Ironwood replay, set `XRACK_GPU_REPORT=1` for `frame_bench`. This reads already collected observations after the timed loop. The report includes the current program, last complete medians, restoration flag, invalid samples, pipeline deferrals, switches, frame vetoes and retests. Absence of a median means no completed comparison. Deep neighborhoods initially assigned to compute can skip fragment replay. Explicit profile mode permits that comparison. Without timestamp support the static choice remains available. Set `XRACK_RDG_ADAPTIVE=0` for static execution. Live feature graphs retain the MLIR and XRS selector for split, fragment and compute alternatives.

For a paired regression of the old two-way selection against this controller, use `benchmark_adaptive_scene` with both package paths and `XRACK_RDG_PREVIOUS=1`. This switch only affects the test harness. The first renderer uses the previous policy. The second uses the new policy and emits a `feedback` row per resolution. Use separate cache directories for independent experiments.

The [GPU regression suite](../../crates/xrack-renderer-wgpu/src/rdg/tests.rs) covers slot reuse, per-mip transitions, parallel recording, placed image reuse and Vulkan and DX12 queue synchronization. The paired benchmark `benchmark_rdg_kernels` in the [effect tests](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/tests/mod.rs) reads `XRACK_RDG_BENCH_PACKAGE` pointing at the four-stage gain, X blur, Y blur, tint package built without an explicit engine. It alternates fixed and adaptive execution on the same device and reads the first and final output back for comparison. Run it in a live-MLIR build with `--ignored --nocapture --test-threads=1`. The measured endpoint is the effect GPU interval, excluding presentation and host-side shader compilation.

## Scene regression and timing

The ignored `benchmark_adaptive_scene` test uses the same package as the kernel benchmark. It creates two renderers on one device, toggles only the offline selector, draws 2,048 instances and a HUD, repeats a 64-step camera path and compares the final RGBA images. Set `XRACK_RDG_SCENE_FRAMES=192` and rotate `XRACK_EFFECT_ROUND` across processes. Run with one test thread. The output fields after `scene` are width, zero-based frame, adaptive flag, actual path, CPU submission nanoseconds, host time to GPU completion in nanoseconds, GPU interval in nanoseconds, interval count and effect GPU nanoseconds. GPU spans may include gaps. Each frame waits for GPU completion, so these results cannot establish presented FPS.

In the December 29, 2026 Windows AOT run on an RTX 4080, each configuration had five paired repetitions. For the 192-pair run, pooling the final 128 frames per repetition gave the following medians. The separate short run pooled the final 40 frames of 64.

| Backend | Size | Static completion, ms | Adaptive completion, ms | Long-run change | Short-run change |
|---|---|---:|---:|---:|---:|
| Vulkan | 3840 × 2160 | 1.2905 | 0.8245 | −36.1% | −39.8% |
| DX12 | 3840 × 2160 | 1.3104 | 1.1987 | −8.5% | +4.8% |
| Vulkan | 1920 × 1080 | 0.4464 | 0.4513 | +1.1% | −0.4% |
| DX12 | 1920 × 1080 | 1.1172 | 1.1071 | −0.9% | −1.7% |

At 4K the adaptive path chose compute in five of five long Vulkan runs and four of five long DX12 runs. At 1080p both arms used compute. The DX12 short runs varied considerably. First-use pipeline creation can also dominate CPU time. Report startup, steady state and scene results separately. This comparison measures kernel selection. It does not isolate the cost of frame scheduling, parallel recording or a second queue.
