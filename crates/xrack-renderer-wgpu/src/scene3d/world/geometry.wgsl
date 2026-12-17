struct Vertex { p:vec4f, normal:vec4f, uv:vec4f, bones:array<vec4u,2>, weights:array<vec4f,2> }
@group(0) @binding(1) var<storage,read> actors:array<Actor>;
@group(0) @binding(2) var<storage,read> mesh:array<Vertex>;
@group(0) @binding(3) var<storage,read> poses:array<mat4x4f>;
@group(0) @binding(14) var<storage,read> pose_map:array<u32>;
fn skin_matrix(id:u32,v:Vertex)->mat4x4f{
    if (frame.work.w&16u)!=0u {
        return mat4x4f(vec4f(1,0,0,0),vec4f(0,1,0,0),vec4f(0,0,1,0),vec4f(0,0,0,1));
    }
    let owner=pose_map[2u+frame.scene.x+id];
    if all(v.weights[1]==vec4f(0.)) && all(v.weights[0].zw==vec2f(0.)) {
        var pair=poses[owner*frame.counts.y+v.bones[0].x]*v.weights[0].x;
        if v.weights[0].y>0. {
            pair+=poses[owner*frame.counts.y+v.bones[0].y]*v.weights[0].y;
        }
        return pair;
    }
    var skin=mat4x4f();
    for(var k=0u;k<8u;k++){
        let weight=v.weights[k/4u][k%4u];
        if weight>0.{
            skin+=poses[owner*frame.counts.y+v.bones[k/4u][k%4u]]*weight;
        }
    }
    return skin;
}
fn world_point(actor:Actor,v:Vertex,skin:mat4x4f)->vec3f{
    return (actor.root.xyz + frame.actor_offset.xyz)+rotate_by(actor.orientation,(skin*v.p).xyz)*actor.root.w;
}
