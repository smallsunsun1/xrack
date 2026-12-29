// Two triangles meet at x == y. The box extends beyond the right edge,
// so the outside rays also exercise triangle rejection.
struct Row {span:vec4u}
struct Face {a:vec3f,b:vec3f,c:vec3f}
struct Hit {t:f32,id:u32,tri:u32}
struct Params {control:vec4f}
const u=Params(vec4f(1.));
var<private> rows=array(Row(vec4u(0,1,2,7)));
const corner_a=vec3f(-1.,-1.,0.);
const corner_c=vec3f(1.,1.,0.);
var<private> faces=array(
    Face(corner_a,vec3f(1.,-1.,0.),corner_c),
    Face(corner_a,corner_c,vec3f(-1.,1.,0.)));
fn to_local(row:Row,v:vec4f)->vec3f{return v.xyz;}
fn miss(t:f32)->Hit{return Hit(t,0xffffffffu,0u);}
fn valid(h:Hit)->bool{return h.id!=0xffffffffu;}
@group(0) @binding(1) var<storage,read_write> errors:array<atomic<u32>,2>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid:vec3u){
    let bucket=gid.x&7u;
    let x=1.98*f32(gid.x>>3u)/32768.-.99;
    let k=gid.x*747796405u+2891336453u;
    let dir=vec2f(f32(k&65535u),f32(k>>16u))/32768.-1.;
    var end=vec3f(x,x,0.);
    var p=vec3f(0.,0.,5.);
    if bucket==1u {p=vec3f(dir,5.);}
    if bucket==2u {p=vec3f(dir*0.1,0.03);}
    if bucket==3u {p=vec3f(100.*dir,1.);}
    if bucket==4u {p=vec3f(5000.*dir,75.);}
    if bucket==5u {p=vec3f(2.*dir,4.);end=vec3f(x,x+0.000001,0.);}
    if bucket==6u {p=vec3f(-dir,-1.1);end=vec3f(x,x-0.000001,0.);}
    if bucket==7u {p=vec3f(dir,10.);end=vec3f(1.00001,x,0.);}
    let d=normalize(end-p);
    let outside=bucket==7u;
    let hit=intersect(p,d,10000.,4u);
    if valid(hit)==outside || pt_blocked(p,d,10000.,1u)==outside {
        atomicAdd(&errors[select(0u,1u,outside)],1u);
    }
}
