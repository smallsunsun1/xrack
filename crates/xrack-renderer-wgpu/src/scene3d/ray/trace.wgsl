// World-space queries over the opaque raster depth. Matrices are rows on
// the host, so all homogeneous points multiply the matrix on the left.
override PT_ONLY:bool=false;
struct TriangleLight { a:vec4f,b:vec4f,c:vec4f,emission:vec4f }
struct PathFrame {emitter_power:f32,jittered:f32,history_shift:vec2f}
struct Params {
    inv:mat4x4f,previous:mat4x4f,clip:mat4x4f,
    viewport:vec4f,sun:vec4f,control:vec4f,options:vec4f,
    lights:array<vec4f,64>,path_frame:PathFrame,emitters:array<TriangleLight,32>,
    path_options:vec4f, background:vec4f, probe:array<vec4f,3>,
    fog:vec4f,fog_depth:vec4f,fog_height:vec4f,view_depth:vec4f,
}
struct Row { x:vec4f,y:vec4f,z:vec4f,tint:vec4f,span:vec4u }
struct Face {a:vec4f,b:vec4f,c:vec4f,color:vec4f}
@group(0) @binding(0) var<uniform> u:Params;
@group(0) @binding(1) var<storage,read> rows:array<Row>;
@group(0) @binding(2) var<storage,read> faces:array<Face>;
@group(0) @binding(4) var depth:DEPTH_TYPE;
@group(0) @binding(5) var source:texture_2d<f32>;
@group(0) @binding(6) var history:texture_2d<f32>;
@group(0) @binding(7) var output_signal:texture_storage_2d<rgba16float,write>;
@group(0) @binding(8) var velocity:texture_2d<f32>;
@group(0) @binding(9) var old_samples:texture_2d<f32>;
@group(0) @binding(10) var new_samples:texture_storage_2d<rgba16float,write>;

@group(0) @binding(13) var surface_data:texture_2d<f32>;
@group(0) @binding(14) var previous_guide:texture_2d<f32>;
@group(0) @binding(15) var guide:texture_storage_2d<rgba16float,write>;

