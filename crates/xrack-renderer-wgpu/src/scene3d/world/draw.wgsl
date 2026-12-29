struct Surface { albedo:vec4f, emission:vec4f, atlas:vec4f }
@group(0) @binding(15) var<storage,read> surfaces:array<Surface>;
@group(0) @binding(16) var<storage,read> material_ids:array<u32>;
struct Pixel{
    @builtin(position) clip:vec4f,
    @location(0) world:vec3f,
    @location(1) normal:vec3f,
    @location(2) uv:vec2f,
    @location(3) @interpolate(flat) owner:u32,
    @location(4) @interpolate(flat) tint:vec3f,
    @location(5) @interpolate(flat) emission:vec3f,
    @location(6) @interpolate(flat) atlas:vec4f,
    @location(7) @interpolate(flat) pbr:vec2f,
    @location(8) @interpolate(flat) surface:u32,
}
@group(0) @binding(4) var<storage,read> visible:array<u32>;
@group(0) @binding(5) var<storage,read> table:array<u32>;
@group(0) @binding(6) var<storage,read_write> demand:array<atomic<u32>>;
@group(0) @binding(7) var atlas:texture_2d_array<f32>;
@group(0) @binding(8) var<storage,read> volume:array<vec4f>;
struct LightGrid{
    lamps:array<Light,128>,
    origin:vec4f,
    scale:vec4f,
    cells:array<vec4u>,
}
@group(0) @binding(9) var<storage,read> lighting:LightGrid;
@group(0) @binding(10) var<storage,read> boxes:array<Block>;
@vertex fn vertex(@builtin(vertex_index) vi:u32,@builtin(instance_index) ii:u32)->Pixel {
    let v=mesh[vi];
    var offset=0u;
    if MULTI_RANGE {offset=u32(v.uv.z)*frame.scene.x;}
    let id=visible[offset+ii];
    return transform_vertex(id,v,vi);
}
fn transform_vertex(id:u32,v:Vertex,vi:u32)->Pixel{
    let actor=actors[id];
    let skin=skin_matrix(id,v);
    let p=world_point(actor,v,skin);
    let a=skin[0].xyz;
    let b=skin[1].xyz;
    let c=skin[2].xyz;
    let cof=mat3x3f(cross(b,c),cross(c,a),cross(a,b));
    var local_normal=(cof*v.normal.xyz)*select(-1.,1.,dot(a,cof[0])>=0.);
    if frame.actor_offset.w>0. {
        let y=(skin*v.p).y;
        if y>0. && y<frame.wind.z {
            local_normal.y-=dot(local_normal.xz,gust(actor))*(2.*y/(frame.wind.z*frame.wind.z));
        }
    }
    let n=rotate_by(actor.orientation,local_normal);
    var tint=actor.tint.rgb;
    var emission=actor.material.rgb;
    var pbr=vec2f(-1.,1.);
    var surface=0u;
    var atlas_rect=vec4f(0.,0.,1.,1.);
    if (frame.work.w&129u)!=0u {
        if (frame.work.w&128u)!=0u {surface=1u;}
        else {surface=material_ids[vi/3u];}
        let material=surfaces[surface];
        pbr=vec2f(material.albedo.w,material.emission.w);
        tint*=material.albedo.rgb;
        emission+=material.emission.rgb;
        atlas_rect=material.atlas;
    }
    return Pixel(project(p),p,n,v.uv.xy,id+1u,tint,emission,atlas_rect,pbr,surface);
}
fn trilinear(p:vec3f,level:u32)->vec3f{
    let hi=frame.dims.xyz-1u;
    if any(p<vec3f(0.))||any(p>vec3f(hi)){return vec3f(0.);}
    let f=fract(p);
    let a=vec3f(1.)-f;
    let cell=vec3u(p);
    let base=level*frame.cache.z+index3(cell);
    // Clamp a neighbor at the upper boundary by zeroing that axis'
    // stride. Preserve the eight weights and the accumulation order.
    let stride=select(vec3u(0u),vec3u(1u,frame.dims.x,frame.dims.x*frame.dims.y),cell<hi);
    let b=base+stride.z;
    var sum=volume[base].rgb*a.x*a.y*a.z;
    sum+=volume[base+stride.x].rgb*f.x*a.y*a.z;
    sum+=volume[base+stride.y].rgb*a.x*f.y*a.z;
    sum+=volume[base+stride.x+stride.y].rgb*f.x*f.y*a.z;
    sum+=volume[b].rgb*a.x*a.y*f.z;
    sum+=volume[b+stride.x].rgb*f.x*a.y*f.z;
    sum+=volume[b+stride.y].rgb*a.x*f.y*f.z;
    sum+=volume[b+stride.x+stride.y].rgb*f.x*f.y*f.z;
    return sum;
}
fn indirect(world:vec3f)->vec3f{
    let hi=vec3f(frame.dims.xyz-1u);
    // Interior samples need neither a level search nor an edge blend.
    let primary=grid_point(world,0u);
    if all(primary>=vec3f(1.)) && all(primary<=hi-1.) {return trilinear(primary,0u);}
    for(var level=0u;level<frame.cache.x;level++){
        let p=grid_point(world,level);
        if any(p<vec3f(0.))||any(p>hi){continue;}
        let value=trilinear(p,level);
        if level+1u==frame.cache.x{return value;}
        let edge=min(p,hi-p);
        let weight=smoothstep(0.,1.,min(edge.x,min(edge.y,edge.z)));
        if weight>=1.{return value;}
        return mix(trilinear(grid_point(world,level+1u),level+1u),value,weight);
    }
    return vec3f(0.);
}
fn unit(v:vec3f)->vec3f{return v*inverseSqrt(max(dot(v,v),1.e-10));}
fn fresnel(f0:vec3f,cosine:f32)->vec3f{
    return f0+(1.-f0)*pow(clamp(1.-cosine,0.,1.),5.);
}
// GGX normal distribution, height-correlated Smith visibility and Schlick Fresnel.
fn reflectance(base:vec3f,mr:vec2f,n:vec3f,v:vec3f,l:vec3f,nl:f32)->vec3f{
    let h=unit(v+l);
    let nv=clamp(dot(n,v),0.0001,1.);
    let nh=clamp(dot(n,h),0.,1.);
    let a=max(mr.y*mr.y,0.0025);
    let a2=a*a;
    let d=nh*nh*(a2-1.)+1.;
    let distribution=a2/(3.14159265*d*d);
    let visibility=0.5/max(nl*sqrt(nv*nv*(1.-a2)+a2)+nv*sqrt(nl*nl*(1.-a2)+a2),1.e-6);
    let f=fresnel(mix(vec3f(0.04),base,mr.x),dot(v,h));
    return base*(1.-mr.x)*(1.-f)/3.14159265+distribution*visibility*f;
}
fn shade_surface(input:Pixel)->vec4f{
    let base=diffuse(input.uv,vec2u(input.clip.xy),input.atlas)*input.tint;
    return shade(input,base,normalize(input.normal),input.pbr,1.,vec3f(0.),vec2f(0.));
}
fn view_vector(p:vec3f)->vec3f{
    return unit(select((frame.viewer.xyz-p)*frame.viewer.w,-frame.viewer.xyz,frame.viewer.w==0.));
}
fn visible_light(p:vec3f,ray:vec3f,owner:u32,cached:bool)->f32{
    if !cached && voxel_shadow(p,ray,owner) {return 0.;}
    for(var b=0u;b<frame.counts.w;b++){
        if occludes(boxes[b],p,ray){return 0.;}
    }
    return 1.;
}
// Return a definite visibility value only if the complete light disk
// agrees for this receiver. Everything else uses the ordinary ray walk.
fn bounded_visibility(p:vec3f,ray:vec3f,owner:u32,i:u32)->f32{
    // The compute pass covers the nested grids together, including beams
    // crossing the fine boundary. An invalid record still requests the DDA.
    let cell_size=frame.grids[0].w;
    var direction= -ray;
    let d=abs(direction);
    let major=max(d.x,max(d.y,d.z));
    let distance=major/cell_size;
    if !(distance>=0.004 && distance<=24.) {return -1.;}
    var face=4u;
    if d.x==major{
        face=0u;
        direction=direction.yzx;
    }else if d.y==major {
        face=2u;
        direction=direction.zxy;
    }
    face+=select(0u,1u,direction.z>0.);
    let tile=vec2u(clamp((direction.xy/major+1.)*(f32(SHADOW_BINS)*0.5),vec2f(0.),vec2f(f32(max(1u,SHADOW_BINS))-1.)));
    let beam=lighting.cells[8192u+((i*6u+face)*SHADOW_BINS+tile.y)*SHADOW_BINS+tile.x];
    if beam.w==0u {return -1.;}
    let lower=bitcast<f32>(select(beam.y,beam.z,owner==beam.x));
    if distance<lower-0.003 {return 1.;}
    if owner!=beam.x && distance>bitcast<f32>(beam.w){return 0.;}
    return -1.;
}

