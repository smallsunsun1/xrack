// One camera sample per pixel. The mesh and instance indices match
// native inline queries and portable traversal, including posed vertices.
const PT_PI=3.14159265;
// Specialize away unused material sampling and replay before GPU compilation.
override PT_TEXTURES:bool=true;
override PT_OPAQUE:bool=false;
override PT_CLEARCOAT:bool=false;
override PT_ANISOTROPY:bool=false;
override PT_FIBERS:bool=false;
override PT_TISSUE:bool=false;
override PT_SHEEN:bool=false;
override PT_FILM:bool=false;
override PT_SMOOTH_SHADOWS:bool=true;
// No transmission, sparse material records or emissive mesh sampling.
// Primary PBR, punctual lights, visibility and all bounces still run.
override PT_PLAIN:bool=false;
override PT_LINEAR_LIGHTS:bool=false;
override PT_REPLAY:bool=false;
@group(0) @binding(26) var<uniform> lighting:Lighting;
@group(0) @binding(22) var path_base: texture_2d<f32>;
@group(0) @binding(23) var path_emissive: texture_2d<f32>;
@group(0) @binding(24) var path_probe:texture_cube<f32>;
@group(0) @binding(25) var path_sampler:sampler;
// Camera fog follows the viewport's depth and height transfer functions.
// Apply exactly once, before display exposure. Secondary segments are
// surface transport and do not accumulate this artistic screen effect.
fn pt_fog(color:vec3f,p:vec3f)->vec3f{
    if u.fog.a<=0. {return color;}
    var depth=0.;
    var amount=0.;
    if u.fog_depth.y>0. {
        depth=clamp((dot(u.view_depth,vec4f(p,1.))-u.fog_depth.x)*u.fog_depth.y,0.,1.);
        amount=pow(depth,u.fog_depth.z);
    }
    if u.fog_height.y!=0. {
        let h=smoothstep(0.,1.,(p.y-u.fog_height.x)*u.fog_height.y);
        amount=max(amount,pow(h,u.fog_height.z));
    }
    var tint=u.fog.rgb;
    if u.fog_depth.w>0. {
        tint+=max(color-tint,vec3f(0.))*(1.-pow(depth,u.fog_depth.w));
    }
    return mix(color,tint,amount*u.fog.a);
}
fn pt_environment(direction:vec3f,specular:bool)->vec3f{
    // The clear color is a visible backdrop, not an emissive sky.
    if u.probe[0].w<0. {return select(vec3f(0.),u.background.rgb,specular);}
    let lookup=vec3f(dot(u.probe[0].xyz,direction),dot(u.probe[1].xyz,direction),dot(u.probe[2].xyz,direction));
    return textureSampleLevel(path_probe,path_sampler,lookup,0.).rgb*u.probe[0].w;
}
struct PathCoat {
    normal:vec3f, amount:f32, curve:vec3f, roughness:f32,
}
struct PathSheen {
    color:vec3f, alpha:f32, strength:f32, view_albedo:f32,
}
struct PathMaterial {
    coat:PathCoat,
    sheen:PathSheen,
    film:ThinFilm, view_film:FilmReflection,
    brush:vec4f, // tangent direction and anisotropic strength
    tissue:f32,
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
    return PathMaterial(PathCoat(),PathSheen(),ThinFilm(),FilmReflection(),vec4f(0.),0.,albedo(hit),f32(bits&255u)/255.,vec3f(pt_emission(face.a.w),pt_emission(face.b.w),pt_emission(face.c.w)),
        f32((bits>>8u)&255u)/255.,select(f32((bits>>16u)&255u)/255.,0.,PT_OPAQUE),1.+(f32(bits>>24u)-1.)/40.);
}
// Binding 11 contains the sparse map table only in the dedicated path pass.
// The first word per triangle points to a descriptor and transformed UVs.
fn pt_wrap(i:i32,size:i32,mode:u32)->i32{
    if mode==0u {return clamp(i,0,size-1);}
    let span=select(size,2*size,mode==2u);
    let x=((i%span)+span)%span;
    return select(x,span-1-x,x>=size);
}
fn pt_texel(p:vec2i,size:vec2i,offset:u32,flags:u32,color:bool)->vec4f{
    let x=pt_wrap(p.x,size.x,flags&3u);
    let y=pt_wrap(p.y,size.y,(flags>>2u)&3u);
    let raw=unpack4x8unorm(previous_radiance[offset+u32(y*size.x+x)]);
    if !color{return raw;}
    let c=raw.rgb;
    return vec4f(select(c/12.92,pow((c+.055)/1.055,vec3f(2.4)),c>vec3f(.04045)),raw.a);
}
fn pt_float(i:u32)->f32{return bitcast<f32>(previous_radiance[i]);}
fn pt_uv(face:u32,map:u32)->vec2f{
    let index=face+1u+((previous_radiance[map+2u]>>5u)&1u)*2u;
    let uv=vec3f(pt_float(index),pt_float(index+1u),1.);
    return vec2f(dot(uv,vec3f(pt_float(map+3u),pt_float(map+4u),pt_float(map+5u))),
                 dot(uv,vec3f(pt_float(map+6u),pt_float(map+7u),pt_float(map+8u))));
}
fn pt_barycentric(hit:Hit,p:vec3f)->vec3f{
    let face=faces[hit.tri];
    let e1=face.b.xyz-face.a.xyz;
    let e2=face.c.xyz-face.a.xyz;
    let axis=cross(e1,e2);
    let scaled=axis/max(dot(axis,axis),1e-20);
    let local=to_local(rows[hit.id],vec4f(p,1.))-face.a.xyz;
    let v=clamp(dot(cross(local,e2),scaled),0.,1.);
    let w=clamp(dot(cross(e1,local),scaled),0.,1.-v);
    return vec3f(1.-v-w,v,w);
}
// A camera pixel covers a disk in the plane normal to the ray. Project
// the two world-space barycentric gradients onto that disk, including
// non-uniform instance scaling and grazing incidence. Reuse this Gram
// matrix for UV0, UV1 and every independently transformed material map.
struct PathUV { bary:vec3f, metric:vec3f }
fn pt_footprint(hit:Hit,view:vec3f,n:vec3f,width:f32)->vec3f {
    let tri=faces[hit.tri];
    let ab=tri.b.xyz-tri.a.xyz;
    let ac=tri.c.xyz-tri.a.xyz;
    let axis=cross(ab,ac);
    let dual=axis*(width/max(dot(axis,axis),1e-20));
    let row=rows[hit.id];
    let inverse=mat3x3f(row.x.xyz,row.y.xyz,row.z.xyz);
    let v=inverse*cross(ac,dual);
    let w=inverse*cross(dual,ab);
    let slope=n/max(.08,dot(n,view));
    let dv=v-slope*dot(v,view);
    let dw=w-slope*dot(w,view);
    return vec3f(dot(dv,dv),2.*dot(dv,dw),dot(dw,dw));
}
fn pt_width(origin:vec3f,extra:f32)->f32 {
    // Orthographic pixel size is constant. Perspective rays continue
    // spreading over the full travelled distance behind a reflector.
    let depth=abs(dot(vec4f(origin,1.),u.clip[3]))+extra*length(u.clip[3].xyz);
    return 2.*depth/max(1e-8,u.viewport.x*length(u.clip[0].xyz));
}
fn pt_filter(uv:vec2f,size:vec2i,offset:u32,flags:u32,color:bool,linear:bool)->vec4f {
    let point=uv*vec2f(size);
    if !linear {return pt_texel(vec2i(floor(point)),size,offset,flags,color);}
    let a=vec2i(floor(point-.5));
    let f=fract(point-.5);
    let c00=pt_texel(a,size,offset,flags,color);
    let c10=pt_texel(a+vec2i(1,0),size,offset,flags,color);
    let c01=pt_texel(a+vec2i(0,1),size,offset,flags,color);
    let c11=pt_texel(a+vec2i(1,1),size,offset,flags,color);
    return mix(mix(c00,c10,f.x),mix(c01,c11,f.x),f.y);
}
fn pt_level(uv:vec2f,dims:vec2u,table:u32,level:u32,flags:u32,color:bool,linear:bool)->vec4f {
    var offset=table;
    if flags>=1024u {
        let first=(flags>>15u)&15u;
        let index=select(level+1u-first,0u,level==0u);
        offset=previous_radiance[table+index];
    }
    let size=vec2i(max(vec2u(1u),dims>>vec2u(level)));
    return pt_filter(uv,size,offset,flags,color,linear);
}
fn pt_sample(face:u32,map:u32,coord:PathUV,color:bool)->vec4f{
    let table=previous_radiance[map];
    if table==0u {return vec4f(1.);}
    let a=pt_uv(face,map);
    let b=pt_uv(face+5u,map);
    let c=pt_uv(face+10u,map);
    let uv=a*coord.bary.x+b*coord.bary.y+c*coord.bary.z;
    let dims=previous_radiance[map+1u];
    let flags=previous_radiance[map+2u];
    let size=vec2u(dims&65535u,dims>>16u);
    var linear=(flags&16u)!=0u;
    var lower=0u;
    var upper=0u;
    var weight=0.;
    if flags>=512u {
        let v=(b-a)*vec2f(size);
        let w=(c-a)*vec2f(size);
        let g=coord.metric;
        let area=max(vec2f(0.),v*v*g.x+v*w*g.y+w*w*g.z);
        let rho2=max(area.x,area.y);
        if rho2>1. {
            if (flags&512u)!=0u {linear=!linear;}
            if flags>=1024u {
                let last=(flags>>10u)&15u;
                let first=(flags>>15u)&15u;
                let lod=min(.5*log2(rho2),f32(last));
                // Tight budgets may omit intermediate levels. Interpolate
                // across that gap without addressing an absent level.
                lower=select(0u,u32(lod),lod>=f32(first));
                upper=clamp(lower+1u,first,last);
                weight=(lod-f32(lower))/f32(max(upper-lower,1u));
                if (flags&16384u)==0u {
                    lower=select(lower,upper,weight>=.5);
                    weight=0.;
                }
            }
        }
    }
    var value=pt_level(uv,size,table,lower,flags,color,linear);
    if weight>0. {
        value=mix(value,pt_level(uv,size,table,upper,flags,color,linear),weight);
    }
    let channel=(flags>>6u)&7u;
    if channel<4u{return vec4f(value[channel]);}
    return value;
}
// Only the active sections carry this extension. Color uses sRGB
// decoding before interpolation. The roughness map is linear.
fn pt_sheen_at(face:u32,start:u32,bary:PathUV,nv:f32)->PathSheen {
    var color=vec3f(pt_float(start),pt_float(start+1u),pt_float(start+2u));
    if PT_TEXTURES {color*=pt_sample(face,start+4u,bary,true).rgb;}
    let strength=max(color.r,max(color.g,color.b));
    if strength<=0. {return PathSheen();}
    var rough=pt_float(start+3u);
    if PT_TEXTURES {rough*=pt_sample(face,start+13u,bary,false).r;}
    let alpha=max(.005,rough*rough);
    return PathSheen(color,alpha,strength,sheen_albedo(clamp(nv,0.,1.),alpha));
}
fn pt_film_at(face:u32,start:u32,bary:PathUV)->ThinFilm {
    var amount=pt_float(start);
    var thickness=pt_float(start+3u);
    if PT_TEXTURES {
        amount*=pt_sample(face,start+4u,bary,false).r;
        if amount>0. && previous_radiance[start+13u]!=0u {
            let t=pt_sample(face,start+13u,bary,false).r;
            thickness=mix(pt_float(start+2u),thickness,t);
        }
    }
    return ThinFilm(select(0.,amount,thickness>0.),pt_float(start+1u),thickness);
}
fn pt_sheen_probability(layer:PathSheen)->f32{
    if !PT_SHEEN || layer.strength==0. {return 0.;}
    return clamp(layer.strength*layer.view_albedo,.025*layer.strength,.85);
}
// Broad fiber highlights reach the horizon, where cosine sampling
// loses support. Mix in a uniform solid-angle proposal for the layer.
fn pt_fiber_direction(n:vec3f,seed:u32)->vec3f{
    let phi=hash(seed)*6.2831853;
    let z=hash(seed+1u);
    let t=normalize(cross(n,select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(n.y)>.95)));
    return z*n+sqrt(1.-z*z)*(cos(phi)*t+sin(phi)*cross(n,t));
}
// Recover the tangent frame from deformed edges. The cofactor columns
// invert the instance transform up to a scale removed by normalization.
fn pt_basis(hit:Hit)->mat3x3f {
    let r=rows[hit.id];
    return mat3x3f(cross(r.y.xyz,r.z.xyz),cross(r.z.xyz,r.x.xyz),cross(r.x.xyz,r.y.xyz));
}
fn pt_frame_uv(face:u32,map:u32)->vec2f {
    if PT_ANISOTROPY && map==0u {
        return vec2f(pt_float(face+1u),pt_float(face+2u));
    }
    return pt_uv(face,map);
}
fn pt_tangent(hit:Hit,n:vec3f,face:u32,map:u32)->vec4f {
    let uv=pt_frame_uv(face,map);
    let ab=pt_frame_uv(face+5u,map)-uv;
    let ac=pt_frame_uv(face+10u,map)-uv;
    let det=ab.x*ac.y-ab.y*ac.x;
    if abs(det)<1e-10{return vec4f(0.);}
    let basis=pt_basis(hit);
    let tri=faces[hit.tri];
    let x=basis*(tri.b.xyz-tri.a.xyz);
    let y=basis*(tri.c.xyz-tri.a.xyz);
    let orientation=sign(det*dot(rows[hit.id].x.xyz,basis[0]));
    let tx=(x*ac.y-y*ab.y)*orientation;
    let ty=(y*ab.x-x*ac.x)*orientation;
    let tangent=tx-n*dot(n,tx);
    if dot(tangent,tangent)<1e-20{return vec4f(0.);}
    let t=normalize(tangent);
    return vec4f(t,sign(dot(cross(n,t),ty)));
}
fn pt_mapped_normal(hit:Hit,n:vec3f,face:u32,map:u32,detail:vec3f)->vec3f{
    let frame=pt_tangent(hit,n,face,map);
    let t=frame.xyz;
    if dot(t,t)<.5{return n;}
    let b=cross(n,t)*frame.w;
    let mapped=t*detail.x+b*detail.y+n*detail.z;
    if dot(mapped,mapped)<1e-12{return n;}
    return normalize(mapped);
}
// Each packed axis uses ten bits per component and a handedness bit.
// Tangents can occupy unused vertex-color words or follow a painted face.
fn pt_unpack_axis(value:u32)->vec3f {
    let rgb=vec3u(value,value>>10u,value>>20u)&vec3u(1023u);
    return vec3f(rgb)*(2./1023.)-1.;
}
fn pt_brush_tangent(hit:Hit,n:vec3f,face:u32,bary:vec3f,flags:u32)->vec4f {
    if (flags&8u)==0u {return vec4f(0.);}
    let painted=(flags&16u)!=0u;
    let first=face+select(5u,16u,painted);
    let stride=select(5u,1u,painted);
    let a=previous_radiance[first];
    let b=previous_radiance[first+stride];
    let c=previous_radiance[first+2u*stride];
    if a==0u || b==0u || c==0u || (((a^b)|(a^c))>>31u)!=0u {return vec4f(0.);}
    let axis=pt_unpack_axis(a)*bary.x+pt_unpack_axis(b)*bary.y+pt_unpack_axis(c)*bary.z;
    let row=rows[hit.id];
    let basis=pt_basis(hit);
    let signum=sign(dot(row.x.xyz,basis[0]));
    let t=(basis*axis)*signum;
    let projected=t-n*dot(n,t);
    if !(dot(projected,projected)>1e-16) {return vec4f(0.);}
    let tri=faces[hit.tri];
    let normal_face=cross(tri.b.xyz-tri.a.xyz,tri.c.xyz-tri.a.xyz);
    let side=sign(dot(normal_face,to_local(row,vec4f(n,0.))));
    let orientation=select(1.,-1.,(a>>31u)!=0u);
    return vec4f(normalize(projected),orientation*side*signum);
}
// A direction map stores the local unit vector in RG and a strength
// multiplier in B. Direction is measured on the base surface, beneath coat.
fn pt_brush(hit:Hit,n:vec3f,record:u32,start:u32,bary:PathUV,flags:u32)->vec4f {
    var strength=pt_float(start);
    let spin=vec2f(pt_float(start+1u),pt_float(start+2u));
    var direction=vec2f(1.,0.);
    var map=0u;
    if PT_TEXTURES && previous_radiance[start+3u]!=0u {
        map=start+3u;
        let texel=pt_sample(record,map,bary,false);
        strength*=texel.b;
        if strength<=0. {return vec4f(0.);}
        let dir=texel.rg*2.-1.;
        if dot(dir,dir)>1e-8 {direction=normalize(dir);}
    }
    let rotated=vec2f(direction.x*spin.x-direction.y*spin.y,dot(direction,spin.yx));
    var frame=pt_brush_tangent(hit,n,record,bary.bary,flags);
    if abs(frame.w)<.5 { frame=pt_tangent(hit,n,record,map); }
    if abs(frame.w)<.5 {
        // Without usable UV derivatives, orient with the instance axes.
        let basis=pt_basis(hit);
        let signum=sign(dot(rows[hit.id].x.xyz,basis[0]));
        var tangent=basis[0]-n*dot(n,basis[0]);
        if dot(tangent,tangent)<1e-16 {tangent=basis[1]-n*dot(n,basis[1]);}
        if signum==0. || dot(tangent,tangent)<1e-16 {return vec4f(0.);}
        frame=vec4f(normalize(tangent)*signum,signum);
    }
    let axis=frame.xyz*rotated.x+cross(n,frame.xyz)*(frame.w*rotated.y);
    return vec4f(normalize(axis),clamp(strength,0.,1.));
}
// The coat extension starts after the 4-word header and six 9-word
// base maps. Keep its tangent frame independent of the base normal map.
fn pt_vertex_color(record:u32,bary:vec3f)->vec4f{
    return unpack4x8unorm(previous_radiance[record+5u])*bary.x+
           unpack4x8unorm(previous_radiance[record+10u])*bary.y+
           unpack4x8unorm(previous_radiance[record+15u])*bary.z;
}
fn pt_coat_mask(channels:u32,vertex:vec4f,role:u32)->f32 {
    let channel=(channels>>(3u*role))&7u;
    if channel>=2u && channel<=5u {return clamp(vertex[channel-2u],0.,1.);}
    return 1.;
}
fn pt_coat_at(hit:Hit,p:vec3f,geom:vec3f,view:vec3f,record:u32,descriptor:u32,bary:PathUV)->PathCoat {
    let start=descriptor+58u;
    let channels=previous_radiance[start+3u];
    var amount=pt_float(start);
    var roughness=pt_float(start+1u);
    var scale=pt_float(start+2u);
    if (channels&0x00ff8000u)!=0u {
        let color=pt_vertex_color(record,bary.bary);
        amount*=pt_coat_mask(channels,color,5u);
        roughness*=pt_coat_mask(channels,color,6u);
        scale*=pt_coat_mask(channels,color,7u);
    }
    let map=start+7u;
    if PT_TEXTURES {
        amount*=pt_sample(record,map,bary,false).r;
        roughness*=pt_sample(record,map+9u,bary,false).r;
    }
    if !(amount>0.) {return PathCoat();}
    let unperturbed=pt_normal(hit,p,geom);
    var normal=select(geom,unperturbed,dot(unperturbed,view)>.0001);
    if PT_TEXTURES && previous_radiance[map+18u]!=0u {
        let detail=(2.*pt_sample(record,map+18u,bary,false).rgb-1.)*vec3f(scale,scale,1.);
        let mapped=pt_mapped_normal(hit,normal,record,map+18u,detail);
        if dot(mapped,view)>.0001 && dot(mapped,geom)>0. {normal=mapped;}
    }
    let curve=vec3f(pt_float(start+4u),pt_float(start+5u),pt_float(start+6u));
    return PathCoat(normal,clamp(amount,0.,1.),curve,clamp(roughness,0.,1.));
}
fn pt_coat_weight(coat:PathCoat,cosine:f32)->f32{
    if !PT_CLEARCOAT || coat.amount==0. {return 0.;}
    let a=clamp(1.-cosine,0.,1.);
    var edge=a*a*a*a*a;
    if coat.curve.x!=5. {edge=pow(a,coat.curve.x);}
    return coat.amount*clamp((.04+.96*edge)*coat.curve.y+coat.curve.z,0.,1.);
}
// A bounded share keeps both distributions sampleable even at grazing
// angles. The same mixture is used for NEE, continuation and emissive MIS.
fn pt_coat_probability(coat:PathCoat,v:vec3f)->f32{
    if !PT_CLEARCOAT || coat.amount==0. {return 0.;}
    return clamp(pt_coat_weight(coat,dot(coat.normal,v)),.04*coat.amount,.95);
}
// Reproject a secondary intersection only onto the same visible surface.
// The depth comparison excludes occluders, transparent glass and cutouts.
fn pt_visible(uv:vec2f,p:vec3f,geometric:vec3f)->bool {
    // Keep the depth read out of divergent early returns on D3D12 WARP.
    // Clamp only the read address. Off-screen hits still fail the test.
    let in_view=u.path_options.w!=0. && on_screen(uv);
    let pixel=clamp(vec2i(uv*u.viewport.xy),vec2i(0),vec2i(u.viewport.xy)-1);
    let z=textureLoad(depth,pixel,0);
    let close=same_raster_surface(world(uv,z),world(uv+1./u.viewport.xy,z),p,geometric);
    return in_view && close && z!=1.-u.options.y;
}
fn path_f0(m:PathMaterial)->vec3f {
    let f=(m.ior-1.)/(m.ior+1.);
    return mix(vec3f(f*f),m.color,m.metal);
}
fn path_fresnel(f0:vec3f,c:f32)->vec3f {
    let a=clamp(1.-c,0.,1.);
    return f0+(1.-f0)*a*a*a*a*a;
}
fn pt_film(m:PathMaterial,c:f32)->FilmReflection {
    let cosine=clamp(c,0.,1.);
    let r=(m.ior-1.)/(m.ior+1.);
    let dielectric=vec3f(r*r);
    let bare=path_fresnel(dielectric,cosine);
    let metal=path_fresnel(m.color,cosine);
    return film_response(m.film,cosine,m.metal,dielectric,m.color,bare,metal);
}
// Anisotropic GGX uses the same tangent and bitangent widths in the
// distribution, correlated masking, half-vector draw and MIS density.
struct BrushAxes {
    t:vec3f, at:f32, b:vec3f, ab:f32,
}
fn pt_axes(n:vec3f,brush:vec4f,a:f32)->BrushAxes {
    return BrushAxes(brush.xyz,mix(a,1.,brush.w*brush.w),cross(n,brush.xyz),a);
}
fn pt_distribution(axes:BrushAxes,h:vec3f,nh:f32)->f32 {
    let d=vec3f(dot(axes.t,h)/axes.at,dot(axes.b,h)/axes.ab,nh);
    let q=max(dot(d,d),1e-6);
    return 1./(PT_PI*axes.at*axes.ab*q*q);
}
fn pt_mask_length(axes:BrushAxes,w:vec3f,nw:f32)->f32 {
    return length(vec3f(axes.at*dot(axes.t,w),axes.ab*dot(axes.b,w),nw));
}
fn pt_base_brdf(m:PathMaterial,n:vec3f,v:vec3f,l:vec3f)->vec3f{
    let nl=dot(n,l);
    let nv=max(dot(n,v),0.0001);
    if nl<=0. {return vec3f(0.);}
    let h=normalize(v+l);
    var f=path_fresnel(path_f0(m),dot(v,h));
    var energy=1.-f;
    if PT_FILM && m.film.strength>0. {
        let response=pt_film(m,dot(v,h));
        energy=vec3f(response.diffuse);
        f=response.specular;
    }
    let a=max(0.0025,m.roughness*m.roughness);
    let nh=clamp(dot(n,h),0.,1.);
    var diffuse=energy*m.color*((1.-m.metal)*(1.-m.transmission)*nl/PT_PI);
    if PT_TISSUE && m.tissue>0. {
        diffuse=energy*m.color*tissue_cosine(nl,m.tissue)/PT_PI;
    }
    if (PT_ANISOTROPY || PT_FIBERS) && m.brush.w>0. {
        let axes=pt_axes(n,m.brush,a);
        let smith=nl*pt_mask_length(axes,v,nv)+nv*pt_mask_length(axes,l,nl);
        return diffuse+f*(pt_distribution(axes,h,nh)*nl*.5/max(smith,1e-5));
    }
    let a2=a*a;
    let q=nh*nh*(a2-1.)+1.;
    let smith=nl*sqrt(nv*nv*(1.-a2)+a2)+nv*sqrt(nl*nl*(1.-a2)+a2);
    let specular=f*(a2*nl*.5/(PT_PI*q*q*max(smith,1e-5)));
    return diffuse+specular;
}
fn path_brdf(m:PathMaterial,n:vec3f,v:vec3f,l:vec3f)->vec3f{
    var base=pt_base_brdf(m,n,v,l);
    if PT_SHEEN && m.sheen.strength>0. && dot(n,l)>0. {
        let nl=clamp(dot(n,l),0.,1.);
        let nv=clamp(dot(n,v),.0001,1.);
        let nh=clamp(dot(n,normalize(v+l)),0.,1.);
        let albedo=max(sheen_albedo(nl,m.sheen.alpha),m.sheen.view_albedo);
        let fabric=m.sheen.color*(nl*sheen_scattering(m.sheen.alpha,nv,nl,nh));
        base=base*(1.-m.sheen.strength*albedo)+fabric;
    }
    if !PT_CLEARCOAT || m.coat.amount==0. {return base;}
    let nl=dot(m.coat.normal,l);
    let nv=dot(m.coat.normal,v);
    if nl<=0. || nv<=0. {return base;}
    let h=normalize(v+l);
    let amount=pt_coat_weight(m.coat,dot(v,h));
    let a=max(.0025,m.coat.roughness*m.coat.roughness);
    let a2=a*a;
    let nh=clamp(dot(m.coat.normal,h),0.,1.);
    let q=nh*nh*(a2-1.)+1.;
    let smith=nl*sqrt(nv*nv*(1.-a2)+a2)+nv*sqrt(nl*nl*(1.-a2)+a2);
    let specular=a2*nl*.5/(PT_PI*q*q*max(smith,1e-5));
    return base*(1.-amount)+vec3f(specular*amount);
}
// Sample the same diffuse/GGX mixture in both directions. PDFs are per
// steradian, including lobe selection, excluding the discrete glass event.
fn pt_spec(m:PathMaterial,n:vec3f,v:vec3f)->f32{
    var f=path_fresnel(path_f0(m),dot(n,v));
    if PT_FILM && m.film.strength>0. {f=m.view_film.specular;}
    return clamp(max(f.x,max(f.y,f.z)),.025,.975);
}
fn pt_base_pdf(m:PathMaterial,n:vec3f,v:vec3f,l:vec3f)->f32{
    let h=normalize(l+v);
    let nh=clamp(dot(n,h),0.,1.);
    let a=max(.0025,m.roughness*m.roughness);
    let q=nh*nh*(a*a-1.)+1.;
    var ggx=a*a*nh/(4.*PT_PI*q*q*max(dot(h,v),1e-6));
    if (PT_ANISOTROPY || PT_FIBERS) && m.brush.w>0. {
        ggx=pt_distribution(pt_axes(n,m.brush,a),h,nh)*nh/(4.*max(dot(h,v),1e-6));
    }
    let diffuse=max(dot(n,l),0.)*(1.-(1.-m.metal)*m.transmission)/PT_PI;
    return mix(diffuse,ggx,pt_spec(m,n,v));
}
fn pt_pdf(m:PathMaterial,n:vec3f,v:vec3f,l:vec3f)->f32{
    var base=pt_base_pdf(m,n,v,l);
    if PT_SHEEN && m.sheen.strength>0. {
        base=mix(base,.5/PT_PI,pt_sheen_probability(m.sheen));
    }
    if !PT_CLEARCOAT || m.coat.amount==0. {return base;}
    let h=normalize(l+v);
    let nh=clamp(dot(m.coat.normal,h),0.,1.);
    let a=max(.0025,m.coat.roughness*m.coat.roughness);
    let q=nh*nh*(a*a-1.)+1.;
    let coat=a*a*nh/(4.*PT_PI*q*q*max(dot(h,v),1e-6));
    return mix(select(0.,base,dot(n,l)>0.),select(0.,coat,dot(m.coat.normal,l)>0.),
               pt_coat_probability(m.coat,v));
}
fn pt_faces_light(m:PathMaterial,n:vec3f,l:vec3f)->bool{
    return dot(n,l)>0. || (PT_CLEARCOAT && m.coat.amount>0. && dot(m.coat.normal,l)>0.);
}
fn pt_mis(a:f32,b:f32)->f32{
    let scale=max(max(a,b),1e-20);
    let x=a/scale;
    let y=b/scale;
    return x*x/max(1e-20,x*x+y*y);
}
// Sampling probability per square world unit. The triangle area in
// the selection weight cancels the conditional density on that triangle.
fn pt_light_pdf(emission:vec3f,d2:f32,cosine:f32)->f32{
    let luminance=dot(emission,vec3f(.2126,.7152,.0722));
    return d2*luminance/max(1e-20,cosine*u.path_frame.emitter_power);
}
fn pt_in_scope(scope:u32,node:u32)->bool{
    return scope==0u || (node>=(scope&65535u) && node<=(scope>>16u));
}
fn pt_next_light(bits:vec4u,start:u32,count:u32)->u32 {
    if PT_LINEAR_LIGHTS {return start;}
    return next_light(bits,start,count);
}
fn pt_fill(node:u32)->vec3f{
    var fill=lighting.ambient.rgb*.22+lighting.ambient_fill.color;
    for(var i=0u;i<lighting.ambient_fill.scoped_count;i++){
        let entry=lighting.scoped_fill[i];
        if pt_in_scope(entry.scope,node){fill+=entry.color;}
    }
    return fill;
}
// Only query the smoothed surface where a lit normal and a triangle's
// horizon disagree. A convex chord sits below the tangent planes of
// its vertices. Estimate the surface height from the three signed plane
// distances, weighted by barycentrics. Use world units under scaling.
// See Hanika, Hacking the Shadow Terminator, Ray Tracing Gems II.
fn pt_shadow_lift(hit:Hit,p:vec3f,g:vec3f,l:vec3f)->f32 {
    let face=faces[hit.tri];
    let codes=bitcast<vec3u>(vec3f(face.a.w,face.b.w,face.c.w)) & vec3u(65535u);
    if any(codes==vec3u(0u)) || all(codes==codes.xxx) {return 0.;}
    let local=mat3x3f(pt_vertex_normal(face.a.w),pt_vertex_normal(face.b.w),pt_vertex_normal(face.c.w));
    let row=rows[hit.id];
    let world=mat3x3f(row.x.xyz,row.y.xyz,row.z.xyz)*local;
    let lengths=vec3f(length(world[0]),length(world[1]),length(world[2]));
    let along=transpose(world)*g;
    // Reject inside faces, hard seams and inconsistent vertex normals.
    // A normal map alone cannot open a hole in a flat wall.
    if any(lengths<=vec3f(1e-10)) || any(along<.8*lengths) {return 0.;}
    let bary=pt_barycentric(hit,p);
    if dot(world*bary,l)<=0. {return 0.;}
    let q=to_local(row,vec4f(p,1.));
    let heights=vec3f(dot(face.a.xyz-q,local[0]),dot(face.b.xyz-q,local[1]),
        dot(face.c.xyz-q,local[2]))/lengths;
    let height=dot(bary,heights);
    // Subtract the planar interpolation error only on the convex side.
    if !(height>0.) || any(heights<vec3f(-.1*height)) {return 0.;}
    return .5*height;
}

