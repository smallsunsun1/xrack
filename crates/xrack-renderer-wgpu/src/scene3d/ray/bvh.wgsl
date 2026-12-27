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
                    let v=tri.b.xyz-tri.a.xyz;
                    let w=tri.c.xyz-tri.a.xyz;
                    let h=cross(b,w);
                    let det=dot(v,h);
                    if abs(det)<1.e-10{continue;}
                    let s=a-tri.a.xyz;
                    let x=dot(s,h)/det;
                    if x<0.||x>1.{continue;}
                    let q=cross(s,v);
                    let y=dot(b,q)/det;
                    if y<0.||x+y>1.{continue;}
                    let t=dot(w,q)/det;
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
