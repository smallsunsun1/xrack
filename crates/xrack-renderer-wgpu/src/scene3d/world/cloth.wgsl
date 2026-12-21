// One workgroup per sheet. The Jacobi iterations read only the previous
// solution. Inactive lanes still visit every barrier, including odd grids.
struct Contact { a:vec4f,b:vec4f }
struct Settings {
    dims:vec4u,
    left:vec4f,right:vec4f,acceleration:vec4f,floor_y:vec4f,
    contacts:array<Contact,4>,
}
struct ParticleState { p:vec4f,velocity:vec4f }
struct StreamVertex { p:vec4f,normal:vec4f,attributes:array<vec4u,5> }
@group(0) @binding(1) var<uniform> cloth:Settings;
@group(0) @binding(2) var<storage,read_write> points:array<ParticleState>;
@group(0) @binding(3) var<storage,read_write> stream:array<StreamVertex>;
var<workgroup> positions:array<vec3f,256>;
var<workgroup> scratch:array<vec3f,256>;

fn resolve_contacts(position:vec3f)->vec3f{
    var p=position;
    for(var k=0u;k<cloth.dims.w;k++){
        let capsule=cloth.contacts[k];
        let ab=capsule.b.xyz-capsule.a.xyz;
        let t=clamp(dot(p-capsule.a.xyz,ab)/max(dot(ab,ab),1.e-12),0.,1.);
        let nearest=capsule.a.xyz+ab*t;
        let delta=p-nearest;
        let distance=length(delta);
        if distance<capsule.a.w {
            let normal=select(vec3f(0.,0.,1.),delta/max(distance,1.e-7),distance>1.e-7);
            p=nearest+normal*capsule.a.w;
        }
    }
    p.y=max(p.y,cloth.floor_y.x);
    return p;
}
fn relax(i:u32,w:u32,h:u32)->vec3f{
    let p=positions[i];
    let grid=vec2i(i32(i%w),i32(i/w));
    var offset=vec3f(0.);
    var count=0.;
    for(var y= -1;y<=1;y++){
        for(var x= -1;x<=1;x++){
            let q=grid+vec2i(x,y);
            if (x==0 && y==0)||any(q<vec2i(0))||any(q>=vec2i(i32(w),i32(h))){continue;}
            let delta=positions[u32(q.y)*w+u32(q.x)]-p;
            let rest=length(vec2f(f32(x)*cloth.left.w,f32(y)*cloth.right.w));
            offset+=delta*(1.-rest/max(length(delta),1.e-7))*select(0.5,1.,q.y==0);
            count+=1.;
        }
    }
    return resolve_contacts(p+offset/count);
}
@compute @workgroup_size(64)
fn solve_panel(@builtin(local_invocation_index) lane:u32){
    let w=cloth.dims.x;
    let h=cloth.dims.y;
    let count=w*h;
    let dt=cloth.acceleration.w;
    for(var step=0u;step<cloth.dims.z;step++){
        for(var i=lane;i<count;i+=64u){
            let p=points[i].p.xyz;
            if i<w {
                let pin=mix(cloth.left.xyz,cloth.right.xyz,f32(i)/f32(w-1u));
                positions[i]=mix(p,pin,1./f32(cloth.dims.z-step));
            }else{
                let velocity=points[i].velocity.xyz*0.99+cloth.acceleration.xyz*dt;
                positions[i]=p+velocity*dt;
            }
        }
        workgroupBarrier();
        for(var iteration=0u;iteration<5u;iteration++){
            for(var i=lane;i<count;i+=64u){
                if i>=w {scratch[i]=relax(i,w,h);}
            }
            workgroupBarrier();
            for(var i=lane;i<count;i+=64u){
                if i>=w {positions[i]=scratch[i];}
            }
            workgroupBarrier();
        }
        for(var i=lane;i<count;i+=64u){
            let p=positions[i];
            let velocity=(p-points[i].p.xyz)/dt;
            points[i]=ParticleState(vec4f(p,0.),vec4f(velocity,0.));
        }
        workgroupBarrier();
    }
    // Keep UVs, mesh range and the skin attributes from the rest sheet.
    for(var q=lane;q<(w-1u)*(h-1u);q+=64u){
        let first=q+q/(w-1u);
        let indices=array<u32,6>(0u,w,1u,1u,w,w+1u);
        for(var j=0u;j<6u;j++){
            let i=first+indices[j];
            let right=positions[min(i+1u,(i/w+1u)*w-1u)]-positions[i-select(1u,0u,i%w==0u)];
            let down=positions[min(i+w,(h-1u)*w+i%w)]-positions[i-select(w,0u,i<w)];
            let n=cross(down,right);
            let normal=select(vec3f(0.,0.,1.),n*inverseSqrt(max(dot(n,n),1.e-12)),dot(n,n)>1.e-12);
            stream[q*6u+j].p=vec4f(positions[i],1.);
            stream[q*6u+j].normal=vec4f(normal,0.);
        }
    }
}