// Previous-frame world cache. One atomic word carries both tag and RGB565
// to avoid tearing. A collision evicts one sample and never mixes its color.
@group(0) @binding(11) var<storage,read> previous_radiance:array<u32>;
@group(0) @binding(12) var<storage,read_write> next_radiance:array<atomic<u32>>;
fn surface_key(p:vec3f,n:vec3f,c:vec3f)->u32{
    let cell=bitcast<vec3u>(vec3i(floor(p*8.)));
    var h=cell.x*73856093u ^ cell.y*19349663u ^ cell.z*83492791u;
    h^=pack4x8snorm(vec4f(round(n*4.)*0.25,1.));
    if (u32(u.options.w)&1u)==0u {h^=pack4x8unorm(vec4f(c,1.))*2654435761u;}
    h=(h^(h>>16u))*2246822519u;
    return (h^(h>>13u))|0x80000000u;
}
fn remember_surface(p:vec3f,n:vec3f,c:vec3f,radiance:vec3f){
    let key=surface_key(p,n,c);
    let v=vec3u(round(sqrt(clamp(radiance*0.25,vec3f(0.),vec3f(1.)))*vec3f(31.,63.,31.)));
    let tag=select(key&0xffff0000u,(key&0x3fff0000u)|0xc0000000u,(u32(u.options.w)&8u)!=0u);
    let word=tag|(v.x<<11u)|(v.y<<5u)|v.z;
    atomicMax(&next_radiance[key&262143u],word);
}
fn miss(limit:f32)->Hit{return Hit(limit,0xffffffffu,0u);}
fn valid(hit:Hit)->bool{return hit.id!=0xffffffffu;}
fn to_local(row:Row,v:vec4f)->vec3f{return vec3f(dot(row.x,v),dot(row.y,v),dot(row.z,v));}
fn normal(hit:Hit,dir:vec3f)->vec3f{
    let face=faces[hit.tri];
    let row=rows[hit.id];
    let n=cross(face.b.xyz-face.a.xyz,face.c.xyz-face.a.xyz);
    let v=normalize(n.x*row.x.xyz+n.y*row.y.xyz+n.z*row.z.xyz);
    return select(v,-v,dot(v,dir)>0.);
}
fn albedo(hit:Hit)->vec3f{return clamp(faces[hit.tri].color.rgb*rows[hit.id].tint.rgb,vec3f(0.),vec3f(1.));}
fn project(q:vec4f)->vec2f{return q.xy/q.w*vec2f(0.5,-0.5)+0.5;}
fn on_screen(uv:vec2f)->bool{return all(uv>=vec2f(0.))&&all(uv<vec2f(1.));}
fn hash(id:u32)->f32{
    var x=id*747796405u+2891336453u;
    x=((x>>((x>>28u)+4u))^x)*277803737u;
    return f32((x>>22u)^x)*2.3283064e-10;
}
fn hemisphere(n:vec3f,seed:u32)->vec3f{
    let a=hash(seed)*6.2831853;
    let r=hash(seed+1u);
    let t=normalize(cross(n,select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(n.y)>0.95)));
    return sqrt(1.-r)*n+sqrt(r)*(cos(a)*t+sin(a)*cross(n,t));
}
fn shade_hit(hit:Hit,d:vec3f,p:vec3f)->vec3f{
    // Visible hits can reuse the full raster material. Off-screen hits use
    // the mesh surface response, including inverse-transpose normals.
    let q=vec4f(p,1.)*u.clip;
    let uv=project(q);
    if q.w>0. && on_screen(uv){
        let at=vec2i(uv*u.viewport.xy);
        let z=textureLoad(depth,at,0);
        if distance(world(uv,z),p)<0.05 {return textureLoad(source,at,0).rgb;}
    }
    let n=normal(hit,d);
    let key=surface_key(p,n,albedo(hit));
    let sample=previous_radiance[key&262143u];
    let age_mask=select(0xffff0000u,0x3fff0000u,(u32(u.options.w)&8u)!=0u);
    if u.viewport.w>0. && sample!=0u && ((sample^key)&age_mask)==0u {
        let v=vec3f(vec3u((sample>>11u)&31u,(sample>>5u)&63u,sample&31u))/vec3f(31.,63.,31.);
        return 4.*v*v;
    }
    return albedo(hit)*(0.12+0.7*max(0.,dot(n,u.sun.xyz))*u.sun.w);
}

fn ray_fresnel(cosine:f32,roughness:f32)->f32{
    let a=1.-cosine;
    return (0.04+0.96*a*a*a*a*a)*(1.-roughness);
}
fn ray_attenuation(t:f32)->f32{
    return 1./(1.+t*t*0.2);
}
struct ResultSet { sun:Hit, diffuse:Hit, mirror:Hit }
struct Shading { delta:vec3f, shadow:f32, ao:f32, bounce:vec3f, reflected:vec3f, diffuse_weight:vec3f }

