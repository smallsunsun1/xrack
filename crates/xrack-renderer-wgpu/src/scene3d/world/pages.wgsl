// Resident page zero is the guaranteed coarsest mip. Resolve last frame's
// fragment demand on the GPU, then expose only a bounded I/O command list.
@group(0) @binding(1) var<storage, read_write> demand:array<atomic<u32>>;
@group(0) @binding(2) var<storage, read> table:array<u32>;
@group(0) @binding(3) var<storage, read> slots:array<u32>;
@group(0) @binding(4) var<storage, read_write> commands:array<vec4u>;
@group(0) @binding(5) var<storage, read> draw_args:array<u32>;
var<workgroup> scores:array<u32,64>;
var<workgroup> winners:array<u32,64>;
var<workgroup> misses:array<u32,64>;
var<workgroup> selected:u32;
var<workgroup> finished:u32;
@compute @workgroup_size(64)
fn resolve(@builtin(local_invocation_index) lane:u32){
    if lane==0u{selected=0u;finished=0u;}
    workgroupBarrier();
    // The color pass stripes hot pages across counters. Sum each page
    // once in place before scoring candidates or comparing resident demand.
    let stripes=frame.work.y;
    for(var page=lane+1u;page<frame.dims.w;page+=64u){
        let base=page*stripes;
        var total=0u;
        for(var i=0u;i<stripes;i++){total+=atomicLoad(&demand[base+i]);}
        atomicStore(&demand[base],total);
    }
    storageBarrier();
    var missing=0u;
    for(var round=0u;round<frame.atlas.w;round++){
        var score=0u;
        var page=0u;
        for(var i=lane+1u;i<frame.dims.w;i+=64u){
            if table[i]!=0u{continue;}
            let pixels=atomicLoad(&demand[i*stripes]);
            if round==0u && pixels>0u{missing++;}
            if pixels>score{score=pixels;page=i;}
        }
        scores[lane]=score;
        winners[lane]=page;
        misses[lane]=missing;
        workgroupBarrier();
        for(var step=32u;step>0u;step>>=1u){
            if lane<step{
                if scores[lane+step]>scores[lane]{
                    winners[lane]=winners[lane+step];scores[lane]=scores[lane+step];
                }
                misses[lane]+=misses[lane+step];
            }
            workgroupBarrier();
        }
        if lane==0u && finished==0u{
            var victim=0u;
            var lowest=0xffffffffu;
            for(var s=1u;s<frame.atlas.z;s++){
                var reserved=false;
                for(var j=1u;j<=selected;j++){
                    if commands[j].y==s{reserved=true;}
                }
                if reserved{continue;}
                let old=slots[s];
                let count=select(0u,atomicLoad(&demand[old*stripes]),old!=0u);
                if count<lowest{victim=s;lowest=count;}
                if old==0u{victim=s;lowest=0u;break;}
            }
            if victim==0u||scores[0]<=lowest+lowest/4u{finished=1u;}
            else{
                selected++;
                commands[selected]=vec4u(winners[0],victim,slots[victim],scores[0]);
                atomicStore(&demand[winners[0]*stripes],0u);
            }
        }
        storageBarrier();
        workgroupBarrier();
    }
    if lane==0u{commands[0]=vec4u(selected,draw_args[1],misses[0],0u);}
}
