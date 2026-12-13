const vscode = require('vscode');
const {randomBytes} = require('node:crypto');
const {registerTimeline} = require('./timeline-panel');
const {frame, laneAt, planCurve, previewSource} = require('./curve-model');

function page(webview, media) {
    const nonce = randomBytes(16).toString('hex');
    const asset = name => webview.asWebviewUri(vscode.Uri.joinPath(media, name));
    return `<!doctype html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width,initial-scale=1">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src ${
        webview.cspSource}; script-src 'nonce-${nonce}';">
    <link rel="stylesheet" href="${asset('curve-editor.css')}">
    <title>Animation Curves</title>
</head>
<body>
<header>
    <h1>Animation Curves</h1><select id="clock" aria-label="Timeline"></select>
    <button id="undo" disabled>Undo</button><button id="redo" disabled>Redo</button>
    <button id="refresh">Reload</button><button id="live">Live Preview</button>
</header>
<p id="notice" role="status">Reading the current document…</p>
<main hidden>
    <div class="bar lanes">
        <div id="tracks"></div>
        <label class="check"><input type="checkbox" id="solo">Isolate</label>
        <label class="check"><input type="checkbox" id="snap">Snap</label>
    </div>
    <section id="canvas">
        <svg id="graph" viewBox="0 0 760 264" role="group" aria-label="Drag curve points, tangent handles and event flags">
            <g id="grid"></g><g id="lines"></g><g id="tangents"></g><g id="dots"></g>
            <g id="playhead"></g><g id="cues"></g>
        </svg>
        <div class="bar transport">
            <button class="primary" id="play">▶ Play</button>
            <button id="previous" title="Previous key">◀</button>
            <button id="next" title="Next key">▶</button>
            <input type="range" min="0" max="10000" step="1" id="scrub" value="0" aria-label="Seek in seconds">
            <output id="position"></output>
            <button id="add">+ Key</button><button id="mark">+ Cue</button>
        </div>
    </section>
    <div class="bar subject">
        <strong id="selection"></strong><span id="hint"></span><button id="locate">Go to source</button>
    </div>
    <form id="form" class="bar">
        <label>Time (s)<input id="time" type="number" min="0" step="any"></label>
        <label id="event-label" hidden>Event<input id="name" autocomplete="off"></label>
        <label class="key">Value<input id="value" type="number" step="any"></label>
        <label class="key">Curve<select id="curve"><option>Hold</option><option>Linear</option><option>Smooth</option><option>Cubic</option></select></label>
        <label class="key">In / s<input id="incoming" type="number" step="any"></label>
        <label class="key">Out / s<input id="outgoing" type="number" step="any"></label>
        <button id="apply" class="primary" type="submit">Apply</button>
        <button id="remove" type="button">Remove</button>
    </form>
    <section id="mixers" aria-label="Ordered layers"></section>
    <section id="scene">
        <div class="bar"><strong id="scene-name"></strong><span id="status">Preparing scene…</span></div>
        <img id="render" hidden alt="Sampled application window" draggable="false">
    </section>
</main>
<script nonce="${nonce}" src="${asset('curve-editor.js')}"></script>
</body></html>`;
}
function registerCurves(context, fetchTimelines, openPreview) {
    registerTimeline(context, fetchTimelines, openPreview, {
        command: 'xrack.openCurveEditor',
        panel: 'xrackCurves',
        title: 'Curves',
        hint: 'Open a local .xr with a named AnimationTimeline and FloatTrack.',
        page,
        previewSource,
        plan: planCurve,
        frame,
        list: 'timelines',
        model: 'timeline',
        response: 'curve_frame',
        result: 'values',
        contains: (item, pos, range) => [item, ...item.tracks ?? []].some(row => range(row.range).contains(pos)),
        locate: (item, {lane, index}) => laneAt(item, lane)?.table?.rows[index]?.range,
    });
}
module.exports = {registerCurves};
