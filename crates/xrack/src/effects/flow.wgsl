// Cell-centred backtracing, closed positive faces and weighted Jacobi.
// All stages dispatch over flattened grids, including single-slice liquids.
struct Jet { center_radius: vec4f, push_soot: vec4f, heat_fuel: vec4f }
struct Exchange { rates: vec4f, drag: vec4f }
struct Controls {
    dims: vec4u, counts: vec4u,
    origin_dt: vec4f, step_limit: vec4f,
    wind_drag: vec4f, lift_loss: vec4f, burn: vec4f, cooling: vec4f,
    jets: array<Jet,64>, coupling: array<Exchange,128>
}
struct Voxel { v: vec4f, hot: vec4f }
struct Mask { divergence: f32, solid: u32 }
struct Deposit { slots: array<atomic<i32>,6> }
struct Particle { data: array<vec4f,15>, tag: vec4u, status: vec4u }
@group(0) @binding(0) var<uniform> c: Controls;
@group(0) @binding(1) var<storage,read_write> grid: array<Voxel>;
@group(0) @binding(2) var<storage,read_write> next: array<Voxel>;
@group(0) @binding(3) var<storage,read> pressure: array<f32>;
@group(0) @binding(4) var<storage,read_write> solution: array<f32>;
@group(0) @binding(5) var<storage,read_write> mask: array<Mask>;
@group(0) @binding(6) var<storage,read_write> injected: array<Deposit>;
@group(0) @binding(7) var<storage,read_write> particles: array<Particle>;
@group(0) @binding(8) var<storage,read_write> vortex: array<vec4f>;