// The RR composite only tests history alpha for coverage. Storing Z
// near 1.0 with the usual +.01 sentinel discards almost all depth
// resolution in fp16. Encode distance from the far device-depth plane.
fn pt_history_z(z:f32)->f32{
    return max(.000001,select(1.-z,z,u.options.y==1.));
}
fn pt_relative_history()->bool {
    return u.path_options.z>0. || (u32(u.options.w)&16u)!=0u;
}
fn prepare_receiver(gid:vec3u)->Receiver {
    let dims=textureDimensions(output_signal);
    if any(gid.xy>=dims){return Receiver();}
    let k=vec2i(gid.xy);
    let stride=u32(u.viewport.z);
    let pixel=vec2i(min(gid.xy*stride+stride/2u,vec2u(u.viewport.xy)-1u));
    let raster_z=textureLoad(depth,pixel,0);
    var z=raster_z;
    let path=PT_ONLY || (u32(u.control.y)&32u)!=0u;
    let use_lights=!PT_ONLY && ((u32(u.control.y)&16u)!=0u || u.control.z==6.);
    if use_lights {textureStore(new_samples,k,vec4f(0.));}
    if !path && z==1.-u.options.y {
        textureStore(guide,k,vec4f(0.));
        textureStore(output_signal,k,vec4f(0.));return Receiver();
    }
    let uv=(vec2f(pixel)+0.5)/u.viewport.xy;
    let near_point=ray_point(uv,1.);
    let near=near_point.xyz/near_point.w;
    let far_point=ray_point(uv,0.);
    let view=normalize(far_point.xyz-near*far_point.w);
    var primary=miss(0.);
    var p=world(uv,z);
    var primary_surface=false;
    if path {
        // Glass may not have written raster depth. Start the camera ray
        // at the near plane for both perspective and ortho projections.
        let opaque=u.path_options.w>1.;
        if opaque && z==1.-u.options.y {
            textureStore(guide,k,vec4f(0.));
            textureStore(output_signal,k,vec4f(0.));return Receiver();
        }
        // On opaque views raster depth bounds the first query. Keep
        // tracing the actual triangle for IOR, emission and geometric normal.
        let bound=distance(p,near);
        let adjacent=world(uv+1./u.viewport.xy,z);
        let span=max(.008,2.*distance(p,adjacent));
        let start=select(0.,max(0.,bound-span),opaque);
        let end=select(u.options.x,min(u.options.x,bound+span),opaque);
        if end>start+.001 {
            primary=intersect(near+view*start,view,end-start,4u);
            primary.t+=start;
        }
        if opaque && !valid(primary) && start>0. {
            primary=intersect(near,view,u.options.x,4u);
        }
        if !valid(primary){
            textureStore(guide,k,vec4f(0.));
            textureStore(output_signal,k,vec4f(0.));return Receiver();
        }
        let raster_point=p;
        p=near+view*primary.t;
        let projected=vec4f(p,1.)*u.clip;
        z=projected.z/projected.w;
        let blocked=raster_occludes(raster_z,z,bound,primary.t,u.options.y==1.);
        let delta=p-raster_point;
        let pixel=adjacent-raster_point;
        let pixel2=dot(pixel,pixel);
        var aligned=dot(delta,delta)<=max(.003*.003,4.*pixel2);
        // Avoid reading geometry again on ordinary, fully covered pixels.
        // Only an oblique, coplanar hit may override a foreground rejection.
        if !aligned || blocked {
            let geometric=normal(primary,view);
            let slanted=grazing_sample(delta,pixel2,geometric);
            if blocked && !(slanted && abs(dot(geometric,view))<.5) {
                textureStore(guide,k,vec4f(0.));
                textureStore(output_signal,k,vec4f(0.));return Receiver();
            }
            aligned=aligned || slanted;
        }
        primary_surface=u.path_options.w!=0. && projected.w>0. && raster_z!=1.-u.options.y && aligned;
    }
    let opts=u32(u.options.w);
    var bias=0.;
    if !path {
        bias=clamp(distance(p,world(uv+vec2f(1./u.viewport.x,0.),z))*0.4,0.002,0.04);
    }
    var n=vec3f(0.);
    var roughness=1.;
    if (opts&1u)!=0u && (!path || abs(raster_z-z)<0.0001) {
        let packed=textureLoad(surface_data,vec2i(uv*vec2f(textureDimensions(surface_data))),0);
        n=packed.xyz;
        roughness=clamp(packed.w,0.,1.);
    }
    // A receiver missing from the raster surface may be procedural or a
    // cutout. Preserve the narrow depth-constrained query for these pixels.
    if dot(n,n)<0.5 {
        primary_surface=false;
        if !path {primary=intersect(p-view*(bias*2.),view,bias*4.,4u);}
        if !valid(primary){
            textureStore(guide,k,vec4f(0.));
            textureStore(output_signal,k,vec4f(0.));return Receiver();
        }
        n=normal(primary,view);
        if path {n=pt_normal(primary,p,n);}
        roughness=select(clamp(faces[primary.tri].color.w,0.,1.),path_material(primary).roughness,path);
    }else{
        primary_surface=primary_surface && dot(n,n)>.5 && dot(n,view)!=0.;
        n=normalize(select(n,-n,dot(n,view)>0.));
    }
    let origin=select(p+n*bias,p,path);
    let flags=u32(u.control.y);
    let debug=u32(u.control.z);
    let frame=u32(u.viewport.w);
    // Reusing color across a pose change should not also advance the
    // stochastic sequence on a stationary wall. Keep its original phase.
    let pose=(opts&96u)==96u;
    let phase=select(frame,0u,pose);
    let seed=(gid.x+gid.y*dims.x)*3919u+phase*7331u;
    // In a dedicated RR path pass the hit guides carry specular distance.
    // Neither the hybrid radiance cache nor the raster-luma test is active.
    var base=vec3f(0.);
    if !PT_ONLY || (opts&128u)==0u {base=textureLoad(source,pixel,0).rgb;}
    if !PT_ONLY && (flags&12u)!=0u && (gid.x&1u)==0u && (gid.y&1u)==0u{
        var surface_color=vec3f(0.);
        if valid(primary){surface_color=albedo(primary);}
        remember_surface(p,n,surface_color,base);
    }
    let prev=vec4f(p,1.)*u.previous;
    var prior=project(prev);
    var accept=frame>0u && prev.w>0. && (opts&4u)!=0u;
    if u.options.z!=0. {
        let v=textureLoad(velocity,vec2i(uv*vec2f(textureDimensions(velocity))),0);
        if v.z< -60.{accept=false;}else if any(v.xy!=vec2f(0.)){prior=uv+v.xy;}
    }
    var old_pixel=clamp(vec2i(prior*vec2f(dims)),vec2i(0),vec2i(dims)-1);
    if u.path_frame.jittered>0. {
        // A half-pixel jitter delta can round to either neighbor. Repeated
        // nearest reprojection then walks along the wall. Lock to this pixel
        // only when the motion left after removing jitter is subpixel noise.
        let residual=(prior-uv-u.path_frame.history_shift)*vec2f(dims);
        if all(abs(residual)<vec2f(.10)) {old_pixel=k;}
    }
    let old=textureLoad(history,old_pixel,0);
    // Near 1.0, half precision can flatten depth differences across several
    // nearby surfaces. Reproject in the same far-relative space as storage.
    let relative_depth=path && pt_relative_history();
    let expected=select(prev.z/prev.w+.01,pt_history_z(prev.z/prev.w),relative_depth);
    let dz=abs(old.w-expected);
    accept=accept && on_screen(prior) && old.w>0. && dz<select(.001,max(.000002,.018*expected),relative_depth);
    let prior_guide=textureLoad(previous_guide,old_pixel,0);
    let luminance=log2(1.+dot(base,vec3f(0.2126,0.7152,0.0722)));
    let change=select(abs(luminance-prior_guide.w),0.,(opts&128u)!=0u);
    let similarity=dot(n,prior_guide.xyz);
    let movement=length((uv-prior)*vec2f(dims));
    accept=accept && similarity>select(.92,.97,pose) && change<select(.12,.065,pose) && movement<select(24.,select(96.,192.,u.path_options.z>0.),path && u.options.z!=0.);
    if path && movement>=24. {
        accept=accept && similarity>.98 && change<.045 && dz<select(.00015,max(.000002,.012*expected),relative_depth);
    }
    if pose {
        // Reprojection uses the camera transform, not skeletal motion.
        // Reject depth discontinuities before history can cross a silhouette.
        accept=accept && abs(old.w-(prev.z/prev.w+0.01))<0.00015;
    }
    if !path || (opts&128u)==0u {textureStore(guide,k,vec4f(n,luminance));}
    // Interleave only stable, low-variance receivers. Never reuse an
    // unverified disocclusion, or skip consecutive samples at a fixed pixel.
    let stable=accept && !pose && movement<0.4 && change<0.016 && similarity>0.997;
    let reuse=((gid.x/4u + gid.y/4u + frame)&1u)!=0u;
    if !PT_ONLY && (opts&2u)!=0u && stable && reuse && frame>1u && debug==0u
        && !use_lights && (flags&32u)==0u && roughness>0.32 {
        textureStore(output_signal,k,vec4f(max(old.xyz,-base),z+0.01));
        // A retained GI receiver can keep its reprojected sample. Sky
        // pixels and misses leave accept=false and must drop old samples.
        var retained:Receiver;
        retained.accept=true;
        retained.old_pixel=old_pixel;
        return retained;
    }
    // The stricter indirect-cache test uses the exact reprojection,
    // depth and normal already fetched above. Spatial candidates still
    // validate their own texels in pt_compatible.
    let cache_match=u.path_options.z>0. && dz<max(.000002,.012*expected) && similarity>.985;
    return Receiver(pixel,seed,z,n,roughness,origin,view,primary,old_pixel,accept,stable,change,true,primary_surface,cache_match);
}

