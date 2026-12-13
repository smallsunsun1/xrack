const vscode = require('vscode');
const {randomBytes} = require('node:crypto');
const {registerTimeline} = require('./timeline-panel');
const {frame, planClips, previewSource} = require('./clip-model');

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
    <link rel="stylesheet" href="${asset('clip-editor.css')}">
    <title>Clip Sequencer</title>
</head>
<body>
<header>
    <h1>Clip Sequencer</h1><select id="sequence" aria-label="Sequence"></select>
    <button id="undo" disabled>Undo</button><button id="redo" disabled>Redo</button>
    <button id="refresh">Reload</button><button id="live">Live Preview</button>
</header>
<p id="notice" role="status">Loading clip library…</p>
<main hidden>
    <div class="bar library"><strong>Clips</strong><div id="library"></div><span id="file"></span></div>
    <section id="board">
        <div id="scroll">
            <svg id="chart" viewBox="0 0 760 190" role="group" aria-label="Alternate lanes show incoming and outgoing clips. Drag either trim handle or the body of the incoming segment.">
                <g id="ruler"></g><g id="bands"></g><g id="markers"></g><g id="head"></g>
            </svg>
        </div>
        <div class="bar transport">
            <button class="primary" id="play">▶ Play</button>
            <button id="prev" title="Previous segment">◀</button>
            <button id="next" title="Next segment">▶</button>
            <input id="position" type="range" min="0" max="10000" step="1" value="0" aria-label="Time">
            <output id="time"></output>
            <label class="check"><input id="snap" type="checkbox">Snap</label>
        </div>
    </section>
    <div class="bar inspector">
        <select id="row" aria-label="Selected segment"></select>
        <button id="earlier">← Earlier</button><button id="later">Later →</button>
        <button id="source">Go to source</button><button id="definition">Open clip</button>
    </div>
    <form id="edit" class="bar">
        <label>Clip<select id="clip"></select></label>
        <label>From (s)<input type="number" step="any" min="0" id="from"></label>
        <label>To (s)<input type="number" step="any" min="0" id="to"></label>
        <label>Speed ×<input type="number" step="any" min="0" id="speed"></label>
        <label>Overlap (s)<input type="number" step="any" min="0" id="overlap"></label>
        <button id="flip" type="button">Reverse</button>
        <button class="primary" id="apply" type="submit">Apply</button>
        <button id="remove" type="button">Remove</button>
    </form>
    <p id="hint"></p>
    <div id="mix">
        <span id="left"></span>
        <progress id="weight" max="1" value="0"></progress>
        <span id="right"></span>
    </div>
    <section>
        <div class="bar heading"><strong id="component"></strong><span id="status">Preparing scene…</span></div>
        <img id="render" hidden alt="Sampled application scene" draggable="false">
    </section>
</main>
<script nonce="${nonce}" src="${asset('clip-schedule.js')}"></script>
<script nonce="${nonce}" src="${asset('clip-editor.js')}"></script>
</body></html>`;
}
function registerClips(context, fetchSequences, openPreview) {
    registerTimeline(context, fetchSequences, openPreview, {
        command: 'xrack.openClipSequencer',
        panel: 'xrackClipSequencer',
        title: 'Clips',
        page,
        hint: 'Open an .xr window containing a named ClipSequence.',
        previewSource,
        plan: planClips,
        frame,
        list: 'sequences',
        model: 'entry',
        response: 'curve_frame',
        result: 'values',
        contains: (entry, pos, range) => range(entry.range).contains(pos),
        locate: (entry, {index}) => entry.segments.rows[index]?.range,
        library: entry => entry?.library?.uri,
        definition: (entry, {clip}) => {
            const resource = entry.library.clips.find(item => item.name === clip);
            if (resource) return {uri: entry.library.uri, range: resource.range};
        },
    });
}
module.exports = {registerClips};
