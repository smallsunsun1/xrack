@group(0) @binding(4) var<storage,read> pieces:array<vec4u>;
@group(0) @binding(8) var<storage,read_write> samples:array<vec4u>;
fn block_count()->u32{return frame.counts.x*frame.work.x;}
fn block_size(block:u32)->u32{return pieces[block].z;}
fn target_size()->vec2f{return vec2f(frame.screen.xy);}
fn scissor_bounds()->vec4f{return vec4f(0.,0.,target_size());}
fn one_sample()->bool{return true;}
// Streamed cuts were already tested against the shared pyramid.
fn hidden(lo:vec3f,hi:vec3f)->bool{return false;}
fn clip_vertex(block:u32,k:u32)->vec4f{
    let desc=pieces[block];
    let v=mesh[desc.y+k];
    let actor=actors[desc.x];
    if (frame.work.w&16u)!=0u {
        return project(actor.root.xyz+frame.actor_offset.xyz+rotate_by(actor.orientation,v.p.xyz)*actor.root.w);
    }
    return project(world_point(actor,v,skin_matrix(desc.x,v)));
}
fn color_index(block:u32,k:u32)->u32{return 96u*block+k;}
fn cover(i:u32,p:vec2u,bary:vec3f,z:f32)->u32{
    samples[i]=vec4u(p.x|(p.y<<16u),bitcast<vec3u>(vec3f(bary.yz,z)));
    return 2u;
}