fn needed(r:Receiver,kind:u32)->bool {
    let flags=u32(u.control.y);
    let debug=u32(u.control.z);
    switch kind {
        case 1u:{return ((flags&1u)!=0u || debug==1u) && u.sun.w>0. && dot(r.n,u.sun.xyz)>0.;}
        case 2u:{return (flags&10u)!=0u || debug==2u || debug==4u;}
        case 3u:{return ((flags&4u)!=0u || debug==3u) && r.roughness<0.85;}
        default:{}
    }
    return r.live;
}
fn specular_direction(r:Receiver)->vec3f {
    return normalize(mix(reflect(r.view,r.n),hemisphere(r.n,r.seed+4u),r.roughness*r.roughness));
}
fn cast_one(r:Receiver,kind:u32)->Hit {
    switch kind{
        case 1u:{
            let d=normalize(u.sun.xyz+hemisphere(u.sun.xyz,r.seed+2u)*0.015);
            return intersect(r.origin,d,min(4.,u.options.x),1u);
        }
        case 2u:{return intersect(r.origin,hemisphere(r.n,r.seed),min(8.,u.options.x),4u);}
        default:{}
    }
    return intersect(r.origin,specular_direction(r),u.options.x,2u);
}
fn shade_receiver(r:Receiver,hits:ResultSet,base:vec3f)->Shading {
    var result:Shading;
    let flags=u32(u.control.y);
    // Source is the lit raster result. A mirror hit replaces a fraction
    // of that signal. Only the remaining fraction receives diffuse GI.
    var mirror=0.;
    if valid(hits.mirror){
        let dir=specular_direction(r);
        result.reflected=shade_hit(hits.mirror,dir,r.origin+dir*hits.mirror.t);
        mirror=ray_fresnel(clamp(dot(r.n,-r.view),0.,1.),r.roughness);
    }
    result.diffuse_weight=min(max(base,vec3f(0.)),vec3f(1.))*(0.36*(1.-mirror));
    var visibility=1.;
    if valid(hits.sun){
        result.shadow=1.-smoothstep(2.,4.,hits.sun.t);
        visibility*=1.-max(0.,dot(r.n,u.sun.xyz))*result.shadow*0.21;
    }
    if valid(hits.diffuse){
        let d=hemisphere(r.n,r.seed);
        let hit=hits.diffuse;
        result.ao=1.-smoothstep(0.,1.5,hit.t);
        if (flags&8u)!=0u || u.control.z==4.{
            result.bounce=shade_hit(hit,d,r.origin+d*hit.t)*ray_attenuation(hit.t);
        }
        if (flags&2u)!=0u {visibility*=1.-result.ao*0.22;}
    }
    result.delta=base*(visibility-1.)*(1.-mirror)
        +(result.reflected-base)*mirror+result.bounce*result.diffuse_weight;
    return result;
}
fn ray_guide(k:vec2i,r:Receiver,hit:Hit) {
    if (u32(u.options.w)&128u)!=0u {
        textureStore(guide,k,vec4f(r.n,select(0.,min(hit.t,65000.),valid(hit))));
    }
}
fn accumulate(k:vec2i,r:Receiver,base:vec3f,light:vec3f){
    accumulate_signal(k,r,base,light,vec3f(1.));
}
// Only path entry points bind path_base. Hybrid wave dispatches share
// accumulate_signal without acquiring a material texture binding.
fn pt_accumulate(k:vec2i,r:Receiver,light:vec3f){
    var gain=vec3f(1.);
    if (u32(u.options.w)&16u)!=0u {gain=pt_signal_gain(pt_filter_surface(k));}
    accumulate_signal(k,r,vec3f(0.),light,gain);
}
fn accumulate_signal(k:vec2i,r:Receiver,base:vec3f,light:vec3f,gain:vec3f){
    if (u32(u.options.w)&128u)!=0u {
        // Feed NGX the original noisy radiance.
        let z=select(r.z+.01,pt_history_z(r.z),u.path_options.z>0.);
        textureStore(output_signal,k,vec4f(clamp(light,-base,vec3f(65000.)),z));
        return;
    }
    let flags=u32(u.control.y);
    let debug=u32(u.control.z);
    let old=textureLoad(history,r.old_pixel,0);
    let accept=r.accept;let stable=r.stable;let change=r.change;let z=r.z;
    var delta=light/gain;
    if accept && (flags&32u)!=0u {
        let options=u32(u.options.w);
        let moving_filter=(options&32u)!=0u && (options&16u)!=0u && !PT_REPLAY;
        if u.path_frame.jittered>0. || moving_filter {
            // The receiver has already passed depth, normal, reprojection
            // and raster lighting tests. Keep a longer average on stable
            // diffuse surfaces. A single noisy path is a poor clip bound.
            let travel=length(vec2f(k-r.old_pixel));
            // A temporal upscaler accumulates the same motion again.
            // Shorten the moving history there, while subpixel jitter on
            // a stationary surface keeps the longer average.
            let shifted=u.path_frame.jittered>0. && travel>0.;
            let confidence=(1.-smoothstep(.018,.075,change))*
                (1.-smoothstep(0.,select(5.,4.,shifted),travel))*smoothstep(.04,.36,r.roughness);
            let span=min(mix(select(1.4,1.1,shifted),select(12.,6.,shifted),confidence),f32(u.viewport.w)+1.);
            delta=mix(old.xyz,delta,1./span);
        }else if (options&32u)!=0u {
            let bound=0.035+0.35*abs(delta);
            let prior=clamp(old.xyz,delta-bound,delta+bound);
            // A new occluder may leave the receiver's depth unchanged.
            let error=abs(old.xyz-delta)/bound;
            let trusted=1.-smoothstep(1.,3.,max(error.r,max(error.g,error.b)));
            let confidence=1.-smoothstep(.015,.085,change);
            let history_weight=mix(.35,.76,confidence)*mix(.45,1.,trusted);
            delta=mix(delta,prior,history_weight);
        } else {
            let history_limit=select(4.,1024.,stable);
            delta=mix(old.xyz,delta,1./min(history_limit,f32(options>>12u)+1.));
        }
    }else if accept && debug!=5u {
        let pose=(u32(u.options.w)&96u)==96u;
        let span=select(0.04+0.3*abs(base),0.021+0.15*abs(base),pose);
        let trust=select(select(0.58,0.84,stable),0.48,pose)*(1.-smoothstep(0.035,0.12,change));
        delta=mix(delta,clamp(old.xyz,delta-span,delta+span),trust);
    }
    // Keep the same absolute radiance ceiling after restoring the albedo.
    let depth_value=select(z+.01,pt_history_z(z),(flags&32u)!=0u && pt_relative_history());
    textureStore(output_signal,k,vec4f(clamp(delta,-base,vec3f(100.)/gain),depth_value));
}

