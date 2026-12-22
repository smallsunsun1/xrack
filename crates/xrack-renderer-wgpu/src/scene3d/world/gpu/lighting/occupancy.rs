//! Batches without emitters need just three cross-batch values per cell.
//! The local owner still wins unless a solid overrides every linked mesh.
//! A participant's resolved grid doubles as scratch until the last dispatch.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Operation {
    Gather,
    Distribute,
    Resolve,
}
impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::Gather => "gather_occupancy",
            Self::Distribute => "distribute_occupancy",
            Self::Resolve => "resolve_occupancy",
        }
    }
    fn program(self, count: usize) -> String {
        // Specialize the number of bound grids, never their dimensions,
        // identities or contents. No extra actor buffer or binding arrays.
        let access = if self == Self::Distribute {
            "read"
        } else {
            "read_write"
        };
        let mut code = format!("@group(0) @binding(0) var<storage,{access}> merged:array<u32>;\n");
        let mut block = format!(
            "@compute @workgroup_size(64) fn {}(@builtin(global_invocation_id) gid:vec3u){{\n\
             let i=gid.x+gid.y*16384u;if i>=arrayLength(&merged){{return;}}\n\
             var mask=merged[i];\n",
            self.label()
        );
        let mut output = String::new();
        let mut slot = 1;
        for n in 0..count {
            code.push_str(&format!(
                "@group(0) @binding({slot}) var<storage,read> source{n}:array<u32>;\n"
            ));
            slot += 1;
            block.push_str(&format!("let owner{n}=source{n}[i];\n"));
            if self != Self::Distribute {
                block.push_str(&format!("mask=max(mask,owner{n});\n"));
            }
            if self == Self::Gather {
                continue;
            }
            let target = if n == 0 && self == Self::Resolve {
                String::from("merged")
            } else {
                code.push_str(&format!(
                    "@group(0) @binding({slot}) var<storage,read_write> out{n}:array<u32>;\n"
                ));
                slot += 1;
                format!("out{n}")
            };
            output.push_str(&format!(
                "{target}[i]=select(foreign,owner{n},owner{n}!=0u && mask!=0xffffffffu);\n"
            ));
        }
        if self == Self::Gather {
            block.push_str("merged[i]=mask;\n");
        } else {
            // A foreign zero-emission actor has RGB8 zero and exponent -32.
            block.push_str("let foreign=select(0x80000000u,mask,mask==0u || mask==0xffffffffu);\n");
            block.push_str(&output);
        }
        code.push_str(&block);
        code.push_str("}\n");
        code
    }
}
#[derive(Default)]
pub(super) struct Programs(BTreeMap<(Operation, usize), Compute>);
impl Programs {
    pub(super) fn merge(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        device: &Device,
        members: &[Member],
        groups: [u32; 3],
    ) -> u64 {
        let limits = device.limits();
        let limit = limits
            .max_storage_buffers_per_shader_stage
            .min(limits.max_bindings_per_bind_group)
            .min(16) as usize;
        // World rendering already requires seven storage buffers per stage.
        debug_assert!(limit >= 7);
        let merged = &members[0].resolved;
        enc.clear_buffer(merged, 0, None);
        let mut calls = 0;
        let mut run = |op: Operation, chunk: &[Member]| {
            let kernel = self.0.entry((op, chunk.len())).or_insert_with(|| {
                let module = shader(device, op.label(), &op.program(chunk.len()));
                Compute::new(device, &module, op.label(), &[])
            });
            let mut buffers = vec![merged];
            for (n, peer) in chunk.iter().enumerate() {
                buffers.push(&peer.local);
                if op != Operation::Gather && !(n == 0 && op == Operation::Resolve) {
                    buffers.push(&peer.resolved);
                }
            }
            debug_assert!(buffers.len() <= limit);
            dispatch(enc, device, kernel, &buffers, groups);
            calls += 1;
        };
        let (head, tail) = members.split_at(members.len().min(limit / 2));
        if !tail.is_empty() {
            for chunk in members.chunks(limit - 1) {
                run(Operation::Gather, chunk);
            }
            for chunk in tail.chunks((limit - 1) / 2) {
                run(Operation::Distribute, chunk);
            }
        }
        // Write the leader last. For small groups this one dispatch reads
        // every owner and publishes every recipient, with no copies.
        run(Operation::Resolve, head);
        calls
    }
}
