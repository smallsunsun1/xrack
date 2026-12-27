// A tile contains at most 128 consecutive physical slots of one mesh.
// Only active ranges from the current table are dispatched.
struct Tile { start:u32, end:u32, pad:vec2u, lo:vec4f, hi:vec4f }
struct Basis { x:vec4f, y:vec4f, z:vec4f }
struct Fit { axes:array<Basis,4>, tiles:array<Tile> }
struct Extrema { lo:vec4f, hi:vec4f }
@group(0) @binding(0) var<storage,read> fit:Fit;
@group(0) @binding(1) var<storage,read> vertices:array<f32>;
@group(0) @binding(2) var<storage,read_write> parts:array<Extrema>;
@group(0) @binding(3) var<storage,read_write> atlas:array<vec4f>;
var<workgroup> lows:array<vec3f,64>;
var<workgroup> highs:array<vec3f,64>;
fn merge(lane:u32, lo:vec3f, hi:vec3f){
    lows[lane]=lo;
    highs[lane]=hi;
    workgroupBarrier();
    for(var step=32u;step>0u;step>>=1u){
        if lane<step{
            lows[lane]=min(lows[lane],lows[lane+step]);
            highs[lane]=max(highs[lane],highs[lane+step]);
        }
        workgroupBarrier();
    }
}
fn row(i:u32)->vec4f{
    return vec4f(vertices[i],vertices[i+1u],vertices[i+2u],vertices[i+3u]);
}
// Keep individual products and sums rounded to f32 as in the CPU
// bounds calculation. Folding them into FMAs moves edge texels.
fn rounded(v:f32)->f32 {
    let bits=bitcast<u32>(v);
    return bitcast<f32>(select(bits,0u,bits==0x80000000u));
}
fn project(a:vec3f,b:vec3f)->f32{
    let xy=rounded(rounded(a.x*b.x)+rounded(a.y*b.y));
    return rounded(xy+rounded(a.z*b.z));
}
// One division per projection coefficient, outside the per-row loop.
// Round the significand to nearest-even even on relaxed shader backends.
fn quotient(x:f32,y:f32)->f32{
    let a=bitcast<u32>(x);
    let b=bitcast<u32>(y);
    var exp=i32((a>>23u)&255u)-i32((b>>23u)&255u)+127;
    var rem=(a&0x7fffffu)|0x800000u;
    let denom=(b&0x7fffffu)|0x800000u;
    if rem<denom {rem<<=1u; exp-=1;}
    if (a&0x7f800000u)==0u || exp<1 || exp>=255 {return x/y;}
    var q=0u;
    for(var i=0u;i<24u;i++){
        q=(q<<1u)|select(0u,1u,rem>=denom);
        rem=(rem-select(0u,denom,rem>=denom))<<1u;
    }
    if rem>denom || (rem==denom && (q&1u)==1u){q+=1u;}
    return bitcast<f32>((a&0x80000000u)|((u32(exp-1)<<23u)+q));
}
@compute @workgroup_size(64)
fn bounds(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let tile=fit.tiles[group.x];
    let basis=fit.axes[group.y];
    var lo=vec3f(3.402823e38);
    var hi=-lo;
    for(var i=tile.start+lane;i<tile.end;i+=64u){
        let base=i*18u;
        let x=row(base);
        let y=row(base+4u);
        let z=row(base+8u);
        for(var corner=0u;corner<8u;corner++){
            let p=select(tile.lo.xyz,tile.hi.xyz,(vec3u(corner)&vec3u(1,2,4))!=vec3u(0));
            let world=vec3f(project(x.xyz,p)+x.w,project(y.xyz,p)+y.w,project(z.xyz,p)+z.w);
            let v=vec3f(project(basis.x.xyz,world),project(basis.y.xyz,world),project(basis.z.xyz,world));
            lo=min(lo,v);
            hi=max(hi,v);
        }
    }
    merge(lane,lo,hi);
    if lane==0u{
        parts[group.y*arrayLength(&fit.tiles)+group.x]=Extrema(vec4f(lows[0],0.),vec4f(highs[0],0.));
    }
}
// The receiver and caster uniforms must contain the same projection.
// Atlas layout matches create_atlas (24 views, six faces per light).
@compute @workgroup_size(64)
fn finish(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let n=arrayLength(&fit.tiles);
    var lo=vec3f(3.402823e38);
    var hi=-lo;
    for(var i=lane;i<n;i+=64u){
        let ext=parts[group.x*n+i];
        lo=min(lo,ext.lo.xyz);
        hi=max(hi,ext.hi.xyz);
    }
    merge(lane,lo,hi);
    if lane!=0u{return;}
    let raw=highs[0]-lows[0];
    let pad=max(vec3f(rounded(raw.x*0.02),rounded(raw.y*0.02),rounded(raw.z*0.02)),vec3f(0.005));
    var a=lows[0]-pad;
    var b=highs[0]+pad;
    let resolution=fit.axes[group.x].x.w;
    if resolution>=128. {
        // DirectionalShadowSpace::locked_projection on the resident rows.
        for(var i=0u;i<3u;i++){
            let padded=raw[i]+2.*pad[i];
            let q=bitcast<f32>(bitcast<u32>(padded)&0x7f800000u)/128.;
            let width=ceil(padded/q)*q;
            let texel=quotient(width,resolution);
            let center=lows[0][i]+0.5*raw[i];
            let snapped=rounded(floor(quotient(center,texel)+0.5)*texel);
            a[i]=snapped-0.5*width;
            b[i]=snapped+0.5*width;
        }
    }
    let w=vec3f(rounded(b.x)-rounded(a.x),rounded(b.y)-rounded(a.y),rounded(b.z)-rounded(a.z));
    let axes=fit.axes[group.x];
    let view=group.x*6u;
    let x=axes.x.xyz*(quotient(2.,w.x));
    let y=axes.y.xyz*(quotient(2.,w.y));
    let depth=quotient(1.,w.z);
    atlas[view*4u]=vec4f(x,quotient(-(rounded(b.x)+rounded(a.x)),w.x));
    atlas[view*4u+1u]=vec4f(y,quotient(-(rounded(b.y)+rounded(a.y)),w.y));
    atlas[view*4u+2u]=vec4f(axes.z.xyz*depth,-a.z*depth);
    atlas[view*4u+3u]=vec4f(0.,0.,0.,1.);
    // 176 vec4s cover the receiver table and its alignment padding.
    // Section clipping is disabled on this path. The tail stays zero.
    let camera=176u+group.x*16u;
    for(var i=0u;i<4u;i++){
        atlas[camera+i]=atlas[view*4u+i];
    }
    atlas[120u+view]=vec4f(0.5*sqrt(project(x,x)),0.5*sqrt(project(y,y)),0.,0.);
}
