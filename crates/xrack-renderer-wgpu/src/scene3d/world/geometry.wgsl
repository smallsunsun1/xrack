struct Vertex { p:vec4f, normal:vec4f, uv:vec4f, bones:array<vec4u,2>, weights:array<vec4f,2> }
@group(0) @binding(1) var<storage,read> actors:array<Actor>;
@group(0) @binding(2) var<storage,read> mesh:array<Vertex>;
@group(0) @binding(3) var<storage,read> poses:array<mat3x4f>;
fn joint_matrix(index:u32)->mat4x4f {
    let rows=poses[index];
    return transpose(mat4x4f(rows[0],rows[1],rows[2],vec4f(0.,0.,0.,1.)));
}
@group(0) @binding(14) var<storage,read> pose_map:array<u32>;
fn skin_matrix(id:u32,v:Vertex)->mat4x4f{
    if (frame.work.w&16u)!=0u {
        return mat4x4f(vec4f(1,0,0,0),vec4f(0,1,0,0),vec4f(0,0,1,0),vec4f(0,0,0,1));
    }
    let owner=pose_map[2u+frame.scene.x+id];
    if all(v.weights[1]==vec4f(0.)) && all(v.weights[0].zw==vec2f(0.)) {
        var pair=joint_matrix(owner*frame.counts.y+v.bones[0].x)*v.weights[0].x;
        if v.weights[0].y>0. {
            pair+=joint_matrix(owner*frame.counts.y+v.bones[0].y)*v.weights[0].y;
        }
        return pair;
    }
    var skin=mat4x4f();
    for(var k=0u;k<8u;k++){
        // Index vectors directly so private temporaries do not inherit
        // the storage buffer's array layout.
        let weight=select(v.weights[0],v.weights[1],k>=4u)[k%4u];
        if weight>0.{
            let joint=select(v.bones[0],v.bones[1],k>=4u)[k%4u];
            skin+=joint_matrix(owner*frame.counts.y+joint)*weight;
        }
    }
    return skin;
}
fn rest_point(actor:Actor,v:Vertex,skin:mat4x4f)->vec3f{
    return (actor.root.xyz + frame.actor_offset.xyz)+rotate_by(actor.orientation,(skin*v.p).xyz)*actor.root.w;
}

// Use the persistent root, so a floating-origin rebase preserves wind phase.
fn gust(actor:Actor)->vec2f{
    let phase=dot(actor.root.xz,vec2f(0.31,0.17))+frame.params.x*frame.wind.w*6.2831853;
    return frame.wind.xy*(0.72*sin(phase)+0.28*sin(phase*1.67+1.4));
}
fn world_point(actor:Actor,v:Vertex,skin:mat4x4f)->vec3f{
    if frame.actor_offset.w==0. {return rest_point(actor,v,skin);}
    let q=(skin*v.p).xyz;
    let h=clamp(q.y/frame.wind.z,0.,1.);
    let bend=gust(actor)*h*h;
    return (actor.root.xyz+frame.actor_offset.xyz)+rotate_by(actor.orientation,q+vec3f(bend.x,0.,bend.y))*actor.root.w;
}