fn trace_lobes(r:Receiver)->ResultSet{
    var hits=ResultSet(miss(0.),miss(0.),miss(0.));
    if needed(r,1u){hits.sun=cast_one(r,1u);}
    if needed(r,2u){hits.diffuse=cast_one(r,2u);}
    if needed(r,3u){hits.mirror=cast_one(r,3u);}
    return hits;
}
fn trace_pixel(gid:vec3u){
    let r=prepare_receiver(gid);
    if !r.live {return;}
    trace_one(r,vec2i(gid.xy));
}
@compute @workgroup_size(8,8)
fn trace(@builtin(global_invocation_id) gid:vec3u){
    trace_pixel(gid);
}
// Reconstruct absolute coordinates before testing bounds, generating a seed,
// looking up history or writing RR guides. Only the last column may overrun.
@group(1) @binding(0) var<uniform> trace_region:vec4u;
@compute @workgroup_size(8,4)
fn trace_column(@builtin(global_invocation_id) local:vec3u,@builtin(num_workgroups) grid:vec3u){
    trace_pixel(local+vec3u(trace_region.x*grid.x*8u,0u,0u));
}

// 0 traces inline, 1 resolves the camera vertex, 2 follows indirect paths.
// The inline and hybrid entry points never bind the worklist. Only a ray
// that survives the camera vertex writes a 96-byte record.
override PT_PHASE:u32=0u;
struct DeferredRays {count:array<atomic<u32>,32>,entries:array<PathContinuation>}
@group(2) @binding(0) var<storage,read_write> pending_rays:DeferredRays;
var<private> continuation:PathContinuation;

