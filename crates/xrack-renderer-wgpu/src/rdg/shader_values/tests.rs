use super::*;

#[test]
fn rdg_value_array_calls_preserve_control_flow_and_storage_reads() -> Result<(), String> {
    let wgsl = r#"
        const points = array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.));
        @group(0) @binding(0) var<storage,read> inputs:array<u32,4>;
        @group(0) @binding(1) var<storage,read_write> dst:array<vec2f,4>;
        fn adjust(i:u32)->u32{return i%3u;}
        fn sample(i:u32)->vec2f{return points[adjust(i)];}
        fn next(i:u32)->vec2f{return sample(i);}
        @compute @workgroup_size(1) fn main() {
            for(var j=0u; j<4u; j++){
                if j!=2u {dst[j]=next(inputs[j])+points[j%3u];}
            }
        }"#;
    let mut m = n::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    let original = m.functions.len();
    assert!(lower(&mut m)?);
    assert_eq!(m.functions.len(), original + 1);
    assert!(!lower(&mut m)?);
    let ep = &m.entry_points[0].function;
    assert!(
        ep.expressions
            .iter()
            .any(|(_, e)| matches!(e, E::Access{base,..}
        if matches!(ep.expressions[*base], E::GlobalVariable(_))))
    );
    Ok(())
}

#[test]
fn rdg_value_array_arguments_and_returns_stay_out_of_function_storage() -> Result<(), String> {
    let wgsl = r#"
        alias Quad = array<vec2i, 4>;
        fn quad(x: i32) -> Quad {
            return Quad(vec2i(x, 0), vec2i(x, 1), vec2i(x, 2), vec2i(x, 3));
        }
        fn sample(points: Quad, index: u32) -> vec2i { return points[index]; }
        @fragment fn main(@builtin(position) pos: vec4f) -> @location(0) vec2i {
            let i = u32(pos.y) % 4u;
            return sample(quad(i32(pos.x)), i) + quad(i32(pos.y))[i];
        }"#;
    let mut m = n::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    let original = m.functions.len();
    assert!(lower(&mut m)?);
    assert_eq!(m.functions.len(), original + 1);
    assert!(!lower(&mut m)?);
    let no_lookup = |f: &n::Function| {
        !f.expressions
            .iter()
            .any(|(_, e)| matches!(e, E::Access { .. }))
    };
    assert!(m.functions.iter().all(|(_, f)| no_lookup(f)));
    assert!(no_lookup(&m.entry_points[0].function));
    Ok(())
}

#[test]
fn rdg_nested_records_keep_struct_values_and_separate_buffer_storage() -> Result<(), String> {
    let wgsl = r#"
struct Surface { base: vec3f, intensity:f32 }
struct Material { surface: Surface, tint: vec4f, mask:u32 }
@group(0) @binding(0) var<storage,read> src:array<Material>;
@group(0) @binding(1) var<storage,read_write> dst:array<Material>;
fn modify(input:Surface) -> Surface {
  var result = input;
  result.base.x = result.base.y*0.5;
  result.intensity += 0.25;
  return result;
}
fn update(input:Material,i:u32)->Material {
  var value = input;
  for(var j=0u; j<3u; j++){
    let prev = value.surface;
    if (i+j)%2u==1u {
       value.tint.x += prev.intensity;
       value.surface = modify(prev);
    } else {
       value.surface.base.z += value.tint.z;
       value.mask ^= j;
    }
  }
  return value;
}
@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id:vec3u) {
  var m = src[id.x];
  if id.x % 2u == 0u { m = update(m,id.x); }
  dst[id.x] = m;
}"#;
    let mut m = n::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    assert!(lower(&mut m)?);
    assert!(!lower(&mut m)?);
    for f in m
        .functions
        .iter()
        .map(|(_, f)| f)
        .chain(m.entry_points.iter().map(|ep| &ep.function))
    {
        assert!(
            f.local_variables
                .iter()
                .all(|(_, v)| !matches!(m.types[v.ty].inner, n::TypeInner::Struct { .. }))
        );
    }
    Ok(())
}

#[test]
fn rdg_record_initializers_use_the_named_constant_and_zero_default() -> Result<(), String> {
    let wgsl = r#"
struct Vertex { position:vec3f, power:f32 }
struct Data { start:Vertex,delta:Vertex }
const PRESET = Vertex(vec3f(1.,2.,3.), 4.);
@fragment fn main(@builtin(position) pos: vec4f) -> @location(0) vec4f{
    var data = Data(PRESET,Vertex(vec3f(5.),0.25));
    var alternate = PRESET;
    var base = Vertex();
    data.start.power+=pos.x;
    data.delta.position *= data.start.power;
    alternate.power+=pos.y;
    base = data.start;
    return vec4(data.delta.position * alternate.power, base.power);
}"#;
    let mut m = n::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    assert!(lower(&mut m)?);
    let f = &m.entry_points[0].function;
    assert_eq!(f.local_variables.len(), 8);
    assert!(
        f.local_variables
            .iter()
            .all(|(_, v)| !matches!(m.types[v.ty].inner, n::TypeInner::Struct { .. }))
    );
    assert!(!lower(&mut m)?);
    Ok(())
}
