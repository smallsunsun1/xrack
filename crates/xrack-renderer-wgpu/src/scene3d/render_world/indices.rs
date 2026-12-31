//! Resident triangle packets use one three-stage compute region. Store
//! descriptor identities in the schedule and keep device handles on the draw.
use crate::rdg::{Access, FrameGraph, Kind, Use};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Inputs {
    ids: HashMap<wgpu::Buffer, usize>,
    pub layout: Layout,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::scene3d) struct Layout {
    buffers: Vec<(&'static str, u64)>,
    packets: Vec<Packet>,
}

#[derive(Clone, PartialEq, Eq)]
struct Packet {
    vertices: usize,
    indices: usize,
    args: usize,
    build: Option<Build>,
}
#[derive(Clone, PartialEq, Eq)]
struct Build {
    projection: usize,
    remap: usize,
    masks: usize,
    depth: Option<usize>,
}

#[derive(Default)]
pub(in crate::scene3d) struct Bindings {
    pub clear: Vec<Use>,
    pub classify: Vec<Use>,
    pub prefix: Vec<Use>,
    pub emit: Vec<Use>,
    pub draw: Vec<Use>,
}

impl Inputs {
    fn id(&mut self, name: &'static str, buffer: &wgpu::Buffer) -> usize {
        if let Some(&id) = self.ids.get(buffer) {
            return id;
        }
        let id = self.layout.buffers.len();
        self.ids.insert(buffer.clone(), id);
        self.layout.buffers.push((name, buffer.size()));
        id
    }
    pub fn add(
        &mut self,
        vertices: &wgpu::Buffer,
        out: &super::triangles::Packet,
        build: Option<(&wgpu::Buffer, &wgpu::Buffer, Option<&wgpu::Buffer>)>,
    ) {
        let vertices = self.id("mesh vertices", vertices);
        let indices = self.id("ordered indices", &out.elements);
        let args = self.id("indexed indirect", &out.args);
        let build = build.map(|(projection, remap, depth)| Build {
            projection: self.id("triangle projection", projection),
            remap: self.id("mesh remap", remap),
            masks: self.id("triangle masks", &out.masks),
            depth: depth.map(|b| self.id("Hi-Z intervals", b)),
        });
        self.layout.packets.push(Packet {
            vertices,
            indices,
            args,
            build,
        });
    }
}

impl Layout {
    pub fn active(&self) -> bool {
        self.packets.iter().any(|p| p.build.is_some())
    }
    pub fn declare(&self, graph: &mut FrameGraph) -> Bindings {
        let mut retained = vec![false; self.buffers.len()];
        let mut parameters = vec![false; self.buffers.len()];
        for p in &self.packets {
            retained[p.indices] = true;
            retained[p.args] = true;
            if let Some(build) = &p.build {
                parameters[build.projection] = true;
                retained[build.masks] = true;
            }
        }
        let ids = self
            .buffers
            .iter()
            .enumerate()
            .map(|(i, &(name, bytes))| {
                let label = format!("geometry {i}/{name}");
                let kind = Kind::Buffer { bytes };
                if parameters[i] {
                    graph.frame_input(label, kind)
                } else if retained[i] {
                    graph.history(label, kind)
                } else {
                    graph.resource(label, kind, true)
                }
            })
            .collect::<Vec<_>>();
        let mut uses = Bindings::default();
        let mut vertices = vec![false; ids.len()];
        let mut classify = vec![false; ids.len()];
        let mut emit = vec![false; ids.len()];
        for packet in &self.packets {
            if !std::mem::replace(&mut vertices[packet.vertices], true) {
                uses.draw.push(ids[packet.vertices].all(Access::Vertex));
            }
            uses.draw.push(ids[packet.indices].all(Access::Index));
            uses.draw.push(ids[packet.args].at(0..20, Access::Indirect));
            let Some(build) = &packet.build else { continue };
            let masks = ids[build.masks];
            uses.clear.push(masks.all(Access::CopyDst));
            let uniform = ids[build.projection].all(Access::Uniform);
            uses.classify.push(uniform.clone());
            uses.prefix.push(uniform.clone());
            uses.emit.push(uniform);
            for id in [Some(packet.vertices), Some(build.remap), build.depth]
                .into_iter()
                .flatten()
            {
                if !std::mem::replace(&mut classify[id], true) {
                    uses.classify.push(ids[id].all(Access::StorageRead));
                }
            }
            uses.classify.push(masks.all(Access::StorageReadWrite));
            uses.prefix.push(masks.all(Access::StorageReadWrite));
            uses.prefix
                .push(ids[packet.args].at(0..28, Access::StorageWrite));
            uses.emit.push(masks.all(Access::StorageRead));
            if !std::mem::replace(&mut emit[build.remap], true) {
                uses.emit.push(ids[build.remap].all(Access::StorageRead));
            }
            uses.emit
                .push(ids[packet.indices].all(Access::StorageWrite));
        }
        uses
    }
}
