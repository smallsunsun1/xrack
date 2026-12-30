struct Particle {
    data: array<vec4f,15>,
    tag:vec4u,
    status:vec4u,
}
struct MeshVertex {point:vec4f,normal:vec4f,uv:vec4f}
struct View {
    clip:array<vec4f,4>,
    // physical target dimensions, reverse Z and soft depth range
    extent:vec4f,
    // origin in world coordinates and world scale
    transform:vec4f,
    // draw kind, clock, history offset and stride
    mode:vec4u,
    // slot base, target attribute, beam steps, branches
    route:vec4u,
    // width or radius, taper or intensity, jitter, density
    response:vec4f,
    // sheet columns, rows, frame rate, has sheet
    atlas:vec4f,
    // directional light plus ambient
    sun:vec4f,
    ops:array<vec4f,36>,
}
@group(0) @binding(0) var<uniform> view:View;
@group(0) @binding(1) var<storage,read> particles:array<Particle>;
@group(0) @binding(2) var<storage,read> trails:array<vec4f>;
@group(0) @binding(3) var<storage,read> mesh:array<MeshVertex>;
@group(0) @binding(4) var sheet:texture_2d<f32>;
@group(0) @binding(5) var tex_sampler:sampler;
// DEPTH_DECLARATION

fn project(point:vec3f)->vec4f {
    let v=vec4f(view.transform.xyz+view.transform.w*point,1.);
    return vec4f(dot(view.clip[0],v),dot(view.clip[1],v),dot(view.clip[2],v),dot(view.clip[3],v));
}
fn safe2(v:vec2f)->vec2f{return v*inverseSqrt(max(dot(v,v),1e-12));}
fn diameter(w:f32,d:f32)->f32 {
    return d*abs(view.transform.w)*length(view.clip[1].xyz)*.5*view.extent.y/max(w,1e-5);
}
fn noise(x:f32)->f32{return fract(sin(x*78.233)*43758.5453)*2.-1.;}
fn beam(root:vec3f,tip:vec3f,serial:u32,j:u32,branch:u32)->vec3f{
    let a=f32(j)/f32(view.route.z);
    let seed=f32(serial%65536u)+f32(branch)*213.5+f32(view.mode.y/4u)*.216;
    let side=vec2f(root.y-tip.y,tip.x-root.x);
    var start=root;
    var end=tip;
    if branch>0u{
        let along=.18+.53*fract(f32(branch)*.618);
        start=mix(root,tip,along);
        end=mix(root,tip,min(1.,along+.25))+vec3f(side*(.13+.22*abs(noise(seed)))*select(1.,-1.,branch%2u==0u),0.);
    }
    let bend=sin(a*3.14159265)*noise(seed+f32(j)*16.7)*view.response.z;
    return mix(start,end,a)+vec3f(safe2(side)*bend,0.);
}
struct Vertex {
    @builtin(position) pos:vec4f,
    @location(0) uv:vec2f,
    @location(1) tint:vec4f,
    @location(2) local:vec2f,
    @location(3) clock:vec4f,
}
@vertex fn vertex_main(@builtin(vertex_index) id:u32,@builtin(instance_index) instance:u32)->Vertex{
    let p=particles[instance];
    var v:Vertex;
    v.pos=vec4f(2.,2.,0.,1.);
    if p.status.x==0u{return v;}
    let kind=view.mode.x;
    let size=max(p.data[3].x,0.);
    let rot=p.data[3].y;
    let c=cos(rot);let s=sin(rot);
    let spin=mat2x2f(c,s,-s,c);
    let color=p.data[2];
    let age=p.data[0].w;
    let life=clamp(age/max(p.data[1].w,1e-6),0.,1.);
    v.clock=vec4f(age,life,p.data[3].zw);
    let origin=p.data[0].xyz;
    let center=project(origin);
    v.tint=vec4f(color.rgb,color.a);
    if kind==1u{
        let m=mesh[id];
        v.pos=project(origin+vec3f(spin*m.point.xy,m.point.z)*size);
        let n=vec3f(spin*m.normal.xy,m.normal.z);
        let diffuse=view.sun.w+(1.-view.sun.w)*max(0.,dot(n,view.sun.xyz));
        v.tint=vec4f(v.tint.rgb*diffuse,v.tint.a);
        v.uv=m.uv.xy;
        return v;
    }
    let corner=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(-1.,1.),vec2f(1.,-1.),vec2f(1.,1.),vec2f(-1.,1.))[id%6u];
    if kind==2u || kind==3u{
        let strip=id/6u;
        var head:vec4f;
        var tail:vec4f;
        var width=size;
        var alpha=1.;
        if kind==2u{
            if strip+1u>=p.status.w{return v;}
            let n=view.mode.w;
            let base=view.mode.z+(instance-view.route.x)*n;
            let latest=(view.mode.y+n-1u)%n;
            let first=trails[base+(latest+n-strip)%n];
            let second=trails[base+(latest+n-strip-1u)%n];
            head=project(first.xyz);tail=project(second.xyz);
            let choose=(corner.x+1.)*.5;
            let ratio=(f32(strip)+choose)/f32(p.status.w-1u);
            width=mix(first.w,second.w,choose)*view.response.x*(1.-view.response.y*ratio);
            alpha=1.-ratio;
        }else{
            let index=strip%view.route.z;
            let branch=strip/view.route.z;
            let dest=p.data[view.route.y].xyz;
            head=project(beam(origin,dest,p.tag.y,index,branch));
            tail=project(beam(origin,dest,p.tag.y,index+1u,branch));
            if branch>0u{width*=.48;alpha=.65;}
        }
        if min(head.w,tail.w)<=0.{return v;}
        let delta=(head.xy/head.w-tail.xy/tail.w)*view.extent.xy;
        let normal=safe2(vec2f(-delta.y,delta.x));
        let point=select(head,tail,corner.x>0.);
        let offset=normal*diameter(point.w,width)*corner.y*point.w/view.extent.xy;
        v.pos=point+vec4f(offset,0.,0.);
        v.tint.a*=alpha;
        v.local=corner;v.uv=.5*(corner+1.);
        return v;
    }
    if center.w<=0.{return v;}
    let d=select(size,view.response.x*2.,kind==4u);
    let offset=spin*corner*diameter(center.w,d)*center.w/view.extent.xy;
    v.pos=center+vec4f(offset,0.,0.);
    v.local=corner;
    v.uv=corner*vec2f(.5,-.5)+.5;
    if view.atlas.w>0.{
        let columns=u32(view.atlas.x);let rows=u32(view.atlas.y);
        let index=u32(age*view.atlas.z)%(columns*rows);
        v.uv=(vec2f(f32(index%columns),f32(index/columns))+v.uv)/vec2f(view.atlas.xy);
    }
    if kind==4u{v.tint=vec4f(color.rgb*view.response.y,color.a);}
    if kind==5u{v.tint.a*=1.-life;}
    return v;
}
@fragment fn fragment_main(v:Vertex)->@location(0)vec4f{
    var coverage=1.;
    // DEPTH_TEST
    var color=v.tint;
    let cells=max(view.atlas.xy,vec2f(1.));
    let cell=clamp(floor(v.uv*cells),vec2f(0.),cells-1.);
    var uv=v.uv*cells-cell;
    var offset=vec3f(0.);
    for(var j=0u;j<36u;j+=3u){
        let op=view.ops[j];
        if op.x==0.{break;}
        let a=view.ops[j+1u];
        let b=view.ops[j+2u];
        switch u32(op.x){
            case 1u:{color*=a;}
            case 2u:{uv=fract(uv+op.yz*v.clock.x);}
            case 3u:{
                let t=v.clock.x*op.w+v.clock.w;
                uv=clamp(uv+vec2f(sin(uv.y*op.z+t),cos(uv.x*op.z-t))*op.y,vec2f(0.),vec2f(1.));
            }
            case 4u:{
                let phase=v.clock.w;
                let d=.5+.25*sin(uv.y*op.w*1.37+phase)+.25*sin(uv.x*op.w+phase);
                let cut=d-op.y-op.z*v.clock.y-v.clock.z;
                offset+=a.xyz*(1.-smoothstep(0.,a.w*2.,abs(cut)));
                coverage*=smoothstep(-a.w,a.w,cut);
            }
            case 5u:{offset+=a.rgb*a.a*smoothstep(1.-op.y,1.,length(v.local));}
            case 6u:{color*=mix(a,b,v.clock.y);}
            case 7u:{
                if op.y>0.{coverage*=smoothstep(0.,op.y,v.clock.y);}
                if op.z>0.{coverage*=smoothstep(0.,op.z,1.-v.clock.y);}
            }
            default:{}
        }
    }
    let half_texel=vec2f(.5)/vec2f(textureDimensions(sheet));
    let coord=clamp((cell+uv)/cells,cell/cells+half_texel,(cell+1.)/cells-half_texel);
    let texel=textureSampleLevel(sheet,tex_sampler,coord,0.);
    if view.atlas.w>0.{color*=texel;}
    let kind=view.mode.x;
    let radius2=dot(v.local,v.local);
    if kind==0u&&view.atlas.w==0.{coverage*=1.-smoothstep(.68,1.,radius2);}
    if kind==2u||kind==3u{coverage*=1.-smoothstep(.42,1.,abs(v.local.y));}
    if kind==4u{coverage*=pow(max(0.,1.-radius2),3.);}
    if kind==5u{
        let chord=2.*sqrt(max(0.,1.-radius2));
        let t=f32(view.mode.y)*.034;
        let density=view.response.w*(.62+.16*sin(v.local.x*13.+t)*cos(v.local.y*9.-t)+.14*sin(dot(v.local,vec2f(6.,18.))-t*.7));
        coverage*=1.-exp(-chord*density);
    }
    let alpha=clamp(color.a*coverage,0.,1.);
    return vec4f((color.rgb+offset)*alpha,alpha);
}
