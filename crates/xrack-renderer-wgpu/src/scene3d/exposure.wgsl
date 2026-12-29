// Meter the scene-linear image, before bloom, the display curve or UI.
// One workgroup covers a fixed stratified grid. No full-size luminance
// attachment, global atomics, mip generation or readback is required.
@group(0) @binding(0) var scene: texture_2d<f32>;
// The first six vectors match the display uniform in tone_map.wgsl.
@group(0) @binding(1) var<storage,read_write> display: array<vec4f,8>;
@group(0) @binding(2) var<storage,read> previous: array<vec4f,8>;
var<workgroup> bins: array<atomic<u32>,64>;
var<workgroup> sums: array<atomic<u32>,64>;

@compute @workgroup_size(64)
fn meter(@builtin(local_invocation_index) lane:u32) {
    let dims=textureDimensions(scene);
    let grid=min(dims,vec2u(64u));
    for (var k=lane; k<grid.x*grid.y; k+=64u) {
        let cell=vec2u(k%grid.x,k/grid.x);
        let p=((cell*2u+1u)*dims)/(grid*2u);
        let sample=textureLoad(scene,vec2i(p),0);
        let luma=dot(max(sample.rgb,vec3f(0.)),vec3f(.2126,.7152,.0722));
        if sample.a>0. && luma>=0. && luma<=65504. {
            // Accumulate fractional EV inside each bin too. Slow changes
            // should not be quantized to a quarter stop.
            let ev=clamp(log2(max(luma,1./4096.))+12.,0.,24.);
            let bin=min(u32(ev*(64./24.)),63u);
            atomicAdd(&bins[bin],1u);
            atomicAdd(&sums[bin],u32(round(ev*4096.)));
        }
    }
    workgroupBarrier();
    if lane!=0u {return;}
    var count=0u;
    for(var i=0u; i<64u; i++) {count+=atomicLoad(&bins[i]);}
    // Trim dark borders and isolated specular lights symmetrically.
    let cut=count/20u;
    var begin=0u;
    var total=0.;
    for(var i=0u; i<64u; i++) {
        let n=atomicLoad(&bins[i]);
        let end=begin+n;
        let kept=clamp(end,cut,count-cut)-clamp(begin,cut,count-cut);
        if kept!=0u {
            total+=f32(atomicLoad(&sums[i]))*f32(kept)/f32(n);
        }
        begin=end;
    }
    let params=display[6];
    var gain=1.;
    if count>0u {
        let mean=total/(4096.*f32(count-2u*cut))-12.;
        gain=clamp(params.x*exp2(-mean),params.y,params.z);
        if params.w<1. {
            let prior=clamp(previous[7].x,params.y,params.z);
            gain=exp2(mix(log2(prior),log2(gain),params.w));
        }
    }
    display[7].x=gain;
    display[0].x=clamp(display[0].x*gain,0.,100.);
}
