// Samples live in area measure at the secondary hit. Re-evaluate the
// geometry term at the receiving pixel before merging a prior reservoir.
struct IndirectSample {
    point:vec3f, weight:f32,
    direction:u32, rg:u32, blue:u32, count:u32,
}
@group(0) @binding(20) var<storage,read> gi_last:array<IndirectSample>;
@group(0) @binding(21) var<storage,read_write> gi_next:array<IndirectSample>;

fn link_density(r:Receiver,x:vec3f,normal_at_x:vec3f)->f32{
    let d=x-r.origin;
    let d2=dot(d,d);
    if !(d2>=0.0001 && d2<=min(64.,u.options.x*u.options.x)){return 0.;}
    let wi=d*inverseSqrt(d2);
    return max(0.,dot(r.n,wi))*max(0.,dot(normal_at_x,-wi))/(3.14159265*d2);
}
fn candidate(x:vec3f,n:vec3f,color:vec3f,w:f32,m:u32)->IndirectSample{
    let c=clamp(color,vec3f(0.),vec3f(64000.));
    return IndirectSample(x,w,pack4x8snorm(vec4f(n,0.)),pack2x16float(c.rg),pack2x16float(vec2f(c.b,0.)),m);
}
fn energy(c:vec3f)->f32{return dot(c,vec3f(0.2126,0.7152,0.0722));}

fn indirect(k:vec2u,r:Receiver,fresh:Hit,bounce:vec3f)->vec3f{
    let dims=textureDimensions(history);
    let index=k.x+k.y*dims.x;
    var chosen:IndirectSample;
    var sum=0.;
    var selected_pdf=0.;
    var samples=1u;
    var reuse=false;
    if valid(fresh) {
        let d=hemisphere(r.n,r.seed);
        let x=r.origin+d*fresh.t;
        let ny=normal(fresh,d);
        let pdf=link_density(r,x,ny);
        if pdf>1e-7 {
            chosen=candidate(x,ny,bounce/ray_attenuation(fresh.t),1.,1u);
            sum=energy(bounce);
            selected_pdf=pdf*sum;
        }
    }
    if r.accept && (u32(u.options.w)&96u)!=96u {
        let offset=array<vec2i,4>(vec2i(1,0),vec2i(-1,0),vec2i(0,1),vec2i(0,-1));
        let nb=r.old_pixel+offset[min(3u,u32(4.*hash(r.seed+89u)))];
        for(var i=0u;i<2u;i++){
            let at=select(r.old_pixel,nb,i==1u);
            if any(at<vec2i(0)) || any(at>=vec2i(dims)){continue;}
            let previous=gi_last[u32(at.x)+u32(at.y)*dims.x];
            if previous.count==0u || dot(textureLoad(previous_guide,at,0).xyz,r.n)<0.94 {continue;}
            if abs(textureLoad(history,at,0).w-textureLoad(history,r.old_pixel,0).w)>0.0008{continue;}
            let pdf=link_density(r,previous.point,unpack4x8snorm(previous.direction).xyz);
            if pdf<=1e-7{continue;}
            let flux=vec3f(unpack2x16float(previous.rg),unpack2x16float(previous.blue).x);
            let target_pdf=pdf*energy(flux)*ray_attenuation(distance(previous.point,r.origin));
            let count=min(previous.count,select(8u,2u,i==1u));
            let added=target_pdf*previous.weight*f32(count);
            samples+=count;
            sum+=added;
            if hash(r.seed+93u+i)*sum<added{
                chosen=previous;
                reuse=true;
                selected_pdf=target_pdf;
            }
        }
    }
    if !(selected_pdf>1e-8 && sum>0. && sum<1.e20){return bounce;}
    let w=min(1.e6,sum/(f32(samples)*selected_pdf));
    if !reuse{
        chosen.weight=w;
        chosen.count=samples;
        gi_next[index]=chosen;
        return bounce*min(4.,w*link_density(r,chosen.point,unpack4x8snorm(chosen.direction).xyz));
    }
    // Only the winning prior sample needs a visibility ray. Never shade
    // stale or disconnected geometry using the old radiance.
    let delta=chosen.point-r.origin;
    let t=length(delta);
    if !(t>=0.01 && t<=min(8.,u.options.x)){return bounce;}
    let wi=delta/t;
    let tolerance=max(0.006,t*0.003);
    let h=intersect(r.origin,wi,t+tolerance,4u);
    if !valid(h) || abs(h.t-t)>tolerance{return bounce;}
    let n=normal(h,wi);
    if dot(n,unpack4x8snorm(chosen.direction).xyz)<0.94{return bounce;}
    let x=r.origin+wi*h.t;
    let flux=shade_hit(h,wi,x);
    gi_next[index]=candidate(x,n,flux,w,samples);
    return flux*(ray_attenuation(h.t)*min(4.,w*link_density(r,x,n)));
}

@compute @workgroup_size(8,8)
fn trace_gi(@builtin(global_invocation_id) gid:vec3u){
    let dims=textureDimensions(history);
    if any(gid.xy>=dims){return;}
    let index=gid.x+gid.y*dims.x;
    gi_next[index]=IndirectSample();
    let r=prepare_receiver(gid);
    if !r.live{
        if r.accept {
            let old=u32(r.old_pixel.x)+u32(r.old_pixel.y)*dims.x;
            var retained=gi_last[old];
            // A reprojected sample supplies no new observation.
            retained.count=min(retained.count,4u);
            gi_next[index]=retained;
        }
        return;
    }
    let base=textureLoad(source,r.pixel,0).rgb;
    let hits=trace_lobes(r);
    ray_guide(vec2i(gid.xy),r,hits.mirror);
    var lit=shade_receiver(r,hits,base);
    let gi=indirect(gid.xy,r,hits.diffuse,lit.bounce);
    lit.delta+=(gi-lit.bounce)*lit.diffuse_weight;
    lit.bounce=gi;
    finish_trace(vec2i(gid.xy),r,base,lit);
}

// Age tags order competing writes by freshness. The next cache is cleared
// each frame, so entries expire even if the original surface disappears.
@compute @workgroup_size(128)
fn age_radiance(@builtin(global_invocation_id) id:vec3u){
    if id.x>=arrayLength(&previous_radiance){return;}
    let entry=previous_radiance[id.x];
    if (entry>>30u)>1u {atomicStore(&next_radiance[id.x],entry-0x40000000u);}
}
