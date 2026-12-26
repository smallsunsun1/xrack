//! Offline diagnostics share the sequence's staging directory and tick clock.
//! Stream numeric records only. No project source or filenames enter script.
use super::studio;
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    time::Duration,
};
use xrack_game::GameSession;
use xrack_renderer_wgpu::{Renderer, SceneDrawStats};

pub(super) struct Timeline {
    data: BufWriter<File>,
    previous: SceneDrawStats,
    frame: u32,
}

impl Timeline {
    pub(super) fn new(dir: &Path) -> io::Result<Self> {
        Ok(Self {
            data: BufWriter::new(File::create_new(dir.join("profile.jsonl"))?),
            previous: Default::default(),
            frame: 0,
        })
    }

    pub(super) fn push(
        &mut self,
        source: &studio::StudioCapture,
        gpu: &Renderer,
        tick: u32,
        simulation: Duration,
        capture: Duration,
    ) -> io::Result<()> {
        let usage = source.with_play(|session| {
            if session.clock().tick != u64::from(tick) {
                return Err(io::Error::other("Snapshot and simulation ticks diverged"));
            }
            Ok(session.runtime.app.world.storage_usage())
        })?;
        let now = gpu.scene_draw_stats();
        let prev = &self.previous;
        let row = serde_json::json!({
            "frame":self.frame, "tick":tick,
            "simulation_us":simulation.as_micros(), "capture_us":capture.as_micros(),
            "entities":usage.entities, "ecs_bytes":usage.buffer_bytes(),
            "upload_bytes":now.instance_upload_bytes.saturating_sub(prev.instance_upload_bytes),
            "views":now.resident_table_views.saturating_sub(prev.resident_table_views),
            "rows":now.resident_table_rows.saturating_sub(prev.resident_table_rows),
            "runs":now.resident_table_runs.saturating_sub(prev.resident_table_runs),
            "shared":now.resident_shared_views.saturating_sub(prev.resident_shared_views),
            "inactive":now.resident_inactive_rows.saturating_sub(prev.resident_inactive_rows),
            "selected":now.resident_selected_views.saturating_sub(prev.resident_selected_views),
            "seeds":now.resident_table_seeds.saturating_sub(prev.resident_table_seeds),
            "evictions":now.resident_table_evictions.saturating_sub(prev.resident_table_evictions),
            "resident_cpu_bytes":now.resident_table_cpu_bytes,
            "resident_gpu_bytes":now.resident_table_gpu_bytes
        });
        serde_json::to_writer(&mut self.data, &row)?;
        self.data.write_all(b"\n")?;
        self.previous = now;
        self.frame += 1;
        Ok(())
    }

    pub(super) fn write(mut self, dir: &Path) -> io::Result<()> {
        self.data.flush()?;
        drop(self.data);
        let mut html = BufWriter::new(File::create_new(dir.join("profile.html"))?);
        html.write_all(HEADER.as_bytes())?;
        io::copy(&mut File::open(dir.join("profile.jsonl"))?, &mut html)?;
        html.write_all(VIEWER.as_bytes())?;
        html.flush()
    }
}