@compute @workgroup_size(8,4)
fn trace_continuations(@builtin(global_invocation_id) local:vec3u,@builtin(num_workgroups) grid:vec3u){
    let id=local+vec3u(trace_region.x*grid.x*8u,0u,0u);
    if PT_PHASE==2u {
        // A short last column can have inactive primary lanes. The work
        // index is dense and independent of the absolute screen position.
        let pt_slot=local.y*grid.x*8u+local.x;
        if pt_slot>=atomicLoad(&pending_rays.count[trace_region.x]){return;}
        continuation=pending_rays.entries[pt_slot];
        let rr=(u32(u.options.w)&128u)!=0u;
        let r=pt_resume(continuation,rr);
        let k=r.pixel;
        let traced=path_radiance(r,continuation.seed,vec4f(0.));
        pt_store_cache(r,k,traced,vec4f(0.));
        if rr {textureStore(guide,k,vec4f(r.n,min(traced.specular_distance,65000.)));}
        pt_accumulate(k,r,pt_fog(traced.radiance,r.origin));
        return;
    }
    trace_pixel(id);
    if PT_PHASE==1u && continuation.bits!=0u {
        let slot=atomicAdd(&pending_rays.count[trace_region.x],1u);
        pending_rays.entries[slot]=continuation;
    }
}

