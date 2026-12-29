//! Translate native compute timestamps into the graphics queue clock.
//! Calibrate each submission batch after retirement. Reject disjoint clocks.
use super::*;
use windows::Win32::System::Performance::QueryPerformanceFrequency;
pub(super) struct Timestamps {
    set: ID3D12QueryHeap,
    read: ID3D12Resource,
}
impl Timestamps {
    pub fn new(d: &ID3D12Device) -> Option<Self> {
        let mut set = None;
        let desc = D3D12_QUERY_HEAP_DESC {
            Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
            Count: 3,
            NodeMask: 0,
        };
        // SAFETY: three u64 timestamp values, a COPY_DEST readback buffer
        // and one private query heap per in-flight command list.
        unsafe { d.CreateQueryHeap(&desc, &mut set) }.ok()?;
        let props = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_READBACK,
            CreationNodeMask: 1,
            VisibleNodeMask: 1,
            ..Default::default()
        };
        let data = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 24,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut read = None;
        unsafe {
            d.CreateCommittedResource(
                &props,
                D3D12_HEAP_FLAG_NONE,
                &data,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut read,
            )
        }
        .ok()?;
        Some(Self {
            set: set?,
            read: read?,
        })
    }
    pub fn stamp(&self, list: &ID3D12GraphicsCommandList, i: u32) {
        // SAFETY: recorded in order on a compute list. Resolve only after
        // all three EndQuery calls have been recorded.
        unsafe {
            list.EndQuery(&self.set, D3D12_QUERY_TYPE_TIMESTAMP, i);
            if i == 2 {
                list.ResolveQueryData(&self.set, D3D12_QUERY_TYPE_TIMESTAMP, 0, 3, &self.read, 0);
            }
        }
    }
    pub fn times(&self, lane: &Lane) -> Option<[u64; 3]> {
        let clock = |q: &ID3D12CommandQueue| {
            let (mut gpu, mut cpu) = (0, 0);
            unsafe { q.GetClockCalibration(&mut gpu, &mut cpu) }.ok()?;
            let hz = unsafe { q.GetTimestampFrequency() }.ok()?;
            (gpu != 0 && cpu != 0 && hz != 0).then_some((
                i128::from(gpu),
                i128::from(cpu),
                i128::from(hz),
            ))
        };
        let (g, gcpu, ghz) = clock(&lane.graphics)?;
        let (c, ccpu, chz) = clock(&lane.queue)?;
        let mut freq = 0;
        unsafe { QueryPerformanceFrequency(&mut freq) }.ok()?;
        if freq <= 0 {
            return None;
        }
        // SAFETY: called only after the consuming queue has retired its
        // fence wait. No native data is dereferenced outside the mapped range.
        let mut data = std::ptr::null_mut();
        unsafe { self.read.Map(0, None, Some(&mut data)) }.ok()?;
        let times = if data.is_null() {
            None
        } else {
            Some(unsafe { data.cast::<[u64; 3]>().read_unaligned() })
        };
        unsafe { self.read.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 })) };
        let [a, b, end] = times?;
        if a == 0 || a > b || b >= end {
            return None;
        }
        let translate = |t: u64| {
            u64::try_from(
                g + (i128::from(t) - c) * ghz / chz + (ccpu - gcpu) * ghz / i128::from(freq),
            )
            .ok()
        };
        Some([translate(a)?, translate(b)?, translate(end)?])
    }
}
