// One camera sample per pixel. The mesh and instance indices match
// native inline queries and portable traversal, including posed vertices.
const PT_PI=3.14159265;
struct PathMaterial {
    color:vec3f, roughness:f32, emission:vec3f, metal:f32, transmission:f32, ior:f32,
}
fn pt_emission(word:f32)->f32 {
    return max(bitcast<f32>(bitcast<u32>(word)&0xffff0000u)-1./65536.,0.);
}
fn pt_vertex_normal(word:f32)->vec3f {
    let bits=bitcast<u32>(word);
    let xy=(vec2f(f32(bits&255u),f32((bits>>8u)&255u))-128.)/127.;
    let z=1.-abs(xy.x)-abs(xy.y);
    let folded=(1.-abs(xy.yx))*select(vec2f(-1.),vec2f(1.),xy>=vec2f(0.));
    return normalize(vec3f(select(xy,folded,z<0.),z));
}
fn pt_normal(hit:Hit,p:vec3f,geometric:vec3f)->vec3f {
    let face=faces[hit.tri];
    if (bitcast<u32>(face.a.w)&65535u)==0u || (bitcast<u32>(face.b.w)&65535u)==0u
        || (bitcast<u32>(face.c.w)&65535u)==0u {return geometric;}
    let row=rows[hit.id];
    let ab=face.b.xyz-face.a.xyz;
    let ac=face.c.xyz-face.a.xyz;
    let ap=to_local(row,vec4f(p,1.))-face.a.xyz;
    let normal_axis=cross(ab,ac);
    let denom=dot(normal_axis,normal_axis);
    if !(denom>1e-20){return geometric;}
    let v=clamp(dot(cross(ap,ac),normal_axis)/denom,0.,1.);
    let w=clamp(dot(cross(ab,ap),normal_axis)/denom,0.,1.-v);
    let local=(1.-v-w)*pt_vertex_normal(face.a.w)+v*pt_vertex_normal(face.b.w)+w*pt_vertex_normal(face.c.w);
    let world_normal=local.x*row.x.xyz+local.y*row.y.xyz+local.z*row.z.xyz;
    if !(dot(world_normal,world_normal)>1e-16){return geometric;}
    let n=normalize(world_normal);
    return select(n,-n,dot(n,geometric)<0.);
}
fn path_material(hit:Hit)->PathMaterial {
    let face=faces[hit.tri];
    let bits=bitcast<u32>(face.color.w);
    return PathMaterial(albedo(hit),f32(bits&255u)/255.,vec3f(pt_emission(face.a.w),pt_emission(face.b.w),pt_emission(face.c.w)),
        f32((bits>>8u)&255u)/255.,f32((bits>>16u)&255u)/255.,1.+(f32(bits>>24u)-1.)/40.);
}
fn path_f0(m:PathMaterial)->vec3f {
    let f=(m.ior-1.)/(m.ior+1.);
    return mix(vec3f(f*f),m.color,m.metal);
}
fn path_fresnel(f0:vec3f,c:f32)->vec3f {
    let a=clamp(1.-c,0.,1.);
    return f0+(1.-f0)*a*a*a*a*a;
}
fn path_smith(c:f32,a2:f32)->f32{
    return (2.*c)/max(1e-6,c+sqrt(a2+(1.-a2)*c*c));
}
fn path_brdf(m:PathMaterial,n:vec3f,v:vec3f,l:vec3f)->vec3f{
    let nl=dot(n,l);
    let nv=max(dot(n,v),0.0001);
    if nl<=0. {return vec3f(0.);}
    let h=normalize(v+l);
    let f=path_fresnel(path_f0(m),dot(v,h));
    let a=max(0.0025,m.roughness*m.roughness);
    let a2=a*a;
    let nh=clamp(dot(n,h),0.,1.);
    let q=nh*nh*(a2-1.)+1.;
    let specular=f*(a2*path_smith(nv,a2)*path_smith(nl,a2)/(4.*PT_PI*nv*q*q));
    let diffuse=(1.-f)*m.color*((1.-m.metal)*(1.-m.transmission)*nl/PT_PI);
    return diffuse+specular;
}
fn pt_direct(m:PathMaterial,origin:vec3f,n:vec3f,v:vec3f,seed:u32)->vec3f{
    var result=vec3f(0.);
    if u.sun.w>0. && dot(n,u.sun.xyz)>0. && !valid(intersect(origin,u.sun.xyz,u.options.x,1u)){
        result+=u.sun_color.rgb*path_brdf(m,n,v,u.sun.xyz);
    }
    for(var i=0u;i<u32(u.control.w);i++){
        let light=u.lights[2u*i];
        let offset=light.xyz-origin;
        let d2=dot(offset,offset);
        if d2<0.0001 || d2*light.w>=1. || dot(n,offset)<=0. {continue;}
        let l=normalize(offset);
        if !valid(intersect(origin,l,sqrt(d2)-0.002,1u)){
            let k=1.-d2*light.w;
            result+=path_brdf(m,n,v,l)*u.lights[2u*i+1u].rgb*(k*k/max(1.,d2));
        }
    }
    if u.sun_color.w>0. {
        let count=min(32u,u32(u.sun_color.w));
        let t=u.emitters[min(count-1u,u32(hash(seed)*f32(count)))];
        let x=sqrt(hash(seed+1u));
        let y=hash(seed+2u);
        let ab=t.b.xyz-t.a.xyz;
        let ac=t.c.xyz-t.a.xyz;
        let offset=t.a.xyz+ab*(x*(1.-y))+ac*(x*y)-origin;
        let d2=dot(offset,offset);
        if d2>0.0001 && dot(n,offset)>0. {
            let l=normalize(offset);
            // Two-sided emitter. The cross product carries twice its area.
            let projected=0.5*abs(dot(cross(ab,ac),l));
            if projected>0. && !valid(intersect(origin,l,sqrt(d2)-0.003,4u)){
                result+=path_brdf(m,n,v,l)*t.emission.rgb*(projected*u.sun_color.w/d2);
            }
        }
    }
    return result;
}
fn pt_half_vector(n:vec3f,a:f32,seed:u32)->vec3f{
    let t=normalize(cross(n,select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(n.y)>0.95)));
    let u1=min(hash(seed),0.999999);
    let phi=hash(seed+1u)*6.28318531;
    let c=sqrt((1.-u1)/(1.+(a*a-1.)*u1));
    return normalize(c*n+sqrt(max(0.,1.-c*c))*(t*cos(phi)+cross(n,t)*sin(phi)));
}
fn path_radiance(r:Receiver)->vec3f{
    var p=r.origin;
    var view=-r.view;
    var hit=r.primary;
    var weight=vec3f(1.);
    var sum=vec3f(0.);
    var specular_chain=true;
    let bounces=(u32(u.options.w)>>8u)&15u;
    for(var i=0u;i<=bounces;i++){
        let seed=r.seed+i*32771u+181u;
        let geom=normal(hit,-view);
        let shading=pt_normal(hit,p,geom);
        let n=select(geom,shading,dot(shading,view)>1e-4);
        let m=path_material(hit);
        // Direct illumination samples emissive triangles explicitly. Only
        // camera, glass and delta reflection paths collect emission on hit.
        if specular_chain {sum+=weight*m.emission;}
        sum+=weight*pt_direct(m,p+geom*0.002,n,view,seed);
        if i==bounces {break;}
        let alpha=max(0.0025,m.roughness*m.roughness);
        let h=pt_half_vector(n,alpha,seed+4u);
        let vh=dot(view,h);
        let nv=max(0.0001,dot(n,view));
        let f=path_fresnel(path_f0(m),max(vh,0.));
        let spec=clamp(max(f.r,max(f.g,f.b)),0.025,0.975);
        let glass=(1.-m.metal)*m.transmission;
        var wi=vec3f(0.);
        specular_chain=false;
        if hash(seed+6u)<spec {
            wi=reflect(-view,h);
            let nl=dot(n,wi);
            if nl<=0. || vh<=0. {break;}
            let g=path_smith(nv,alpha*alpha)*path_smith(nl,alpha*alpha);
            weight*=f*(g*vh/max(1e-6,spec*nv*dot(n,h)));
            specular_chain=m.roughness<0.08;
        }else if hash(seed+7u)<glass {
            let face=faces[hit.tri];
            let outward=cross(face.b.xyz-face.a.xyz,face.c.xyz-face.a.xyz);
            let local_view=to_local(rows[hit.id],vec4f(view,0.));
            let eta=select(m.ior,1./m.ior,dot(local_view,outward)>0.);
            wi=refract(-view,n,eta);
            let transmitted=dot(wi,wi)>0.5;
            if !transmitted {wi=reflect(-view,n);}
            weight*=(1.-f)*select(vec3f(1.),m.color,transmitted)/(1.-spec);
            specular_chain=true;
        }else{
            wi=hemisphere(n,seed+8u);
            let kd=(1.-m.metal)*(1.-m.transmission);
            weight*=(1.-f)*m.color*(kd/max(1e-6,(1.-spec)*(1.-glass)));
        }
        if max(weight.x,max(weight.y,weight.z))<0.0001 {break;}
        p+=geom*select(-0.002,0.002,dot(wi,geom)>0.);
        hit=intersect(p,wi,u.options.x,4u);
        if !valid(hit){
            sum+=weight*mix(vec3f(0.08,0.09,0.12),vec3f(0.45,0.58,0.85),clamp(wi.y*0.5+0.5,0.,1.));
            break;
        }
        p+=wi*hit.t;
        view=-wi;
    }
    return clamp(sum,vec3f(0.),vec3f(100.));
}
