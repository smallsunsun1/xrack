struct Node {lo:vec3f,start:u32,hi:vec3f,count:u32}
@group(0) @binding(3) var<storage,read> tree:array<Node>;
fn reciprocal(d:vec3f)->vec3f{
    return 1./select(d,vec3f(1.e-20),abs(d)<vec3f(1.e-20));
}
fn inside(origin:vec3f,inv:vec3f,node:Node,limit:f32)->bool{
    let a=(node.lo-origin)*inv;
    let b=(node.hi-origin)*inv;
    let lo=min(a,b);let hi=max(a,b);
    return max(max(lo.x,lo.y),max(lo.z,0.))<=min(min(hi.x,hi.y),min(hi.z,limit));
}
// Ray-space edge functions (Woop, Benthin and Wald, JCGT 2013).
// Cyclically permute the dominant ray axis to Z. Adjacent triangles
// then use the same two projected coordinates for every shared vertex.
fn ray_axes(v:vec3f,axis:u32)->vec3f{
    if axis==0u{return v.yzx;}
    if axis==1u{return v.zxy;}
    return v;
}
fn ray_axis(d:vec3f)->u32{
    let a=abs(d);
    if a.x>a.y && a.x>a.z{return 0u;}
    return select(2u,1u,a.y>a.z);
}
fn traverse(p:vec3f,d:vec3f,limit:f32,mask:u32,any_hit:bool)->Hit {
    var hit=miss(limit);
    let inv=reciprocal(d);
    var root=0u;
    while root<u32(u.control.x){
        let group_node=tree[root];
        if !inside(p,inv,group_node,hit.t){
            root=select(root+1u,group_node.start,group_node.count==0u);
            continue;
        }
        root++;
        for(var i=0u;i<group_node.count;i++){
            let id=group_node.start+i;
            let row=rows[id];
            if (row.span.w & mask)==0u {continue;}
            let a=to_local(row,vec4f(p,1.));
            // Preserve ray parameterization through non-uniform transforms.
            let b=to_local(row,vec4f(d,0.));
            let inv_b=reciprocal(b);
            let axis=ray_axis(b);
            let direction=ray_axes(b,axis);
            if direction.z==0.{continue;}
            let shear=direction.xy/direction.z;
            var next=row.span.y;
            while next<row.span.z {
                let node=tree[next];
                if !inside(a,inv_b,node,hit.t){
                    next=select(next+1u,node.start,node.count==0u);
                    continue;
                }
                next++;
                for (var j=0u;j<node.count;j++){
                    let tri=faces[node.start+j];
                    let p0=ray_axes(tri.a.xyz-a,axis);
                    let p1=ray_axes(tri.b.xyz-a,axis);
                    let p2=ray_axes(tri.c.xyz-a,axis);
                    let depths=vec3f(p0.z,p1.z,p2.z);
                    let x=vec3f(p0.x,p1.x,p2.x)-depths*shear.x;
                    let y=vec3f(p0.y,p1.y,p2.y)-depths*shear.y;
                    let plus=x.yzx*y.zxy;
                    let minus=x.zxy*y.yzx;
                    let edge=plus-minus;
                    // Cover the rounding of the two products, including drivers
                    // which fuse only one multiply. No constant mesh-space padding.
                    let roundoff=1.192093e-7*(abs(plus)+abs(minus));
                    if any(edge>roundoff)&&any(edge < -roundoff){continue;}
                    let area=edge.x+edge.y+edge.z;
                    let det=area*direction.z;
                    if abs(det)<1.e-10{continue;}
                    let t=dot(edge,depths)/det;
                    if t>0.001 && t<hit.t {
                        hit=Hit(t,id,node.start+j);
                        if any_hit{return hit;}
                    }
                }
            }
        }
    }
    return hit;
}

fn intersect(p:vec3f,d:vec3f,limit:f32,mask:u32)->Hit {
    return traverse(p,d,limit,mask,false);
}
fn pt_blocked(p:vec3f,d:vec3f,limit:f32,mask:u32)->bool{
    return valid(traverse(p,d,limit,mask,true));
}
