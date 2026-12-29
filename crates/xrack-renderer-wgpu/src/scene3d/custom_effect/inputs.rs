//! Never overwrite an offset before submission. Rotating pages only drops
//! our handles. Recorded draws keep their own references until completion.
use super::*;

struct Page {
    buffer: wgpu::Buffer,
    end: u64,
    offsets: HashMap<Box<[u8]>, u32>,
}
pub(super) struct Record {
    buffer: wgpu::Buffer,
    pub offset: u32,
    size: u64,
}
impl Record {
    pub fn resource(&self, dynamic: bool) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.buffer,
            offset: if dynamic { 0 } else { u64::from(self.offset) },
            size: wgpu::BufferSize::new(self.size),
        })
    }
}
#[derive(PartialEq)]
pub(super) enum ProgramKey {
    Draw(wgpu::BindGroupLayout, wgpu::Sampler),
    Compute(wgpu::ComputePipeline, u32),
}
struct Cached {
    key: ProgramKey,
    uniform: wgpu::Buffer,
    size: u64,
    input: wgpu::TextureView,
    other: wgpu::TextureView,
    group: wgpu::BindGroup,
}
#[derive(Default)]
pub(super) struct Inputs {
    pages: VecDeque<Page>,
    bindings: VecDeque<Cached>,
}
impl Inputs {
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> Record {
        let size = bytes.len() as u64;
        for page in &self.pages {
            if let Some(&offset) = page.offsets.get(bytes) {
                return Record {
                    buffer: page.buffer.clone(),
                    offset,
                    size,
                };
            }
        }
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(4);
        if self
            .pages
            .front()
            .is_none_or(|p| p.end.next_multiple_of(align) + size > p.buffer.size())
        {
            if self.pages.len() >= 3
                && let Some(old) = self.pages.pop_back()
            {
                self.bindings.retain(|b| b.uniform != old.buffer);
            }
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRack effect uniform page"),
                size: (16 * 1024).max(size),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.pages.push_front(Page {
                buffer,
                end: 0,
                offsets: HashMap::new(),
            });
        }
        let page = &mut self.pages[0];
        let offset = page.end.next_multiple_of(align);
        queue.write_buffer(&page.buffer, offset, bytes);
        page.end = offset + size;
        page.offsets.insert(bytes.into(), offset as u32);
        Record {
            buffer: page.buffer.clone(),
            offset: offset as u32,
            size,
        }
    }
    pub fn bind(
        &mut self,
        key: ProgramKey,
        record: &Record,
        input: &wgpu::TextureView,
        other: &wgpu::TextureView,
        create: impl FnOnce() -> wgpu::BindGroup,
    ) -> wgpu::BindGroup {
        let hit = self.bindings.iter().position(|b| {
            b.key == key
                && b.uniform == record.buffer
                && b.size == record.size
                && b.input == *input
                && b.other == *other
        });
        let entry = hit
            .and_then(|i| self.bindings.remove(i))
            .unwrap_or_else(|| Cached {
                key,
                uniform: record.buffer.clone(),
                size: record.size,
                input: input.clone(),
                other: other.clone(),
                group: create(),
            });
        let group = entry.group.clone();
        self.bindings.truncate(15);
        self.bindings.push_front(entry);
        group
    }
    // Bind groups own their resource handles. Releasing a texture from
    // scratch must also release old groups referring to it.
    pub fn release_view(&mut self, view: &wgpu::TextureView) {
        self.bindings
            .retain(|b| b.input != *view && b.other != *view);
    }
    pub fn retain_views(&mut self, original: &wgpu::TextureView, targets: &VecDeque<Attachment>) {
        let keep = |v: &wgpu::TextureView| v == original || targets.iter().any(|a| a.view == *v);
        self.bindings.retain(|b| keep(&b.input) && keep(&b.other));
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn bytes(&self) -> u64 {
        self.pages.iter().map(|p| p.buffer.size()).sum()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a graphics adapter"]
fn render_feature_uniform_records_reuse_without_overwriting()
-> Result<(), Box<dyn std::error::Error>> {
    let renderer = pollster::block_on(crate::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut inputs = Inputs::default();
    let mut upload = |v: u32| inputs.upload(&renderer.device, &renderer.queue, &v.to_ne_bytes());
    let first = upload(1);
    let second = upload(2);
    assert_eq!(first.buffer, second.buffer);
    assert_ne!(first.offset, second.offset);
    assert_eq!(
        second.offset % renderer.device.limits().min_uniform_buffer_offset_alignment,
        0
    );
    assert_eq!(first.offset, upload(1).offset);
    for i in 3..=1100 {
        upload(i);
    }
    assert!(inputs.pages.len() <= 3);
    assert!(inputs.bytes() <= 3 * 16384);
    renderer.queue.submit([]);
    Ok(())
}