fn cell(i:u32)->vec3u {
    return vec3u(i%c.dims.x,(i/c.dims.x)%c.dims.y,i/(c.dims.x*c.dims.y));
}
fn index(p:vec3u)->u32 {
    return p.x+c.dims.x*(p.y+c.dims.y*p.z);
}
fn neighbor(p:vec3u,axis:u32,forward:bool)->u32 {
    if select(p[axis]==0u,p[axis]+1u>=c.dims[axis],forward){return c.dims.w;}
    var q=p;
    q[axis]=select(p[axis]-1u,p[axis]+1u,forward);
    let i=index(q);
    return select(i,c.dims.w,mask[i].solid!=0u);
}
fn beside(p:vec3u,axis:u32,forward:bool)->u32{
    let i=neighbor(p,axis,forward);
    return select(i,index(p),i==c.dims.w);
}
fn derivative(p:vec3u,axis:u32)->vec3f{
    let hi=grid[beside(p,axis,true)].v.xyz;
    let lo=grid[beside(p,axis,false)].v.xyz;
    return (hi-lo)*(0.5/c.step_limit[axis]);
}
@compute @workgroup_size(64)
fn rotation(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=c.dims.w{return;}
    let p=cell(i);
    let x=derivative(p,0u);
    let y=derivative(p,1u);
    let z=derivative(p,2u);
    let omega=vec3f(y.z-z.y,z.x-x.z,x.y-y.x);
    vortex[i]=vec4f(omega,length(omega));
}
fn confine(p:vec3u)->vec3f{
    var grad=vec3f(0.);
    for(var axis=0u;axis<3u;axis++){
        let hi=vortex[beside(p,axis,true)].w;
        let lo=vortex[beside(p,axis,false)].w;
        grad[axis]=(hi-lo)*0.5/c.step_limit[axis];
    }
    return cross(grad*inverseSqrt(dot(grad,grad)+1e-4),vortex[index(p)].xyz);
}
fn spin(p:vec3f,t:f32)->vec3f{
    return vec3f(cos(p.y+t)-sin(p.z-t*0.7),cos(p.z+t*0.7)-sin(p.x-t*0.3),cos(p.x+t*0.3)-sin(p.y-t));
}
fn read_flow(x:vec3f)->Voxel {
    let p=clamp(x,vec3f(0.),vec3f(c.dims.xyz-vec3u(1)));
    let lo=vec3u(p);
    let f=p-vec3f(lo);
    var value=Voxel();
    for(var k=0u;k<8u;k++){
        let step=vec3u(k&1u,(k>>1)&1u,(k>>2)&1u);
        let t=select(1.-f,f,step!=vec3u(0));
        let w=t.x*t.y*t.z;
        let v=grid[index(min(lo+step,c.dims.xyz-vec3u(1)))];
        value.v+=v.v*w;
        value.hot+=v.hot*w;
    }
    return value;
}
@compute @workgroup_size(64)
fn couple(@builtin(global_invocation_id) gid:vec3u){
    let id=gid.x;
    if id>=c.counts.x||particles[id].status.x==0u{return;}
    let at=(particles[id].data[0].xyz-c.origin_dt.xyz)/c.step_limit.xyz;
    let nearest=floor(at+0.5);
    if any(nearest<vec3f(0.))||any(nearest>=vec3f(c.dims.xyz)){return;}
    let i=index(vec3u(nearest));
    if mask[i].solid!=0u{return;}
    let exchange=c.coupling[particles[id].tag.x];
    let velocity=particles[id].data[1];
    let force=velocity.xyz*exchange.rates.w;
    let rates=array<f32,6>(force.x,force.y,force.z,exchange.rates.x,exchange.rates.y,exchange.rates.z);
    for(var k=0u;k<6u;k++){
        let amount=i32(clamp(rates[k]*c.origin_dt.w*128.,-2047.,2047.));
        if amount!=0{atomicAdd(&injected[i].slots[k],amount);}
    }
    if exchange.drag.x>0.{
        let fluid=read_flow(at).v.xyz;
        let v=velocity.xyz+(fluid-velocity.xyz)*min(c.origin_dt.w*exchange.drag.x,1.);
        particles[id].data[1]=vec4f(v,velocity.w);
    }
}
@compute @workgroup_size(64)
fn advect(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=c.dims.w{return;}
    if mask[i].solid!=0u{next[i]=Voxel();return;}
    let q=cell(i);
    let p=c.origin_dt.xyz+vec3f(q)*c.step_limit.xyz;
    let dt=c.origin_dt.w;
    let back=(p-grid[i].v.xyz*dt-c.origin_dt.xyz)/c.step_limit.xyz;
    let old=read_flow(back);
    var d:array<f32,6>;
    for(var k=0u;k<6u;k++){d[k]=f32(atomicLoad(&injected[i].slots[k]))/128.;}
    var velocity=old.v.xyz+vec3f(d[0],d[1],d[2]);
    var soot=old.v.w+d[3];
    var heat=old.hot.x+d[4];
    var fuel=old.hot.y+d[5];
    for(var k=0u;k<c.counts.y;k++){
        let jet=c.jets[k];
        let delta=p-jet.center_radius.xyz;
        let r=jet.center_radius.w;
        let u=max(1.-dot(delta,delta)/(r*r),0.);
        let weight=u*u*dt;
        soot+=jet.push_soot.w*weight;
        heat+=jet.heat_fuel.x*weight;
        fuel+=jet.heat_fuel.y*weight;
        velocity+=jet.push_soot.xyz*weight;
    }
    if c.cooling.z>0.{
        let at=p*c.cooling.w;
        let time=bitcast<f32>(c.counts.z);
        let force=spin(at,time*3.8)+0.42*spin(at*2.07,time*5.7);
        velocity+=force*(c.cooling.z*dt*min(1.,heat*0.7+soot*0.4));
    }
    if c.cooling.y>0.{
        let h=min(c.step_limit.x,min(c.step_limit.y,c.step_limit.z));
        velocity+=confine(q)*(c.cooling.y*h*dt);
    }
    let consumed=min(fuel,dt*c.burn.y*max(heat-c.burn.x,0.));
    fuel=clamp(fuel-consumed,0.,4096.);
    heat=clamp((heat+consumed*c.burn.z)/(1.+dt*c.cooling.x),0.,4096.);
    soot=clamp((soot+consumed*c.burn.w)/(1.+dt*c.lift_loss.w),0.,4096.);
    velocity=(velocity+(c.wind_drag.xyz+c.lift_loss.xyz*heat)*dt)/(1.+dt*c.wind_drag.w);
    velocity=clamp(velocity,vec3f(-c.step_limit.w),vec3f(c.step_limit.w));
    for(var axis=0u;axis<3u;axis++){
        if neighbor(q,axis,true)==c.dims.w{velocity[axis]=0.;}
    }
    next[i]=Voxel(vec4f(velocity,soot),vec4f(heat,fuel,0.,0.));
}
@compute @workgroup_size(64)
fn divergence(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=c.dims.w||mask[i].solid!=0u{return;}
    let q=cell(i);
    var d=0.;
    for(var axis=0u;axis<3u;axis++){
        let k=neighbor(q,axis,false);
        var prev=0.;
        if k<c.dims.w{prev=next[k].v[axis];}
        d+=(next[i].v[axis]-prev)/c.step_limit[axis];
    }
    mask[i].divergence=d;
}
@compute @workgroup_size(64)
fn relax(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=c.dims.w||mask[i].solid!=0u{return;}
    let q=cell(i);
    var sum= -mask[i].divergence;
    var w=0.;
    for(var a=0u;a<3u;a++){
        let h=c.step_limit[a];
        let weight=1./(h*h);
        for(var n=0u;n<2u;n++){
            let k=neighbor(q,a,n==1u);
            if k<c.dims.w{
                sum+=pressure[k]*weight;
                w+=weight;
            }
        }
    }
    var solved=0.;
    if w>0.{solved=0.25*pressure[i]+0.75*(sum/w);}
    solution[i]=solved;
}
@compute @workgroup_size(64)
fn project(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=c.dims.w{return;}
    if mask[i].solid!=0u{grid[i]=Voxel();return;}
    let q=cell(i);
    var v=next[i];
    for(var axis=0u;axis<3u;axis++){
        let k=neighbor(q,axis,true);
        if k<c.dims.w{
            let gradient=(pressure[k]-pressure[i])/c.step_limit[axis];
            v.v[axis]=clamp(v.v[axis]-gradient,-c.step_limit.w,c.step_limit.w);
        }
    }
    grid[i]=v;
}