// Queue only tile-local pixel indices. Keep receiver state in registers.
// Sort likely refreshes (smooth materials and the rotating update set)
// ahead of likely cache hits. Validation still runs after compaction.
var<workgroup> pt_order:array<u32,128>;
var<workgroup> pt_long:atomic<u32>;
var<workgroup> pt_short:atomic<u32>;
@compute @workgroup_size(16,8)
fn trace_queued(@builtin(global_invocation_id) gid:vec3u,@builtin(local_invocation_index) lane:u32,
                @builtin(workgroup_id) tile:vec3u){
    if all(gid.xy<textureDimensions(output_signal)){
        let k=vec2i(gid.xy);
        let refresh=((gid.x/8u+gid.y/4u*3u+u32(u.viewport.w))&3u)==0u;
        var slot=0u;
        if u.path_options.z>0. && !refresh && textureLoad(surface_data,k,0).w>.32 {
            slot=127u-atomicAdd(&pt_short,1u);
        }else{
            slot=atomicAdd(&pt_long,1u);
        }
        pt_order[slot]=lane;
    }
    workgroupBarrier();
    if lane<128u-atomicLoad(&pt_short) && lane>=atomicLoad(&pt_long){return;}
    let at=pt_order[lane];
    let xy=tile.xy*vec2u(16,8)+vec2u(at%16u,at/16u);
    let r=prepare_receiver(vec3u(xy,0u));
    if r.live {trace_one(r,vec2i(xy));}
}
fn trace_one(r:Receiver,k:vec2i){
    if PT_ONLY || ((u32(u.control.y)&32u)!=0u && u.control.z==0.) {
        // Accumulate radiance, never a difference from a potentially
        // much brighter raster highlight in a different pixel.
        let prior=pt_lookup(r,k);
        let result=pt_resolve(r,k,prior);
        if u.path_options.z>1.5 {
            atomicAdd(&next_radiance[0],1u);
            if prior.w>0. && result.cacheable {atomicAdd(&next_radiance[1],1u);}
        }
        if PT_PHASE==1u && continuation.bits!=0u {return;}
        pt_store_cache(r,k,result,prior);
        if (u32(u.options.w)&128u)!=0u {
            textureStore(guide,k,vec4f(r.n,min(result.specular_distance,65000.)));
        }
        pt_accumulate(k,r,pt_fog(result.radiance,r.origin));
        return;
    }
    let base=textureLoad(source,r.pixel,0).rgb;
    let hits=trace_lobes(r);
    ray_guide(k,r,hits.mirror);
    finish_trace(k,r,base,shade_receiver(r,hits,base));
}
fn finish_trace(k:vec2i,r:Receiver,base:vec3f,lit:Shading){
    let flags=u32(u.control.y);
    let debug=u32(u.control.z);
    let use_lights=(flags&16u)!=0u || debug==6u;
    var delta=lit.delta;
    let n=r.n;let primary=r.primary;let origin=r.origin;let seed=r.seed;
    let old_pixel=r.old_pixel;let old=textureLoad(history,old_pixel,0);let accept=r.accept;
    if use_lights {
        let reservoir=textureLoad(old_samples,old_pixel,0);
        let neighbor=min(old_pixel+select(vec2i(0,1),vec2i(1,0),hash(seed+19u)>0.5),
                         vec2i(textureDimensions(history))-1);
        let neighbor_depth=textureLoad(history,neighbor,0).w;
        let neighbor_sample=textureLoad(old_samples,neighbor,0);
        let reuse=accept && (u32(u.options.w)&96u)!=96u;
        let sample=sample_direct(origin,n,seed,select(vec4f(0.),reservoir,reuse),
            select(vec4f(0.),neighbor_sample,reuse&&abs(neighbor_depth-old.w)<0.0008));
        textureStore(new_samples,k,sample);
        // Raster already evaluated these point lights. Only subtract
        // the occluded estimate for lights without a shadow map.
        delta-=blocked_direct(origin,n,sample)*base;
    }
    switch debug {
        case 1u:{delta=vec3f(1.-lit.shadow)-base;}
        case 2u:{delta=vec3f(1.-lit.ao)-base;}
        case 3u:{delta=lit.reflected-base;}
        case 4u:{delta=lit.bounce-base;}
        case 5u:{delta=vec3f(hash(primary.id),hash(primary.id+17u),hash(primary.id+32u))-base;}
        case 6u:{delta=textureLoad(old_samples,old_pixel,0).xxx/32.-base;}
        default:{}
    }
    accumulate(k,r,base,delta);
}

