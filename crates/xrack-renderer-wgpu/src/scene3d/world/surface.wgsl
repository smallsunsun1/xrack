// Auxiliary +Y shadow coverage and an unsigned distance/radiance volume.
// All positions are in world space. The first two components of the
// projected point are pixel coordinates, the third is a positive depth.
struct Face { a:vec4f, b:vec4f, c:vec4f, emission:vec4f }
struct Field { origin_span:vec4f, shape:vec4u }
@group(0) @binding(8) var<storage,read_write> field:array<vec4f>;
@group(0) @binding(9) var<storage,read> faces:array<Face>;
@group(0) @binding(10) var<uniform> volume:Field;
@group(0) @binding(11) var large_depth:texture_depth_2d;
@group(0) @binding(12) var<storage,read_write> micro:array<atomic<u32>>;

fn sq(v:vec3f)->f32{return dot(v,v);}
fn segment(p:vec3f,a:vec3f,b:vec3f)->f32{
    let d=b-a;
    return sq(p-a-clamp(dot(p-a,d)/max(1.e-30,sq(d)),0.,1.)*d);
}
fn distance2(p:vec3f,f:Face)->f32{
    let a=f.a.xyz;
    let b=f.b.xyz;
    let c=f.c.xyz;
    let n=cross(b-a,c-a);
    if sq(n)>1.e-24 && dot(cross(b-a,p-a),n)>=0.
            && dot(cross(c-b,p-b),n)>=0. && dot(cross(a-c,p-c),n)>=0. {
        let t=dot(p-a,n);
        return (t*t)/sq(n);
    }
    return min(segment(p,a,b),min(segment(p,b,c),segment(p,c,a)));
}
fn cell_index(p:vec3u)->u32{
    return p.x+volume.shape.x*(p.y+volume.shape.x*p.z);
}
fn cell_center(p:vec3u)->vec3f{
    return volume.origin_span.xyz+(vec3f(p)+0.5)*(volume.origin_span.w/f32(volume.shape.x));
}
struct Branch { low:vec3f, skip:u32, high:vec3f, face:u32 }
@group(0) @binding(13) var<storage,read> tree:array<Branch>;
@group(0) @binding(14) var<storage,read_write> owner:array<u32>;
@group(0) @binding(15) var<storage,read> edits:array<u32>;
@group(0) @binding(16) var<storage,read_write> repair:array<atomic<u32>>;
@compute @workgroup_size(4,4,4)
fn build_field(@builtin(global_invocation_id) i:vec3u){
    if any(i>=vec3u(volume.shape.x)){return;}
    let p=cell_center(i);
    let cell=cell_index(i);
    let count=edits[0];
    var best=3.e38;
    var found=0xffffffffu;
    if count>0u {
        let old=owner[cell];
        var displaced=false;
        for(var j=0u;j<count;j++){
            displaced=displaced || edits[1u+j]==old;
        }
        if !displaced{
            // The incumbent still exists. Only edited triangles can beat it.
            // Compare exact squared distances, not the rounded cached sqrt.
            found=old;
            best=distance2(p,faces[old]);
            for(var j=0u;j<count;j++){
                let k=edits[1u+j];
                let d=distance2(p,faces[k]);
                if d<best || (d==best && k<found){best=d;found=k;}
            }
            if found==old{return;}
        }
    }
    if found==0xffffffffu {
        var node=0u;
        while node<volume.shape.z*2u-1u {
            let b=tree[node];
            let delta=max(max(b.low-p,p-b.high),vec3f(0.));
            if sq(delta)>best*(1.+1.e-5)+1.e-10 {node=b.skip;continue;}
            if b.face!=0xffffffffu {
                let d=distance2(p,faces[b.face]);
                if d<best || (d==best && b.face<found){best=d;found=b.face;}
            }
            node++;
        }
        atomicAdd(&repair[1],1u);
    }
    owner[cell]=found;
    field[cell]=vec4f(faces[found].emission.xyz,sqrt(best));
    atomicAdd(&repair[0],1u);
}
fn mesh_surface(p:vec3f)->vec4f{
    let uv=(p-volume.origin_span.xyz)/volume.origin_span.w;
    let size=volume.shape.x;
    let i=min(vec3u(clamp(uv,vec3f(0.),vec3f(1.))*f32(size)),vec3u(size-1u));
    let sample=field[cell_index(i)];
    // Distance to a surface is 1-Lipschitz. Subtracting the distance to
    // the voxel center avoids stepping past a thin sheet between centers.
    let outside=length(max(max(-uv,uv-1.),vec3f(0.)))*volume.origin_span.w;
    return vec4f(sample.rgb,max(outside,sample.w-length(cell_center(i)-p)));
}

fn sun_project(p:vec3f)->vec3f {
    let uv=(p-volume.origin_span.xyz)/volume.origin_span.w;
    return vec3f(uv.xz*f32(volume.shape.y),0.5+uv.y*0.5);
}
fn tiny(a:vec3f,b:vec3f,c:vec3f)->bool{
    let lo=floor(min(a.xy,min(b.xy,c.xy)));
    let hi=floor(max(a.xy,max(b.xy,c.xy)));
    return all(hi-lo<vec2f(8.));
}
@vertex fn large_vertex(@builtin(vertex_index) v:u32)->@builtin(position) vec4f {
    let f=faces[v/3u];
    let a=sun_project(f.a.xyz);
    let b=sun_project(f.b.xyz);
    let c=sun_project(f.c.xyz);
    if tiny(a,b,c){return vec4f(0.,0.,-1.,1.);}
    let p=select(select(a,b,v%3u==1u),c,v%3u==2u);
    let ndc=p.xy*(2./f32(volume.shape.y))-1.;
    return vec4f(ndc.x,-ndc.y,p.z,1.);
}
fn edge(a:vec2f,b:vec2f)->f32{return a.x*b.y-a.y*b.x;}
@compute @workgroup_size(8,8)
fn raster_micro(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_id) lane:vec3u) {
    let f=faces[g.x];
    let a=sun_project(f.a.xyz);
    let b=sun_project(f.b.xyz);
    let c=sun_project(f.c.xyz);
    if !tiny(a,b,c){return;}
    let id=vec2u(min(a.xy,min(b.xy,c.xy)))+lane.xy;
    if any(id>=vec2u(volume.shape.y)){return;}
    let p=vec2f(id)+0.5;
    let det=edge(b.xy-a.xy,c.xy-a.xy);
    if abs(det)<1.e-10{return;}
    let uv=vec2f(edge(p-a.xy,c.xy-a.xy),edge(b.xy-a.xy,p-a.xy))/det;
    if any(uv<vec2f(0.)) || uv.x+uv.y>1.{return;}
    let z=a.z+dot(uv,vec2f(b.z,c.z)-a.z);
    atomicMax(&micro[id.y*volume.shape.y+id.x],bitcast<u32>(z));
}
fn mesh_height(p:vec2f)->f32{
    let uv=(p-volume.origin_span.xz)/volume.origin_span.w;
    if any(uv<vec2f(0.))||any(uv>=vec2f(1.)){return -1.e20;}
    let side=volume.shape.y;
    let xy=min(vec2u(uv*f32(side)),vec2u(side-1u));
    let z=max(textureLoad(large_depth,vec2i(xy),0),bitcast<f32>(atomicLoad(&micro[xy.y*side+xy.x])));
    return select(-1.e20,volume.origin_span.y+(2.*z-1.)*volume.origin_span.w,z>0.);
}
