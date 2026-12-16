//! Import only copies immutable asset channels. Per-instance evaluation,
//! hierarchy propagation and inverse-bind multiplication happen in WGSL.
use super::*;
use xrack_runtime::scene3d::{
    AnimatedMesh, MeshAnimationProperty as Property, MeshInterpolation as Interpolation,
    MeshNodeTransform, MeshTopology,
};
#[derive(Clone)]
pub enum Skin {
    /// Uniformly spaced skin transforms, in frame-major order.
    Baked { joints: u32, palette: Vec<Joint> },
    /// Original glTF local tracks and hierarchy, without CPU resampling.
    Gltf(Tracks),
}
#[derive(Clone)]
pub struct Tracks {
    nodes: Vec<[u32; 48]>,
    keys: Vec<[f32; 4]>,
}
const IDENTITY: [[f32; 4]; 4] = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];
fn matrix(dest: &mut [u32], columns: [[f32; 4]; 4]) {
    for (v, x) in dest.iter_mut().zip(columns.into_iter().flatten()) {
        *v = x.to_bits()
    }
}
impl Skin {
    pub fn joints(&self) -> u32 {
        match self {
            Self::Baked { joints, .. } => *joints,
            Self::Gltf(r) => r.nodes.len() as u32,
        }
    }
    pub(super) fn samples(&self) -> usize {
        match self {
            Self::Baked { joints, palette } => palette.len() / (*joints).max(1) as usize,
            Self::Gltf(_) => 1,
        }
    }
    pub(super) fn valid(&self) -> bool {
        if !(1..=192).contains(&self.joints()) {
            return false;
        }
        match self {
            Self::Baked { joints, palette } => {
                !palette.is_empty()
                    && palette.len().is_multiple_of(*joints as usize)
                    && palette.len() <= 4_194_304
                    && palette
                        .iter()
                        .all(|p| finite(p.translation) && quaternion(p.rotation))
            }
            Self::Gltf(r) => !r.keys.is_empty() && r.keys.len() <= 8_388_608,
        }
    }
    pub(super) fn payload_bytes(&self) -> u64 {
        match self {
            Self::Baked { palette, .. } => palette.len() as u64 * 32,
            Self::Gltf(r) => r.keys.len() as u64 * 16 + r.nodes.len() as u64 * 192,
        }
    }
    pub(super) fn encode(&self) -> (Vec<u8>, Vec<u8>) {
        match self {
            Self::Baked { palette, .. } => {
                let mut keys = Vec::with_capacity(palette.len() * 32);
                for p in palette {
                    gpu::floats(&mut keys, p.rotation);
                    gpu::xyz(&mut keys, p.translation, 0.);
                }
                (keys, Vec::new())
            }
            Self::Gltf(r) => {
                let mut keys = vec![];
                let mut nodes = vec![];
                for &v in &r.keys {
                    gpu::floats(&mut keys, v);
                }
                for &n in &r.nodes {
                    gpu::words(&mut nodes, n);
                }
                (keys, nodes)
            }
        }
    }
}
impl Batch {
    /// Select one skinned mesh node and clip by index in AnimatedMesh.
    /// Actor.fps is playback speed (1 = authored rate), phase is in seconds.
    pub fn from_gltf(
        model: &AnimatedMesh,
        mesh_node: usize,
        clip_index: usize,
        capacity: u32,
        texture: VirtualTexture,
        volume: Volume,
    ) -> Result<Self, String> {
        let node = model
            .nodes()
            .get(mesh_node)
            .ok_or("unknown skinned mesh node")?;
        let mesh = model
            .meshes()
            .get(node.mesh.ok_or("no mesh on node")?)
            .ok_or("missing skinned mesh")?;
        let skin = model
            .skins()
            .get(node.skin.ok_or("no skin on node")?)
            .ok_or("missing skin")?;
        let clip = model
            .clips()
            .get(clip_index)
            .ok_or("unknown animation clip")?;
        if !clip.morph_tracks.is_empty()
            || mesh
                .parts()
                .iter()
                .any(|p| p.topology != MeshTopology::Triangles)
        {
            return Err("world skin batches require triangle geometry without morph tracks".into());
        }
        let influences = mesh.influences().ok_or("missing vertex influences")?;
        if influences.len() != mesh.vertices().len() {
            return Err("skin stream length mismatch".into());
        }
        // Remap only ancestors relevant to this skin. Non-joint transform
        // nodes must also participate in hierarchy evaluation.
        let mut active = std::collections::BTreeSet::new();
        for joint in &skin.joints {
            let mut current = Some(joint.node);
            while let Some(id) = current {
                if !active.insert(id) {
                    break;
                }
                current = model.nodes().get(id).ok_or("unknown joint node")?.parent;
            }
        }
        if active.is_empty() || active.len() > 192 {
            return Err("skin exceeds GPU workgroup palette".into());
        }
        let indices = active
            .into_iter()
            .enumerate()
            .map(|(index, id)| (id, index as u32))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut nodes = vec![[0u32; 48]; indices.len()];
        for (&id, &j) in &indices {
            let n = &model.nodes()[id];
            let out = &mut nodes[j as usize];
            out[0] = n.parent.map_or(u32::MAX, |p| indices[&p]);
            out[2] = clip.duration().to_bits();
            let rest = match n.transform {
                MeshNodeTransform::Matrix(columns) => {
                    out[1] = 1;
                    columns
                }
                MeshNodeTransform::Trs {
                    translation: [x, y, z],
                    rotation,
                    scale: [sx, sy, sz],
                } => [[x, y, z, 0.], rotation, [sx, sy, sz, 0.], [0.; 4]],
            };
            matrix(&mut out[4..20], rest);
            matrix(&mut out[20..36], IDENTITY);
        }
        for joint in &skin.joints {
            matrix(
                &mut nodes[indices[&joint.node] as usize][20..36],
                joint.inverse_bind,
            );
        }
        let mut keys = vec![[0.; 4]];
        for track in &clip.tracks {
            let Some(&joint) = indices.get(&track.node) else {
                continue;
            };
            let channel = match track.property {
                Property::Translation => 0,
                Property::Rotation => 1,
                Property::Scale => 2,
            };
            let mode = match track.interpolation {
                Interpolation::Step => 0,
                Interpolation::Linear => 1,
                Interpolation::CubicSpline => 2,
            };
            let stride = if mode == 2 { 3 } else { 1 };
            let k = 36 + channel * 4;
            let dest = &mut nodes[joint as usize];
            if dest[1] != 0
                || dest[k + 1] != 0
                || track.times.is_empty()
                || track.times.len() * stride != track.values.len()
            {
                return Err("invalid node animation tracks".into());
            }
            dest[k..k + 4].copy_from_slice(&[keys.len() as u32, track.times.len() as u32, mode, 0]);
            for (&time, data) in track.times.iter().zip(track.values.chunks_exact(stride)) {
                keys.push([time, 0., 0., 0.]);
                keys.extend_from_slice(data);
            }
        }
        let mut vertices = Vec::with_capacity(influences.len());
        for (v, influence) in mesh.vertices().iter().zip(influences) {
            let mut bones = [0u32; 8];
            for (i, &joint) in influence.joints.iter().enumerate() {
                if influence.weights[i] > 0. {
                    let source = skin
                        .joints
                        .get(joint as usize)
                        .ok_or("invalid vertex bone")?;
                    bones[i] = indices[&source.node];
                }
            }
            vertices.push(Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
                bones,
                weights: influence.weights,
            });
        }
        let result = Self {
            vertices,
            skin: Skin::Gltf(Tracks { nodes, keys }),
            capacity,
            texture,
            volume,
        };
        result.validate()?;
        Ok(result)
    }
}