// The four lanes carry selected light + 1, normalized weight, effective
// sample count and target density. Visibility is retested after reuse.
fn contribution(p:vec3f,n:vec3f,id:u32)->vec3f{
    let l=u.lights[id*2u];
    let d=l.xyz-p;
    let d2=max(dot(d,d),0.01);
    let attenuation=max(0.,1.-d2*l.w);
    return u.lights[id*2u+1u].rgb*(max(0.,dot(d,n))*inverseSqrt(d2)*attenuation*attenuation/max(1.,d2));
}
fn sample_direct(p:vec3f,n:vec3f,seed:u32,reused:vec4f,neighbor:vec4f)->vec4f{
    let count=u32(u.control.w);
    if count==0u{return vec4f(0.);}
    var sum=0.;var selected=0u;var density=0.;var m=0.;
    for(var j=0u;j<6u;j++){
        var id=min(count-1u,u32(hash(seed+j*2u+20u)*f32(count)));
        var scale=f32(count);var samples=1.;
        if j>=4u{
            let old=select(reused,neighbor,j==5u);
            if old.x<1.||old.x>f32(count)||old.z<1.{continue;}
            id=u32(old.x)-1u;samples=min(12.,old.z);scale=samples*old.y;
        }
        let v=dot(contribution(p,n,id),vec3f(0.2126,0.7152,0.0722));
        let w=v*scale;
        sum+=w;m+=samples;
        if hash(seed+j*2u+21u)*sum<w{selected=id;density=v;}
    }
    if density<=0. {return vec4f(0.);}
    return vec4f(f32(selected+1u),min(sum/(density*m),1024.),m,min(density,65000.));
}
fn blocked_direct(p:vec3f,n:vec3f,sample:vec4f)->vec3f{
    if sample.x<1.{return vec3f(0.);}
    let id=u32(sample.x)-1u;
    let d=u.lights[id*2u].xyz-p;
    if length(d)<0.005||!valid(intersect(p,normalize(d),max(length(d)-0.002,0.002),1u)){return vec3f(0.);}
    return min(contribution(p,n,id)*sample.y,vec3f(1.))*0.18;
}
