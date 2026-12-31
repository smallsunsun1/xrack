//! Atomically replace the previous frame's exported images and buffers.
//! The next graph imports them by name. Driver retirement owns any handles
//! still referenced by an earlier, already submitted command buffer.
use super::*;

pub struct HistoryResources {
    limit: u64,
    bytes: u64,
    generation: u64,
    device: Option<wgpu::Device>,
    values: BTreeMap<String, (Kind, Physical)>,
}
impl HistoryResources {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            bytes: 0,
            generation: 0,
            device: None,
            values: BTreeMap::new(),
        }
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn clear(&mut self) {
        self.values.clear();
        self.device = None;
        self.bytes = 0;
        self.generation = self.generation.saturating_add(1);
    }
    /// Publish a complete generation. Entries not supplied are retired.
    /// Duplicate keys, borrowed handles, missing exports or excessive memory
    /// leave the previous generation intact.
    pub fn advance(
        &mut self,
        outputs: &Extracted,
        entries: &[(&str, Resource)],
    ) -> Result<(), String> {
        let mut next = BTreeMap::new();
        let mut bytes = 0u64;
        let mut seen = BTreeSet::new();
        for &(name, id) in entries {
            if name.trim().is_empty() || next.contains_key(name) || !seen.insert(id) {
                return Err("invalid or repeated history binding".into());
            }
            let kind = *outputs
                .kinds
                .get(&id)
                .ok_or("history needs a graph-owned export")?;
            let handle = if let Some(t) = outputs.texture(id) {
                Physical::Texture(t.clone())
            } else if let Some(b) = outputs.buffer(id) {
                Physical::Buffer(b.clone())
            } else {
                return Err("unavailable history output".into());
            };
            bytes = bytes
                .checked_add(kind.bytes())
                .ok_or("history size overflow")?;
            if bytes > self.limit {
                return Err(format!(
                    "history requires {bytes} bytes, limit {}",
                    self.limit
                ));
            }
            next.insert(name.to_owned(), (kind, handle));
        }
        self.values = next;
        self.device = if entries.is_empty() {
            None
        } else {
            outputs.device.clone()
        };
        self.bytes = bytes;
        self.generation = self.generation.saturating_add(1);
        Ok(())
    }
    /// A new device or a resized descriptor invalidates the old sample.
    /// In that case no declaration is added and the caller can seed the frame.
    pub fn import<'a>(
        &'a self,
        renderer: &crate::Renderer,
        graph: &mut FrameGraph,
        name: &str,
        expected: Kind,
    ) -> Option<(Resource, ImageInput<'a>)> {
        let (kind, value) = self.values.get(name)?;
        if self.device.as_ref() != Some(&renderer.device) || *kind != expected {
            return None;
        }
        let id = graph.history(name, expected);
        let binding = match value {
            Physical::Texture(t) => ImageInput::Texture(id, t),
            Physical::Buffer(b) => ImageInput::Buffer(id, b),
        };
        Some((id, binding))
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a graphics adapter"]
fn rdg_history_images_and_buffers_commit_and_invalidate_together() -> Result<(), String> {
    let r = tests::renderer()?;
    let kind = Kind::Image {
        size: [5, 3],
        format: wgpu::TextureFormat::Rgba8Unorm,
        mips: 1,
        layers: 1,
    };
    let tiny = Kind::Buffer { bytes: 4 };
    let mut g = FrameGraph::default();
    let image = g.resource("scene", kind, false);
    let data = g.resource("exposure", tiny, false);
    g.upload_image("color", image.plane(0, 0), vec![125; 60])?;
    g.upload_buffer("first", data, 0, vec![1, 2, 3, 4])?;
    g.export_as(image, Access::CopySrc)?;
    g.export_as(data, Access::CopySrc)?;
    let frame = r.submit_graph(&g, &[], GraphBudget::default(), QueuePolicy::Serial)?;
    let mut set = HistoryResources::new(64);
    let keys = [("scene", image), ("exposure", data)];
    set.advance(&frame.outputs, &keys)?;
    assert_eq!((set.generation(), set.bytes()), (1, 64));
    assert!(
        set.advance(&frame.outputs, &[("bad", image), ("bad", data)])
            .is_err()
    );
    assert!(
        set.advance(&frame.outputs, &[("a", image), ("b", image)])
            .is_err()
    );
    assert!(
        HistoryResources::new(63)
            .advance(&frame.outputs, &keys)
            .is_err()
    );
    assert_eq!((set.generation(), set.bytes()), (1, 64));
    drop(frame);
    let mut parent = FrameGraph::default();
    assert!(set.import(&r, &mut parent, "scene", tiny).is_none());
    assert!(parent.resources.is_empty());
    let (old, a) = set
        .import(&r, &mut parent, "scene", kind)
        .ok_or("missing color")?;
    let (value, b) = set
        .import(&r, &mut parent, "exposure", tiny)
        .ok_or("missing buffer")?;
    let read = parent.read_image("pixel data", old.plane(0, 0))?;
    let buf = parent.read_buffer("exposure data", value, 0..4)?;
    let plan = parent.compile(false)?;
    assert_eq!(plan.memory().history_bytes, 64);
    assert_eq!(plan.memory().primary(), 0);
    let mut next = r.submit_graph(
        &parent,
        &[a, b],
        GraphBudget::default(),
        QueuePolicy::Serial,
    )?;
    set.clear();
    let result = next
        .readback
        .take()
        .ok_or("missing history readback")?
        .wait()?;
    assert_eq!(result[&read], [125u8; 60]);
    assert_eq!(result[&buf], [1u8, 2, 3, 4]);
    assert_eq!((set.generation(), set.bytes()), (2, 0));
    Ok(())
}
