override PT_TISSUE:bool=false;
struct Params {inv:mat4x4f,previous:mat4x4f,clip:mat4x4f,viewport:vec4f,sun:vec4f,control:vec4f,options:vec4f}
@group(0) @binding(0) var<uniform> u:Params;
@group(0) @binding(1) var signal:texture_2d<f32>;
@group(0) @binding(2) var depth:DEPTH_TYPE;
@group(0) @binding(3) var guide:texture_2d<f32>;
@group(0) @binding(4) var path_base:texture_2d<f32>;
// Short-range diffusion on the path image. Only tagged skin participates.
// Filter irradiance, then put back local pigment. Depth, normals and a
// per-tap material test keep eyelids, hair and silhouettes out of the kernel.
fn skin_position(pixel:vec2i)->vec3f {
    let z=textureLoad(depth,pixel,0);
    return world((vec2f(pixel)+.5)/u.viewport.xy,z);
}
fn skin_filter(at:vec2i,color:vec3f)->vec3f {
    if !PT_TISSUE {return color;}
    let dims=vec2i(textureDimensions(path_base));
    let stride=i32(u.viewport.z);
    let last=vec2i(u.viewport.xy)-1;
    let pixel=min(at*stride+stride/2,last);
    let mat=textureLoad(path_base,min(dims-1,pixel*dims/vec2i(u.viewport.xy)),0);
    if mat.a>=0. || mat.a< -1024. {return color;}
    let bits=u32(-mat.a)-1u;
    let strength=f32((bits&31u)+1u)/32.;
    let radius=.00025*f32((bits>>5u)+1u);
    let center=skin_position(pixel);
    let span=abs(dot(vec4f(center,1.),u.clip[3]));
    let pixels=radius*length(u.clip[0].xyz)*u.viewport.x/(2.*max(.0001,span)*u.viewport.z);
    if pixels<.45 {return color;}
    let normal=textureLoad(guide,at,0).xyz;
    let base=max(mat.rgb,vec3f(.09));
    let local=color/base;
    var sum=local;
    var weight=vec3f(1.);
    let axis=vec4f(1.,-1.,0.,0.);
    let diagonal=vec4f(.88,-.88,.88,-.88);
    let extent=vec2i(textureDimensions(signal));
    for(var j=0u;j<8u;j++) {
        let k=j%4u;
        let dir=select(vec2f(axis[k],axis.zwxy[k]),vec2f(diagonal[k],diagonal.xyyx[k]),j>=4u);
        let tap=dir*min(7.,pixels)*select(.55,1.,j>=4u);
        let q=at+vec2i(round(tap));
        if all(q==at) || any(q<vec2i(0)) || any(q>=extent) {continue;}
        let qp=min(q*stride+stride/2,last);
        let neighbor=textureLoad(path_base,min(dims-1,qp*dims/vec2i(u.viewport.xy)),0);
        if neighbor.a>=0. || neighbor.a< -1024. {continue;}
        let light=textureLoad(signal,q,0);
        if light.a<=0. {continue;}
        let delta=(skin_position(qp)-center)/radius;
        let similarity=smoothstep(.8,.995,dot(normal,textureLoad(guide,q,0).xyz));
        // A wider red lobe models the longer mean free path of red light.
        let w=similarity*exp(-dot(delta,delta)*vec3f(.88,2.25,4.8));
        // RR and unfiltered paths store radiance directly. The built-in
        // filter owns a demodulated history at each neighboring pixel.
        var irradiance=light.rgb;
        if (u32(u.options.w)&16u)!=0u {irradiance*=pt_signal_gain(neighbor);}
        let indirect=irradiance/max(vec3f(.09),neighbor.rgb);
        sum+=w*min(indirect,local*2.+.35);
        weight+=w;
    }
    return mix(color,base*(sum/weight),strength*vec3f(.78,.57,.39));
}
@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    return vec4f(f32((i<<1u)&2u)*2.-1.,f32(i&2u)*2.-1.,0.,1.);
}
@fragment fn filter_delta(@builtin(position) pos:vec4f)->@location(0) vec4f{
    let pixel=vec2i(pos.xy);
    let z=textureLoad(depth,pixel,0);
    if (u32(u.options.w)&128u)!=0u {
        let value=textureLoad(signal,pixel,0);
        var light=value.rgb;
        if value.a>0. {light=skin_filter(pixel,light);}
        return vec4f(light,select(0.,1.,value.a>0. && (u32(u.control.y)&32u)!=0u));
    }
    if (u32(u.control.y)&32u)!=0u && u.control.z==0. {
        let at=vec2i(pos.xy/u.viewport.z);
        let target_signal=textureLoad(signal,at,0);
        if target_signal.w<=0. {return vec4f(0.);}
        if (u32(u.options.w)&16u)==0u {return vec4f(skin_filter(at,target_signal.rgb),1.);}
        // Denoise the HDR path result with depth, normal and raster
        // luminance as edge guides. Misses retain the raster background.
        let g=textureLoad(guide,at,0);
        // The temporal pass has removed the diffuse color once per pixel.
        let surface=pt_filter_surface(at);
        let base=pt_signal_gain(surface);
        // A wider diffuse kernel is appropriate only on tagged skin.
        let tissue=PT_TISSUE && surface.a<0. && surface.a>=-1024.;
        let center_color=target_signal.rgb;
        var color=vec3f(0.);
        var second_moment=0.;
        let luma=vec3f(.2126,.7152,.0722);
        var total=1.;
        let fresh=(u32(u.options.w)>>12u)<8u;
        let radius=select(select(1,2,fresh),4,tissue && fresh);
        let spatial=select(1.,0.18,tissue);
        let floor_cos=select(.82,.68,tissue);
        let depth_scale=1./max(target_signal.w,.00004);
        for(var y=-radius;y<=radius;y++){
            for(var x=-radius;x<=radius;x++){
                let q=at+vec2i(x,y);
                if (x==0 && y==0)||any(q<vec2i(0))||any(q>=vec2i(textureDimensions(signal))){continue;}
                let a=textureLoad(signal,q,0);
                if a.w<=0. {continue;}
                let other=textureLoad(guide,q,0);
                let weight=smoothstep(floor_cos,1.,dot(other.xyz,g.xyz))
                    * (1.-smoothstep(.01,.06,abs(a.w-target_signal.w)*depth_scale))
                    / ((1.+8.*abs(other.w-g.w))*(1.+spatial*f32(x*x+y*y)));
                let sample=a.rgb;
                let light=dot(sample,luma);
                second_moment+=weight*light*light;
                color+=sample*weight;
                total+=weight;
            }
        }
        // Exclude the center from its own variance estimate. A real
        // highlight supported by similar neighbors retains its energy.
        var current=center_color;
        if total>=2.5 {
            let average=dot(color,luma)/(total-1.);
            let deviation=sqrt(max(0.,second_moment/(total-1.)-average*average));
            let ceiling=.04+average*1.5+2.5*deviation;
            current*=min(1.,ceiling/max(dot(current,luma),.00001));
        }
        return vec4f(skin_filter(at,base*(color+current)/total),1.);
    }
    if z==1.-u.options.y {return vec4f(0.);}
    let k=pos.xy/u.viewport.z-0.5;
    let start=vec2i(floor(k));let f=fract(k);
    let center=textureLoad(guide,vec2i(pos.xy/u.viewport.z),0);
    var sum=vec3f(0.);var weights=0.;
    for(var j=0;j<4;j++){
        let offset=vec2i(j&1,j>>1);
        let h=textureLoad(signal,start+offset,0);
        let w=select(1.-f,f,offset==vec2i(1));
        let neighbor=textureLoad(guide,start+offset,0);
        let agreement=max(0.,dot(neighbor.xyz,center.xyz));
        let edge=agreement*agreement/(1.+8.*abs(neighbor.w-center.w));
        let weight=select(0.,edge*w.x*w.y*(1.-smoothstep(0.0005,0.002,abs(z+0.01-h.w))),h.w>0.);
        sum+=h.xyz*weight; weights+=weight;
    }
    var delta=sum/max(weights,0.15);
    // Only isolate hot, positive single samples in the additive ray pass.
    // Direct raster highlights, contact shadows and path radiance stay intact.
    if (u32(u.options.w)&64u)!=0u {
        let peak=max(delta.x,max(delta.y,delta.z));
        let tolerance=.034+.135*max(center.w,0.);
        if peak>tolerance {
            let at=vec2i(pos.xy/u.viewport.z);
            let dims=vec2i(textureDimensions(signal));
            var support=0.;
            var count=0u;
            for(var j=0;j<4;j++){
                let step=select(-1,1,(j&1)==0);
                let q=at+select(vec2i(step,0),vec2i(0,step),j>1);
                if any(q<vec2i(0)) || any(q>=dims){continue;}
                let a=textureLoad(signal,q,0);
                let g=textureLoad(guide,q,0);
                if a.w>0. && abs(a.w-(z+.01))<.00035 &&
                    dot(center.xyz,g.xyz)>.965 && abs(center.w-g.w)<.065 {
                    support=max(support,max(a.x,max(a.y,a.z)));
                    count+=1u;
                }
            }
            if count>=3u && peak>support+tolerance {
                delta=min(delta,vec3f(0.))+max(delta,vec3f(0.))*((support+tolerance)/peak);
            }
        }
    }
    return vec4f(delta,0.);
}
