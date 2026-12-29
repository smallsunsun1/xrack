//! Bounded per-renderer capture. Command encoding never waits for a sample.
use super::{Insights, PipelineCoverage, capture};
use crate::{GpuPassCapture, Renderer};
use std::collections::VecDeque;

struct Frame {
    id: u64,
    report: Insights,
    coverage: PipelineCoverage,
    #[cfg(all(xrg_experiment, xrg_live))]
    joint_trial: Option<&'static str>,
}
pub struct FrameHistory {
    frames: VecDeque<Frame>,
    samples: GpuPassCapture,
    capacity: usize,
    next: u64,
}
impl FrameHistory {
    pub fn new(capacity: usize) -> Self {
        Self {
            frames: VecDeque::new(),
            samples: GpuPassCapture::default(),
            capacity: capacity.clamp(1, 120),
            next: 1,
        }
    }
    /// Wrap exactly one draw in the capture. Use one history per renderer.
    pub fn record<T>(&mut self, r: &mut Renderer, draw: impl FnOnce(&mut Renderer) -> T) -> T {
        self.poll(r);
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        self.samples.sample(r, id, 1);
        let before = r.screen_pipeline_coverage();
        let (out, mut report) = capture(|| draw(r));
        report.attach_feedback(r);
        let p = r.screen_pipeline_coverage();
        let coverage = PipelineCoverage {
            draws: p.draws - before.draws,
            cached: p.cached - before.cached,
            requested: p.requested - before.requested,
            prewarmed: p.prewarmed - before.prewarmed,
            cold: p.cold - before.cold,
            late: p.late - before.late,
        };
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(Frame {
            id,
            report,
            coverage,
            #[cfg(all(xrg_experiment, xrg_live))]
            joint_trial: r.specializations.joint_trial(),
        });
        out
    }
    /// Poll after the usual device progress call. Unavailable timings stay blank.
    pub fn poll(&mut self, r: &mut Renderer) {
        r.poll_viewport_gpu_timing();
        for f in &mut self.frames {
            f.report.timings.poll();
            if f.report.timeline.is_empty() {
                f.report.attach_gpu(&self.samples, f.id);
            }
        }
    }
    pub fn latest(&self) -> Option<&Insights> {
        self.frames.back().map(|f| &f.report)
    }
    pub fn json(&self) -> serde_json::Value {
        use serde_json::json;
        let frames:Vec<_>=self.frames.iter().map(|f|{
            let mut obj=f.report.json();
            let p=f.coverage;
            obj["id"]=json!(f.id);
            #[cfg(all(xrg_experiment,xrg_live))]
            if let Some(selected)=f.joint_trial {
                obj["joint_trial"]=json!(selected);
            }
            obj["screen_pso"]=json!({"draws":p.draws,"cached":p.cached,"requested":p.requested,"prewarmed":p.prewarmed,"cold":p.cold,"late":p.late});
            obj
        }).collect();
        json!({"format":"xrack.history.v1","frames":frames})
    }
    /// Standalone interactive viewer. All captured strings are text, never markup.
    pub fn html(&self) -> String {
        let data = self
            .json()
            .to_string()
            .replace('<', "\\u003c")
            .replace('>', "\\u003e")
            .replace('&', "\\u0026");
        VIEW.replace("__FRAMES__", &data)
    }
}
const VIEW: &str = r##"<!doctype html><html lang="zh"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>XRack · 帧分析</title>
<style>
*{box-sizing:border-box}body{margin:0 auto;max-width:1320px;padding:28px;background:#101722;color:#e8edf4;font:14px system-ui}
h1{font-size:24px}h2{font-size:16px;color:#9ad8ce;margin-top:26px}
section{display:grid;grid-template-columns:repeat(auto-fit,minmax(190px,1fr));gap:12px}
article,button,input,select,pre{padding:12px;border:1px solid #394758;border-radius:8px;background:#182333;color:inherit}
nav{display:flex;gap:8px;flex-wrap:wrap;align-items:center}input[type=range]{flex:1;accent-color:#74d5c0;min-width:140px}
button{cursor:pointer}button:hover,button:focus{background:#26514e}table{border-collapse:collapse;width:100%}td,th{padding:8px;border-bottom:1px solid #293749;text-align:left}
td:last-child{min-width:180px}b{display:block;background:#71c6b6;border-radius:4px;min-width:2px;height:12px}
small{color:#a5b8cf}pre{overflow:auto;max-height:330px;white-space:pre-wrap}#stats{margin-top:20px}
</style>
<h1>XRack · 帧分析</h1>
<nav><button id="prev">上一帧</button><input id="scrub" type="range" min="0" aria-label="选择帧"><button id="next">下一帧</button><strong id="counter"></strong>
<input id="search" type="search" placeholder="筛选 Pass 或资源"><select id="region" aria-label="渲染区域"></select></nav>
<section id="stats"></section>
<h2>GPU 时间线 · µs</h2><div id="gpu"></div>
<h2>特化决策</h2><div id="feedback"></div>
<h2>执行计划</h2><small>选择一个 Pass 查看转换范围和别名。资源槽编号仅在所属区域内有效。</small><div id="graph"></div><pre id="detail"></pre>
<h2>资源生命周期</h2><div id="memory"></div>
<script id="data" type="application/json">__FRAMES__</script>
<script>
const $=s=>document.getElementById(s),frames=JSON.parse($("data").textContent).frames;
const el=(parent,tag,text)=>{const child=document.createElement(tag);parent.appendChild(child);if(text!=null)child.textContent=text;return child};
const table=(name,heads)=>{const parent=$(name);parent.replaceChildren();let t=el(parent,"table"),h=el(t,"tr");heads.forEach(x=>el(h,"th",x));return values=>{let row=el(t,"tr");return values.map(x=>el(row,"td",x))}};
function bar(cell,a,b){let v=el(cell,"b");v.style.marginLeft=(a*100)+"%";v.style.width=((b-a)*100)+"%"}
const us=n=>n==null?"—":(n/1000).toFixed(2),scrub=$("scrub");
scrub.max=Math.max(0,frames.length-1);scrub.value=scrub.max;
function show(){
 const f=frames[+scrub.value];if(!f){$("counter").textContent="暂无记录";return}
 $("counter").textContent="帧 "+f.id+" · "+(+scrub.value+1)+" / "+frames.length;
 if(f.joint_trial)$("counter").textContent+=" · 联合实测 "+f.joint_trial;
 const p=f.screen_pso,filter=$("search").value.toLowerCase(),has=s=>s.toLowerCase().includes(filter);
 const pick=$("region"),prior=pick.value;pick.replaceChildren();el(pick,"option","全部区域").value="";
 f.graphs.forEach((g,i)=>el(pick,"option",g.scope+" #"+i).value=g.scope+" #"+i);
 pick.value=prior;if(pick.selectedIndex<0)pick.selectedIndex=0;
 const graphs=f.graphs.filter((g,i)=>!pick.value||pick.value===g.scope+" #"+i);
 const end=Math.max(0,...f.timeline.map(t=>t.end_ns)),stats=$("stats");stats.replaceChildren();
 ["GPU 跨度 "+(f.timeline.length?us(end-Math.min(...f.timeline.map(t=>t.start_ns)))+" µs":"—"),
 "区域 "+graphs.length+" · Pass "+graphs.reduce((n,g)=>n+g.plan.tasks.length,0),
 "光照 PSO 冷建 "+p.cold+" · 延迟 "+p.late,"光照 PSO 命中 "+p.cached+" · 预热命中 "+p.prewarmed].forEach(x=>el(stats,"article",x));
 const gpu=table("gpu",["区域","Pass","耗时","时间跨度"]);
 f.timeline.filter(t=>has(t.name)).forEach(t=>bar(gpu([t.domain,t.name,us(t.end_ns-t.start_ns),""])[3],t.start_ns/(end||1),t.end_ns/(end||1)));
 const fb=table("feedback",["特化族","当前方案","状态","GPU 局部 / 帧 µs","样本 / 否决 / 复测"]);
 f.feedback.filter(t=>has(t.family)).forEach(t=>fb([t.family,t.program,t.warming?"预热":t.settled?"稳定":"采样",us(t.kernel_ns)+" / "+us(t.frame_ns),[t.samples,t.frame_vetoes,t.retests].join(" / ")]));
 const pass=table("graph",["区域","Pass","队列","依赖","等待","资源转换"]),mem=table("memory",["区域","资源","槽","字节","生命周期"]);
 $("detail").textContent="选择 Pass 查看详细信息";
 for(const {scope,plan} of graphs){
   for(const t of plan.tasks.filter(t=>has(t.label))){
    const row=pass([scope,"",t.pipe,t.dependencies.join(", "),t.waits.join(", "),t.transitions.length]);
    el(row[1],"button",t.id+" · "+t.label).onclick=()=>{$("detail").textContent=JSON.stringify(t,null,2)};
   }
   const n=Math.max(1,plan.tasks.length);
   for(const r of plan.resources.filter(t=>has(t.label))){const row=mem([scope,r.label,r.slot??"—",r.bytes,""]);bar(row[4],r.first/n,Math.min(n,r.last+1)/n)}
 }
}
$("prev").onclick=()=>{scrub.stepDown();show()};$("next").onclick=()=>{scrub.stepUp();show()};scrub.oninput=show;$("region").onchange=show;$("search").oninput=show;show()
</script></html>"##;
