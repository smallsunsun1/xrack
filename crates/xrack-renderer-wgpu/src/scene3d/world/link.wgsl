// One invocation owns a whole probe. Contributors dispatch in stable name
// order, then every recipient restores its own exact IDs for self-shadowing.
@group(0) @binding(0) var<storage,read> local_cells:array<u32>;
@group(0) @binding(1) var<storage,read_write> linked_cells:array<u32>;
@group(0) @binding(2) var<storage,read> emitters:array<Actor>;

fn cell_index(p:vec3u)->u32 {return p.x+p.y*16384u;}
@compute @workgroup_size(64)
fn merge_occupants(@builtin(global_invocation_id) gid:vec3u) {
    let i=cell_index(gid);
    if i>=arrayLength(&local_cells){return;}
    let id=local_cells[i];
    if id==0u || linked_cells[i]==0xffffffffu{return;}
    if id==0xffffffffu {linked_cells[i]=id;return;}
    // Local owners are <=65535. Foreign occupants carry RGB8 with a
    // shared six-bit exponent so HDR emission fits one occupancy word.
    let c=emitters[id-1u].material.rgb;
    let e=ceil(log2(max(max(c.r,c.g),max(c.b,exp2(-32.)))));
    let rgb=vec3u(round(clamp(c*exp2(-e),vec3f(0.),vec3f(1.))*255.));
    linked_cells[i]=0x80000000u|(u32(e+32.)<<24u)|(rgb.z<<16u)|(rgb.y<<8u)|rgb.x;
}
@compute @workgroup_size(64)
fn restore_owners(@builtin(global_invocation_id) gid:vec3u){
    let i=cell_index(gid);
    if i>=arrayLength(&local_cells){return;}
    let id=local_cells[i];
    if id!=0u && linked_cells[i]!=0xffffffffu {linked_cells[i]=id;}
}
