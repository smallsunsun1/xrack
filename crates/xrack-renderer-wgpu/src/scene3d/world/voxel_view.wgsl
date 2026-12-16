// Instanced rigid mesh data is copied in object space. All transformation,
// clipping, projection and voxel coverage execute on the GPU.
struct Rigid{rows:array<vec4f,3>}
@group(0) @binding(1) var<storage,read> positions:array<vec4f>;
@group(0) @binding(2) var<storage,read> instances:array<Rigid>;
@group(0) @binding(3) var<storage,read> tiles:array<vec4u>;
fn to_world(id:u32,p:vec4f)->vec3f{
    let rows=instances[id].rows;
    let world=vec3f(dot(rows[0],p),dot(rows[1],p),dot(rows[2],p));
    return world;
}
@compute @workgroup_size(64)
fn voxelize_view(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let tile=tiles[group.x];
    if lane>=tile.z{return;}
    let base=tile.y+3u*lane;
    cover_triangle(to_world(tile.x,positions[base]),
                   to_world(tile.x,positions[base+1u]),
                   to_world(tile.x,positions[base+2u]),0xffffffffu);
}
