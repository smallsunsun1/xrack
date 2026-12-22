// A compact world-space grid shared by all the fragment invocations of a
// batch. One workgroup scatters a light's conservative bounding box. Each
// cell has one bit per light, so dense overlap cannot overflow a light list.
struct GridWrite {
    lamps:array<Light,128>,
    origin:vec4f,
    scale:vec4f,
    words:array<atomic<u32>>,
}
@group(0) @binding(1) var<storage,read_write> output_grid:GridWrite;
var<workgroup> lows:array<vec3f,64>;
var<workgroup> highs:array<vec3f,64>;

@compute @workgroup_size(64)
fn build_light_grid(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    var lo=vec3f(1.e30);
    var hi=vec3f(-1.e30);
    for(var i=lane;i<frame.counts.z;i+=64u){
        let l=output_grid.lamps[i].center;
        lo=min(lo,l.xyz-l.w);
        hi=max(hi,l.xyz+l.w);
    }
    lows[lane]=lo;
    highs[lane]=hi;
    workgroupBarrier();
    for(var step=32u;step>0u;step>>=1u){
        if lane<step {
            lows[lane]=min(lows[lane],lows[lane+step]);
            highs[lane]=max(highs[lane],highs[lane+step]);
        }
        workgroupBarrier();
    }
    let extent=max(highs[0]-lows[0],vec3f(0.001));
    let layout_key=grid_layout(extent);
    let dims=light_dims(layout_key);
    let scale=vec3f(dims)/extent;
    if group.x==0u && lane==0u{
        output_grid.origin=vec4f(lows[0],0.);
        output_grid.scale=vec4f(scale,layout_key);
    }
    let l=output_grid.lamps[group.x].center;
    // Probe receivers can be half a cell away from the shaded sample.
    let extra=select(0.,frame.volume.w*0.867,(frame.work.w&32u)!=0u);
    let guard=max(vec3f(l.w),abs(l.xyz))*0.00001+extent*0.00001+extra;
    // Reject cells in the corners of the AABB. Measure in world units
    // since the grid can be anisotropic. Include receiver and FP padding.
    let center=(l.xyz-lows[0])*scale;
    let radius=l.w+length(guard);
    let lower=light_cell(l.xyz-l.w-guard,lows[0],scale,dims);
    let upper=light_cell(l.xyz+l.w+guard,lows[0],scale,dims);
    let span=upper-lower+1u;
    for(var i=lane;i<span.x*span.y*span.z;i+=64u){
        let p=lower+vec3u(i%span.x,(i/span.x)%span.y,i/(span.x*span.y));
        let closest=clamp(center,vec3f(p),vec3f(p)+1.);
        let to=(closest-center)/scale;
        if dot(to,to)<=radius*radius {
            atomicOr(&output_grid.words[light_index(p,dims)*4u+group.x/32u],1u<<(group.x%32u));
        }
    }
}

// Optional amortized receiver shadows for dense surfaces. The visibility
// mask only gates the ray test. Attenuation, normals and BRDF remain per pixel.
@compute @workgroup_size(4,4,4)
fn cache_light_shadows(@builtin(global_invocation_id) gid:vec3u){
    if any(gid>=frame.dims.xyz){return;}
    let i=index3(gid);
    let x=frame.volume.xyz+vec3f(gid)*frame.volume.w;
    let owner=occupancy[i];
    let samples=select(1u,4u,frame.response.z>0.);
    let dims=light_dims(output_grid.scale.w);
    let cell=light_cell(x,output_grid.origin.xyz,output_grid.scale.xyz,dims);
    let offset=light_index(cell,dims)*4u;
    for(var k=0u;k<4u;k++){
        var masks=vec4u(0u);
        var candidates=atomicLoad(&output_grid.words[offset+k]);
        while candidates!=0u{
            let bit=firstTrailingBit(candidates);
            candidates=candidates&(candidates-1u);
            let light=output_grid.lamps[k*32u+bit].center;
            let ray=light.xyz-x;
            let reach=light.w+frame.volume.w*0.867;
            if dot(ray,ray)>reach*reach{continue;}
            for(var tap=0u;tap<samples;tap++){
                var direction=ray;
                if samples>1u {direction=disk_ray(ray,tap);}
                if !voxel_shadow(x,direction,select(owner,0x7fffffffu,owner==0u)){
                    masks[tap]|=1u<<bit;
                }
            }
        }
        for(var tap=0u;tap<samples;tap++){
            atomicStore(&output_grid.words[(8192u+i+tap*frame.cache.z)*4u+k],masks[tap]);
        }
    }
}
