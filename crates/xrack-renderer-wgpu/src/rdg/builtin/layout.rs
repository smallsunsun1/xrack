//! Legalize the layout annotations of SPIR-V emitted by XRack's Naga writer.
//! Buffer, push-constant and interface types retain their full ABI. Types
//! used exclusively by shader variables have no host offsets or strides.
use spirv::{Decoration, Op, StorageClass};

const LOCAL: u8 = 1;
const INTERFACE: u8 = 2;

// The only input is the output of write_vec on a validated Naga module.
// Record instruction boundaries once. Naga emits nested types before users.
fn instructions(words: &[u32]) -> Result<Vec<(usize, Op)>, String> {
    if words.len() < 5 || words[0] != spirv::MAGIC_NUMBER {
        return Err("missing SPIR-V header".into());
    }
    let mut declarations = Vec::new();
    let mut i = 5;
    while i < words.len() {
        let len = (words[i] >> 16) as usize;
        if len == 0 || len > words.len() - i {
            return Err("truncated SPIR-V instruction".into());
        }
        match Op::from_u32(words[i] & 0xffff) {
            Some(Op::Function) => break,
            Some(
                op @ (Op::TypePointer
                | Op::TypeArray
                | Op::TypeRuntimeArray
                | Op::TypeStruct
                | Op::Decorate
                | Op::MemberDecorate),
            ) => declarations.push((i, op)),
            _ => {}
        }
        i += len;
    }
    Ok(declarations)
}

pub(in crate::rdg) fn legalize(mut words: Vec<u32>) -> Result<Vec<u32>, String> {
    let declarations = instructions(&words)?;
    let mut use_class = vec![0u8; words[3] as usize];
    for &(i, op) in &declarations {
        if op == Op::TypePointer {
            let class = StorageClass::from_u32(words[i + 2]);
            let pointee = words[i + 3] as usize;
            use_class[pointee] |= match class {
                Some(StorageClass::Function | StorageClass::Private | StorageClass::Workgroup) => {
                    LOCAL
                }
                _ => INTERFACE,
            };
        }
    }
    for &(i, op) in declarations.iter().rev() {
        let class = use_class[words[i + 1] as usize];
        match op {
            Op::TypeArray | Op::TypeRuntimeArray => use_class[words[i + 2] as usize] |= class,
            Op::TypeStruct => {
                let end = i + (words[i] >> 16) as usize;
                for &member in &words[i + 2..end] {
                    use_class[member as usize] |= class;
                }
            }
            _ => {}
        }
    }
    let mut copied = 0;
    let mut output = 0;
    for (i, op) in declarations {
        let layout = match op {
            Op::Decorate => words[i + 2] == Decoration::ArrayStride as u32,
            Op::MemberDecorate => matches!(
                Decoration::from_u32(words[i + 3]),
                Some(
                    Decoration::Offset
                        | Decoration::MatrixStride
                        | Decoration::RowMajor
                        | Decoration::ColMajor
                )
            ),
            _ => false,
        };
        if !layout || use_class[words[i + 1] as usize] != LOCAL {
            continue;
        }
        // Preserve all IDs, decorations on bindings, and the executable body.
        let end = i + (words[i] >> 16) as usize;
        words.copy_within(copied..i, output);
        output += i - copied;
        copied = end;
    }
    if copied > 0 {
        words.copy_within(copied.., output);
        words.truncate(output + words.len() - copied);
    }
    Ok(words)
}

#[test]
fn rdg_spirv_preserves_buffer_and_matrix_layouts_but_removes_local_strides() -> Result<(), String> {
    use wgpu::naga::{self as n, back::spv};
    let source = r#"
        struct Payload { matrix: mat4x4f, lanes: array<vec4u, 3> }
        struct Local { xy: vec2u, pairs: array<vec2u, 2> }
        @group(0) @binding(7) var<storage, read_write> dst: Payload;
        var<workgroup> tile: array<u32, 8>;
        var<private> value: Local;
        @compute @workgroup_size(8)
        fn main(@builtin(local_invocation_index) i: u32) {
            tile[i] = i;
            workgroupBarrier();
            value.pairs[1].x = tile[7u - i];
            if i == 0u { dst.lanes[1].x = value.pairs[1].x; }
        }
    "#;
    let module = n::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    let info = n::valid::Validator::new(
        n::valid::ValidationFlags::all(),
        n::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|e| e.to_string())?;
    let words = spv::write_vec(
        &module,
        &info,
        &spv::Options {
            lang_version: (1, 5),
            ..Default::default()
        },
        None,
    )
    .map_err(|e| e.to_string())?;
    let normalized = legalize(words.clone())?;
    assert_eq!(normalized[..5], words[..5]);
    let body = |words: &[u32]| {
        let mut i = 5;
        while words[i] & 0xffff != Op::Function as u32 {
            i += (words[i] >> 16) as usize;
        }
        i
    };
    assert_eq!(normalized[body(&normalized)..], words[body(&words)..]);
    let mut strides = Vec::new();
    let mut matrix_stride = None;
    let mut binding = None;
    for (i, op) in instructions(&normalized)? {
        match op {
            Op::Decorate if normalized[i + 2] == Decoration::Binding as u32 => {
                binding = Some(normalized[i + 3])
            }
            Op::Decorate if normalized[i + 2] == Decoration::ArrayStride as u32 => {
                strides.push(normalized[i + 3])
            }
            Op::MemberDecorate if normalized[i + 3] == Decoration::MatrixStride as u32 => {
                matrix_stride = Some(normalized[i + 4])
            }
            _ => {}
        }
    }
    assert_eq!(strides, [16]);
    assert_eq!(matrix_stride, Some(16));
    assert_eq!(binding, Some(7));
    assert_eq!(legalize(normalized.clone())?, normalized);
    Ok(())
}
