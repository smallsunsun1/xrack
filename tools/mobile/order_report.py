"""Build a portable, offline comparison of two Order Desk frame captures."""

import json
from collections.abc import Callable
from pathlib import Path


def write_report(
    root: Path, target: Path, parse: Callable[[str], list[dict[str, int]]], rounds: int
) -> None:
    if not 1 <= rounds <= 50:
        raise ValueError("Expected 1 to 50 pairs of captures")
    data: dict[str, dict[str, list[list[dict[str, int]]]]] = {}
    for platform in ("android", "ios"):
        data[platform] = {}
        for version in ("base", "fast"):
            data[platform][version] = [
                parse((root / f"{version}-{platform}-{n}.csv").read_text())[8:]
                for n in range(1, rounds + 1)
            ]
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(
        TEMPLATE.replace("DATA_HERE", json.dumps(data, separators=(",", ":")))
    )


TEMPLATE = """<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>XRack · Mobile frame timings</title>
<style>
*{box-sizing:border-box}body{font:15px/1.65 system-ui,sans-serif;background:#f3f6fa;color:#12233d;margin:0}
main{max-width:1120px;margin:auto;padding:32px 5%}header{letter-spacing:2px;color:#2e61b9;font-weight:750}
h1,h2{line-height:1.2;margin:16px 0}h1{font-size:clamp(24px,4vw,38px)}h2{font-size:20px}
section,.card{background:white;padding:20px;border:1px solid #dfe5ec;border-radius:14px;margin-top:16px;overflow:auto}
.stats{display:grid;gap:12px;grid-template-columns:repeat(auto-fit,minmax(195px,1fr))}
small,p{color:#53657b}small{font-size:13px}.num{font-size:24px;font-weight:700;white-space:nowrap}
button,select{font:inherit;border:1px solid #bccadd;border-radius:7px;padding:5px 12px;color:inherit;background:white;cursor:pointer}
button[aria-pressed=true]{color:white;background:#183861;border-color:#183861}
nav{display:flex;align-items:center;gap:10px;flex-wrap:wrap;margin:20px 0 4px}
table{width:100%;border-collapse:collapse;white-space:nowrap}td,th{text-align:right;border-bottom:1px solid #ebeff5;padding:7px 10px;font-variant-numeric:tabular-nums}td:first-child,th:first-child{text-align:left}
.line{display:grid;grid-template-columns:48px 1fr 78px;gap:10px;align-items:center;margin:12px 0}
.track{display:flex;height:24px;background:#f2f5fa;border-radius:4px;overflow:hidden}
dot-mark{display:inline-block;width:11px;height:11px;border-radius:3px;margin-right:8px}
.legend{display:flex;gap:8px 15px;flex-wrap:wrap;font-size:13px}
input{width:100%;accent-color:#126f73}.note{border-left:4px solid #34766f;padding-left:12px}
</style>
<main><header>XRACK / ORDER DESK</header>
<h1>Where does the time go when reopening an order?</h1>
<p>Each run alternates between opening the order and returning for 72 steps in an emulator window. The first eight steps warm up the app. Each step checks the stack depth and waits for a new submission. Both platforms use the embedded interpreter.</p>
<nav><button id="android">Android</button><button id="ios">iOS</button>
<label>Run <select id="run"><option value="-1">All</option></select></label>
<label>Action <select id="op"><option value="-1">Open and back</option><option value="0">Open</option><option value="1">Back</option></select></label></nav>
<div class="stats" id="stats"></div>
<section><h2>Mean frame time</h2><div id="bars"></div><div class="legend" id="legend"></div>
<p class="note">Reading temporary rows subscribed to objects that lived for only one evaluation. Dropping those objects triggered repeated evaluation and layout. The fix tracks the actual model and mounted rows. Bars use the same scale for mean time per stage.</p></section>
<section><h2>Time by stage in milliseconds</h2><div id="timings"></div></section>
<section><h2>Inspect a single action</h2><small id="where"></small><input id="frame" type="range" min="0" value="0" aria-label="Select action"><div id="trace"></div>
<small>Action callbacks are timed separately from display frames. Queue time until the next display callback is excluded.</small></section>
<p>Timing starts at the display callback and includes synchronous waits. Submission and presentation measure CPU API calls. GPU execution, vertical sync and display latency require separate measurements. Stage times are exclusive. Nearest-rank P95 values cannot be added.</p></main>
<script>
const data=DATA_HERE
const cols=['scene','layout','acquire','paint','encode','submit','present','bridge','host']
const names=['Scene update','Layout','Acquire texture','Prepare draw','Encode','Submit','Present','Native bridge','Host sync']
const colors=['#5276c9','#168879','#edab45','#9a64d2','#dd6e65','#526c88','#8a9054','#48a6d1','#965b6d']
const el=id=>document.getElementById(id),ms=n=>n.toFixed(3),mean=a=>a.reduce((s,x)=>s+x,0)/a.length
function stat(a,c){const b=a.map(r=>r[c+'_ns']/1e6).sort((x,y)=>x-y),n=b.length
return {avg:mean(b),p50:(b[Math.floor((n-1)/2)]+b[Math.floor(n/2)])/2,p95:b[Math.ceil(.95*n)-1],max:b[n-1],over:b.filter(x=>x>1000/60).length}}
const mark=i=>'<dot-mark style="background:'+colors[i]+'"></dot-mark>'+names[i]
function bars(groups){const m=Math.max(.000001,...groups.map(g=>g.reduce((s,v)=>s+v,0)))
return groups.map((values,j)=>'<div class="line"><strong>'+['Before','After'][j]+'</strong><div class="track">'+values.map((v,i)=>'<div style="background:'+colors[i]+';width:'+100*v/m+'%" title="'+names[i]+' '+ms(v)+' ms"></div>').join('')+'</div><strong>'+ms(values.reduce((s,v)=>s+v,0))+' ms</strong></div>').join('')}
let platform='android',groups=[]
data.ios.base.forEach((_,i)=>el('run').add(new Option('Run '+(i+1)+'',i)))
el('legend').innerHTML=cols.map((_,i)=>'<span>'+mark(i)+'</span>').join('')
function inspect(){
 const j=+el('frame').value,a=groups.map(g=>g[j]),r=a[0]
 el('where').textContent='Run '+r.run+' · Step '+(r.step+1)+' · '+(r.step%2?'Back':'Open order 57')+' · Callback '+a.map(x=>ms(x.action_ns/1e6)).join(' → ')+' ms'
 el('trace').innerHTML=bars(a.map(x=>cols.map(c=>x[c+'_ns']/1e6)))+'<div class="legend">'+cols.map((c,i)=>'<span>'+mark(i)+' '+a.map(x=>ms(x[c+'_ns']/1e6)).join(' → ')+'</span>').join('')+'</div>'
}
function draw(){
 for(const p of ['ios','android'])el(p).setAttribute('aria-pressed',String(p===platform))
 const run=+el('run').value,op=+el('op').value
 groups=['base','fast'].map(v=>data[platform][v].flatMap((rows,i)=>run<0||run===i?rows.map(r=>({...r,run:i+1})):[]).filter(r=>op<0||r.step%2===op))
 const ts=groups.map(g=>stat(g,'total')),pair=k=>ts.map(t=>ms(t[k])).join(' → ')
 el('stats').innerHTML=[['Median · ms',pair('p50')],['P95 · ms',pair('p95')],['Samples over 16.67 ms',ts.map(t=>t.over+' / '+groups[0].length).join(' → ')],['P95 reduction',((1-ts[1].p95/ts[0].p95)*100).toFixed(1)+'%']].map(([k,v])=>'<div class="card"><small>'+k+'</small><div class="num">'+v+'</div></div>').join('')
 el('bars').innerHTML=bars(groups.map(g=>cols.map(c=>stat(g,c).avg)))
 el('timings').innerHTML='<table><thead><tr><th>Stage</th><th>Old P50</th><th>New P50</th><th>Old P95</th><th>New P95</th></tr></thead><tbody>'+[...cols,'total','action'].map((c,i)=>{
 const s=groups.map(g=>stat(g,c));return '<tr><td>'+(i<9?mark(i):i===9?'Total display callback':'Action callback (separate)')+'</td>'+['p50','p95'].flatMap(k=>s.map(t=>'<td>'+ms(t[k])+'</td>')).join('')+'</tr>'}).join('')+'</tbody></table>'
 el('frame').max=groups[0].length-1;el('frame').value=groups[0].findIndex(r=>r.total_ns===Math.max(...groups[0].map(t=>t.total_ns)));inspect()
}
for(const p of ['android','ios'])el(p).onclick=()=>{platform=p;draw()}
el('run').onchange=el('op').onchange=draw;el('frame').oninput=inspect;draw()
</script></html>"""