fn light_visibility(p:vec3f,ray:vec3f,owner:u32,cached:bool,cell:u32,i:u32)->f32{
    if SHADOW_BINS>0u && (frame.work.w&8u)!=0u && frame.counts.w==0u {
        let result=bounded_visibility(p,ray,owner,i);
        if result>=0. {return result;}
    }
    // Outside the high-detail cache use one center ray. The uncached
    // reference always integrates all four samples at every distance.
    if frame.response.z==0. || (!cached && (frame.work.w&32u)!=0u) {
        return visible_light(p,ray,owner,cached);
    }
    if cached && frame.counts.w==0u {
        let start=8192u+cell;
        let stride=frame.cache.z;
        let lane=i/32u;
        let masks=vec4u(lighting.cells[start][lane],lighting.cells[start+stride][lane],
            lighting.cells[start+stride*2u][lane],lighting.cells[start+stride*3u][lane]);
        return dot(vec4f((masks>>vec4u(i%32u))&vec4u(1u)),vec4f(0.25));
    }
    if !cached && frame.counts.w==0u && frame.scene.z!=0u && (frame.work.w&8u)!=0u {
        let visibility=fast_disk(p,ray,owner);
        if visibility>=0.{return visibility;}
    }
    var sum=0.;
    for(var tap=0u;tap<4u;tap++){
        if cached {
            let bits=lighting.cells[8192u+cell+tap*frame.cache.z][i/32u];
            if (bits & (1u<<(i%32u)))==0u {continue;}
        }
        sum+=visible_light(p,disk_ray(ray,tap),owner,cached);
    }
    return sum*0.25;
}
fn shade(input:Pixel,base:vec3f,n:vec3f,mr:vec2f,ao:f32,reflection:vec3f,coat:vec2f)->vec4f{
    let x=input.world+n*0.001;
    var indirect_light=vec3f(0.);
    if frame.params.w!=0. {
        indirect_light=indirect(x+n*frame.volume.w*0.35)*frame.params.w;
    }
    var illumination=(frame.sky.rgb+indirect_light)*ao;
    let v=view_vector(input.world);
    var coat_light=vec3f(0.);
    var color=vec3f(0.);
    if mr.x>=0. {
        // The probe cache stores diffuse irradiance, not a specular environment.
        color=base*(1.-mr.x)*illumination;
    }
    // Iterate in source order so culling does not change accumulation.
    var bits=vec4u(0u);
    if (frame.work.w&8u)!=0u {
        let dims=light_dims(lighting.scale.w);
        let coord=(x-lighting.origin.xyz)*lighting.scale.xyz;
        if all(coord>=vec3f(-0.001)) && all(coord<=vec3f(dims)+0.001) && !blocked_receiver(x,input.owner) {
            bits=lighting.cells[light_index(vec3u(clamp(coord,vec3f(0.),vec3f(dims-1u))),dims)];
        }
    }else{
        bits=vec4u(0xffffffffu);
    }
    let sample_grid=grid_point(x,0u);
    let cached=(frame.work.w&32u)!=0u && inside_volume(sample_grid);
    var probe=0u;
    if cached {
        probe=index3(cell_of(sample_grid));
        let start=8192u+probe;
        var visible_taps=lighting.cells[start];
        if frame.response.z>0. {
            let stride=frame.cache.z;
            visible_taps |= lighting.cells[start+stride] | lighting.cells[start+2u*stride] | lighting.cells[start+3u*stride];
        }
        bits&=visible_taps;
    }
    var group=0u;
    while any(bits!=vec4u(0u)) && group*32u<frame.counts.z {
        var mask=bits.x;
        bits=vec4u(bits.yzw,0u);
        while mask!=0u {
            let i=group*32u+firstTrailingBit(mask);
            if i>=frame.counts.z {break;}
            mask=mask&(mask-1u);
            let light=lighting.lamps[i];
            let ray=light.center.xyz-x;
            let alignment=dot(n,ray);
            if (alignment<=0. && frame.response.x==0.)||dot(ray,ray)>=light.center.w*light.center.w{continue;}
            let visibility=light_visibility(x,ray,input.owner,cached,probe,i);
            if visibility>0.{
                let cosine=alignment*inverseSqrt(max(dot(ray,ray),1e-8));
                let incident=visibility*attenuate(light,x);
                if cosine<=0. {
                    let transmitted=incident*(-cosine)*frame.response.x/3.14159265;
                    if mr.x>=0. {color+=transmitted*base*(1.-mr.x);}
                    else {illumination+=transmitted;}
                    continue;
                }
                let energy=cosine*incident;
                if frame.response.y>0. && mr.x>=0. {
                    let grazing=pow(1.-clamp(dot(v,unit(v+unit(ray))),0.,1.),5.);
                    color+=energy*frame.response.y*grazing*(1.-mr.x)*mr.y*sqrt(base);
                }
                if mr.x>=0. {color+=energy*reflectance(base,mr,n,v,unit(ray),cosine);}
                else {illumination+=energy;}
                if coat.x>0. {
                    coat_light+=energy*reflectance(vec3f(0.),vec2f(0.,coat.y),n,v,unit(ray),cosine);
                }
            }
        }
        group++;
    }
    var output=select(base*illumination,color,mr.x>=0.)+input.emission+reflection;
    if coat.x>0. {
        let transmitted=1.-coat.x*fresnel(vec3f(0.04),dot(v,n)).x;
        output=output*transmitted+coat.x*coat_light;
    }
    return vec4f(output,1.);
}

