// Sprites, deformed rigs and spline strips share a sorted triangle stream.
struct Camera {
    clip: array<vec4f,4>,
    surface:vec4f,
    tile_grid:vec4f,
    global:vec4f,
    bake:vec4f,
    // Light bins width and height, light records offset, index table start.
    info:vec4u,
    // offsets base, baked colour offset, bake width and height.
    offsets:vec4u,
    // Logical XY artwork embedded in an arbitrary world plane.
    origin:vec4f,
    u:vec4f,
    v:vec4f,
    z:vec4f,
}
struct Vertex {position_uv:vec4f, indices:vec4u, weights:vec4f, info:vec4u}
struct Item {
    x:vec4f, y:vec4f,
    color:vec4f,
    emission:vec4f,
    properties:vec4u,
    region:vec4f, relief:vec4f,
    water:vec4f, optical:vec4f,
}
struct Joint {x:vec4f,y:vec4f}
@group(0) @binding(0) var<uniform> cam:Camera;
@group(0) @binding(1) var<storage,read> points:array<Vertex>;
@group(0) @binding(2) var<storage,read> draws:array<Item>;
@group(0) @binding(3) var<storage,read> bones:array<Joint>;
@group(0) @binding(4) var<storage,read> field:array<u32>;
@group(0) @binding(5) var paint:texture_2d<f32>;
@group(0) @binding(6) var detail:texture_2d<f32>;
@group(0) @binding(7) var matte:texture_2d<f32>;
@group(0) @binding(11) var coating:texture_2d<f32>;
@group(0) @binding(12) var glow:texture_2d<f32>;
// DEPTH_DECLARATION
struct Pixel{
    @builtin(position) pos:vec4f,
    @location(0) uv:vec2f,
    @location(1) xy:vec2f,
    @location(2) @interpolate(flat) index:u32,
    @location(3) original:vec2f,
}
@vertex fn vertex_main(@builtin(vertex_index) i:u32)->Pixel{
    let point=points[i];let item=draws[point.info.x];
    var bind=point.position_uv.xy;
    if point.info.y!=0u{
        let x=vec3f(bind,1.);
        var v=vec2f(0.);
        for(var j=0u;j<4u;j++){
            let bone=bones[point.info.y-1u+point.indices[j]];
            v+=vec2f(dot(bone.x.xyz,x),dot(bone.y.xyz,x))*point.weights[j];
        }
        bind=v;
    }
    let p=vec3f(bind,1.);
    let at=vec2f(dot(item.x.xyz,p),dot(item.y.xyz,p));
    if cam.surface.w>0.{
        let xy=(at-cam.bake.xy)/cam.bake.zw*vec2f(2.,-2.)+vec2f(-1.,1.);
        return Pixel(vec4f(xy,0.5,1.),point.position_uv.zw,at,point.info.x,bitcast<vec2f>(point.info.zw));
    }
    let world=vec4f(cam.origin.xyz+cam.u.xyz*at.x+cam.v.xyz*at.y+cam.z.xyz*item.x.w,1.);
    let h=vec4f(dot(cam.clip[0],world),dot(cam.clip[1],world),dot(cam.clip[2],world),dot(cam.clip[3],world));
    return Pixel(h,point.position_uv.zw,at,point.info.x,bitcast<vec2f>(point.info.zw));
}
fn scalar(at:u32)->f32{return bitcast<f32>(field[at]);}
fn v2(at:u32)->vec2f{return vec2f(scalar(at),scalar(at+1u));}
fn v3(at:u32)->vec3f{return vec3f(v2(at),scalar(at+2u));}
fn safe(v:vec2f)->vec2f{return v*inverseSqrt(max(dot(v,v),1e-10));}
fn determinant2(a:vec2f,b:vec2f)->f32{return a.x*b.y-a.y*b.x;}
fn blocked(lamp:u32,p:vec2f,q:vec2f,mask:u32)->f32{
    var visibility=1.;
    let d=q-p;
    let start=field[lamp+16u];let end=start+6u*field[lamp+17u];
    for(var j=start;j<end;j+=6u){
        if (field[j+4u]&mask)==0u{continue;}
        let a=v2(j);
        let e=v2(j+2u)-a;
        let det=determinant2(d,e);
        if abs(det)<=1e-6{continue;}
        let t=determinant2(a-p,e)/det;
        let u=determinant2(a-p,d)/det;
        if t>.0001 && t<.9999 && u>=0. && u<1.{
            visibility*=1.-scalar(j+5u);if visibility<=0.{break;}
        }
    }
    return visibility;
}
fn contains_polygon(at:u32,count:u32,p:vec2f)->bool{
    var a=v2(at+2u*(count-1u));
    var inside=false;
    for(var i=0u;i<count;i++){
        let b=v2(at+2u*i);
        if (a.y>p.y)!=(b.y>p.y){
            if p.x<a.x+(p.y-a.y)*(b.x-a.x)/(b.y-a.y){inside=!inside;}
        }
        a=b;
    }
    return inside;
}
fn texcoord(uv:vec2f,dim:vec2u)->vec2i{return clamp(vec2i(uv*vec2f(dim)),vec2i(0),vec2i(dim)-1);}
fn bake_sample(p:vec2f)->vec4f{
    if cam.surface.w>0.||cam.offsets.y==0u{return vec4f(0.,0.,0.,1.);}
    let uv=(p-cam.bake.xy)/cam.bake.zw;
    if any(uv<vec2f(0.))||any(uv>=vec2f(1.)){return vec4f(0.,0.,0.,1.);}
    let n=cam.offsets.zw;
    let at=uv*vec2f(n)-.5;
    let lo=vec2i(floor(at));
    var sum=vec4f(0.);
    for(var k=0u;k<4u;k++){
        let side=vec2u(k&1u,k>>1u);
        let cell=clamp(lo+vec2i(side),vec2i(0),vec2i(n)-1);
        let w=select(1.-fract(at),fract(at),side!=vec2u(0u));
        let base=cam.offsets.y+4u*(u32(cell.x)+u32(cell.y)*n.x);
        var radiance=vec4f(v3(base),scalar(base+3u));
        if cam.global.w>0.{
            let offset=base+4u*n.x*n.y;
            let fixed_page=vec4f(v3(offset),scalar(offset+3u));
            if fixed_page.w>=0.{radiance=mix(fixed_page,radiance,cam.global.w);}
        }
        sum+=radiance*(w.x*w.y);
    }
    return sum;
}
fn shading(p:vec2f,n:vec3f,m:Item,albedo:vec3f)->vec3f{
    let baked=bake_sample(p);
    var result=(cam.global.xyz+baked.xyz)*albedo*baked.w;
    let tile=clamp(vec2i(floor((p-cam.tile_grid.xy)/cam.tile_grid.zw)),vec2i(0),vec2i(cam.info.xy)-1);
    let offset=cam.offsets.x+u32(tile.y)*cam.info.x+u32(tile.x);
    let count=field[offset+1u];
    let rough=clamp(m.y.w,.04,1.);
    let metal=m.emission.w;
    for(var j=field[offset];j<count;j++){
        let base=cam.info.z+20u*field[cam.info.w+j];
        let shape=field[base+8u];
        let mask=field[base+9u]&m.properties.x;
        if mask==0u{continue;}
        var tint=v3(base+4u);
        let r=scalar(base+2u);
        var to=v2(base);
        var ray=to-p;
        var l=vec3f(ray,scalar(base+3u));
        var weight=pow(max(0.,1.-dot(ray,ray)/(r*r)),2.);
        let axis=v2(base+12u);
        if shape==1u{
            weight*=smoothstep(scalar(base+15u),scalar(base+14u),-dot(safe(ray),safe(axis)));
        }else if shape==2u{
            if !contains_polygon(field[base+18u],field[base+19u],-ray){continue;}
        }else if shape==3u{
            let uv=.5-vec2f(dot(ray,axis),dot(ray,vec2f(-axis.y,axis.x)))*(.5/r);
            let w=field[base+19u]&65535u;
            let xy=vec2u(texcoord(uv,vec2u(w,field[base+19u]>>16u)));
            let cookie=unpack4x8unorm(field[field[base+18u]+xy.y*w+xy.x]);
            tint*=cookie.rgb*cookie.a;
        }else if shape==4u{
            l=v3(base+12u);ray=safe(l.xy)*r;to=p+ray;weight=1.;
        }
        if weight<=0.{continue;}
        if field[base+17u]>0u{
            let softness=scalar(base+11u);
            let side=safe(vec2f(-ray.y,ray.x))*softness;
            let taps=select(1,5,softness>0.);
            var visibility=0.;
            for(var i=0;i<taps;i++){
                visibility+=blocked(base,p,to+side*((f32(i)-2.)*.5),mask);
            }
            weight*=visibility/f32(taps);
        }
        let light=l*inverseSqrt(max(dot(l,l),1e-10));
        let nl=max(dot(n,light),0.);
        let half_dir=light+vec3f(0.,0.,1.);
        let nh=max(dot(n,half_dir*inverseSqrt(max(dot(half_dir,half_dir),1e-10))),0.);
        let a=pow(rough,4.);
        let spec=a/max(.004,3.14159265*pow(1.+nh*nh*(a-1.),2.));
        let f=mix(vec3f(.04),albedo,metal);
        let energy=albedo*(1.-metal)+f*(spec*.25);
        let signal=tint*weight*scalar(base+7u)*nl*energy;
        let mode=field[base+10u];
        if mode==1u{result=max(result,signal);}
        else if mode==2u{result=1.-(1.-min(result,vec3f(1.)))*(1.-min(signal,vec3f(1.)));}
        else{result+=signal;}
    }
    return result;
}

