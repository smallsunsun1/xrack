// Orthographic sun along +Y. All inputs and history are linear HDR.
// Surface motion maps current UV to previous UV. Zero depth is background.
struct Params {
    sizes:vec4u, // source.xy, reconstructed.zw
    grid:vec4u,  // pages along axis, tile size, physical slots, boxes
    domain:vec4f, // min XZ, span, bias
    sunlight:vec4f, // RGB, history blend
    temporal:vec4f, // jitter XY in source pixels, GI gain, reflection gain
    dirty:vec4f, // XZ union of changed caster bounds, including old positions
}
struct Surface { position:vec4f, normal:vec4f, base:vec4f, motion:vec4f }
struct Obstacle { lo:vec4f, hi:vec4f, radiance:vec4f }
struct Table {
    written:atomic<u32>, missing:atomic<u32>, resident:atomic<u32>, padding:u32,
    // demand flags, physical address + 1, previous owner + 1, dirty physical slots.
    words:array<atomic<u32>>,
}
@group(0) @binding(0) var<uniform> params:Params;
@group(0) @binding(1) var<storage,read> surfaces:array<Surface>;
@group(0) @binding(2) var<storage,read> boxes:array<Obstacle>;
@group(0) @binding(3) var<storage,read_write> table:Table;
@group(0) @binding(4) var<storage,read_write> atlas:array<f32>;
@group(0) @binding(5) var<storage,read_write> lighting:array<vec4f>;
@group(0) @binding(6) var<storage,read> last:array<vec4f>;
@group(0) @binding(7) var<storage,read_write> result:array<vec4f>;