@fragment fn fragment(input:Pixel)->@location(0) vec4f{
    return shade_surface(input);
}
struct WeightedColor {
    @location(0) accumulation:vec4f,
    @location(1) opacity:f32,
}
@fragment fn weighted_fragment(input:Pixel)->WeightedColor{
    return weight_color(shade_surface(input),input.world);
}
fn weight_color(color:vec4f,world:vec3f)->WeightedColor{
    let opacity=frame.sky.w;
    let depth=clamp(dot(frame.oit_depth,vec4f(world,1.)),0.,128.);
    let importance=(0.25+0.75*opacity)/(1.+depth*depth);
    let weight=max(importance,0.0078125)*0.03125;
    return WeightedColor(color*(opacity*weight),opacity);
}

@group(0) @binding(12) var<storage,read> packed_clusters:array<vec4u>;
@group(0) @binding(13) var<storage,read> packed_order:array<u32>;
@vertex fn cluster_vertex(@builtin(vertex_index) vi:u32,@builtin(instance_index) ii:u32)->Pixel{
    let start=packed_order[frame.scene.x*frame.work.x+vi/192u];
    let desc=packed_clusters[packed_order[start+ii]];
    let original=desc.y+min(vi%192u,desc.z-1u);
    return transform_vertex(desc.x,mesh[original],original);
}

