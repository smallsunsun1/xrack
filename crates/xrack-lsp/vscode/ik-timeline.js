const vscode = require('vscode');
const {randomBytes} = require('node:crypto');
const {registerTimeline} = require('./timeline-panel');
const {keyRows, planIK, previewSource, writable} = require('./ik-model');

function page(webview, media) {
    const nonce = randomBytes(16).toString('hex');
    const asset = name => webview.asWebviewUri(vscode.Uri.joinPath(media, name));
    return `<!doctype html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src ${
        webview.cspSource}; script-src 'nonce-${nonce}';">
    <link rel="stylesheet" href="${asset('ik-timeline.css')}">
    <title>IK Timeline</title>
</head>
<body>
<header>
    <h1>IK Timeline</h1><select id="rig" aria-label="IK controller"></select>
    <button id="undo" disabled>Undo</button><button id="redo" disabled>Redo</button>
    <button id="refresh">Reload</button><button id="live">Live Preview</button>
</header>
<p id="notice" role="status">Reading the current document…</p>
<main hidden>
    <div class="bar">
        <strong id="reach">Preparing scene…</strong>
        <output id="gap"></output>
        <select id="plane" aria-label="Editing plane">
            <option value="xy">Front  ·  XY</option><option value="xz">Top  ·  XZ</option><option value="zy">Side  ·  ZY</option>
        </select>
        <label class="check"><input type="checkbox" id="snap">Snap</label>
        <button id="fit">Fit</button>
    </div>
    <div id="workspace">
        <section id="stage" aria-label="Pose projection">
            <svg id="pose" viewBox="0 0 520 320" role="group" aria-label="Drag target or pole. Use the wheel to zoom.">
                <g id="grid"></g><g id="skeleton"></g>
            </svg>
            <div class="key"><span>Target</span><span id="pole-label">Bend pole</span><span id="unit"></span></div>
        </section>
        <form id="data">
            <div class="bar"><strong id="key-name">Key</strong><button type="button" id="locate">Go to source</button></div>
            <div id="timing">
                <label>Time (s)<input type="number" id="time" step="any" min="0"></label>
                <label>Curve<select id="curve"><option>Linear</option><option>Smooth</option><option>Hold</option></select></label>
            </div>
            <label id="event-field">Event<input id="event" autocomplete="off" placeholder="No event"></label>
            <fieldset><legend>Target</legend><div id="target"></div></fieldset>
            <fieldset id="pole-field"><legend>Bend direction</legend><div id="bend-direction"></div></fieldset>
            <label class="check" id="flip"><input type="checkbox" id="clockwise">Clockwise bend</label>
            <div class="bar"><button id="remove" type="button">Remove</button><button id="apply" class="primary">Apply</button></div>
        </form>
    </div>
    <section id="timeline">
        <div class="bar">
            <button id="play" class="primary" title="Play or pause">▶ Play</button>
            <button id="prev" title="Previous key">◀</button><button id="next" title="Next key">▶</button>
            <input type="range" id="scrub" min="0" max="10000" value="0" aria-label="Seek the IK track">
            <output id="cursor"></output>
            <button id="add">+ Key</button>
        </div>
        <svg id="ruler" viewBox="0 0 760 74" role="group" aria-label="Drag a key to retime it">
            <g id="ticks"></g><g id="keys"></g><line id="playhead" y1="5" y2="65"/>
        </svg>
    </section>
    <p id="hint"></p>
    <section id="scene">
        <div class="bar"><strong>Scene</strong><span id="scene-name"></span><span>Game clock paused</span></div>
        <img id="render" alt="Sampled application window" draggable="false">
    </section>
</main>
<script nonce="${nonce}" src="${asset('ik-timeline.js')}"></script>
</body></html>`;
}

function registerIKTimeline(context, fetchRigs, openPreview) {
    registerTimeline(context, fetchRigs, openPreview, {
        command: 'xrack.openIKTimeline',
        panel: 'xrackIKTimeline',
        title: 'IK',
        hint: 'Open a local .xr file with IKTrack2D, IKTrack3D or a named TwoBoneIK controller.',
        page,
        previewSource,
        plan: planIK,
        list: 'rigs',
        model: 'rig',
        response: 'ik_frame',
        result: 'pose',
        contains: (rig, position, range) => range(rig.range).contains(position),
        frame(rig, {time, slot, point}) {
            if (!Array.isArray(point) || point.length !== 3 || !point.every(Number.isFinite)) return;
            if (slot >= 0 &&
                !writable(keyRows(rig)[Math.floor(slot / 2)]?.fields[slot % 2 ? 'bend-direction' : 'target']))
                return;
            return {type: 'ik_frame', time, slot, point};
        },
        locate(rig, {index}) {
            const row = keyRows(rig)[index];
            return rig.track ? row?.range : row?.fields.target?.range ?? rig.range;
        }
    });
}

module.exports = {registerIKTimeline};
