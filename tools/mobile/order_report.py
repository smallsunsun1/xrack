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
<html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>XRack · 移动端帧分析</title>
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
<h1>重复打开同一订单，时间花在哪里？</h1>
<p>每轮在真实模拟器窗口中连续打开和返回 72 次，剔除前 8 次预热。每步都核对栈深度并等待一次新提交。两端均为嵌入式解释器。</p>
<nav><button id="android">Android</button><button id="ios">iOS</button>
<label>轮次 <select id="run"><option value="-1">全部</option></select></label>
<label>操作 <select id="op"><option value="-1">打开与返回</option><option value="0">打开</option><option value="1">返回</option></select></label></nav>
<div class="stats" id="stats"></div>
<section><h2>每帧平均耗时</h2><div id="bars"></div><div class="legend" id="legend"></div>
<p class="note">临时行读取订阅了只存在于当次求值的对象。对象释放后触发重复求值和布局。修复保留真实模型与挂载行的依赖。色块按相同尺度显示各阶段的平均时间。</p></section>
<section><h2>各阶段耗时 · 毫秒</h2><div id="timings"></div></section>
<section><h2>检查单次操作</h2><small id="where"></small><input id="frame" type="range" min="0" value="0" aria-label="选择操作"><div id="trace"></div>
<small>操作回调与显示帧单独计时。这里不包含操作到下一次显示回调之间的排队时间。</small></section>
<p>计时从宿主进入显示回调开始，覆盖同步等待。提交与呈现列记录 CPU 侧 API 调用，不能解释为 GPU 执行时间、垂直同步等待或真实上屏时间。阶段采用互斥计时，P95 依最近秩计算，各阶段 P95 不可相加。</p></main>
<script>
const data=DATA_HERE
const cols=['scene','layout','acquire','paint','encode','submit','present','bridge','host']
const names=['场景更新','布局','取纹理','绘制准备','命令编码','队列提交','请求呈现','原生桥接','宿主同步']
const colors=['#5276c9','#168879','#edab45','#9a64d2','#dd6e65','#526c88','#8a9054','#48a6d1','#965b6d']
const el=id=>document.getElementById(id),ms=n=>n.toFixed(3),mean=a=>a.reduce((s,x)=>s+x,0)/a.length
function stat(a,c){const b=a.map(r=>r[c+'_ns']/1e6).sort((x,y)=>x-y),n=b.length
return {avg:mean(b),p50:(b[Math.floor((n-1)/2)]+b[Math.floor(n/2)])/2,p95:b[Math.ceil(.95*n)-1],max:b[n-1],over:b.filter(x=>x>1000/60).length}}
const mark=i=>'<dot-mark style="background:'+colors[i]+'"></dot-mark>'+names[i]
function bars(groups){const m=Math.max(.000001,...groups.map(g=>g.reduce((s,v)=>s+v,0)))
return groups.map((values,j)=>'<div class="line"><strong>'+['优化前','优化后'][j]+'</strong><div class="track">'+values.map((v,i)=>'<div style="background:'+colors[i]+';width:'+100*v/m+'%" title="'+names[i]+' '+ms(v)+' ms"></div>').join('')+'</div><strong>'+ms(values.reduce((s,v)=>s+v,0))+' ms</strong></div>').join('')}
let platform='android',groups=[]
data.ios.base.forEach((_,i)=>el('run').add(new Option('第 '+(i+1)+' 轮',i)))
el('legend').innerHTML=cols.map((_,i)=>'<span>'+mark(i)+'</span>').join('')
function inspect(){
 const j=+el('frame').value,a=groups.map(g=>g[j]),r=a[0]
 el('where').textContent='第 '+r.run+' 轮 · 第 '+(r.step+1)+' 步 · '+(r.step%2?'返回':'打开订单 57')+' · 回调 '+a.map(x=>ms(x.action_ns/1e6)).join(' → ')+' ms'
 el('trace').innerHTML=bars(a.map(x=>cols.map(c=>x[c+'_ns']/1e6)))+'<div class="legend">'+cols.map((c,i)=>'<span>'+mark(i)+' '+a.map(x=>ms(x[c+'_ns']/1e6)).join(' → ')+'</span>').join('')+'</div>'
}
function draw(){
 for(const p of ['ios','android'])el(p).setAttribute('aria-pressed',String(p===platform))
 const run=+el('run').value,op=+el('op').value
 groups=['base','fast'].map(v=>data[platform][v].flatMap((rows,i)=>run<0||run===i?rows.map(r=>({...r,run:i+1})):[]).filter(r=>op<0||r.step%2===op))
 const ts=groups.map(g=>stat(g,'total')),pair=k=>ts.map(t=>ms(t[k])).join(' → ')
 el('stats').innerHTML=[['中位数 · ms',pair('p50')],['P95 · ms',pair('p95')],['超过 16.67 ms 的样本',ts.map(t=>t.over+' / '+groups[0].length).join(' → ')],['P95 降幅',((1-ts[1].p95/ts[0].p95)*100).toFixed(1)+'%']].map(([k,v])=>'<div class="card"><small>'+k+'</small><div class="num">'+v+'</div></div>').join('')
 el('bars').innerHTML=bars(groups.map(g=>cols.map(c=>stat(g,c).avg)))
 el('timings').innerHTML='<table><thead><tr><th>阶段</th><th>原 P50</th><th>新 P50</th><th>原 P95</th><th>新 P95</th></tr></thead><tbody>'+[...cols,'total','action'].map((c,i)=>{
 const s=groups.map(g=>stat(g,c));return '<tr><td>'+(i<9?mark(i):i===9?'显示回调合计':'操作回调（单列）')+'</td>'+['p50','p95'].flatMap(k=>s.map(t=>'<td>'+ms(t[k])+'</td>')).join('')+'</tr>'}).join('')+'</tbody></table>'
 el('frame').max=groups[0].length-1;el('frame').value=groups[0].findIndex(r=>r.total_ns===Math.max(...groups[0].map(t=>t.total_ns)));inspect()
}
for(const p of ['android','ios'])el(p).onclick=()=>{platform=p;draw()}
el('run').onchange=el('op').onchange=draw;el('frame').oninput=inspect;draw()
</script></html>"""