// The compute rasterizer packs covered single-sample triangles in
// original order beside the ordinary indexed triangles. A conservative
// subpixel primitive delivers one pre-interpolated sample to the same
// material, lighting, and depth stages as the hardware triangles.
@vertex fn ordered_vertex(@builtin(vertex_index) index:u32)->Pixel{
    let vi=index&0x7fffffffu;
    let desc=packed_clusters[vi/96u];
    let start=desc.y+vi%96u;
    if index==vi{return transform_vertex(desc.x,mesh[start],start);}
    let lane=vi%3u;
    let base=start-lane;
    let i=(vi/3u)*4u;
    let packed=packed_order[i];
    let uv=vec2f(bitcast<f32>(packed_order[i+1u]),bitcast<f32>(packed_order[i+2u]));
    let a=transform_vertex(desc.x,mesh[base],base);
    let b=transform_vertex(desc.x,mesh[base+1u],base+1u);
    let c=transform_vertex(desc.x,mesh[base+2u],base+2u);
    var pixel=a;
    pixel.world=a.world+(b.world-a.world)*uv.x+(c.world-a.world)*uv.y;
    pixel.normal=a.normal+(b.normal-a.normal)*uv.x+(c.normal-a.normal)*uv.y;
    pixel.uv=a.uv+(b.uv-a.uv)*uv.x+(c.uv-a.uv)*uv.y;
    let corner=array<vec2f,3>(vec2f(-0.4375,-0.4375),vec2f(0.4375,-0.4375),vec2f(0.,0.4375));
    let screen=vec2f(f32(packed&65535u),f32(packed>>16u))+0.5+corner[lane];
    let ndc=screen/vec2f(frame.screen.xy)*vec2f(2.,-2.)+vec2f(-1.,1.);
    pixel.clip=vec4f(ndc,bitcast<f32>(packed_order[i+3u]),1.);
    return pixel;
}