struct Receiver{
    @location(0) outgoing:vec4f,
    @location(1) albedo:vec4f,
    @location(2) channels:u32,
}
fn albedo_linear(c:vec3f)->vec3f{
    return select(c/12.92,pow((c+0.055)/1.055,vec3f(2.4)),c>vec3f(0.04045));
}
fn footprint(tex:texture_2d<f32>,uv:vec2f,du:vec2f,dv:vec2f,m:Item)->vec4f{
    let dims=textureDimensions(tex);
    let width=max(length(du*vec2f(dims)),length(dv*vec2f(dims)));
    let flags=m.properties.y;
    if (flags&128u)==0u || width<=1.16{return textureLoad(tex,texcoord(uv,dims),0);}
    let n=select(select(5u,3u,width<=4.5),2u,width<=2.3);
    var s=vec4f(0.);
    for(var y=0u;y<n;y++){for(var x=0u;x<n;x++){
        let p=(vec2f(f32(x),f32(y))+.5)/f32(n)-.5;
        var at=uv+p.x*du+p.y*dv;
        if (flags&8u)!=0u{at=fract(at);}
        if (flags&64u)!=0u{at=clamp(at,m.region.xy,m.region.zw);}
        let t=textureLoad(tex,texcoord(at,dims),0);
        s+=vec4f(t.rgb*t.a,t.a);
    }}
    return vec4f(s.rgb/max(0.000001,s.a),s.a/f32(n*n));
}
fn material_at(v:Pixel)->Receiver{
    // Differentiate before alpha or stencil rejection. Recover the affine
    // transform of this triangle, including weighted bones and shape keys.
    let du=dpdx(v.original);
    let dv=dpdy(v.original);
    let dx=dpdx(v.xy);
    let dy=dpdy(v.xy);
    let sx=dpdx(v.uv);let sy=dpdy(v.uv);
    var m=draws[v.index];
    let flags=m.properties.y;
    var uv=select(v.uv,fract(v.uv),(flags&8u)!=0u);
    var ambient_visibility=1.;
    if (flags&16u)!=0u{
        let dim=textureDimensions(coating);
        let h=textureLoad(coating,texcoord(uv,dim),0).w;
        uv+=m.relief.xy*((h-0.5)/vec2f(dim));
        if (flags&8u)!=0u && (flags&64u)==0u{uv=fract(uv);}else{uv=clamp(uv,m.region.xy,m.region.zw);}
        let orm=textureLoad(coating,texcoord(uv,dim),0);
        ambient_visibility=orm.r;
        m.y.w=orm.g;
        m.emission.w=orm.b;
    }
    if (flags&32u)!=0u{
        let e=textureLoad(glow,texcoord(uv,textureDimensions(glow)),0);
        m.emission=vec4f(m.emission.rgb*albedo_linear(e.rgb)*e.a,m.emission.w);
    }
    var color=m.color;
    if (flags&1u)!=0u{
        let texel=footprint(paint,uv,sx,sy,m);
        color*=vec4f(albedo_linear(texel.rgb),texel.a);
    }
    if (flags&4u)!=0u{color.a*=footprint(matte,uv,sx,sy,m).a;}
    if m.relief.z>0.{
        let cell=vec2u(clamp((uv-m.region.xy)/max(m.region.zw-m.region.xy,vec2f(1e-6)),vec2f(0.),vec2f(1.))*63.99);
        var n=cell.x*1664525u+cell.y*1013904223u;
        n=(n^(n>>16u))*2246822519u;
        let d=f32((n^(n>>13u))&65535u)/65536.-m.relief.z;
        if d<0.{discard;}
        if m.relief.w>0.{
            m.emission=vec4f(m.emission.rgb+m.color.rgb*max(0.,1.-d/m.relief.w),m.emission.w);
        }
    }
    if color.a<=bitcast<f32>(m.properties.z){discard;}
    var normal=vec3f(0.,0.,1.);
    if (flags&2u)!=0u{
        let map=textureLoad(detail,texcoord(uv,textureDimensions(detail)),0).xyz*2.-1.;
        let denom=determinant2(du,dv);
        var a=vec2f(m.x.x,m.y.x);
        var b=vec2f(m.x.y,m.y.y);
        if abs(denom)>1e-15{
            a=(dx*dv.y-dy*du.y)/denom;
            b=(dy*du.x-dx*dv.x)/denom;
        }
        let det=determinant2(a,b);
        let adj=vec2f(b.y*map.x-a.y*map.y,a.x*map.y-b.x*map.x);
        let world=vec3f(adj*sign(det),map.z*sqrt(abs(det)));
        normal=world*inverseSqrt(max(dot(world,world),1e-10));
    }
    var value=color.rgb*ambient_visibility;
    if m.properties.x!=0u{value=shading(v.xy,normal,m,value);}
    let alpha=clamp(color.a,0.,1.);
    return Receiver(vec4f((value+m.emission.xyz)*alpha,alpha),vec4f(color.rgb*alpha*ambient_visibility,alpha),m.properties.x);
}
@fragment fn gather(v:Pixel)->Receiver{return material_at(v);}
@fragment fn fragment_main(v:Pixel)->@location(0)vec4f{
    // DEPTH_TEST
    return material_at(v).outgoing;
}