const HEADER: &str = r##"<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>XRack Studio · Frame inspector</title>
<style>
*{box-sizing:border-box}body{margin:0;background:#101924;color:#f2f7ff;font:15px/1.55 system-ui}
main{max-width:1180px;margin:auto;padding:3vw}h1{margin:4px 0 18px;letter-spacing:-.04em}
small{color:#72dcca;letter-spacing:.12em}section{display:grid;grid-template-columns:2fr 1fr;gap:20px}
img,aside,canvas{background:#192737;border-radius:12px;width:100%;display:block}
img{object-fit:contain;max-height:68vh}aside{padding:18px}div,nav{display:flex;justify-content:space-between;align-items:center;gap:10px}
div{padding:5px 0;border-bottom:1px solid #334152;color:#b5c6db}
b,output{font-variant-numeric:tabular-nums;color:white}button{border:0;border-radius:7px;padding:9px 14px;background:#62d7bf;color:#10262d;font-weight:600;cursor:pointer}
nav{margin:16px 0;flex-wrap:wrap}canvas{height:104px;cursor:crosshair}input{width:100%;accent-color:#63dcca}
p{font-size:13px;color:#b5c6db}@media(max-width:780px){section{grid-template-columns:1fr}}
</style><main><small>XRACK STUDIO / PLAYBACK</small><h1>Frame inspector</h1>
<section><img id="still" alt="Captured frame"><aside id="metrics"></aside></section>
<nav><output id="label"></output><button id="slow">Slowest capture</button><button id="heavy">Largest upload</button></nav>
<canvas id="plot" height="160" width="1600" aria-label="Simulation and capture durations"></canvas>
<input type="range" id="seek" min="0" aria-label="Frame">
<p><span style="color:#62d7bf">Simulation</span> covers steps since the previous image.
<span style="color:#86adff">Capture</span> includes rendering, readback and PNG encoding. Both exclude output file writes.
These are offline durations. ECS and instance row bytes exclude decoded asset payloads and driver allocations.</p>
</main><script type="application/json" id="data">
"##;

const VIEWER: &str = r##"</script><script>
const $=id=>document.getElementById(id);
const rows=$('data').textContent.trim().split('\n').map(line=>JSON.parse(line));
const slider=$('seek'), chart=$('plot'), ctx=chart.getContext('2d');
slider.max=rows.length-1;
const ms=v=>(v/1000).toFixed(2)+' ms', kb=v=>(v/1024).toFixed(1)+' KiB';
const total=r=>r.simulation_us+r.capture_us;
const peak=rows.reduce((n,r)=>Math.max(n,total(r)),1);
const stride=chart.width/rows.length;
function show(i){
 const r=rows[i];slider.value=i;
 $('still').src='frame-'+String(i).padStart(6,'0')+'.png';
 $('label').textContent='Frame '+(i+1)+' / '+rows.length+' · Tick '+r.tick;
 $('metrics').replaceChildren();
 for(const [name,value] of [['Simulation',ms(r.simulation_us)],['Capture',ms(r.capture_us)],['Entities',r.entities],
 ['ECS buffers',kb(r.ecs_bytes)],['Instance upload',kb(r.upload_bytes)],['CPU rows',kb(r.resident_cpu_bytes)],['GPU rows',kb(r.resident_gpu_bytes)],
 ['Active rows / runs',r.rows+' / '+r.runs],['Inactive slots',r.inactive],['Resident / shared views',r.views+' / '+r.shared],
 ['Selected views',r.selected],['Seeds / evictions',r.seeds+' / '+r.evictions]]){
 const line=document.createElement('div'),v=document.createElement('b');v.textContent=value;
 line.append(name,v);$('metrics').append(line);
 }
 ctx.clearRect(0,0,chart.width,chart.height);
 rows.forEach((row,j)=>{
 const h=row.simulation_us*150/peak,g=row.capture_us*150/peak,w=Math.max(1,stride-2);
 ctx.fillStyle='#62d7bf';ctx.fillRect(j*stride,160-h,w,h);
 ctx.fillStyle='#86adff';ctx.fillRect(j*stride,160-h-g,w,g);
 });
 ctx.fillStyle='#fff';ctx.fillRect((i+.5)*stride-1,0,3,160);
}
const maxFrame=f=>rows.reduce((a,b)=>f(b)>f(a)?b:a).frame;
$('slow').onclick=()=>show(maxFrame(r=>r.capture_us));
$('heavy').onclick=()=>show(maxFrame(r=>r.upload_bytes));
slider.oninput=()=>show(Number(slider.value));
chart.onclick=e=>show(Math.min(rows.length-1,Math.floor(e.offsetX/chart.clientWidth*rows.length)));
show(0);
</script></html>"##;