// Auxiliary material data is only bound for layered fragment entry points.
struct Layers { normal:vec4f, orm:vec4f, sky:vec4f, params:vec4f }
@group(0) @binding(17) var<storage,read> layers:array<Layers>;
@group(0) @binding(18) var data_atlas:texture_2d_array<f32>;
fn layer_sample(uv:vec2f,dx:vec2f,dy:vec2f,screen:vec2u,rect:vec4f)->vec3f{
    let size=rect.zw-rect.xy;
    return atlas_sample(rect.xy+uv*size,screen,rect,max(length(dx*size),length(dy*size)),data_atlas);
}
fn layered(input:Pixel)->vec4f{
    let m=layers[input.surface];
    let screen=vec2u(input.clip.xy);
    let base=diffuse(input.uv,screen,input.atlas)*input.tint;
    let dx=dpdx(input.uv);
    let dy=dpdy(input.uv);
    let px=dpdx(input.world);
    let py=dpdy(input.world);
    var n=unit(input.normal);
    let det=dx.x*dy.y-dx.y*dy.x;
    if m.normal.z>0. && abs(det)>1.e-12 {
        // Construct a tangent frame on the deformed surface, preserving mirrored UVs.
        let tangent=(px*dy.y-py*dx.y)*sign(det);
        let bitangent=(py*dx.x-px*dy.x)*sign(det);
        let t=unit(tangent-n*dot(tangent,n));
        let handed=dot(cross(n,t),bitangent);
        if abs(handed)>1.e-12 && dot(t,t)>0.99 {
            let b=cross(n,t)*sign(handed);
            let normal=layer_sample(input.uv,dx,dy,screen,m.normal)*2.-1.;
            let mapped=(normal.x*t+normal.y*b)*m.params.x+normal.z*n;
            if dot(mapped,mapped)>1.e-8 {n=normalize(mapped);}
        }
    }
    var mr=input.pbr;
    var ao=1.;
    if m.orm.z>0. {
        let values=layer_sample(input.uv,dx,dy,screen,m.orm);
        ao=values.r;
        mr*=values.bg;
    }
    var env=vec3f(0.);
    if m.sky.z>0. {
        let v=view_vector(input.world);
        let axis=reflect(-v,n);
        let longitude=atan2(axis.x,select(axis.z,1.,all(axis.xz==vec2f(0.))));
        let latlong=vec2f(longitude*0.159154943+0.5,0.5-asin(clamp(axis.y,-1.,1.))*0.318309886);
        let uv=m.sky.xy+latlong*(m.sky.zw-m.sky.xy);
        let footprint=exp2(mr.y*log2(f32(frame.atlas.y)))/f32(frame.atlas.y*frame.atlas.x);
        let f0=mix(vec3f(0.04),base,mr.x);
        env=atlas_sample(uv,screen,m.sky,footprint,atlas)*fresnel(f0,dot(v,n))*m.params.y;
    }
    return shade(input,base,n,mr,ao,env,m.params.zw);
}
@fragment fn layered_fragment(input:Pixel)->@location(0) vec4f {return layered(input);}
@fragment fn layered_weighted_fragment(input:Pixel)->WeightedColor{
    return weight_color(layered(input),input.world);
}
