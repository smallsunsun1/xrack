(() => {
    'use strict';
    const vscode = acquireVsCodeApi();
    const $ = id => document.getElementById(id);
    const sides = ['source', 'target'];
    const svg = (name, attributes) => {
        const element = document.createElementNS('http://www.w3.org/2000/svg', name);
        for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, String(value));
        return element;
    };
    const button = (text, click) => {
        const item = document.createElement('button');
        item.type = 'button';
        item.textContent = text;
        item.addEventListener('click', click);
        return item;
    };
    let map;
    let token = 0;
    let row = -1;
    let selected = {};
    let pose;
    let playing = false;
    let lastTime;
    let time = 0;
    let duration = 0;
    let camera = {yaw: 32, pitch: 9};
    let dragging;
    let hits = [];
    let serial = 0;
    // A previous clip can finish rendering while the new clip is loading.
    let generation = 0;
    let bones = true;
    let frameRequested = false;
    let displayedLabel;
    const rows = () => map?.rows ?? [];
    const joint = (side, id) => map?.[side].joints.find(node => node.id === id);
    const link = (side, id) => id == null ? undefined : rows().find(item => item[side] === id);
    const label = bone => bone?.name || bone?.selector || 'Choose joint';
    const send = (type, data = {}) => vscode.postMessage({type, token, ...data});
    const tell = (message, error = false) => {
        if (!message && map?.fallback)
            message =
                'Dynamic alignment. The inspector uses identity. Open Live Preview to see application bindings.';
        $('status').textContent = message;
        $('status').classList.toggle('error', error);
        $('status').hidden = !message;
    };
    function markSelection() {
        const entry = rows()[row];
        for (const side of sides) {
            const name = joint(side, selected[side]);
            $(side === 'source' ? 'from' : 'to').textContent = name ? label(name) : 'Choose ' + side;
            for (const item of $(side).children) {
                item.setAttribute('aria-pressed', String(+item.dataset.joint === selected[side]));
            }
        }
        $('apply').textContent = entry ? 'Apply' : 'Link';
        $('apply').disabled = !joint('source', selected.source) || !joint('target', selected.target);
        $('locate').disabled = $('unlink').disabled = !entry;
        $('scale').value = String(entry?.scale ?? 0);
        drawBones();
        drawLinks();
    }

    function chooseRow(index) {
        const entry = rows()[index];
        row = entry?.index ?? -1;
        selected = entry ? {source: entry.source, target: entry.target} : {};
        markSelection();
        tell(entry?.problem ?? '', !!entry?.problem);
    }

    function choose(side, id, scroll = false) {
        if (!joint(side, id)) return;
        // A source pick starts a new pair. A target pick edits that source.
        // Invalid source literals may also be repaired from the problems list.
        const current = rows()[row];
        if (side === 'source' && current?.source == null && current?.problem) {
            selected.source = id;
        } else if (side === 'source' || selected.source == null) {
            const existing = link(side, id);
            chooseRow(existing?.index);
            selected[side] = id;
        } else {
            selected.target = id;
        }
        markSelection();
        const prior = link('target', selected.target);
        if (prior && prior.index !== row) {
            tell(
                'Target already linked to ' + label(joint('source', prior.source)) + '. Unlink that pair first.',
                true);
            $('apply').disabled = true;
        } else
            tell('');
        if (scroll) {
            const node = $(side).querySelector('[aria-pressed=true]');
            node?.scrollIntoView({block: 'nearest'});
        }
    }

    function drawLinks() {
        const canvas = $('connections');
        canvas.replaceChildren();
        if (!map || !canvas.clientWidth) return;
        const box = canvas.getBoundingClientRect();
        canvas.setAttribute('height', String(Math.max($('source').offsetHeight, $('target').offsetHeight)));
        const ordered = rows().slice().sort((a, b) => Number(a.index === row) - Number(b.index === row));
        for (const pair of ordered) {
            const nodes = sides.map(side => $(side).querySelector('[data-joint="' + pair[side] + '"]'));
            if (!nodes.every(Boolean)) continue;
            const [a, b] = nodes.map(n => n.getBoundingClientRect());
            const x = a.right - box.left, end = b.left - box.left;
            const y = a.top - box.top + a.height / 2, other = b.top - box.top + b.height / 2;
            const center = (x + end) / 2;
            const attributes = {
                d: 'M' + x + ',' + y + ' C' + center + ',' + y + ' ' + center + ',' + other + ' ' + end + ',' +
                    other,
                class: pair.index === row ? 'active' :
                    pair.problem          ? 'invalid' :
                                            ''
            };
            const path = svg('path', attributes);
            path.dataset.row = pair.index;
            path.addEventListener('click', () => chooseRow(pair.index));
            canvas.append(path);
        }
    }

    function buildTrees() {
        const query = $('filter').value.trim().toLowerCase();
        const allowed = {source: new Set(), target: new Set()};
        for (const side of sides) {
            for (const item of map[side].joints) {
                if (!query ||
                    [item.name, item.selector, '#' + item.id].some(s => s.toLowerCase().includes(query))) {
                    allowed[side].add(item.id);
                    const pair = link(side, item.id);
                    if (pair) {
                        allowed.source.add(pair.source);
                        allowed.target.add(pair.target);
                    }
                }
            }
        }
        for (const side of sides) {
            const list = $(side);
            list.replaceChildren();
            const levels = new Map();
            for (const item of map[side].joints) {
                const depth = item.parent == null ? 0 : (levels.get(item.parent) ?? 0) + 1;
                levels.set(item.id, depth);
                if (!allowed[side].has(item.id)) continue;
                const entry = link(side, item.id);
                const pick = button('', () => choose(side, item.id));
                pick.dataset.joint = item.id;
                pick.title = item.path + '   #' + item.id;
                pick.classList.toggle('linked', !!entry);
                pick.classList.toggle('broken', !!entry?.problem);
                pick.setAttribute('aria-pressed', String(selected[side] === item.id));
                const indent = document.createElement('span');
                indent.className = 'indent';
                indent.textContent = depth ? '  '.repeat(Math.min(depth - 1, 6)) + '└ ' : '';
                const name = document.createElement('span');
                name.className = 'name';
                name.textContent = label(item);
                const number = document.createElement('span');
                number.className = 'number';
                number.textContent = '#' + item.id;
                const dot = document.createElement('span');
                dot.className = 'port';
                if (side === 'source')
                    pick.append(indent, name, number, dot);
                else
                    pick.append(dot, indent, name, number);
                list.appendChild(pick);
            }
        }
        drawLinks();
    }

    function drawBones() {
        const layer = $('points');
        layer.replaceChildren();
        hits = [];
        if (!bones || !pose || !map) return;
        for (const [i, side] of sides.entries()) {
            const group = svg('g', {class: side});
            const points = new Map();
            for (const [j, node] of map[side].joints.entries()) {
                const location = pose.points[i][j];
                if (!location || node.mesh) continue;
                const p = {x: location[0] + i * 380, y: location[1], depth: location[2], side, id: node.id};
                if (!Number.isFinite(p.x + p.y)) continue;
                points.set(node.id, p);
                hits.push(p);
            }
            for (const node of map[side].joints) {
                const p = points.get(node.id), parent = points.get(node.parent);
                if (p && parent) group.append(svg('line', {x1: p.x, y1: p.y, x2: parent.x, y2: parent.y}));
            }
            for (const p of [...points.values()].sort((a, b) => b.depth - a.depth)) {
                const active = selected[side] === p.id;
                const circle = svg('circle', {
                    cx: p.x,
                    cy: p.y,
                    r: active ? 6 : 3.2,
                    class: active        ? 'selected' :
                        link(side, p.id) ? 'linked' :
                                           ''
                });
                circle.dataset.joint = p.id;
                group.append(circle);
            }
            layer.append(group);
        }
    }

    function requestFrame() {
        if (frameRequested || !map) return;
        frameRequested = true;
        requestAnimationFrame(() => {
            frameRequested = false;
            if (map)
                send(
                    'frame',
                    {generation, clip: $('clip').value, time, ...camera, strength: Number($('mix').value) / 100});
        });
    }
    function transport() {
        $('time').disabled = $('play').disabled = duration <= 0;
        $('time').value = String(duration ? Math.round(1000 * time / duration) : 0);
        $('position').textContent = time.toFixed(2) + ' / ' + duration.toFixed(2) + ' s';
        $('play').textContent = playing ? 'Ⅱ' : '▶';
        $('play').setAttribute('aria-label', playing ? 'Pause animation' : 'Play animation');
        $('percent').textContent = $('mix').value + '%';
    }
    function stop() {
        playing = false;
        transport();
    }
    function playNext() {
        if (!playing || !map || duration <= 0) return;
        const now = performance.now();
        time = (time + (now - lastTime) / 1000) % duration;
        lastTime = now;
        transport();
        requestFrame();
    }
    function display(frame) {
        const current = ++serial;
        const image = new Image();
        image.onload = () => {
            if (current !== serial || frame.token !== token || !map) return;
            $('render').src = image.src;
            $('loading').hidden = true;
            pose = frame.pose;
            duration = pose.duration;
            time = Math.min(time, duration);
            drawBones();
            transport();
            if (!pose.valid && !rows().some(r => r.problem))
                tell('No transferable pose. Check the clip, rig frames and joint map.', true);
            playNext();
        };
        image.onerror = () => {
            if (current !== serial || frame.token !== token || !map) return;
            stop();
            tell('Could not decode the frame.', true);
        };
        image.src = 'data:image/png;base64,' + frame.image;
    }
    function configure(data) {
        token = data.token;
        map = data;
        pose = undefined;
        serial++;
        const title = JSON.stringify([data.selected, data.names[data.selected]]);
        const same = title === displayedLabel;
        displayedLabel = title;
        const previousClip = same ? $('clip').value : null;
        stop();
        $('loading').hidden = false;
        $('loading').textContent = 'Preparing models…';
        $('render').removeAttribute('src');
        $('left-label').textContent = 'FROM   /   ' + data.source.file.split(/[\\/]/).pop();
        $('right-label').textContent = 'TO   /   ' + data.target.file.split(/[\\/]/).pop();
        $('clip').replaceChildren(...data.source.clips.map(clip => new Option(clip, clip)));
        if (data.source.clips.includes(previousClip))
            $('clip').value = previousClip;
        else {
            if (data.source.clips.includes(data.clip)) $('clip').value = data.clip;
            time = 0;
        }
        if (!same) {
            $('filter').value = '';
            $('mix').value = '100';
            camera = {yaw: 32, pitch: 9};
        }
        const conflicts = rows().filter(row => row.problem);
        $('count').textContent = (rows().length - conflicts.length) + ' linked  ·  ' + data.source.joints.length +
            ' → ' + data.target.joints.length + ' nodes';
        $('problems')
            .replaceChildren(...conflicts.map(
                item => button('Row ' + (item.index + 1) + ' · ' + item.problem, () => chooseRow(item.index))));
        $('problems').hidden = conflicts.length === 0;
        document.querySelector('main').hidden = false;
        const keep = same ? link('source', selected.source) : null;
        buildTrees();
        chooseRow(keep?.index ?? conflicts[0]?.index ?? rows()[0]?.index);
        if (!data.source.clips.length) tell('No source clips. The map is editable in the bind pose.');
        duration = 0;
        transport();
        requestFrame();
    }
    window.addEventListener('message', event => {
        const data = event.data;
        if (data.names) {
            $('controller').replaceChildren(...data.names.map((label, index) => new Option(label, String(index))));
            $('controller').value = String(data.selected);
            $('controller').disabled = data.names.length < 2;
        }
        if (data.type === 'model') configure(data);
        if (data.type === 'empty') {
            map = null;
            token = data.token;
            stop();
            document.querySelector('main').hidden = true;
            tell(data.message, true);
        }
        if (data.type === 'history') {
            $('undo').disabled = !data.undo;
            $('redo').disabled = !data.redo;
        }
        if (data.type === 'notice') tell(data.message, true);
        if (data.generation != null && data.generation !== generation) return;
        if (data.type === 'render-error' && data.token === token) {
            stop();
            $('loading').textContent = 'Preview unavailable';
            $('loading').hidden = false;
            tell(data.message, true);
        }
        if (data.type === 'frame' && data.token === token) display(data);
    });
    $('controller').onchange = () => send('select', {index: Number($('controller').value)});
    $('refresh').onclick = () => send('refresh');
    $('undo').onclick = () => send('undo');
    $('redo').onclick = () => send('redo');
    $('preview').onclick = () => send('preview');
    $('filter').oninput = buildTrees;
    $('clear').onclick = () => chooseRow(-1);
    $('apply').onclick = () => send('apply', {index: row, ...selected, scale: $('scale').valueAsNumber});
    $('unlink').onclick = () => send('remove', {index: row});
    $('locate').onclick = () => send('locate', {index: row});
    $('auto').onclick = () => send('match');
    $('clip').onchange = () => {
        generation++;
        serial++;
        stop();
        time = 0;
        duration = 0;
        transport();
        requestFrame();
    };
    $('time').oninput = () => {
        const next = Number($('time').value) * duration / 1000;
        stop();
        time = next;
        transport();
        requestFrame();
    };
    $('mix').oninput = () => {
        transport();
        requestFrame();
    };
    $('play').onclick = () => {
        if (playing)
            stop();
        else {
            playing = true;
            lastTime = performance.now();
            playNext();
        }
    };
    $('bones').onclick = () => {
        bones = !bones;
        $('bones').setAttribute('aria-pressed', String(bones));
        drawBones();
    };
    $('reset-view').onclick = () => {
        camera = {yaw: 32, pitch: 9};
        requestFrame();
    };
    function hit(event) {
        const rect = $('stage').getBoundingClientRect();
        const x = (event.clientX - rect.left) * 760 / rect.width,
              y = (event.clientY - rect.top) * 304 / rect.height;
        return hits.map(point => ({...point, d: Math.hypot(point.x - x, point.y - y)}))
            .filter(p => p.d < 11)
            .sort((a, b) => a.d - b.d || a.depth - b.depth)[0];
    }
    const stage = $('stage');
    stage.onpointerdown = event => {
        if (event.button || !map) return;
        dragging = {x: event.clientX, y: event.clientY, ...camera, id: event.pointerId};
        stage.setPointerCapture(event.pointerId);
    };
    stage.onpointermove = event => {
        if (!dragging) {
            const p = hit(event);
            stage.title = p ? label(joint(p.side, p.id)) : 'Drag to orbit · Click a joint to select';
            return;
        }
        if (dragging.id !== event.pointerId) return;
        const dx = event.clientX - dragging.x, dy = event.clientY - dragging.y;
        if (Math.hypot(dx, dy) > 3 || dragging.moved) {
            dragging.moved = true;
            camera = {
                yaw: (dragging.yaw + dx * 0.6) % 360,
                pitch: Math.max(-85, Math.min(85, dragging.pitch + dy * 0.45))
            };
            requestFrame();
        }
    };
    stage.onpointerup = event => {
        if (dragging?.id !== event.pointerId) return;
        if (!dragging.moved) {
            const p = hit(event);
            if (p) choose(p.side, p.id, true);
        }
        dragging = undefined;
    };
    stage.onlostpointercapture = () => {
        dragging = undefined;
    };
    document.addEventListener('visibilitychange', () => {
        if (document.hidden) stop();
    });
    new ResizeObserver(drawLinks).observe($('lists'));
    send('ready');
})();
