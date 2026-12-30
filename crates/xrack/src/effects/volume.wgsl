// Reconstruct a world ray per pixel. The same optical integration supports a
// single slab in a 2D canvas and a finite grid viewed from inside or outside.
struct View {
    clip:array<vec4f,4>, inverse:array<vec4f,4>,
    dimensions:vec4u, extent:vec4f, transform:vec4f,
    origin:vec4f, cell:vec4f, sun:vec4f, smoke:vec4f, fire:vec4f, scatter:vec4f,
    core:vec4f, detail:vec4f, drift:vec4f,
}
struct Voxel { velocity_density:vec4f, energy:vec4f }
@group(0) @binding(0) var<uniform> camera:View;
@group(0) @binding(1) var<storage,read> voxels:array<Voxel>;
// DEPTH
@vertex fn vertex_main(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    let p=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(p*2.-1.,0.,1.);
}
fn unproject(ndc:vec2f,z:f32)->vec3f {
    let p=vec4f(ndc,z,1.);
    let v=vec4f(dot(camera.inverse[0],p),dot(camera.inverse[1],p),dot(camera.inverse[2],p),dot(camera.inverse[3],p));
    return (v.xyz/v.w-camera.transform.xyz)/camera.transform.w;
}
fn interval(p:vec3f,d:vec3f)->vec2f {
    let first=camera.origin.xyz-0.5*camera.cell.xyz;
    let last=first+camera.cell.xyz*vec3f(camera.dimensions.xyz);
    let r=select(d,vec3f(1e-10),abs(d)<vec3f(1e-10));
    let a=(first-p)/r;
    let b=(last-p)/r;
    let t=min(a,b);
    let u=max(a,b);
    return vec2f(max(0.,max(t.x,max(t.y,t.z))),min(u.x,min(u.y,u.z)));
}
fn medium(p:vec3f)->vec3f {
    let n=camera.dimensions.xyz;
    let c=clamp((p-camera.origin.xyz)/camera.cell.xyz,vec3f(0.),vec3f(n-vec3u(1)));
    let base=vec3u(c);
    let f=c-vec3f(base);
    var result=vec3f(0.);
    for(var k=0u;k<8u;k++){
        let a=vec3u(k&1u,(k>>1)&1u,(k>>2)&1u);
        let w=select(1.-f,f,a!=vec3u(0));
        let b=min(base+a,n-vec3u(1));
        let v=voxels[b.x+n.x*(b.y+n.y*b.z)];
        result+=vec3f(v.velocity_density.w,v.energy.xy)*(w.x*w.y*w.z);
    }
    // Open volume boundary. Fade over the outer two cell centres to
    // suppress a hard smoke rectangle while keeping single-slice effects.
    let edge=min(c+0.5,vec3f(n)-0.5-c);
    let feather=select(smoothstep(vec3f(0.5),vec3f(2.5),edge),vec3f(1.),n<=vec3u(3));
    return result*feather.x*feather.y*feather.z;
}
// The small-scale component lives in the medium's frame. The playhead,
// rather than wall time, drives it in the editor, offline bake and runtime.
fn value(i:vec3i)->f32{
    let q=bitcast<vec3u>(i);
    var n=(q.x*0x9E3779B9u)^(q.y*0x85EBCA6Bu)^(q.z*0xC2B2AE35u);
    n=(n^(n>>16u))*0x7FEB352Du;
    n=(n^(n>>15u))*0x846CA68Bu;
    return f32((n^(n>>16u))>>8u)/8388608.-1.;
}
fn noise(p:vec3f)->f32{
    let cell=vec3i(floor(p));
    let t=fract(p);
    let f=t*t*(3.-2.*t);
    let b0=mix(value(cell),value(cell+vec3i(1,0,0)),f.x);
    let b1=mix(value(cell+vec3i(0,1,0)),value(cell+vec3i(1,1,0)),f.x);
    let t0=mix(value(cell+vec3i(0,0,1)),value(cell+vec3i(1,0,1)),f.x);
    let t1=mix(value(cell+vec3i(0,1,1)),value(cell+vec3i(1,1,1)),f.x);
    return mix(mix(b0,b1,f.y),mix(t0,t1,f.y),f.z);
}
fn perturb(p:vec3f, field:vec3f)->vec3f{
    let strength=camera.detail.y;
    if strength<=0.||field.x+field.y<0.0001{return field;}
    let t=camera.scatter.w;
    let q=(p-camera.drift.xyz*t)*camera.detail.z;
    let broad=noise(q*vec3f(1.,0.61,1.)+vec3f(0.,0.,0.21*t));
    let fine=noise(q.yzx*vec3f(1.28,2.37,2.09)+vec3f(broad*0.8,0.55*t,0.));
    let n=strength*(broad+0.45*fine);
    return field*max(vec3f(0.),1.+vec3f(0.52,1.,0.43)*n);
}
fn lighting(p:vec3f,l:vec3f)->f32{
    let steps=u32(camera.scatter.y);
    if steps==0u{return 1.;}
    let travel=interval(p,l).y;
    let stride=travel/f32(steps);
    var optical=0.;
    for(var i=0u;i<steps;i++){
        optical+=medium(p+l*(f32(i)+0.5)*stride).x*stride;
    }
    return exp(-optical*camera.smoke.w);
}
fn visible(p:vec3f,coord:vec2f)->f32{
    return 1.; // VISIBILITY
}
@fragment fn fragment_main(@builtin(position) frag:vec4f)->@location(0) vec4f{
    let ndc=frag.xy/camera.extent.xy*vec2f(2.,-2.)+vec2f(-1.,1.);
    let near=select(0.,1.,camera.extent.z>0.);
    var start=unproject(ndc,near);
    var direction=normalize(unproject(ndc,select(0.99999,0.00001,near>0.))-start);
    if camera.extent.w>0.{
        start.z=camera.origin.z-camera.cell.z;
        direction=vec3f(0.,0.,1.);
    }
    let span=interval(start,direction);
    if span.y<=span.x{discard;}
    let count=u32(clamp(ceil(length(direction/camera.cell.xyz)*(span.y-span.x)*1.25),1.,f32(camera.dimensions.w)));
    let step_size=(span.y-span.x)/f32(count);
    let sun=select(vec3f(0.,0.,1.),normalize(camera.sun.xyz),dot(camera.sun.xyz,camera.sun.xyz)>1e-8);
    let g=camera.scatter.x;
    let phase=(1.-g*g)*pow(max(1.+g*g-2.*g*dot(sun,direction),0.01),-1.5);
    var result=vec3f(0.);
    var transmittance=1.;
    for(var i=0u;i<count;i++){
        let p=start+direction*(span.x+(f32(i)+0.5)*step_size);
        let coverage=visible(p,frag.xy);
        if coverage==0.{break;}
        let field=perturb(p,medium(p));
        let soot=field.x;
        let hot=clamp(field.y-camera.scatter.z,0.,8.);
        if soot+hot<0.00001{continue;}
        let absorption=camera.detail.x*hot;
        let extinction=soot*camera.smoke.w+absorption;
        if extinction<=1e-6{continue;}
        let alpha=(1.-exp(-extinction*step_size))*coverage;
        let light=lighting(p,sun);
        let ambient=camera.sun.w;
        let color=camera.smoke.xyz*(ambient+light*phase);
        let flame=mix(camera.fire.xyz,camera.core.xyz,smoothstep(0.,camera.core.w,hot));
        let incandescence=(0.55+0.5*min(field.z,1.))*camera.fire.w;
        let source=color*(soot*camera.smoke.w)+flame*(absorption*incandescence);
        result+=transmittance*source*(alpha/max(extinction,1e-6));
        transmittance*=1.-alpha;
        if transmittance<0.004{break;}
    }
    return vec4f(result,1.-transmittance);
}