fn pt_light_visible(hit:Hit,p:vec3f,g:vec3f,l:vec3f,limit:f32,mask:u32)->bool {
    var origin=p+g*.002;
    var direction=l;
    var reach=limit;
    let facing=dot(g,l);
    if !(facing>0.) {
        if !PT_SMOOTH_SHADOWS || facing < -.5 {return false;}
        let amount=pt_shadow_lift(hit,p,g,l);
        if !(amount>0.) || amount>=limit {return false;}
        let lift=g*amount;
        let segment=l*limit-lift;
        reach=length(segment);
        if !(reach>.001) {return false;}
        origin+=lift;
        direction=segment/reach;
    }
    // Converge the two cases before traversal. Near a curved horizon
    // a wave can contain both lifted and ordinary shadow rays.
    return !pt_blocked(origin,direction,reach,mask);
}

fn pt_direct(m:PathMaterial,hit:Hit,p:vec3f,geom:vec3f,n:vec3f,v:vec3f,node:u32,seed:u32,more:bool,secondary:bool)->vec3f{
    var result=vec3f(0.);
    let origin=p+geom*.002;
    // Same light records, spot cone and distance falloff as the forward pass.
    // Sample one visibility ray at secondary vertices, with probability
    // proportional to the unoccluded RGB contribution. Primary shadows
    // remain exact. Store the sum in luminance units for normalization.
    var weight_sum=0.;
    var chosen=vec3f(0.);
    var direction=vec3f(0.);
    var distance_limit=0.;
    let count=u32(lighting.settings.x);
    var bits=vec4u(0u);
    if !PT_LINEAR_LIGHTS {bits=cluster_mask(p,count);}
    for(var i=pt_next_light(bits,0u,count);i<count;i=pt_next_light(bits,i+1u,count)){
        let light=lighting.lights[i];
        if !pt_in_scope(light.scope,node){continue;}
        let incident=incident_light(light,p);
        let l=incident.axis;
        if !pt_faces_light(m,n,l) || incident.attenuation<=0. {continue;}
        if !PT_SMOOTH_SHADOWS && dot(geom,l)<=0. {continue;}
        var limit=u.options.x;
        if light.position_kind.w!=0. {limit=distance(light.position_kind.xyz,p)-.003;}
        if limit<=.001 {continue;}
        let value=path_brdf(m,n,v,l)*incident.radiance;
        if !secondary || count<4u {
            if pt_light_visible(hit,p,geom,l,limit,1u) {result+=value;}
            continue;
        }
        let mass=dot(value,vec3f(.2126,.7152,.0722));
        if mass<=0. {continue;}
        weight_sum+=mass;
        if hash(seed+71u+i)*weight_sum<mass {
            chosen=value/mass;
            direction=l;
            distance_limit=limit;
        }
    }
    if weight_sum>0. && distance_limit>.001 && pt_light_visible(hit,p,geom,direction,distance_limit,1u){
        result+=chosen*weight_sum;
    }
    if !PT_PLAIN && u.path_frame.emitter_power>0. {
        let triangles=32u;
        let t=u.emitters[min(triangles-1u,u32(hash(seed)*f32(triangles)))];
        let x=sqrt(hash(seed+1u));
        let y=hash(seed+2u);
        let ab=t.b.xyz-t.a.xyz;
        let ac=t.c.xyz-t.a.xyz;
        let offset=t.a.xyz+ab*(x*(1.-y))+ac*(x*y)-origin;
        let d2=dot(offset,offset);
        if d2>0.0001 && pt_faces_light(m,n,offset) {
            let l=normalize(offset);
            // The sampled triangle emits from either side.
            let projected=abs(dot(normalize(cross(ab,ac)),l));
            if projected>0. && pt_light_visible(hit,p,geom,l,sqrt(d2)-0.003,4u){
                let pdf=pt_light_pdf(t.emission.rgb,d2,projected);
                let mis=select(1.,pt_mis(pdf,pt_pdf(m,n,v,l)),more);
                result+=path_brdf(m,n,v,l)*t.emission.rgb*(mis/pdf);
            }
        }
    }
    return result;
}
fn pt_half_vector(n:vec3f,a:f32,brush:vec4f,seed:u32)->vec3f{
    let u1=min(hash(seed),0.999999);
    let phi=hash(seed+1u)*6.28318531;
    if (PT_ANISOTROPY || PT_FIBERS) && brush.w>0. {
        let axes=pt_axes(n,brush,a);
        let slope=axes.t*(axes.at*cos(phi))+axes.b*(axes.ab*sin(phi));
        return normalize(n*sqrt(1.-u1)+slope*sqrt(u1));
    }
    let t=normalize(cross(n,select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(n.y)>0.95)));
    let c=sqrt((1.-u1)/(1.+(a*a-1.)*u1));
    return normalize(c*n+sqrt(max(0.,1.-c*c))*(t*cos(phi)+cross(n,t)*sin(phi)));
}
struct PathResult {
    radiance:vec3f, specular_distance:f32,
    indirect:vec3f, cacheable:bool,
}
fn pt_medium_transmittance(offset:u32,distance_in_medium:f32)->vec3f {
    if offset==0u {return vec3f(1.);}
    let coefficient=vec3f(pt_float(offset),pt_float(offset+1u),pt_float(offset+2u));
    let distance=select(distance_in_medium,pt_float(offset+3u),distance_in_medium<0.);
    return pt_beer(coefficient,distance);
}
fn path_radiance(r:Receiver,sequence:u32,cached:vec4f)->PathResult{
    var direct=vec3f(0.);
    var cacheable=false;
    var specular_distance=0.;
    var p=r.origin;
    var view=-r.view;
    var hit=r.primary;
    var weight=vec3f(1.);
    var sum=vec3f(0.);
    var previous_pdf=0.;
    var travelled=0.;
    var media=vec2u(0u);
    var volumes:VolumeLayers;
    let bounces=(u32(u.options.w)>>8u)&15u;
    // The second dispatch starts just before the first indirect query.
    // Preserve ray position and direction, including the geometric bias,
    // the original pixel seed, the previous PDF and the RR parallax guide.
    var begin=0u;
    if PT_PHASE==2u {
        let q=continuation;
        sum=q.light;
        direct=sum;
        cacheable=(q.bits&2u)!=0u;
        specular_distance=q.dir_dist.w;
        weight=q.weight;
        let launch=q.point;
        if (q.bits&8u)!=0u {
            media.x=(q.bits>>4u)&255u;
            if media.x!=0u {
                volumes.count=1u;
                volumes.coefficients[0]=q.payload;
            }
        } else {
            previous_pdf=bitcast<f32>(q.payload);
            let face=pt_inside_face(q.bits);
            if !PT_OPAQUE && face!=0u {
                media.x=bitcast<u32>(faces[face-1u].color.w)>>24u;
                volumes.count=1u;
                if !PT_PLAIN && u.background.w>0. {
                    let record=previous_radiance[face-1u];
                    if record!=0u {volumes.coefficients[0]=previous_radiance[previous_radiance[record]];}
                }
            }
        }
        let direction=q.dir_dist.xyz;
        begin=1u;
        hit=intersect(launch,direction,u.options.x,4u);
        if !valid(hit) {
            if !PT_OPAQUE {weight*=pt_medium_transmittance(pt_active_volume(&volumes),-1.);}
            sum+=weight*pt_environment(direction,(q.bits&12u)!=0u);
            begin=bounces+1u;
        }else if (q.bits&4u)!=0u {specular_distance=hit.t;}
        p=launch+direction*hit.t;
        view=-direction;
    }
    // The first compact dispatch only visits the camera vertex. It hands
    // the sampled direction to the second dispatch, which starts at bounce
    // one. Specialize both loops without changing the requested path length,
    // the sample sequence, or the weight used to terminate later bounces.
    for(var i=begin;i<=select(bounces,0u,PT_PHASE==1u);i++){
        let camera=PT_PHASE==1u || (PT_PHASE==0u && i==0u);
        if PT_TEXTURES && !camera {travelled+=hit.t;}
        if !PT_OPAQUE && !camera {
            weight*=pt_medium_transmittance(pt_active_volume(&volumes),hit.t);
        }
        let seed=sequence+i*32771u+181u;
        let geom=normal(hit,-view);
        var n=geom;
        var m=path_material(hit);
        var boundary:DielectricBoundary;
        if !PT_OPAQUE && m.transmission>0. {
            let tri=faces[hit.tri];
            let outward=cross(tri.b.xyz-tri.a.xyz,tri.c.xyz-tri.a.xyz);
            let local_view=to_local(rows[hit.id],vec4f(view,0.));
            let code=bitcast<u32>(tri.color.w)>>24u;
            let entering=dot(local_view,outward)>0.;
            media=pt_incident_stack(media,code,entering,camera);
            boundary=pt_boundary(media,code,entering);
            m.ior=boundary.relative;
        }
        let emitter=m.emission;
        var captured=false;
        var occlusion=1.;
        if PT_OPAQUE || m.transmission==0. {
            let camera_hit=camera && r.primary_surface;
            var uv=(vec2f(r.pixel)+.5)/u.viewport.xy;
            if camera_hit {
                captured=true;
                n=r.n;
                m.roughness=r.roughness;
            }else{
                // Secondary and silhouette samples must still validate
                // against the visible surface independently.
                let projected=vec4f(p,1.)*u.clip;
                if !camera {uv=project(projected);}
                if projected.w>0. && pt_visible(uv,p,geom) {
                    let at=vec2i(uv*vec2f(textureDimensions(path_base)));
                    let nr=textureLoad(surface_data,at,0);
                    if dot(nr.xyz,nr.xyz)>.5 {
                        captured=true;
                        m.roughness=clamp(nr.a,0.,1.);
                        n=normalize(select(-nr.xyz,nr.xyz,dot(nr.xyz,view)>0.));
                    }
                }
            }
            if captured {
                let at=vec2i(uv*vec2f(textureDimensions(path_base)));
                let base=textureLoad(path_base,at,0);
                let emission=textureLoad(path_emissive,at,0);
                m.color=clamp(base.rgb,vec3f(0.),vec3f(1.));
                m.metal=clamp(base.a,0.,1.);
                if PT_TISSUE && base.a<0. && base.a>=-1024. {
                    m.tissue=f32(1u+((u32(-base.a)-1u)&31u))/32.;
                }
                if PT_FIBERS && base.a< -1024. {m.brush=profile_brush(n,base.a);}
                m.emission=emission.rgb;
                occlusion=clamp(emission.a,0.,1.);
            }
        }
        if !captured {
            let shading=pt_normal(hit,p,geom);
            n=select(geom,shading,dot(shading,view)>1e-4);
        }
        var medium=0u;
        if !PT_PLAIN && (!captured || PT_CLEARCOAT || PT_ANISOTROPY || PT_SHEEN || PT_FILM) && u.background.w>0. {
            let record=previous_radiance[hit.tri];
            if record!=0u {
                let descriptor=previous_radiance[record];
                let map=descriptor+4u;
                let flags=previous_radiance[descriptor+3u];
                // Plain fabric and film factors need neither UVs nor
                // vertex interpolation. A coat can use vertex masks.
                let painted=!captured && (flags&1u)!=0u;
                var bary:PathUV;
                if PT_TEXTURES || painted || (flags&10u)!=0u {
                    bary.bary=pt_barycentric(hit,p);
                    if PT_TEXTURES && (flags&128u)!=0u {
                        bary.metric=pt_footprint(hit,view,geom,pt_width(r.origin,travelled));
                    }
                }
                if PT_CLEARCOAT && (flags&2u)!=0u {
                    m.coat=pt_coat_at(hit,p,geom,view,record,descriptor,bary);
                }
                if !captured {
                    medium=previous_radiance[descriptor];
                    if (flags&1u)!=0u {m.color*=pt_vertex_color(record,bary.bary).rgb;}
                }
                if !captured && PT_TEXTURES {
                    m.color*=pt_sample(record,map,bary,true).rgb;
                    m.emission*=pt_sample(record,map+9u,bary,true).rgb;
                    let rough=pt_sample(record,map+18u,bary,false).r;
                    m.roughness=select(m.roughness*rough,1.-(1.-m.roughness)*rough,
                        previous_radiance[descriptor+2u]!=0u);
                    m.metal*=pt_sample(record,map+27u,bary,false).r;
                    if previous_radiance[map+36u]!=0u {
                        let scale=pt_float(descriptor+1u);
                        let detail=(2.*pt_sample(record,map+36u,bary,false).rgb-1.)*vec3f(scale,scale,1.);
                        let mapped=pt_mapped_normal(hit,n,record,map+36u,detail);
                        if dot(mapped,view)>.0001 && dot(mapped,geom)>0. {n=mapped;}
                    }
                    if !PT_OPAQUE {m.transmission*=pt_sample(record,map+45u,bary,false).r;}
                }
                if (PT_TISSUE || PT_FIBERS) && !captured && (flags&256u)!=0u &&
                   m.metal==0. && m.transmission==0. {
                    let mode=pt_float(descriptor-1u);
                    if PT_TISSUE && mode<0. {
                        m.tissue=pt_float(descriptor-4u);
                    } else if PT_FIBERS && mode>0. {
                        let tangent=vec3f(pt_float(descriptor-4u),pt_float(descriptor-3u),pt_float(descriptor-2u));
                        // pt_basis is the inverse transform's adjugate.
                        // Its common scale and sign cancel for a strand axis.
                        let axis=fiber_axis(n,pt_basis(hit)*tangent);
                        if dot(axis,axis)>.5 {m.brush=vec4f(axis,mode);}
                    }
                }
                let start=descriptor+58u+select(0u,34u,(flags&2u)!=0u);
                if PT_ANISOTROPY && (flags&4u)!=0u && m.brush.w==0. {
                    m.brush=pt_brush(hit,n,record,start,bary,flags);
                }
                let fabric=start+select(0u,12u,(flags&4u)!=0u);
                if PT_SHEEN && (flags&32u)!=0u {
                    m.sheen=pt_sheen_at(record,fabric,bary,dot(n,view));
                }
                if PT_FILM && (flags&64u)!=0u {
                    let film=fabric+select(0u,22u,(flags&32u)!=0u);
                    m.film=pt_film_at(record,film,bary);
                    // Reuse the view response for lobe selection, all of
                    // its PDF evaluations, ambient fill and transmission.
                    if m.film.strength>0. {m.view_film=pt_film(m,dot(n,view));}
                }
            }
        }
        // A camera inside glass can first see the back face. The visible
        // segment already traveled through that volume before this hit.
        if camera && !PT_OPAQUE && m.transmission>0. && !boundary.entering {
            volumes.count=1u;
            volumes.coefficients[0]=medium;
            weight*=pt_medium_transmittance(medium,hit.t);
        }
        if (bitcast<u32>(faces[hit.tri].color.w)>>24u)==125u {
            sum+=weight*(m.color+m.emission);
            break;
        }
        // Ambient approximates unresolved indirect lighting. Adding it at
        // every vertex makes even a sealed room brighter with bounce count.
        let node=u32(rows[hit.id].tint.w);
        let undercoat=1.-pt_coat_weight(m.coat,dot(m.coat.normal,view));
        if camera {
            var energy=1.-path_f0(m);
            if PT_FILM && m.film.strength>0. {energy=vec3f(m.view_film.diffuse);}
            var diffuse=energy*m.color*((1.-m.metal)*(1.-m.transmission));
            if PT_SHEEN && m.sheen.strength>0. {
                diffuse=diffuse*(1.-m.sheen.strength*m.sheen.view_albedo)+m.sheen.color*m.sheen.view_albedo;
            }
            sum+=diffuse*pt_fill(node)*occlusion*undercoat;
        }
        var mis=1.;
        if !PT_PLAIN && previous_pdf>0. && u.path_frame.emitter_power>0. && any(emitter>vec3f(0.)) {
            mis=pt_mis(previous_pdf,pt_light_pdf(emitter,hit.t*hit.t,abs(dot(view,geom))));
        }
        sum+=weight*(m.emission*mis*undercoat+pt_direct(m,hit,p,geom,n,view,node,seed,(i<bounces),!camera));
        if camera && u.path_options.z>0. {
            direct=sum;
            cacheable=captured && (!PT_CLEARCOAT || m.coat.amount==0.) &&
                (!(PT_ANISOTROPY || PT_FIBERS) || m.brush.w==0.) && (!PT_SHEEN || m.sheen.strength==0.) &&
                (!PT_FILM || m.film.strength==0.) && m.transmission==0. && m.metal<.18 &&
                m.roughness>.32 && dot(view,n)>.22 && dot(n,r.n)>.995;
            if cacheable && cached.w>0. {
                // Only the indirect term may be reused. The primary ray,
                // emission, light sampling and visibility remain current.
                sum+=cached.rgb;
                break;
            }
        }
        if i==bounces {break;}
        let spec=pt_spec(m,n,view);
        let glass=(1.-m.metal)*m.transmission;
        var wi=vec3f(0.);
        let coat_probability=pt_coat_probability(m.coat,view);
        let top=PT_CLEARCOAT && coat_probability>0. && hash(seed+13u)<coat_probability;
        let fiber_probability=pt_sheen_probability(m.sheen);
        let fiber=PT_SHEEN && !top && fiber_probability>0. && hash(seed+14u)<fiber_probability;
        let glossy=top || (!fiber && hash(seed+6u)<spec);
        // Glossy reflections need a stable parallax guide even when this
        // frame's stochastic path chose the diffuse lobe.
        let polished=PT_CLEARCOAT && m.coat.amount>.25 && m.coat.roughness<m.roughness;
        if camera && !glossy && select(m.roughness,m.coat.roughness,polished)<.22 && (u32(u.options.w)&128u)!=0u {
            let mirror=intersect(p+geom*.002,reflect(-view,select(n,m.coat.normal,polished)),u.options.x,4u);
            if valid(mirror){specular_distance=mirror.t;}
        }
        let through=!PT_OPAQUE && !glossy && !fiber && hash(seed+7u)<glass;
        previous_pdf=0.;
        if glossy {
            let rough=select(m.roughness,m.coat.roughness,top);
            let axis=select(n,m.coat.normal,top);
            let brush=select(m.brush,vec4f(0.),top);
            let h=pt_half_vector(axis,max(.0025,rough*rough),brush,seed+4u);
            wi=reflect(-view,h);
            if dot(axis,wi)<=0. || dot(view,h)<=0. {break;}
        }else if through {
            let ray=pt_dielectric(media,boundary,-view,n,geom);
            wi=ray.direction;
            pt_cross_volume(&volumes,media,boundary,ray.transmitted,medium);
            media=ray.media;
            var f=path_fresnel(path_f0(m),dot(view,n));
            if PT_FILM && m.film.strength>0. {f=m.view_film.specular;}
            weight*=(1.-f)*select(vec3f(1.),m.color,ray.transmitted && boundary.entering)/(1.-spec);
            if PT_CLEARCOAT {weight*=undercoat/(1.-coat_probability);}
            if PT_SHEEN && m.sheen.strength>0. {
                weight*=(1.-m.sheen.strength*m.sheen.view_albedo)/(1.-fiber_probability);
            }
        }else if fiber {
            wi=pt_fiber_direction(n,seed+8u);
        }else{
            wi=hemisphere(n,seed+8u);
        }
        // A shading normal can point below the geometric tangent plane.
        // Reflections must not leak to the opposite side of the surface.
        if !through {
            if dot(wi,geom)<=0. {break;}
            previous_pdf=pt_pdf(m,n,view,wi);
            weight*=path_brdf(m,n,view,wi)/max(previous_pdf,1e-8);
        }
        let peak=max(weight.x,max(weight.y,weight.z));
        if !(peak>0.) {break;}
        // Always keep the first indirect bounce and all primary highlights.
        if !camera && u.path_options.y!=0. {
            let survival=clamp(peak,.12,.98);
            if hash(seed+11u)>=survival {break;}
            weight/=survival;
        }
        p+=geom*select(-0.002,0.002,dot(wi,geom)>0.);
        if PT_PHASE==1u {
            // At most one boundary precedes the compact continuation.
            let bits=1u | select(0u,2u,cacheable) | select(0u,4u,glossy) | select(0u,8u,through) | ((media.x&255u)<<4u);
            // The cache-only direct term stays zero on fresh native paths.
            // Carry the complete lighting accumulated at the camera vertex.
            continuation=pt_continue(r,(u32(u.options.w)&128u)!=0u,vec4f(p,previous_pdf),
                                     vec4f(wi,specular_distance),weight,bits,sum,sequence,pt_active_volume(&volumes));
            return PathResult();
        }
        hit=intersect(p,wi,u.options.x,4u);
        if camera && valid(hit) && glossy {specular_distance=hit.t;}
        if !valid(hit){
            if !PT_OPAQUE {weight*=pt_medium_transmittance(pt_active_volume(&volumes),-1.);}
            sum+=weight*pt_environment(wi,glossy || through);
            break;
        }
        p+=wi*hit.t;
        view=-wi;
    }
    return PathResult(clamp(sum,vec3f(0.),vec3f(100.)),specular_distance,clamp(sum-direct,vec3f(0.),vec3f(100.)),cacheable);
}