fn pages()->u32{return params.grid.x*params.grid.x;}
fn local_uv(p:vec3f)->vec2f{return (p.xz-params.domain.xy)/params.domain.z;}
fn address(p:vec3f)->u32{
    let uv=local_uv(p);
    if !(all(uv>=vec2f(0.))&&all(uv<vec2f(1.))){return pages();}
    let xy=vec2u(uv*f32(params.grid.x));
    return xy.y*params.grid.x+xy.x;
}
@compute @workgroup_size(8,8)
fn request_pages(@builtin(global_invocation_id) i:vec3u){
    if any(i.xy>=params.sizes.xy){return;}
    let s=surfaces[i.x+i.y*params.sizes.x];
    if s.position.w<=0.{return;}
    let page=address(s.position.xyz);
    if page<pages(){atomicStore(&table.words[page],1u);}
}
// One bounded scan per view. Keep requested pages pinned before allocating
// any newcomers. Over-subscription uses direct shadow queries, never stale data.
@compute @workgroup_size(1)
fn map_pages(){
    let n=pages();
    let slots=params.grid.z;
    let owners=n*2u;
    atomicStore(&table.missing,0u);
    atomicStore(&table.written,0u);
    for(var i=0u;i<slots;i++){
        atomicStore(&table.words[owners+slots+i],0u);
        let owner=atomicLoad(&table.words[owners+i]);
        if owner==0u{continue;}
        let id=owner-1u;
        let step=params.domain.z/f32(params.grid.x);
        let lo=params.domain.xy+vec2f(f32(id%params.grid.x),f32(id/params.grid.x))*step;
        let hi=lo+step;
        if all(lo<=params.dirty.zw)&&all(hi>=params.dirty.xy){
            atomicStore(&table.words[owners+i],0u);
            atomicStore(&table.words[n+id],0u);
            atomicSub(&table.resident,1u);
        }
    }
    var cursor=0u;
    for(var page=0u;page<n;page++){
        if atomicLoad(&table.words[page])==0u{continue;}
        let old=atomicLoad(&table.words[n+page]);
        if old!=0u{continue;}
        loop{
            if cursor>=slots{break;}
            let o=atomicLoad(&table.words[owners+cursor]);
            if o==0u||atomicLoad(&table.words[o-1u])==0u{break;}
            cursor++;
        }
        if cursor==slots{atomicAdd(&table.missing,1u);continue;}
        let owner=atomicLoad(&table.words[owners+cursor]);
        if owner!=0u{atomicStore(&table.words[n+owner-1u],0u);}
        else{atomicAdd(&table.resident,1u);}
        atomicStore(&table.words[n+page],cursor+1u);
        atomicStore(&table.words[owners+cursor],page+1u);
        atomicStore(&table.words[owners+slots+cursor],1u);
        atomicAdd(&table.written,1u);
        cursor++;
    }
    for(var page=0u;page<n;page++){atomicStore(&table.words[page],0u);}

}
fn sun_height(p:vec2f)->f32{
    var h=mesh_height(p);
    for(var i=0u;i<params.grid.w;i++){
        let b=boxes[i];
        if all(p>=b.lo.xz)&&all(p<=b.hi.xz){h=max(h,b.hi.y);}
    }
    return h;
}
@compute @workgroup_size(8,8)
fn raster_pages(@builtin(global_invocation_id)i:vec3u){
    let edge=params.grid.y;
    let n=pages();
    if any(i.xy>=vec2u(edge))||atomicLoad(&table.words[2u*n+params.grid.z+i.z])==0u{return;}
    let id=atomicLoad(&table.words[2u*n+i.z])-1u;
    let base=vec2u(id%params.grid.x,id/params.grid.x)*edge;
    let p=params.domain.xy+(vec2f(base+i.xy)+0.5)/f32(edge*params.grid.x)*params.domain.z;
    atlas[(i.z*edge+i.y)*edge+i.x]=sun_height(p);
}
fn direct(p:vec3f)->f32{
    let id=address(p);
    var h=-1e20;
    if id<pages(){
        let page=atomicLoad(&table.words[pages()+id]);
        let size=params.grid.x*params.grid.y;
        let xy=vec2u(local_uv(p)*f32(size));
        if page!=0u{
            let local=xy%vec2u(params.grid.y);
            h=atlas[((page-1u)*params.grid.y+local.y)*params.grid.y+local.x];
        }else{
            h=sun_height(params.domain.xy+(vec2f(xy)+0.5)/f32(size)*params.domain.z);
        }
    }else{h=sun_height(p.xz);}
    return select(0.,1.,p.y+params.domain.w>=h);
}
fn radiance(p:vec3f,d:vec3f)->vec3f{
    var t=0.01;
    for(var step=0u;step<32u;step++){
        let mesh_sample=mesh_surface(p+d*t);
        var distance_to_geometry=min(params.domain.z,mesh_sample.w);
        var color=mesh_sample.rgb;
        for(var i=0u;i<params.grid.w;i++){
            let box=boxes[i];
            let q=abs(p+d*t-(box.lo.xyz+box.hi.xyz)*0.5)-(box.hi.xyz-box.lo.xyz)*0.5;
            let sdf=length(max(q,vec3f(0.)))+min(max(q.x,max(q.y,q.z)),0.);
            if sdf<distance_to_geometry{distance_to_geometry=sdf;color=box.radiance.rgb;}
        }
        if distance_to_geometry<0.003{return color/(1.+0.1*t*t);}
        t+=distance_to_geometry;
        if t>=params.domain.z{break;}
    }
    return vec3f(0.);
}
@compute @workgroup_size(8,8)
fn shade_surfaces(@builtin(global_invocation_id) i:vec3u){
    if any(i.xy>=params.sizes.xy){return;}
    let idx=i.x+i.y*params.sizes.x;
    let s=surfaces[idx];
    if s.position.w<=0.||dot(s.normal.xyz,s.normal.xyz)<0.00001{lighting[idx]=vec4f(s.base.rgb,0.);return;}
    let p=s.position.xyz;
    let n=normalize(s.normal.xyz);
    var rgb=s.base.rgb*params.sunlight.rgb*(max(n.y,0.)*direct(p));
    if params.temporal.z>0.{
        // One diffuse bounce, stratified in the receiver tangent frame.
        let up=select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(n.y)>0.9);
        let a=normalize(cross(up,n));
        let b=cross(n,a);
        var bounce=vec3f(0.);
        for(var j=0u;j<4u;j++){
            let offset=select(a,b,j>=2u)*select(-1.,1.,j%2u==0u);
            bounce+=radiance(p+n*0.01,normalize(n+offset*0.65));
        }
        rgb+=s.base.rgb*bounce*(params.temporal.z*0.25);
    }
    let mirror=params.temporal.w*(1.-clamp(s.normal.w,0.,1.));
    if mirror>0.{
        let to_eye=vec3f(s.motion.zw,1.);
        rgb+=mirror*radiance(p+n*0.01,reflect(-normalize(to_eye),n));
    }
    lighting[idx]=vec4f(rgb,s.position.w);
}
fn index_of(p:vec2i,size:vec2u)->u32{
    let xy=vec2u(clamp(p,vec2i(0),vec2i(size)-1));
    return xy.y*size.x+xy.x;
}
@compute @workgroup_size(8,8)
fn reconstruct(@builtin(global_invocation_id) i:vec3u){
    let source=params.sizes.xy;
    let dest=params.sizes.zw;
    if any(i.xy>=dest){return;}
    let uv=(vec2f(i.xy)+0.5)/vec2f(dest);
    let xy=uv*vec2f(source)-0.5-params.temporal.xy;
    let low=vec2i(floor(xy));
    let f=fract(xy);
    let nearest=index_of(vec2i(floor(xy+0.5)),source);
    let s=surfaces[nearest];
    let depth=lighting[nearest].w;
    var mn=lighting[nearest].rgb;var mx=mn;
    var sum=vec3f(0.); var weight=0.;
    let tol=max(0.002,abs(depth)*0.02);
    for(var j=0;j<4;j++){
        let offset=vec2i(j%2,j/2);
        let v=lighting[index_of(low+offset,source)];
        if abs(v.w-depth)>tol{continue;}
        mn=min(mn,v.rgb);mx=max(mx,v.rgb);
        let w=select(vec2f(1.)-f,f,offset==vec2i(1));
        sum+=v.rgb*w.x*w.y;weight+=w.x*w.y;
    }
    var color=sum/max(weight,0.000001);
    let prev=uv+s.motion.xy;
    if params.sunlight.w>0. && depth>0. && all(prev>=vec2f(0.))&&all(prev<vec2f(1.)){
        let old=last[index_of(vec2i(prev*vec2f(dest)),dest)];
        if abs(old.w-depth)<=tol{
            let confidence=params.sunlight.w*(1.-clamp(s.base.w,0.,1.));
            color=mix(color,clamp(old.rgb,mn,mx),confidence);
        }
    }
    result[i.y*dest.x+i.x]=vec4f(color,depth);
}
