const assert = require('node:assert/strict');
const { test } = require('node:test');
const { promisify } = require('node:util');
const fs = require('node:fs/promises');
const path = require('node:path');
const Module = require('node:module');

test('failed UI test exports the event prefix and replays against current sources', async t => {
    const commands = new Map();
    const state = new Map();
    const panels = [];
    const scenario = {version:1, component:'Counter', source:'/app/counter.xr', steps:[
        { type:'click', id:'increment' }, { type:'expect_property', name:'count', value:8 },
    ]};
    const failure = {step:2, actual:1, reproduction:scenario, snapshot:{ asserted:1 },
        message:'<script>unsafe</script>', timeline:[{step:1,layoutRuns:1,layoutReuses:0,
            events:[{kind:'write', target:'root.count', before:'0', after:'1'}]}]};
    const execFile = (_exe, _args, _options, callback) =>
        callback(new Error('failed'), JSON.stringify({failure}), 'expected 8');
    execFile[promisify.custom] = async (exe, [mode, file, dir]) => {
        assert.equal(exe, 'preview');
        assert.equal(mode, '--replay-ui-test');
        assert.deepEqual(JSON.parse(await fs.readFile(file, 'utf8')),scenario);
        await fs.writeFile(path.join(dir,'result.json'),JSON.stringify({report:{failure},changedPixels:13}));
    };
    const vscode = {
        workspace:{isTrusted:true}, ViewColumn:{Beside:2}, Uri:{file:uri=>uri},
        commands:{registerCommand:(id,fn)=>commands.set(id,fn)},
        window:{
            activeTextEditor:{document:{uri:{scheme:'file',fsPath:'/app/check.xrtest'},fileName:'check.xrtest'}},
            createOutputChannel:()=>({appendLine(){},clear(){},show(){}}),
            showErrorMessage:async ()=>undefined,
            createWebviewPanel:(_type,_title,_view,options)=>{
                assert.equal(options.enableScripts,false);
                const panel={webview:{asWebviewUri:uri=>uri,cspSource:'test:'}};
                panels.push(panel);
                return panel;
            },
        },
    };
    const load = Module._load;
    let registerUiTests;
    try {
        Module._load = (name,...args) => {
            if(name==='vscode') return vscode;
            if(name==='node:child_process') return {execFile};
            if(name==='./checkpoint') return {registerCheckpoints(){}};
            if(name==='./preview') return {compilerFor:()=> 'compiler',interpreterFor:()=> 'preview',findCheckout:()=>null};
            return load(name,...args);
        };
        ({registerUiTests}=require('./ui-test'));
    } finally { Module._load=load; }
    registerUiTests({subscriptions:[],workspaceState:{get:key=>state.get(key),update:(key,value)=>state.set(key,value)}});
    assert.equal(await commands.get('xrack.runUiTest')(),false);
    for(let i=0;i<100 && !panels.length;i++) await new Promise(resolve=>setTimeout(resolve,10));
    const {test:file}=state.get('xrack.lastFailure');
    t.after(()=>fs.rm(path.dirname(file),{recursive:true,force:true}));
    const report=JSON.parse(await fs.readFile(path.join(path.dirname(file),'failure.json'),'utf8'));
    assert.equal(report.snapshot.asserted,1);
    assert.match(panels[0].webview.html, /root.count  +0 → 1/);
    assert.doesNotMatch(panels[0].webview.html, /<script>/);
    assert.match(panels[0].webview.html,/13 pixels differ/);
    assert.match(panels[0].webview.html,/diff.png/);
    await commands.get('xrack.replayUiFailure')();
    assert.equal(panels.length,2);
    vscode.workspace.isTrusted=false;
    await commands.get('xrack.replayUiFailure')();
    assert.equal(panels.length,2);
});