// Reservoirs are double buffered. The left plane holds path samples
// when replay is on. Cache entries occupy the last width of the image.
fn pt_cache_offset()->vec2i {
    return vec2i(i32(textureDimensions(old_samples).x)-i32(textureDimensions(history).x),0);
}
fn pt_material_key(base:vec3f)->u32 {
    let q=vec3u(round(sqrt(clamp(base,vec3f(0.),vec3f(1.)))*7.));
    return q.x|(q.y<<3u)|(q.z<<6u);
}
fn pt_modulation(base:vec3f)->vec3f{
    return .15+.85*clamp(base,vec3f(0.),vec3f(1.));
}
fn pt_compatible(r:Receiver,at:vec2i)->bool {
    let z=textureLoad(history,at,0).w;
    let projected=vec4f(r.origin,1.)*u.previous;
    let depth=projected.z/projected.w;
    let relative_depth=pt_relative_history();
    let expected=select(depth+.01,pt_history_z(depth),relative_depth);
    let error=abs(z-expected);
    let limit=select(.0005,max(.000002,.012*expected),relative_depth);
    return z>0. && error<limit && dot(textureLoad(previous_guide,at,0).xyz,r.n)>.985;
}
fn pt_lookup(r:Receiver,k:vec2i)->vec4f{
    if u.path_options.z==0. || !r.accept || r.roughness<=.32 || dot(r.n,-r.view)<=.22 {
        return vec4f(0.);
    }
    // Rotate updates, with a hard expiry even under camera motion that
    // follows the update pattern. Newly visible pixels always trace.
    if ((u32(k.x)/8u+u32(k.y)/4u*3u+u32(u.viewport.w))&3u)==0u ||
        !r.cache_match{return vec4f(0.);}
    let cache=textureLoad(old_samples,r.old_pixel+pt_cache_offset(),0);
    if cache.w<1. {return vec4f(0.);}
    let key=u32(cache.w)-1u;
    let mat=textureLoad(path_base,r.pixel,0);
    if (key&3u)>=3u || (key>>2u)!=pt_material_key(mat.rgb) || mat.a>=.18 {return vec4f(0.);}
    return vec4f(cache.rgb*pt_modulation(mat.rgb),cache.w+1.);
}
fn pt_store_cache(r:Receiver,k:vec2i,result:PathResult,prior:vec4f) {
    if u.path_options.z==0. {return;}
    var entry=vec4f(0.);
    if result.cacheable {
        let base=textureLoad(path_base,r.pixel,0).rgb;
        // 9-bit material signature and a two-bit age are exact in fp16.
        let fresh=f32(1u+(pt_material_key(base)<<2u));
        entry=vec4f(result.indirect/pt_modulation(base),max(prior.w,fresh));
    }
    textureStore(new_samples,k+pt_cache_offset(),entry);
}
fn pt_valid_reservoir(v:vec4f)->bool{
    return v.w>=1. && v.z>0. && v.z<65504.;
}
// Random replay maps the selected sequence to the current surface.
// No radiance from the neighbor is copied. Every accepted proposal
// repeats the BSDF, visibility tests, MIS and roulette at this receiver.
fn pt_spatial(r:Receiver)->vec4f{
    if u.path_options.x<2. || !r.accept || r.roughness<.3 {return vec4f(0.);}
    let dirs=array<vec2i,8>(vec2i(2,0),vec2i(-2,0),vec2i(0,2),vec2i(0,-2),
                            vec2i(1,1),vec2i(-1,1),vec2i(1,-1),vec2i(-1,-1));
    let j=min(7u,u32(hash(r.seed+903u)*8.));
    let q=r.old_pixel+dirs[j];
    if any(q<vec2i(0)) || any(q>=vec2i(textureDimensions(history))) || !pt_compatible(r,q){
        return vec4f(0.);
    }
    return textureLoad(old_samples,q,0);
}
fn pt_resolve(r:Receiver,k:vec2i,prior:vec4f)->PathResult{
    if !PT_REPLAY || u.path_options.x==0. {return path_radiance(r,r.seed,prior);}
    var temporal=vec4f(0.);
    if r.accept && r.change<.045 {temporal=textureLoad(old_samples,r.old_pixel,0);}
    if prior.w>0. {
        // Carry the previous representative forward without pretending
        // that a cached frame provided an independent proposal.
        textureStore(new_samples,k,temporal);
        return path_radiance(r,r.seed,prior);
    }
    let spatial=pt_spatial(r);
    let fresh=u32(hash(r.seed+901u)*4194304.)&4194303u;
    var total=0.;
    var count=0.;
    var selected=fresh;
    var density=1.;
    var result=PathResult();
    let candidates=select(2u,3u,u.path_options.x>=2.);
    for(var j=0u;j<candidates;j++){
        let old=select(temporal,spatial,j==2u);
        if j>0u && !pt_valid_reservoir(old){continue;}
        let seed=select(fresh,u32(old.x)|(u32(old.y)<<11u),j>0u);
        if j>0u && seed==fresh {continue;}
        if j==2u && pt_valid_reservoir(temporal) && all(temporal.xy==spatial.xy){continue;}
        if u.path_options.z>1.5 && j>0u {atomicAdd(&next_radiance[1u+j],1u);}
        let sample=path_radiance(r,seed,vec4f(0.));
        let target_pdf=max(.0001,dot(sample.radiance,vec3f(.2126,.7152,.0722)));
        let limit=select(select(2.,5.,r.stable),1.,j==2u);
        let m=select(1.,min(old.w,limit),j>0u);
        let multiplicity=select(1.,m*old.z,j>0u);
        let w=target_pdf*multiplicity;
        count+=m;
        total+=w;
        if j==0u || hash(r.seed+904u+j)*total<w {
            selected=seed;
            density=target_pdf;
            result.specular_distance=sample.specular_distance;
        }
        result.radiance+=sample.radiance*multiplicity;
        result.indirect+=sample.indirect*multiplicity;
        result.cacheable=sample.cacheable;
    }
    let normalized=total/(density*count);
    var next=vec4f(0.);
    if normalized<65504. {
        next=vec4f(f32(selected&2047u),f32(selected>>11u),normalized,count);
    }
    textureStore(new_samples,k,next);
    result.radiance=clamp(result.radiance/count,vec3f(0.),vec3f(100.));
    result.indirect=clamp(result.indirect/count,vec3f(0.),vec3f(100.));
    return result;
}
