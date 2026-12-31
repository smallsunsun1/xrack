//! A self-contained viewer. The only interpolated string is escaped JSON.
//! Dynamic labels are always written with textContent.
pub(super) fn render(data: &serde_json::Value) -> String {
    let data = data
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    VIEW.replace("__STYLE__", include_str!("explorer.css"))
        .replace("__EXPLORER__", include_str!("explorer.js"))
        .replace("__FRAMES__", &data)
}

const VIEW: &str = r###"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:">
<title>XRack · Render Graph Insights</title>
<style>
:root{color-scheme:dark;--text:#e5edf7;--dim:#a3b4cc;--bg:#10161f;--card:#161f2c;--rule:#2b394d;--green:#6ed5c6;--blue:#7fb5fa;--orange:#ffb96a;--red:#ff9393}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:14px/1.55 system-ui,"Microsoft Yahei",sans-serif;font-variant-numeric:tabular-nums}main{max-width:1600px;margin:auto;padding:24px 3% 72px}header,nav,.row{display:flex;align-items:center;flex-wrap:wrap;gap:10px}
header{justify-content:space-between;margin-bottom:18px}h1{font-size:22px;letter-spacing:.03em;margin:0}h1 span,h3{color:var(--green)}h2{font-size:17px;margin:26px 0 8px}h3{font-size:14px;margin:14px 0 6px}small,.muted{color:var(--dim)}section,nav,article,pre,button,select,input{border-radius:8px;border:1px solid var(--rule);background:var(--card)}
section{padding:13px;margin:10px 0;overflow:auto}button,select,input{font:inherit;color:var(--text);padding:7px 11px}button{cursor:pointer}button:hover,button:focus-visible,button.active{color:var(--green);border-color:var(--green);background:#1e3a3e}select{max-width:100%}nav{position:sticky;top:0;z-index:2;padding:10px;box-shadow:0 4px 14px #0003}input[type=search]{width:205px}input[type=range]{flex:1;min-width:126px;accent-color:var(--green)}#counter{font-weight:650;min-width:96px}#badges{margin:10px 0;color:var(--green)}
#cards{display:grid;gap:10px;grid-template-columns:repeat(auto-fit,minmax(158px,1fr))}article{padding:12px 16px}article strong{display:block;font-weight:640;font-size:21px;white-space:nowrap}#strip{display:flex;align-items:end;width:100%;height:56px;gap:2px}#strip button{flex:1;min-width:1px;padding:0;max-height:100%;border-radius:2px 2px 0 0;background:#3c648e;border:0}#strip button.active{background:var(--green)}#strip button:hover{background:var(--orange)}
table{border-spacing:0;width:100%;text-align:left;min-width:620px;font-size:13px}th{color:var(--dim);font-weight:500}th,td{padding:7px 9px;border-bottom:1px solid var(--rule);vertical-align:middle}td button{background:none;padding:3px 7px;text-align:left}tr:last-child td{border-bottom:0}tr:hover td{background:#29364a55}td:nth-last-child(1){max-width:420px;overflow-wrap:anywhere}th{white-space:nowrap}#timeline td:last-child,#memory td:last-child,#lanes td:last-child{width:40%;min-width:185px}
.track{display:block;position:relative;width:100%;height:13px;border-radius:3px;background:repeating-linear-gradient(90deg,#ffffff0c,#ffffff0c 1px,transparent 1px,transparent 10%),#0e1621}.track i{position:absolute;top:0;height:100%;border-radius:3px;min-width:2px;background:var(--green)}
.good{color:var(--green)}.warn{color:var(--orange)}.bad{color:var(--red)}pre{font:12px/1.6 ui-monospace,Consolas,monospace;white-space:pre-wrap;word-break:break-word;max-height:360px;overflow:auto;padding:12px;margin:8px 0;background:#101823}summary{cursor:pointer}#focus{border-left:3px solid var(--blue);margin:12px 0;padding:10px 14px;background:#162334}.chip{font:12px ui-monospace,Consolas,monospace;background:#23334a;padding:4px 7px;border-radius:5px;color:var(--blue)}
[hidden]{display:none!important}#map{max-height:338px;overflow:auto;background:#101922}#path{margin:10px 0}#path button{border-color:#365e57;color:var(--green)}.field{position:relative;min-width:100%}.field svg{position:absolute;inset:0;pointer-events:none}.field .wave{position:absolute;top:1px;transform:translateX(-50%);font:11px ui-monospace,monospace}.field button{position:absolute;transform:translate(-50%,-50%);width:37px;height:31px;padding:0;font-size:12px;color:#d7e3f5;border-radius:7px;border-color:#446787;background:#1e344b}.field button.compute{border-color:#9070b4;background:#322743}.field button.copy{border-color:#687685;background:#28313d}.field button.route{border-color:var(--green)}.field button.chosen{background:var(--orange);border-color:var(--orange);color:#111b26;opacity:1!important;font-weight:700}.field button:hover{border-color:#fff}.pass:focus-visible{outline:2px solid var(--orange)}nav input[type=search]{width:244px}#graph,#memory,#timeline,#changes{max-height:510px}th{top:-14px;position:sticky;background:var(--card);z-index:1}#focus{max-height:360px;overflow:auto}#focus h3{margin-top:0}.legend{display:flex;gap:14px;flex-wrap:wrap}.legend b{font-weight:500;color:var(--green)}#cards{margin-bottom:15px}#regionInfo{font-size:13px}.one nav{justify-content:space-between}.one #prev,.one #next,.one #scrub,.one #base-label,.one #slow,.one #plot,.one #comparison{display:none}
.words{max-height:315px;overflow:auto}.words td{font-family:ui-monospace,Consolas,monospace}.words th{top:0}.pixels{display:flex;gap:24px;align-items:flex-start;flex-wrap:wrap}.surface{position:relative;max-width:100%;flex:1 1 360px;min-width:0;overflow:hidden;background:#101823}.surface canvas{display:block;width:100%;max-height:384px;image-rendering:pixelated;cursor:crosshair}.surface canvas:focus-visible{outline:3px solid var(--orange);outline-offset:-3px}.cursor{position:absolute;border-radius:50%;transform:translate(-50%,-50%);width:13px;height:13px;pointer-events:none;border:2px solid #fff;box-shadow:0 0 0 1px #000,inset 0 0 0 1px #000}.sample{display:grid;gap:8px;flex:1 1 200px;max-width:360px;min-width:0}.sample pre{font-size:13px;line-height:1.5}.sample input{width:100%;padding:0}.sample output{color:var(--green)}#previews p{margin:8px 0 14px}#lanes>div{overflow:auto}
@media(max-width:750px){main{padding:15px}nav{position:static}section{padding:6px}table{font-size:12px}#cards{grid-template-columns:1fr 1fr}article{padding:10px}article strong{font-size:17px}}
__STYLE__
</style></head><body><main id="page">
<header><h1><span>XRack</span> · Render Graph Insights</h1><small id="summary"></small>
<div id="capture-tools" class="row">
 <button id="load-json" title="Append an XRack capture or history for comparison">Open JSON</button>
 <input id="file-json" type="file" multiple accept=".json,application/json" hidden>
 <button id="save-range">Export selection</button>
 <button id="save-svg">Save chart</button>
 <span id="file-status" role="status"></span>
</div></header>
<nav><button id="prev" aria-label="Previous frame">←</button><input type="range" id="scrub" min="0" aria-label="Select a frame"><button id="next" aria-label="Next frame">→</button>
<span id="counter"></span><label id="base-label">Baseline <select id="base"></select></label><button id="slow">Slowest frame</button><input id="search" type="search" placeholder="Find a pass, resource or variant" aria-label="Search"></nav>
<section id="plot"><div id="strip"></div></section><div id="badges"></div>
<div id="cards"></div><div id="issues"></div>
<div class="row section-head"><h2>Trace explorer</h2><select id="region" aria-label="Select a graph"></select><small id="source-name"></small></div>
<div id="regionInfo" class="muted"></div>
<section id="explore" aria-label="Interactive trace">
 <div class="row explore-tools">
   <div class="row domain-tabs" role="group" aria-label="Timeline">
     <button data-axis="gpu">GPU time</button><button data-axis="cpu">CPU time</button>
     <button data-axis="order">Pass order</button><button data-axis="memory">Memory</button>
   </div>
   <div class="row track-actions">
     <button id="zoom-out" title="Zoom out (−)" aria-label="Zoom out">−</button>
     <button id="zoom-in" title="Zoom in (+)" aria-label="Zoom in">+</button>
     <button id="zoom-selection" disabled>Zoom to range</button>
     <button id="fit" title="Show all (Home)">Fit</button>
     <button id="isolate" aria-pressed="false" title="Follow inputs and downstream consumers">Isolate chain</button>
     <button id="mark">Bookmark</button>
   </div>
 </div>
 <div class="explore-grid">
  <div id="track-area">
    <div id="track-head" class="row"></div>
    <div id="ruler"></div>
    <div id="viewport"><svg id="tracks" role="group" aria-label="Selectable timing and resource lanes" tabindex="0"></svg></div>
    <div class="row overview"><span id="zoom-level"></span><input type="range" id="pan" min="0" max="10000" aria-label="Pan timeline"><button id="clear-range" disabled>Clear range</button></div>
    <div id="range-info" aria-live="polite"></div>
    <div id="explore-legend" class="row"></div>
    <div id="guidance" class="muted">Drag to measure · Shift-drag to pan · Ctrl-scroll to zoom · Select a bar to inspect its inputs</div>
  </div>
  <aside id="trace-focus" aria-label="Current selection"></aside>
 </div>
 <div id="bookmarks" class="row" hidden></div>
</section>
<div id="tooltip" role="tooltip" hidden></div>
<details id="diff-panel" hidden>
 <summary>Graph changes <span id="diff-summary"></span></summary>
 <div id="diff-body"></div>
</details>
<div id="timed"><h2>GPU timeline</h2><small>All times are in microseconds. Overlapping intervals count once. Gaps may include synchronization, timestamp overhead or uninstrumented work.</small>
<section id="timeline"></section></div>
<div id="comparison"><h2>Frame comparison</h2><small>Passes match by domain, name and occurrence. Missing timings are shown as dashes.</small><section id="changes"></section></div>
<div id="previews" hidden></div>
<div id="lanes"></div>
<h2>Resource dependencies</h2>
<small>Graphs can share commands, so their memory totals overlap. The frame attachments graph includes observed attachments and registered reads and writes.</small>
<div id="path" class="row"></div><small class="legend"><b>Highlighted chain</b><span>W = dependency level</span><span>Dashed lines mark waits</span><span>Select a pass ID to inspect it</span></small>
<section id="map"></section><div id="focus"></div><section id="graph"></section>
<h2>Resource lifetimes</h2><small>Bars follow execution order. Blue marks imports, green marks temporary resources and orange marks exports. Slot numbers are local to the selected graph.</small>
<section id="memory"></section><section id="slots"></section>
<div id="policies"><h2>GPU specialization</h2><section id="feedback"></section></div>
<h2>Execution events</h2><section id="events"></section>
<div id="features"><h2>Render features</h2><section id="samples"></section></div>
<script id="data" type="application/json">__FRAMES__</script>
<script>
"use strict";
const $=id=>document.getElementById(id), data=JSON.parse($("data").textContent),frames=data.frames;
const el=(parent,tag,text,cls)=>{const node=document.createElement(tag);if(text!=null)node.textContent=String(text);if(cls)node.className=cls;parent.appendChild(node);return node};
const us=n=>n==null?"—":(n/1000).toFixed(2),bytes=n=>n==null?"—":n>=1048576?(n/1048576).toFixed(2)+" MiB":n>=1024?(n/1024).toFixed(1)+" KiB":n+" B";
const table=(id,headers,append=false)=>{const parent=typeof id==="string"?$(id):id;if(!append)parent.replaceChildren();const t=el(parent,"table"),h=el(t,"tr");headers.forEach(s=>el(h,"th",s));return values=>{const row=el(t,"tr");return values.map(v=>el(row,"td",v))}};
const bar=(cell,a,b,n,c="var(--green)")=>{const tr=el(cell,"span",null,"track"),v=el(tr,"i");v.style.left=(100*a/(n||1))+"%";v.style.width=(100*Math.max(0,b-a)/(n||1))+"%";v.style.background=c};
function details(parent,name,value){const box=el(parent,"details");el(box,"summary",name);el(box,"pre",JSON.stringify(value,null,2))}
const counter=$("counter"),scrub=$("scrub"),baseline=$("base"),pick=$("region");
let strips=[],maximum,graphInspect,displayedFrame;
__EXPLORER__
const explorer=createTraceExplorer();
installTraceFiles();
function diffRows(f){
 const times=new Map(),seen=new Map();
 for(const item of f?.timeline||[]){const k=JSON.stringify([item.domain,item.name]),i=(seen.get(k)||0)+1;seen.set(k,i);
 times.set(k+i,{name:item.name,domain:item.domain,i,ns:item.end_ns-item.start_ns})}
 return times
}
function compare(f,b,match){
 const prior=diffRows(b),next=diffRows(f),keys=new Set([...prior.keys(),...next.keys()]);
 const changes=[...keys].map(k=>{const a=prior.get(k),c=next.get(k);return {t:a||c,a:a?.ns,c:c?.ns,d:a&&c?c.ns-a.ns:null}});
 changes.sort((x,y)=>Math.abs(y.d||0)-Math.abs(x.d||0));
 const row=table("changes",["Domain","Pass","Baseline µs","Current µs","Change µs"]);
 changes.filter(v=>match(v.t.name)).forEach(v=>{const cells=row([v.t.domain,v.t.name+" #"+v.t.i,us(v.a),us(v.c),v.d==null?(v.a==null?"Added":"Removed"):(v.d>0?"+":"")+us(v.d)]);cells[4].className=v.d==null?"muted":v.d>0?"warn":v.d<0?"good":""})
}
function defaultGraph(f){
 const hasView=f.graphs.findIndex(g=>g.scope==="planned submission"&&g.plan.tasks.some(p=>/^view( [0-9]+)?\//.test(p.label)));
 if(hasView>=0)return hasView;
 const measured=f.graphs.findIndex(g=>g.scope==="frame attachments"&&g.plan.tasks.some(t=>t.gpu_ns!=null));
 if(measured>=0 && !f.graphs.some(g=>g.scope==="queue submission"))return measured;
 for(const scope of ["queue submission","native heap",f.events.find(v=>v.type==="display_plan")?.name,"frame attachments","planned submission"]){
    const i=f.graphs.findIndex(g=>g.scope===scope);if(i>=0)return i
 }
 return 0
}
function graphNames(graphs){
 const totals=new Map(),n=new Map();
 for(const g of graphs)totals.set(g.scope,(totals.get(g.scope)||0)+1);
 return graphs.map(g=>{
    const i=(n.get(g.scope)||0)+1;n.set(g.scope,i);
    return totals.get(g.scope)>1?g.scope+" · "+i+"/"+totals.get(g.scope):g.scope
 })
}
let focusKey="",focusId;
function dependencyMap(p,choose,match){
 const host=$("map"),title=$("path"),hot=p.metrics.path;
 host.replaceChildren();title.replaceChildren();
 if(!p.tasks.length)return ()=>{};
 const route=new Map(hot.tasks.map((k,i)=>[k,i]));
 const label=hot.work_ns==null?"Longest chain · "+route.size+" passes":(hot.groups.length?"Heaviest group chain · ":"Heaviest chain · ")+us(hot.work_ns)+" µs";
 const jump=el(title,"button",label);
 jump.onclick=()=>choose(hot.tasks.at(-1),true);
 el(title,"small",hot.work_ns==null?"Ranked by pass count. A complete matching timeline is unavailable.":hot.groups.length?"GPU groups "+hot.groups.join(" → ")+". A merged duration counts once. This sum can include overlapping work.":"Sum of pass durations on the highlighted dependency chain. Overlapping work can count twice.");
 if(p.tasks.length>512||p.tasks.reduce((s,a)=>s+a.dependencies.length,0)>4096){
   el(host,"small","Use the searchable task table for this large graph.");return ()=>{}
 }
 const points=new Map(),rows=new Map();
 let cols=0,height=0;
 const svg=(name,attrs)=>{
    const v=document.createElementNS("http://www.w3.org/2000/svg",name);for(const [k,val]of Object.entries(attrs))v.setAttribute(k,val);return v
 };
 for(const t of p.tasks){
   const level=t.dependencies.reduce((m,id)=>Math.max(m,1+(points.get(id)?.level??-1)),0);
   const order=rows.get(level)||0;rows.set(level,order+1);cols=Math.max(cols,level+1);height=Math.max(height,order+1);
   points.set(t.id,{level,order});
 }
 const field=el(host,"div",null,"field"),width=Math.max(host.clientWidth-28||660,cols*62),space=Math.min(124,width/cols),h=height*54+40;
 field.style.width=width+"px";field.style.height=h+"px";
 const drawing=svg("svg",{width,height:h,"aria-hidden":"true"});field.appendChild(drawing);
 for(const [wave,count] of rows){
    const tag=el(field,"small","W"+wave,"wave");
    tag.style.left=((wave+.5)*space)+"px";
 }
 const nodes=new Map();
 for(const t of p.tasks){
    const pt=points.get(t.id);
    pt.x=(pt.level+.5)*space;pt.y=33+54*(pt.order+.5);
    const btn=el(field,"button",t.id,"pass "+t.pipe.toLowerCase()+(route.has(t.id)?" route":""));
    btn.style.left=pt.x+"px";btn.style.top=pt.y+"px";btn.title=t.id+" · "+t.pipe+" on "+t.queue+" · "+t.label;
    if(t.gpu_ns!=null)btn.title+=" · "+us(t.gpu_ns)+" µs";
    btn.setAttribute("aria-label",btn.title);
    if(!match(t))btn.style.opacity=".38";
    btn.onclick=()=>choose(t.id,true);nodes.set(t.id,btn);
 }
 const links=[];
 for(const t of p.tasks){
   const b=points.get(t.id);
   for(const prev of t.dependencies){
     const a=points.get(prev);if(!a)continue;
     const x=a.x+18,y=a.y,x2=b.x-18,y2=b.y;
     const active=route.has(prev)&&route.get(prev)+1===route.get(t.id);
     const across=b.level-a.level>1&&y===y2;
     const turn=across?y-25:y;
     const path=across?"M"+x+" "+y+" Q"+(x+9)+" "+turn+" "+(x+24)+" "+turn+" H"+(x2-24)+" Q"+(x2-9)+" "+turn+" "+x2+" "+y2:
         "M"+x+" "+y+" C"+(x+15)+" "+y+" "+(x2-15)+" "+y2+" "+x2+" "+y2;
     const wire=svg("path",{d:path,
      "stroke-width":active?2:1.25,fill:"none",stroke:active?"var(--green)":"#4b6580"});
     if(t.waits.includes(prev))wire.setAttribute("stroke-dasharray","5 3");
     drawing.appendChild(wire);links.push({from:prev,to:t.id,wire,active})
   }
 }
 return (id,scroll)=>{
   for(const [k,button] of nodes){button.classList.toggle("chosen",id===k);button.setAttribute("aria-pressed",k===id?"true":"false");}
   for(const l of links){
      l.wire.setAttribute("stroke",id===l.from||id===l.to?"var(--orange)":l.active?"var(--green)":"#4b6580");
   }
   const active=points.get(id);
   if(scroll&&active){
      if(active.x<host.scrollLeft+25||active.x>host.scrollLeft+host.clientWidth-45)host.scrollLeft=Math.max(0,active.x-host.clientWidth/2);
      if(active.y<host.scrollTop+25||active.y>host.scrollTop+host.clientHeight-45)host.scrollTop=Math.max(0,active.y-host.clientHeight/2);
   }
 }
}

function graph(f,match){
 graphInspect=null;
 const index=+pick.value||0,g=f.graphs[index],p=g?.plan;
 for(const id of ["graph","memory","slots","focus","regionInfo","map","path"])$(id).replaceChildren();
 if(!p){$("regionInfo").textContent="No graph recorded for this frame";return}
 const n=p.tasks.length,stats=p.metrics;
 const observed=new Map(),timing=f.events.find(v=>v.type==="queues"&&v.timing_id===p.timing_id);
 if(timing)timing.commands.forEach((group,i)=>group.passes.forEach(id=>observed.set(id,[group,i+1])));
 const gpuTime=(t)=>{
    const measured=observed.get(t.id);if(!measured)return us(t.gpu_ns);
    const [v,i]=measured;return v.passes.length>1?"Group "+i:commandTime(v)
 };
 const phase={planned:"Before recording",observed:"Reconstructed from capture",submitted:"Submitted",region:"Region"}[g.phase];
 const groups=stats.recording_groups==null?"":" · "+stats.recording_groups+" possible recording groups";
 $("regionInfo").textContent=phase+" · "+n+" passes"+groups+" · "+p.culled.length+" culled · "+stats.transitions+" transitions · "+stats.waits+" waits · "+stats.aliases+" logical alias changes · "+stats.recorded+" pre-recorded · Logical read "+bytes(stats.read_bytes)+" · write "+bytes(stats.write_bytes);
 const resources=new Map(p.resources.map(v=>[v.id,v])),names=new Map(p.tasks.map(t=>[t.id,t.label]));
 const visible=t=>match(t.label)||t.uses.some(u=>match(resources.get(u.resource)?.label||""));
 const mark=dependencyMap(p,inspect,visible);
 graphInspect=inspect;
 const link=(element,id)=>{const b=el(element,"button",id+" · "+(names.get(id)||""));b.onclick=()=>inspect(id,true)};
 function inspect(id,scroll){
    const item=p.tasks.find(t=>t.id===id);if(!item)return;
    mark(id,scroll);focusId=id;focusKey=pick.selectedOptions[0]?.textContent;
    const panel=$("focus");panel.replaceChildren();el(panel,"h3",id+" · "+item.label+(item.gpu_ns==null?"":" · "+us(item.gpu_ns)+" µs"));
    if(observed.has(id)){
       const [v,number]=observed.get(id);
       el(panel,"small","GPU group "+number+" · "+v.queue+" queue · "+commandTime(v)+" µs"+(v.passes.length>1?" shared by passes "+v.passes.join(", "):""))
    }
    for(const [title,ids] of [["Dependencies",item.dependencies],["Consumers",p.tasks.filter(t=>t.dependencies.includes(id)).map(t=>t.id)],["Waits",item.waits]]){
        const row=el(panel,"div",null,"row");el(row,"span",title,"muted");ids.forEach(v=>link(row,v));if(!ids.length)el(row,"span","—")
    }
    el(panel,"small",(item.recorded?"Already recorded · ":"")+"Logical read "+bytes(item.read_bytes)+" · write "+bytes(item.write_bytes));
    if(item.causes.length){
        const reason=table(panel,["From","Dependency","Resource","Range","Payload"],true);
        for(const e of item.causes){
            const r=resources.get(e.resource);
            const row=reason(["",e.cause,r?.label??"—",r?e.start+" … "+e.end:"—",r?bytes(e.bytes):"—"]);
            link(row[0],e.source);
        }
    }
    const use=table(panel,["Resource","Access","Start","End","Slot","Discard"],true);
    item.uses.forEach(v=>{const r=resources.get(v.resource);use([r?.label,v.access,v.start,v.end,r?.slot??"External",item.discard.includes(v.resource)?"Yes":""])});
    details(panel,"Transitions",item.transitions);
    if(scroll)explorer.pass(id);
 }
 const pass=table("graph",["Pass","Pipeline","Queue","Wave","GPU µs","Dependencies","Waits","Uses","Transitions"]);
 p.tasks.filter(visible).forEach(t=>{
    const cells=pass(["",t.pipe,t.queue,t.wave,gpuTime(t),t.dependencies.join(", "),t.waits.join(", "),t.uses.length,t.transitions.length]);link(cells[0],t.id)
 });
 if(p.culled.length)details($("graph"),"Culled "+p.culled.length+" passes",p.culled);
 const mem=table("memory",["Resource","Slot","Payload","Lifetime"]);
 p.resources.filter(r=>match(r.label)||match(r.kind)).forEach(r=>{
    const row=mem(["",r.slot??(r.imported?"External":"Control"),bytes(r.bytes),""]);row[0].title=r.kind;
    el(row[0],"button",r.label).onclick=()=>{explorer.resource(r.id,true);$("explore").scrollIntoView({block:"center"})};
    bar(row[3],r.first,Math.min(r.last+1,n),n,r.imported?"var(--blue)":r.exported?"var(--orange)":"var(--green)")
 });
 el($("slots"),"span","Allocated "+bytes(p.allocated_bytes)+" · Logical "+bytes(p.logical_bytes)+" · Peak live "+bytes(stats.peak_live_bytes)+" · Baseline "+bytes(p.baseline_bytes),"chip");
 if(stats.slots.length){const row=table("slots",["Slot","Bytes","Resources in execution order"],true);
 stats.slots.forEach(v=>row([v.id,bytes(v.bytes),v.resources.map(i=>resources.get(i)?.label).join(" → ")]))}
 const current=p.tasks.find(t=>pick.selectedOptions[0]?.textContent===focusKey&&t.id===focusId&&visible(t))||p.tasks.find(visible);
 if(current)inspect(current.id,false);else el($("focus"),"small","No matching pass in this graph.");
}
// Texture previews are sampled bytes. Color controls never change the raw readout.
function texelReader(format,view){
 const u32=p=>view.getUint32(p,true);
 const fp=(v,m)=>{const e=v>>>m,f=v&((1<<m)-1);return e===31?(f?NaN:Infinity):((e?1:0)+f/(1<<m))*2**((e||1)-15)};
 if(format==="Rg11b10Ufloat")return p=>{const w=u32(p);return [fp(w&2047,6),fp(w>>>11&2047,6),fp(w>>>22,5)]};
 if(format==="Rgb9e5Ufloat")return p=>{const w=u32(p);return [0,9,18].map(b=>(w>>>b&511)*2**((w>>>27)-24))};
 if(format==="Rgb10a2Unorm"||format==="Rgb10a2Uint")return p=>{const w=u32(p);return [0,10,20,30].map(b=>{const max=b===30?3:1023;return (w>>>b&max)/(format.endsWith("Uint")?1:max)})};
 const parts=/^(R|Rg|Rgba|Bgra|Depth)(8|16|32)(Unorm|Snorm|Uint|Sint|Float)(?:Srgb)?$/.exec(format);
 if(!parts)return null;
 const [,order,bits,type]=parts,n=order==="Depth"?1:order.length;
 const scalar=p=>{
    if(type==="Float"){
       if(bits==="32")return view.getFloat32(p,true);
       const v=view.getUint16(p,true);return (v&32768?-1:1)*fp(v&32767,10)
    }
    const v=view[(type.startsWith("S")?"getInt":"getUint")+bits](p,true);
    return type==="Unorm"?v/(2**bits-1):type==="Snorm"?Math.max(-1,v/(2**(bits-1)-1)):v
 };
 return p=>Array.from({length:n},(_,i)=>scalar(p+(order==="Bgra"?[2,1,0,3][i]:i)*bits/8));
}
function previewBuffer(node,v,view){
 el(node,"p",bytes(view.byteLength)+" shown of "+bytes(v.bytes)+" · Little-endian words","muted");
 const list=el(node,"div",null,"words"),row=table(list,["Byte offset","Memory order","u32","i32","f32"]);
 for(let i=0;i<view.byteLength;i+=4){
    const complete=i+4<=view.byteLength;
    row([v.offset+i,v.hex.slice(i*2,i*2+8).match(/../g).join(" "),complete?view.getUint32(i,true):"—",complete?view.getInt32(i,true):"—",complete?view.getFloat32(i,true).toPrecision(7):"—"])
 }
}
function previewTexture(node,v,view){
 const read=texelReader(v.format,view),w=Math.ceil(v.width/v.step),h=Math.ceil(v.height/v.step);
 el(node,"p",v.format+" · "+v.width+" × "+v.height+" · Mip "+v.mip+" · Layer "+v.layer+(v.step>1?" · Step "+v.step+" pixels":" · Full resolution"),"muted");
 if(!read||w*h*v.texel!==view.byteLength||w>256||h>256){el(node,"small","No decoder available. Showing up to 256 bytes in memory order.");el(node,"pre",v.hex.slice(0,512));return}
 const content=el(node,"div",null,"pixels"),frame=el(content,"div",null,"surface"),canvas=el(frame,"canvas"),cursor=el(frame,"span",null,"cursor");
 frame.style.maxWidth="min(100%, "+Math.round(384*w/h)+"px)";canvas.width=w;canvas.height=h;canvas.tabIndex=0;canvas.setAttribute("aria-label","Pixel values. Use arrow keys to inspect neighboring samples.");
 const ctx=canvas.getContext("2d"),image=ctx.createImageData(w,h),controls=el(content,"div",null,"sample");
 const channel=el(controls,"select");channel.setAttribute("aria-label","View channel");
 el(channel,"option","Composite").value=-1;
 read(0).forEach((_,i)=>el(channel,"option","RGBA"[i]+" channel").value=i);
 const label=el(controls,"label","Exposure "),ev=el(label,"output","0 EV"),gain=el(controls,"input");gain.type="range";gain.min=-32;gain.max=12;gain.step=1;gain.value=0;gain.setAttribute("aria-label","Exposure in stops");
 const reset=el(controls,"button","Reset view"),info=el(controls,"pre");
 el(controls,"small","Move the pointer or use the arrow keys. Readouts use the original data. Magenta marks non-finite values.");
 function paint(){
   ev.textContent=gain.value+" EV";
   for(let i=0;i<w*h;i++){
     const a=read(i*v.texel);
     const c=+channel.value,color=c>=0?[a[c],a[c],a[c]]:a.length===1?[a[0],a[0],a[0]]:[a[0],a[1],a[2]??0];
     const ok=color.every(Number.isFinite);
     for(let k=0;k<3;k++)image.data[4*i+k]=ok?255*color[k]*2**(+gain.value):(k===1?0:255);
     image.data[4*i+3]=255
   }
   ctx.putImageData(image,0,0)
 }
 let x=w>>1,y=h>>1;
 function point(a,b){
   x=Math.max(0,Math.min(w-1,Math.floor(a)));y=Math.max(0,Math.min(h-1,Math.floor(b)));
   cursor.style.left=100*(x+.5)/w+"%";cursor.style.top=100*(y+.5)/h+"%";
   const index=(y*w+x)*v.texel,lines=read(index).map((n,i)=>"RGBA"[i]+"   "+(Number.isFinite(n)?+n.toPrecision(8):String(n)));
   info.textContent="("+x*v.step+", "+y*v.step+")\n"+lines.join("\n")+"\n"+v.hex.slice(2*index,2*(index+v.texel)).match(/../g).join(" ");
   canvas.setAttribute("aria-description",info.textContent);
 }
 const hover=e=>{const r=canvas.getBoundingClientRect();point((e.clientX-r.left)*w/r.width,(e.clientY-r.top)*h/r.height)};
 canvas.onpointermove=hover;canvas.onpointerdown=hover;
 canvas.onkeydown=e=>{const dir={ArrowLeft:[-1,0],ArrowUp:[0,-1],ArrowRight:[1,0],ArrowDown:[0,1]}[e.key];if(dir){e.preventDefault();e.stopPropagation();point(x+dir[0],y+dir[1])}};
 channel.onchange=paint;gain.oninput=paint;reset.onclick=()=>{gain.value=0;channel.value=-1;paint();point(w>>1,h>>1)};paint();point(x,y)
}
let currentPreview;
function previews(f){
 const panel=$("previews"),items=f.previews;
 panel.replaceChildren();panel.hidden=!items?.length;if(panel.hidden)return;
 el(panel,"h2","Resource versions");
 const section=el(panel,"section"),picker=el(section,"select");picker.setAttribute("aria-label","Resource and producing pass");
 const body=el(section,"div");
 items.forEach((v,i)=>el(picker,"option",v.label+" · after "+v.after+" "+v.pass).value=i);
 picker.selectedIndex=Math.max(0,items.findIndex(v=>v.download===currentPreview));
 picker.onchange=()=>{
    const v=items[+picker.value];currentPreview=v.download;body.replaceChildren();
    const view=new DataView(Uint8Array.from(v.hex.match(/../g)||[],s=>parseInt(s,16)).buffer);
    if(v.kind==="buffer")previewBuffer(body,v,view);else previewTexture(body,v,view)
 };picker.onchange()
}
function commandTime(v){return v.end_ns===v.start_ns?"< tick":us(v.end_ns-v.start_ns)}
function commandGroups(section,f,timing,match){
 if(timing.command_error)el(section,"p","Command timing unavailable · "+timing.command_error,"warn");
 if(!timing.commands.length)return;
 const index=f.graphs.findIndex(g=>g.plan.timing_id===timing.timing_id);
 if(index<0){el(section,"p","Unmatched submission · "+timing.timing_id,"warn");return}
 const row=table(section,["GPU group","Queue","Logical passes","Start µs","Group µs","Timeline"],true);
 const groups=section.lastElementChild;groups.classList.add("commands");
 for(const [i,group] of timing.commands.entries()){
    if(!group.labels.some(match)&&!match(group.queue)&&!match(group.pipe))continue;
    const cells=row([i+1,group.queue,"",us(group.start_ns),commandTime(group),""]);
    const links=el(cells[2],"div",null,"row");
    for(const [j,id] of group.passes.entries()){
       const b=el(links,"button",id+" · "+group.labels[j]);
       b.onclick=()=>{
         pick.selectedIndex=index;focusId=id;focusKey=pick.selectedOptions[0].textContent;
         $("search").value="";show();$("focus").scrollIntoView({block:"center"})
       };
    }
    if(group.end_ns>group.start_ns)bar(cells[5],group.start_ns,group.end_ns,timing.gpu_ns,group.queue==="Compute"?"var(--blue)":"var(--green)")
 }
 el(section,"small","One duration per physical group. Merged passes share a timestamp pair. Uninstrumented callbacks are omitted.")
}
function events(f,match){
 const lanes=$("lanes"),panel=$("events");lanes.replaceChildren();panel.replaceChildren();
 if(!f.events.length)el(panel,"small","No execution events");
 for(const v of f.events){
    if(v.type==="queues"){
       el(lanes,"h2","Queue timing · "+v.policy+" · #"+v.timing_id);const s=el(lanes,"section");
       const plan=f.events.find(p=>p.type==="queue_plan"&&p.timing_id===v.timing_id);
       if(plan){
          const row=table(s,["Interval","Prelude","Producers","Graphics","Join at","Tail"],true);
          for(const [i,phase] of plan.segments.entries())row([i+1,...["prelude","producers","graphics","joins","tail"].map(k=>phase[k].join(", ")||"—")]);
       }
       el(s,"small","Span "+us(v.gpu_ns)+" µs · Overlap "+us(v.overlap_ns)+" µs. Overlap can include stalls.");
       const row=table(s,["Interval","Queue or phase","Time µs","Timeline"],true);
       for(const [i,window] of v.intervals.entries()){
          for(const [name,span,color] of [["Compute",window.compute,"--blue"],["Graphics prefix",window.graphics,"--green"],["Join window",window.join,"--orange"]]){
             if(span[1]>span[0])bar(row([i+1,name,us(span[1]-span[0]),""])[3],span[0],span[1],v.gpu_ns,"var("+color+")")
          }
       }
       commandGroups(s,f,v,match)
    }
    let title=v.type;
    if(v.type==="heap"){
       title=v.backend+" · Native heap "+bytes(v.before)+" → "+bytes(v.after)+" · "+v.switches.filter(x=>x.split).length+" split barriers · "+bytes(v.recycled_bytes)+" recycled";
       if(v.buffers.length){
          const buffers=el(lanes,"section");
          el(buffers,"h3","Buffer packing · "+bytes(v.buffer_before)+" → "+bytes(v.buffer_after));
          const row=table(buffers,["Backing","Slot","Lifetime","Alignment","Offset","Size","Memory range"],true);
          const cap=new Map();for(const b of v.buffers)cap.set(b.backing,Math.max(cap.get(b.backing)||0,b.offset+b.bytes));
          for(const b of v.buffers){
             const c=row([b.backing,b.slot,b.first+" – "+b.last,bytes(b.alignment),bytes(b.offset),bytes(b.bytes),""]);
             bar(c[6],b.offset,b.offset+b.bytes,cap.get(b.backing),b.offset?"var(--blue)":"var(--green)")
          }
       }
       if(v.slots.length){
          el(lanes,"h2",title);
          const group=new Map();
          for(const s of v.slots)group.set(s.heap,Math.max(group.get(s.heap)||0,s.offset+s.bytes));
          const cells=table(lanes,["Heap","Slot","Format","Lifetime","Offset","Size","Memory range"],true);
          for(const s of v.slots){
             const c=cells([s.heap,s.slot,s.format+" ×"+s.samples+(s.mips>1||s.layers>1?" · "+s.mips+" mips × "+s.layers+" layers":""),s.first+" – "+s.last,bytes(s.offset),bytes(s.bytes),""]);
             bar(c[6],s.offset,s.offset+s.bytes,group.get(s.heap),s.offset?"var(--blue)":"var(--green)");
             c[6].title=s.offset+" – "+(s.offset+s.bytes)+" B · Alignment "+bytes(s.alignment);
          }
          const change=table(lanes,["Previous slot","Next slot","Last use","Release after","Acquire before","Barrier"],true);
          for(const edge of v.switches)change([edge.from,edge.to,edge.last_use,edge.release,edge.acquire,edge.split?"Split":"Immediate"]);
       }
    }
    if(v.type==="scene_recording")title="Scene · "+v.commands+" packets · "+v.buffers+" buffers · "+v.batches+" batches · "+v.swaps.length+" swaps";
    if(v.type==="schedule_trial"){
       title="Compute set "+(v.variant+1)+" · "+v.probe+" · tasks "+v.compute.join(", ");
    }
    if(v.type==="xrg_variant"){
       title="XRG candidate · "+v.order.length+" tasks · "+bytes(v.allocated_bytes)+" storage · "+v.waits+" waits";
    }
    if(v.type==="xrg_storage_bound")title="Precompiled XRG · "+v.order.length+" tasks · "+bytes(v.baseline_bytes)+" → "+bytes(v.allocated_bytes)+" · Minimum storage proven";
    if(v.type==="xrg_recording")title=v.scope+" · "+v.movable.length+" movable tasks · "+(v.reordered?"Reordered":"Order retained")+" · "+v.slots+" slots";
    if(v.type==="graph_setup")title="Background setup · "+us(v.cpu_ns)+" µs · "+(v.success?"Ready":"Failed");
    if(v.type==="replay")title="Replay · "+v.policy+" · "+v.order.length+" tasks · "+v.inputs+" imports";
    if(v.type==="deferred_bloom")title="Window Bloom · "+v.draws+" deferred draws";
    if(v.type==="queue_plan"){
       title=v.policy+(v.timing_id?" · #"+v.timing_id:"")+" · "+v.compute_candidates.length+" compute candidates · "+bytes(v.staging_bytes)+" private"+(v.skipped_setup?" · Stable primary schedule":"");
       const panel=el(lanes,"div");el(panel,"h2",title);
       if(v.independent&&v.private_views.length){
          const view=table(panel,["Interval","Resource","Start","End (exclusive)","Private payload"],true);
          for(const s of v.private_views)view([s.interval+1,s.resource,s.start,s.end,bytes(s.bytes)]);
       }
       if(v.independent&&v.indirect_checks)el(panel,"p",v.indirect_checks+" validated indirect argument blocks");
       if(v.independent&&v.published.length)el(panel,"p","Published resource IDs · "+v.published.join(", "));
       if(v.image_edges.length){
          const edge=table(panel,["Private image","Producer","Next use","Transition"],true);
          for(const [id,src,dst,needed,split] of v.image_edges)edge([id,src,dst,split?"Split":needed?"Immediate":"Read layout retained"]);
       }
       if(v.vulkan_families)el(panel,"small","Vulkan families · graphics "+v.vulkan_families[0]+" / compute "+v.vulkan_families[1]);
       if(v.independent)el(panel,"p","Fork after · "+v.forks.map(id=>id??"start").join(", ")+" · Private slot reuse "+bytes(v.logical_staging_bytes-v.staging_bytes));
       const row=table(panel,["Primary → compute","Compute → primary","Read directly","Internal reads","Join points"],true);
       row([bytes(v.input_bytes),bytes(v.return_bytes),bytes(v.direct_bytes),v.internal_reads,v.independent?v.joins.map(item=>item[0]+" ("+item[1]+")").join(", ")||"—":"—"]);
    }
    if(v.type==="queue_search")title="Graph schedule · "+(v.cached?"Reused":"Compiled")+" · "+us(v.elapsed_ns)+" µs CPU · "+v.chosen.length+" of "+v.candidates.length+" selected · "+bytes(v.serial_bytes)+" → "+bytes(v.selected_bytes);
    if(v.type==="rejected_clock")title="Timing rejected · #"+v.timing_id+" · "+v.reason;
    if(v.type==="queue_fallback")title="Primary queue fallback · "+v.reason;
    if(v.type==="recording"||v.type==="preparation"){
       title="CPU · "+v.mode+" · "+v.threads+(v.threads===1?" thread":" threads")+" · "+us(v.elapsed_ns)+" µs";
       const group=el(lanes,"section");el(group,"h3",title);
       el(group,"small","Times are relative to this group. Thread numbers are local. Command ranges exclude their end.");
       const row=table(group,["Job","Thread","Range","Start µs","Time µs","CPU timeline"],true);
       for(const [i,span] of v.spans.entries()){
          const [a,b]=v.ranges[i];
          bar(row([span.name??i+1,span.worker+1,a+" – "+b,us(span.start_ns),us(span.end_ns-span.start_ns),""])[5],
            span.start_ns,span.end_ns,v.elapsed_ns,span.worker%2?"var(--blue)":"var(--green)")
       }
    }
    if(v.type==="shader_ir")title="Compute IR · "+(v.ready?v.hit?"Cache hit":"Validated":"Invalid")+" · "+bytes(v.bytes)+" source";
    if(v.type==="native_sampler")title="Sampler state · "+(v.ready?v.hit?"Cache hit":"Built":"Unavailable")+" · "+v.bindings+" bindings";
    if(v.type==="native_pipeline")title="Compute pipeline · "+(v.ready?v.hit?"Cache hit":"Built":"Unavailable")+" · "+v.bindings+" bindings";
    if(v.type==="inspection")title="Resource probes · "+v.copies+" copies · "+v.fills+" fills"+(v.isolated?" · Aliasing disabled":"");
    if(v.type==="transfer_batch")title="Transfers · "+v.uploads+" uploads ("+bytes(v.upload_bytes)+") · "+v.downloads+" downloads ("+bytes(v.download_bytes)+")";
    if(v.type==="batch")title="Pass batching · "+v.logical+" → "+v.physical;
    if(v.type==="decision")title=v.family+" · "+v.outcome;
    if(v.type==="fusion")title=v.name+" · "+v.before+" → "+v.after+(v.row_bytes?" · "+bytes(v.row_bytes)+" intermediate rows removed":"");
    if(v.type==="submission_plan")title=(v.worker?"Window":"Offscreen")+" submission · "+(v.cached?"Reused":"Compiled")+" · mask "+v.mask;
    if(v.type==="forward_plan")title="Forward · "+(v.cached?"Reused":"Compiled")+(v.geometry_first?" · geometry first":"")+(v.ao_first?" · early AO":"");
    if(v.type==="shadow_bindings")title="Shadow atlas · "+v.layers+" layers · "+v.writes+" updated ranges · "+bytes(v.packed_bytes)+" packed";
    if(v.type==="highlight_plans")title="Bloom and flare · "+v.variants+" prepared layouts";
    if(v.type==="display_handoff")title="Display · "+(v.deferred?"Deferred to window worker":v.tracked?"Recorded in viewport":"Opaque boundary")+(v.timing?" · Timed scope":"");
    if(v.type==="submission_error")title="Submission validation · "+v.reason;
    if(v.type==="display_plan")title=v.name+" · "+(v.cached?"Reused":"Compiled")+" · "+bytes(v.bytes)+" planned reuse";
    if(v.type==="handoff")title=v.name+" · "+bytes(v.bytes)+" reused";
    if(v.type==="coverage_recording")title=(v.parallel?"Parallel":"Serial")+" atlas recording · "+us(v.total_cpu_ns)+" µs CPU";
    if(v.type==="schedule_decision")title=(v.reverted?"Restored prior order":"Accepted schedule")+" · median "+v.median_ns.map(us).join(" → ")+" µs · upper sample "+v.upper_ns.map(us).join(" → ")+" µs";
    if(v.type==="schedule_replay")title="Saved schedule · "+v.phase;
    details(panel,title,v);
 }
}
function show(graphIndex){
 const i=+scrub.value,f=frames[i];if(!f){counter.textContent="No frames";return}
 const b=frames[+baseline.value<0?i-1:+baseline.value],needle=$("search").value.toLowerCase(),match=x=>String(x).toLowerCase().includes(needle);
 strips.forEach((el,k)=>el.classList.toggle("active",i===k));counter.textContent="Frame "+f.id+" · "+(i+1)+"/"+frames.length;
 $("badges").textContent=f.joint_replay?"Joint replay · "+f.joint_replay:f.joint_trial?"Joint trial · "+f.joint_trial:"";
 const p=f.screen_pso,d=f.gpu&&b?.gpu?f.gpu.elapsed_ns-b.gpu.elapsed_ns:null;
 $("timed").hidden=!f.timeline.length;
 $("comparison").hidden=!b||!b.timeline.length||!f.timeline.length;
 $("policies").hidden=!f.feedback.length;
 $("features").hidden=!f.samples.length;
 const cards=$("cards");cards.replaceChildren();
 if(!f.gpu){
    const main=f.graphs[defaultGraph(f)];
    const ps=f.events.find(v=>v.type==="pso"),heap=f.events.find(v=>v.type==="heap");
    if(main)for(const [name,value] of [["Graphs",f.graphs.length],["Passes · "+main.scope,main.plan.tasks.length],["Resources",main.plan.resources.length],["Pipeline creations",ps?.creations??"—"],[heap?"Heap saved":"Transitions",heap?bytes(heap.before-heap.after+heap.buffer_before-heap.buffer_after):main.plan.metrics.transitions]]){
       const card=el(cards,"article");el(card,"small",name);el(card,"strong",value)
    }
 }else
 for(const [name,value] of [["GPU span µs",us(f.gpu?.elapsed_ns)],["Change from baseline µs",(d>0?"+":"")+us(d)],["Unlabelled µs",us(f.gpu?.unlabelled_ns)],["Longest gap µs",us(f.gpu?.largest_gap_ns)],["Lighting PSO hits",p?p.cached+" / "+p.draws:"—"],["Cold / late lighting PSOs",p?p.cold+" / "+p.late:"—"]]){
   if(value==="—")continue;const card=el(cards,"article");el(card,"small",name);el(card,"strong",value)
 }
 $("issues").replaceChildren();if(f.pending_timings)el($("issues"),"p","Queue samples pending · "+f.pending_timings,"warn");if(f.pending_workers)el($("issues"),"p","Unreported window jobs · "+f.pending_workers,"warn");for(const msg of f.issues)el($("issues"),"p",msg,"bad");
 const row=table("timeline",["Domain","Pass","Duration µs","Timeline"]);
 const end=Math.max(1,...f.timeline.map(t=>t.end_ns));
 f.timeline.filter(t=>match(t.name)||match(t.domain)).forEach(t=>bar(row([t.domain,t.name,us(t.end_ns-t.start_ns),""])[3],t.start_ns,t.end_ns,end));
 compare(f,b,match);events(f,match);previews(f);
 const selected=Number.isInteger(graphIndex)?graphIndex:displayedFrame?relatedGraph(displayedFrame,f,pick.selectedIndex):-1;
 displayedFrame=f;
 pick.replaceChildren();
 const labels=graphNames(f.graphs);
 labels.forEach((label,k)=>el(pick,"option",label).value=k);
 pick.selectedIndex=f.graphs[selected]?selected:defaultGraph(f);
 graph(f,match);
 $("source-name").textContent=sources.get(f)||"";
 explorer.refresh(f,b,match);
 const fb=table("feedback",["Family","Variant","State","Kernel / frame µs","Accepted / rejected / vetoed / retested"]);
 f.feedback.filter(v=>match(v.family)||match(v.program)).forEach(v=>{const cells=fb([v.family,v.program,v.warming?"Warming up":v.restored?"Restored":v.settled?"Settled":"Measuring",us(v.kernel_ns)+" / "+us(v.frame_ns),[v.samples,v.rejected,v.frame_vetoes,v.retests].join(" / ")]);cells[0].title=v.workload});
 const samples=table("samples",["View","Feature","Path","CPU µs","GPU µs","Pass","Allocation"]);
 f.samples.filter(v=>match(v.name)).forEach(v=>samples([v.view,v.name,v.route,us(v.cpu_ns),us(v.gpu_ns),v.passes??"—",bytes(v.allocated_bytes)]))
}
$("prev").onclick=()=>{scrub.stepDown();show()};$("next").onclick=()=>{scrub.stepUp();show()};
$("slow").onclick=()=>{const i=frames.findIndex(v=>v.gpu?.elapsed_ns===maximum);if(i>=0){scrub.value=i;show()}};
document.onkeydown=e=>{if(e.defaultPrevented||["INPUT","SELECT","TEXTAREA"].includes(e.target?.tagName)||e.ctrlKey||e.altKey||e.metaKey)return;if(e.key==="ArrowLeft"||e.key==="ArrowRight"){e.preventDefault();$(e.key==="ArrowLeft"?"prev":"next").onclick()}};
scrub.oninput=show;baseline.onchange=show;pick.onchange=show;$("search").oninput=show;setupFrames();show();
</script></main></body></html>"###;
