use super::*;
fn pixels(w: u32, h: u32) -> Kind {
    Kind::Image {
        size: [w, h],
        format: wgpu::TextureFormat::Rgba8Unorm,
        mips: 1,
        layers: 1,
    }
}

#[test]
fn rdg_transfer_versioning_and_terminal_access() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let b = g.resource("data", Kind::Buffer { bytes: 16 }, false);
    let tex = g.resource("col", pixels(3, 5), false);
    let other = FrameGraph::default().resource("x", Kind::Buffer { bytes: 4 }, true);
    let before = g.tasks.len();
    assert!(g.upload_buffer("bad offset", b, 1, vec![0; 4]).is_err());
    assert!(
        g.upload_buffer("overflow", b, u64::MAX, vec![0; 4])
            .is_err()
    );
    assert!(
        g.upload_buffer("bad resource", other, 0, vec![0; 4])
            .is_err()
    );
    assert!(g.copy_buffer("self", b, 0..4, b, 4).is_err());
    assert!(g.read_buffer("wrong resource", tex, 0..4).is_err());
    assert!(
        g.upload_image("bad payload", tex.plane(0, 0), vec![0; 59])
            .is_err()
    );
    assert!(g.read_image("absent mip", tex.plane(1, 0)).is_err());
    assert!(g.export_as(b, Access::Sample).is_err());
    assert_eq!(before, g.tasks.len());
    let old = g.upload_buffer("dead upload", b, 0, vec![0; 8])?;
    g.upload_buffer("prefix", b, 0, vec![1; 8])?;
    g.clear_buffer("clear tail", b, 8..16)?;
    g.export_as(b, Access::Vertex)?;
    let p = g.compile(false)?;
    assert_eq!(p.culled, [(old, "dead upload".into())]);
    assert!(
        p.passes
            .last()
            .is_some_and(|p| p.barriers.iter().all(|b| b.to == Access::Vertex))
    );
    g.clear_buffer("too late", b, 0..16)?;
    assert!(g.compile(false).is_err());
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_managed_graph_batches_uploads_rebinds_and_extracts_without_stalling() -> Result<(), String> {
    let r = tests::renderer()?;
    let mut g = FrameGraph::default();
    let image = g.resource(
        "atlas",
        Kind::Image {
            size: [26, 14],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 2,
            layers: 2,
        },
        false,
    );
    let result = g.resource("color", pixels(13, 7), false);
    let data = g.resource("data", Kind::Buffer { bytes: 20 }, false);
    let read = g.resource("read", Kind::Buffer { bytes: 20 }, false);
    let src = image.plane(1, 1);
    let dead = g.upload_image("unused version", src, vec![255; 13 * 7 * 4])?;
    let tex_id = g.upload_image("pixels", src, vec![0; 13 * 7 * 4])?;
    let input = g.upload_buffer("args", data, 4, vec![0; 12])?;
    g.clear_buffer("prefix", read, 0..8)?;
    g.copy_buffer("body", data, 4..16, read, 8)?;
    let buffer_id = g.read_buffer("read body", read, 0..20)?;
    let mut child = FrameGraph::default();
    let input_image = child.resource("source", g.binding_kind(image)?, true);
    let target = child.resource("target", pixels(13, 7), false);
    child.image_filter(
        "permutation",
        input_image.plane(1, 1),
        target.plane(0, 0),
        "fn filter_pixel(p:vec2u)->vec4f{return load_pixel(vec2i(p)).bgra;}",
    )?;
    child.export(target)?;
    let linked = g.link("grade", &child, &[(input_image, image)])?;
    g.copy_image(
        "transfer plane",
        linked.resource(target)?.plane(0, 0),
        result.plane(0, 0),
    )?;
    let image_id = g.read_image("read pixels", result.plane(0, 0))?;
    g.export_as(result, Access::CopySrc)?;
    g.export_as(read, Access::CopySrc)?;
    let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(0))?;
    assert!(exec.arena().plan().culled.iter().any(|&(p, _)| p == dead));
    assert!(exec.update_upload(dead, vec![1; 13 * 7 * 4]).is_err());
    assert!(exec.update_upload(input, vec![1; 8]).is_err());
    let (up, down) = exec.transfer_storage();
    assert_eq!(up, 256 * 7 + 12);
    assert_eq!(down, 32 + 256 * 7);
    assert!(
        r.submit_graph(
            &g,
            &[],
            GraphBudget {
                transfer: Some(up + down - 1),
                ..Default::default()
            },
            QueuePolicy::Serial
        )
        .is_err()
    );
    let mut pending = Vec::new();
    for stamp in [14u8, 62] {
        exec.update_upload(tex_id, [stamp, 1, 2, 255].repeat(13 * 7))?;
        exec.update_upload(input, vec![stamp; 12])?;
        let (result, capture) = capture(|| exec.submit_managed(QueuePolicy::Serial));
        result?;
        assert!(
            capture
                .events
                .iter()
                .any(|e| e["type"] == "transfer_batch" && e["uploads"] == 2 && e["downloads"] == 2)
        );
        pending.push((stamp, exec.take_readback().ok_or("missing downloads")?));
    }
    let mut final_frame = exec.submit_and_extract(QueuePolicy::Serial)?;
    let check = |stamp: u8, data: Downloads| {
        assert_eq!(data[&image_id], [2, 1, stamp, 255].repeat(13 * 7));
        assert_eq!(data[&buffer_id], [vec![0; 8], vec![stamp; 12]].concat());
    };
    for (stamp, mut readback) in pending {
        let data = match readback.poll()? {
            Some(v) => v,
            None => readback.wait()?,
        };
        check(stamp, data);
    }
    assert!(final_frame.outputs.texture(image).is_none());
    assert!(final_frame.outputs.buffer(data).is_none());
    let mut next = FrameGraph::default();
    let tex = next.resource("previous", pixels(13, 7), true);
    let buf = next.resource("previous values", Kind::Buffer { bytes: 20 }, true);
    let t = next.read_image("image", tex.plane(0, 0))?;
    let b = next.read_buffer("bytes", buf, 8..20)?;
    let bindings = [
        ImageInput::Buffer(
            buf,
            final_frame
                .outputs
                .buffer(read)
                .ok_or("missing exported buffer")?,
        ),
        ImageInput::Texture(
            tex,
            final_frame
                .outputs
                .texture(result)
                .ok_or("missing exported texture")?,
        ),
    ];
    assert!(
        r.submit_graph(
            &next,
            &bindings[..1],
            GraphBudget::default(),
            QueuePolicy::Serial
        )
        .is_err()
    );
    assert!(
        r.submit_graph(
            &next,
            &[bindings[0], bindings[0]],
            GraphBudget::default(),
            QueuePolicy::Serial
        )
        .is_err()
    );
    let mut reused = r.submit_graph(&next, &bindings, GraphBudget::default(), QueuePolicy::Auto)?;
    check(
        62,
        final_frame
            .readback
            .take()
            .ok_or("missing last downloads")?
            .wait()?,
    );
    drop(final_frame);
    let bytes = reused
        .readback
        .take()
        .ok_or("missing chained readback")?
        .wait()?;
    assert_eq!(bytes[&t], [2, 1, 62, 255].repeat(13 * 7));
    assert_eq!(bytes[&b], vec![62; 12]);
    println!(
        "batched readback {:?} upload={up} download={down} plane=13x7",
        r.device.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires placed attachments"]
fn rdg_full_plane_activation_and_storage_writes_are_visible_after_alias() -> Result<(), String> {
    let r = tests::renderer()?;
    let mut g = FrameGraph::default();
    let t = |format| Kind::Image {
        size: [256, 256],
        format,
        mips: 1,
        layers: 1,
    };
    let a = g.resource("single channel", t(wgpu::TextureFormat::R8Unorm), false);
    let b = g.resource("storage color", t(wgpu::TextureFormat::Rgba8Unorm), false);
    let p = g.resource("gap", Kind::Buffer { bytes: 64 }, false);
    g.upload_image("original", a.plane(0, 0), vec![29; 256 * 256])?;
    let old = g.read_image("keep old", a.plane(0, 0))?;
    let gap = g.clear_buffer("independent clear", p, 0..64)?;
    g.depends_on(gap, old)?;
    let check = g.read_buffer("gap read", p, 0..4)?;
    let create = g.upload_image("second", b.plane(0, 0), [5, 7, 9, 255].repeat(256 * 256))?;
    g.depends_on(create, check)?;
    let prior = g.read_image("before compute", b.plane(0, 0))?;
    let source="@group(0) @binding(1) var v:texture_storage_2d<rgba8unorm,write>;
        @compute @workgroup_size(8,8) fn update(@builtin(global_invocation_id) id:vec3u){textureStore(v,id.xy,vec4f(0.,1.,0.,1.));}";
    g.dispatch_shader(
        "write storage",
        source,
        "update",
        &[(0, 1, ShaderInput::Resource(b))],
        Grid::Direct([32, 32, 1]),
    )?;
    let after = g.read_image("after compute", b.plane(0, 0))?;
    let frame = r.submit_graph(&g, &[], GraphBudget::default(), QueuePolicy::Serial)?;
    if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
        && cfg!(target_arch = "x86_64")
        && matches!(
            r.device.adapter_info().backend,
            wgpu::Backend::Vulkan | wgpu::Backend::Dx12
        )
    {
        assert!(
            frame.heap.switches.iter().any(HeapSwitch::split),
            "{:?}",
            frame.heap
        );
        assert!(frame.heap.heap_bytes < frame.heap.unaliased_bytes);
    }
    let result = frame.readback.ok_or("missing storage readback")?.wait()?;
    assert!(result[&old].iter().all(|&v| v == 29));
    assert_eq!(result[&check], [0; 4]);
    assert!(result[&prior].chunks_exact(4).all(|v| v == [5, 7, 9, 255]));
    assert!(
        result[&after]
            .chunks_exact(4)
            .all(|v| v == [0, 255, 0, 255])
    );
    println!(
        "storage alias {:?} {}/{}",
        r.device.adapter_info().backend,
        frame.heap.heap_bytes,
        frame.heap.unaliased_bytes
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_transient_buffers_share_offsets_keep_array_length_and_enforce_budget() -> Result<(), String>
{
    let r = tests::renderer()?;
    let mut g = FrameGraph::default();
    let mut alloc = |bytes| g.resource(format!("scratch {bytes}"), Kind::Buffer { bytes }, false);
    let a = alloc(4096);
    let b = alloc(2048);
    let c = alloc(1024);
    let d = alloc(3072);
    g.upload_buffer("large", a, 0, vec![11; 4096])?;
    let ra = g.read_buffer("capture large", a, 0..4096)?;
    let wb = g.upload_buffer("left", b, 0, vec![19; 2048])?;
    g.depends_on(wb, ra)?;
    let wc = g.upload_buffer("right", c, 0, vec![0; 1024])?;
    g.depends_on(wc, wb)?;
    let kernel="@group(0) @binding(0) var<storage,read_write> out:array<u32>;
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) p:vec3u){out[p.x]+=arrayLength(&out)+p.x;}";
    let adjust = g.storage_kernel("view length", kernel, &[c], [4, 1, 1])?;
    let rb = g.read_buffer("capture left", b, 0..2048)?;
    g.depends_on(rb, adjust)?;
    let rc = g.read_buffer("capture right", c, 0..1024)?;
    g.depends_on(rc, rb)?;
    let wd = g.upload_buffer("last", d, 0, vec![101; 3072])?;
    g.depends_on(wd, rc)?;
    let rd = g.read_buffer("capture last", d, 0..3072)?;
    let auto = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
    let cap = if auto { 4096 } else { 10240 };
    let budget = |limit| GraphBudget {
        transient: Some(limit),
        ..Default::default()
    };
    assert!(
        r.submit_graph(&g, &[], budget(cap - 1), QueuePolicy::Serial)
            .is_err()
    );
    let (frame, trace) = capture(|| r.submit_graph(&g, &[], budget(cap), QueuePolicy::Serial));
    let frame = frame?;
    assert_eq!(frame.heap.total_bytes, cap);
    if auto {
        assert_eq!(frame.heap.buffer_payload_bytes, 10240);
        assert_eq!(frame.heap.buffer_heap_bytes, 4096);
        assert!(
            frame
                .heap
                .buffers
                .iter()
                .any(|s| s.offset == 2048 && s.bytes == 1024)
        );
        assert!(
            trace
                .events
                .iter()
                .any(|e| e["type"] == "heap" && e["buffer_after"] == 4096)
        );
    }
    let data = frame.readback.ok_or("missing suballocation data")?.wait()?;
    trace.save_test("buffer-layout")?;
    assert_eq!(data[&ra], vec![11; 4096]);
    assert_eq!(data[&rb], vec![19; 2048]);
    assert_eq!(data[&rd], vec![101; 3072]);
    for (i, x) in data[&rc].chunks_exact(4).enumerate() {
        assert_eq!(x, (256u32 + i as u32).to_ne_bytes());
    }
    println!(
        "buffer alias {:?} payload={} physical={} ranges={}",
        r.device.adapter_info().backend,
        frame.heap.buffer_payload_bytes,
        frame.heap.buffer_heap_bytes,
        frame.heap.buffers.len()
    );
    Ok(())
}
#[test]
#[ignore = "requires a GPU"]
fn rdg_co_bound_buffer_ranges_and_exports_do_not_alias() -> Result<(), String> {
    let r = tests::renderer()?;
    let mut g = FrameGraph::default();
    let a = g.resource("staging", Kind::Buffer { bytes: 6144 }, false);
    let b = g.resource("source", Kind::Buffer { bytes: 4096 }, false);
    let c = g.resource("destination", Kind::Buffer { bytes: 2048 }, false);
    g.clear_buffer("large", a, 0..6144)?;
    let end = g.read_buffer("large result", a, 0..16)?;
    let write = g.upload_buffer("seed", b, 0, vec![37; 4096])?;
    g.depends_on(write, end)?;
    g.copy_buffer("copy", b, 1024..3072, c, 0)?;
    let read = g.read_buffer("capture", c, 0..2048)?;
    let frame = r.submit_graph(&g, &[], GraphBudget::default(), QueuePolicy::Serial)?;
    assert!(frame.heap.buffers.len() <= 2);
    assert_eq!(
        frame.readback.ok_or("missing copy")?.wait()?[&read],
        vec![37; 2048]
    );
    g.dedicate(b)?;
    g.export(c)?;
    let frame = r.submit_graph(&g, &[], GraphBudget::default(), QueuePolicy::Serial)?;
    assert!(frame.heap.buffers.is_empty());
    assert_eq!(
        frame.outputs.buffer(c).ok_or("missing output")?.size(),
        2048
    );
    Ok(())
}
