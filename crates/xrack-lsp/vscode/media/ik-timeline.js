(() => {
    'use strict';
    const vscode = acquireVsCodeApi();
    const $ = id => document.getElementById(id);
    const send = (type, params = {}) => vscode.postMessage({type, token, ...params});
    const clamp = (x, a, b) => Math.min(b, Math.max(a, x));
    const round = (x, places = 4) => Number(x.toFixed(places));
    const writable = field => field?.value != null && !field.comment;
    function svg(layer, name, attrs, content) {
        const node = document.createElementNS('http://www.w3.org/2000/svg', name);
        for (const [key, val] of Object.entries(attrs)) node.setAttribute(key, String(val));
        if (content != null) node.textContent = content;
        layer.append(node);
        return node;
    }
    function line(layer, a, b, cls, color) {
        return svg(layer, 'line', {
            x1: a[0],
            y1: a[1],
            x2: b[0],
            y2: b[1],
            class: cls,
            ...color &&
                {
                    stroke: color
                }
        });
    }
    const mouse = (view, e) => new DOMPoint(e.clientX, e.clientY).matrixTransform(view.getScreenCTM().inverse());
    let rig, token = 0, rows = [], duration = 0, time = 0, index = 0, pose, sequence = 0, displayed = -1;
    let scale = 1, center, drag, playing = false, lastTime;
    let pendingFrame, queued = false, awaiting;
    const atKey = () => !rig.track || !!rows[index] && Math.abs(rows[index].fields.time.value - time) < 1e-8;
    const axes = () => [...'xy'].map((_, i) => 'xyz'.indexOf($('plane').value[i]));
    function notice(message = '') {
        $('notice').hidden = !message;
        $('notice').textContent = message;
    }
    function fit() {
        if (!pose) return;
        const delta = pose.target.map((v, i) => v - pose.anchor[i]);
        const extent = Math.max(
            Math.hypot(...delta), pose.lower + pose.upper, rig.spatial ? Math.hypot(...pose.pole) : 0, 0.001);
        center = pose.anchor;
        scale = 132 / extent;
        draw();
    }
    function project(p) {
        const [a, b] = axes();
        return [260 + (p[a] - center[a]) * scale, 160 + (p[b] - center[b]) * scale * (rig.spatial ? -1 : 1)];
    }
    function updateGrid() {
        const grid = $('grid');
        grid.replaceChildren();
        const order = Math.pow(10, Math.floor(Math.log10(40 / scale)));
        const step = [1, 2, 5, 10].map(v => order * v).find(v => v * scale >= 30) ?? order * 10;
        const gap = step * scale;
        if (!Number.isFinite(gap) || gap <= 0) return;
        for (let i = -Math.ceil(260 / gap); i <= Math.ceil(260 / gap); i++) {
            const x = 260 + i * gap, y = 160 + i * gap;
            line(grid, [x, 0], [x, 320], i ? 'guide' : 'axis');
            line(grid, [0, y], [520, y], i ? 'guide' : 'axis');
        }
        const [a, b] = $('plane').value.toUpperCase();
        svg(grid, 'text', {x: 496, y: 152}, '+' + a);
        svg(grid, 'text', {x: 269, y: 15}, (rig.spatial ? '+' : '−') + b);
        $('unit').textContent = 'Grid  ' + Number(step.toPrecision(3)) + (rig.spatial ? ' units' : ' px');
    }
    function draw() {
        if (!rig || !pose || !center) return;
        updateGrid();
        const layer = $('skeleton');
        layer.replaceChildren();
        const p = pose;
        const anchor = project(p.anchor);
        const target = project(p.target);
        const end = project(p.tip);
        const joint = project(p.joint);
        const gap = Math.hypot(...p.tip.map((x, i) => x - p.target[i]));
        $('reach').textContent = !p.valid ? 'Invalid pose' : p.reached ? 'Reached' : 'Clamped';
        $('reach').classList.toggle('clamped', !p.valid || !p.reached);
        $('gap').textContent = 'Gap ' + round(gap, 3) + '  ·  Reach ' + round(Math.abs(p.upper - p.lower), 2) +
            ' – ' + round(p.upper + p.lower, 2) + (rig.spatial ? '' : ' px');
        const circle = (pt, r, cls) => svg(layer, 'circle', {cx: pt[0], cy: pt[1], r, class: cls});
        // Slice the reach sphere at the target's fixed depth in the editing plane.
        const [a, b] = axes();
        const depth = Math.abs(p.target[3 - a - b] - p.anchor[3 - a - b]);
        const radius = reach => depth >= reach ? 0 : reach * Math.sqrt(1 - (depth / reach) ** 2);
        circle(anchor, radius(p.upper + p.lower) * scale, 'outer');
        circle(anchor, radius(Math.abs(p.upper - p.lower)) * scale, 'inner');
        if (rig.track) {
            const authored = rows.map(r => r.fields.target.value);
            for (let i = 0; i < authored.length; i++) {
                if (!authored[i]) continue;
                const v = project(authored[i]);
                if (authored[i + 1]) line(layer, v, project(authored[i + 1]), 'trail');
                if (i !== index || !atKey()) {
                    const dot = circle(v, 4.5, 'knot');
                    svg(dot, 'title', {}, 'Key ' + (i + 1));
                    dot.onclick = () => choose(i);
                }
            }
        }
        if (p.valid) {
            line(layer, anchor, joint, 'bone', 'var(--pole)');
            line(layer, joint, end, 'bone', 'var(--target)');
            circle(anchor, 7, 'pivot');
            circle(joint, 6, 'pivot');
            circle(end, 5, 'pivot');
            if (!p.reached) line(layer, target, end, 'miss');
        }
        function grip(key, point, description, color) {
            const enabled = !playing && atKey() && writable(rows[index]?.fields[key]);
            const g =
                svg(layer, 'g',
                    {transform: 'translate(' + point.join(' ') + ')', class: enabled ? 'grip' : 'read-only'});
            if (enabled) g.dataset.handle = key;
            svg(g, 'circle', {r: 15, fill: 'transparent'});
            if (key === 'target')
                svg(g, 'circle', {r: 11, fill: 'none', stroke: color, 'stroke-width': 2.5});
            else
                svg(g, 'polygon',
                    {points: '0,-9 9,0 0,9 -9,0', fill: color, stroke: 'var(--paper)', 'stroke-width': 2});
            const right = point[0] < 433;
            svg(g, 'text', {
                x: right ? 15 : -15,
                y: point[1] < 32 ? 21 : -10,
                class: 'caption',
                'text-anchor': right ? 'start' : 'end'
            },
                description);
        }
        if (rig.spatial) {
            const pole = project(p.anchor.map((v, i) => v + p.pole[i]));
            line(layer, anchor, pole, 'line');
            grip('bend-direction', pole, 'Pole', 'var(--pole)');
        }
        grip('target', target, 'Target', p.reached ? 'var(--target)' : 'var(--bad)');
    }
    function request(slot = -1, point = [0, 0, 0]) {
        if (!rig) return;
        pendingFrame = {sequence: ++sequence, time, slot, point};
        $('pose').setAttribute('aria-busy', String(!playing && !drag));
        transport();
        if (queued) return;
        queued = true;
        requestAnimationFrame(() => {
            queued = false;
            if (pendingFrame) send('frame', pendingFrame);
            pendingFrame = undefined;
        });
    }
    function frame(data) {
        if (!rig || data.sequence < displayed) return;
        const image = new Image();
        const id = token;
        image.onload = () => {
            if (!rig || id !== token || data.sequence < displayed) return;
            displayed = data.sequence;
            $('render').src = image.src;
            $('render').hidden = false;
            pose = data.pose;
            if (displayed === sequence) {
                $('pose').setAttribute('aria-busy', 'false');
                if (rig.track && !atKey()) {
                    $('time').value = String(round(time));
                    $('event').value = '';
                    $('curve').value = rows.findLast(r => r.fields.time.value <= time)?.fields.curve.value ?? '';
                    for (const [i, value] of pose.target.entries()) {
                        const axis =
                            $('target-' +
                              'XYZ'[i]);
                        if (axis) axis.value = String(round(value));
                    }
                    if (rig.spatial) {
                        pose.pole.forEach(
                            (n, i) => $('bend-direction-' +
                                        'XYZ'[i])
                                          .value = String(round(n)));
                    } else
                        $('clockwise').checked = pose.clockwise;
                }
            }
            if (!center)
                fit();
            else
                draw();
            transport();
            if (playing && displayed === sequence) {
                const now = performance.now();
                time = (time + (now - lastTime) / 1000) % duration;
                lastTime = now;
                request();
            }
        };
        image.onerror = () => {
            if (id === token) {
                stop();
                notice('Could not decode the scene.');
            }
        };
        image.src = 'data:image/png;base64,' + data.image;
    }

    const keyX = t => 24 + 712 * t / Math.max(duration, 0.001);
    function ruler() {
        $('ticks').replaceChildren();
        $('keys').replaceChildren();
        line($('ticks'), [24, 39], [736, 39], 'axis');
        for (let j = 0; j <= 8; j++) {
            const x = 24 + 89 * j;
            line($('ticks'), [x, 32], [x, 46], 'axis');
            if (j % 2 === 0)
                svg($('ticks'), 'text', {x, y: 69, 'text-anchor': 'middle'}, round(j * duration / 8, 3) + 's');
        }
        const keys = $('keys');
        rows.forEach(({fields}, i) => {
            if (!fields.time) return;
            const at = fields.time.value;
            const x = keyX(at);
            const event = fields.event.value;
            const node = svg(keys, 'g', {
                transform: 'translate(' + x + ' 39)',
                role: 'button',
                tabindex: '0',
                'aria-label': 'Key ' + (i + 1) + ' at ' + at + ' seconds',
                'data-key': i,
                class: i === index && atKey() ? 'selected' : ''
            });
            svg(node, 'title', {}, 'Key ' + (i + 1) + ' · ' + at + 's · ' + (event || 'No event'));
            svg(node, 'rect', {x: -11, y: -26, width: 22, height: 39, fill: 'transparent'});
            svg(node, 'polygon', {points: '0,-8 8,0 0,8 -8,0'});
            if (event)
                svg(node, 'text',
                    {x: 0,
                     y: -17,
                     'text-anchor': x < 70 ? 'start' :
                         x > 690           ? 'end' :
                                             'middle'},
                    event.length > 15 ? event.slice(0, 14) + '…' : event);
            node.onkeydown = e => {
                if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    choose(i);
                }
            };
        });
    }
    function transport() {
        $('play').textContent = playing ? 'Ⅱ Pause' : '▶ Play';
        $('play').disabled = duration <= 0;
        $('scrub').disabled = duration <= 0;
        $('scrub').value = String(duration ? Math.round(time * 10000 / duration) : 0);
        $('cursor').textContent = time.toFixed(2) + ' / ' + duration.toFixed(2) + ' s';
        $('playhead').setAttribute('x1', keyX(time));
        $('playhead').setAttribute('x2', keyX(time));
        const append = atKey() && time === duration;
        $('add').textContent = append ? '+ Extend' : '+ Key';
        $('add').disabled =
            playing || !pose || (!pose.valid && rows.length > 0) || displayed !== sequence || (!append && atKey());
        $('prev').disabled = time <= 0;
        $('next').disabled = time >= duration;
        $('apply').disabled = playing || !atKey();
        $('remove').disabled = playing || !atKey() || index === 0;
        $('locate').disabled = playing || !atKey();
        for (const input of $('data').querySelectorAll('input,select')) {
            if (input.dataset.locked == null) input.dataset.locked = String(input.disabled);
            input.disabled = input.dataset.locked === 'true' || playing || !atKey();
        }
        $('key-name').textContent = !atKey() ? 'Sample' : rig.track ? 'Key ' + (index + 1) : 'Pose';
        for (const node of $('keys').children)
            node.classList.toggle('selected', atKey() && Number(node.dataset.key) === index);
    }
    function stop() {
        playing = false;
        transport();
    }
    function fill(key, fields) {
        const field = fields?.[key];
        const input = $(key);
        const locked = !writable(field);
        input.disabled = locked;
        input.title = locked ? field?.expected ?? 'Edit in source' : '';
        if (key === 'clockwise')
            input.checked = field?.value === true;
        else if (key === 'target' || key === 'bend-direction') {
            for (const [i, axis] of [...input.querySelectorAll('input')].entries()) {
                axis.disabled = locked;
                axis.value = field?.value?.[i] ?? '';
                axis.placeholder = locked ? 'ƒ' : '';
            }
        } else
            input.value = field?.value ?? '';
    }
    function inputs() {
        for (const input of $('data').querySelectorAll('input,select')) delete input.dataset.locked;
        const fields = rows[index]?.fields;
        if (!fields) return;
        for (const key of ['target', rig.spatial ? 'bend-direction' : 'clockwise']) fill(key, fields);
        if (rig.track) {
            for (const key of ['time', 'curve', 'event']) fill(key, fields);
            $('time').disabled ||= index === 0;
        }
        $('hint').textContent = !writable(fields.target) ?
            'Computed target · edit the expression in source.' :
            'Drag a handle to edit a pose. Release to write one edit. Escape cancels.' +
                (rig.track ? ' Drag a diamond to retime. Scrub between keys to insert.' : '');
    }
    function choose(i) {
        if (!rows[i]) return;
        stop();
        notifySelection(i);
        inputs();
        request();
    }
    function notifySelection(i) {
        index = i;
        time = rows[i].fields.time?.value ?? 0;
        notice();
    }
    function setTime(t) {
        time = clamp(t, 0, duration);
        const at = rows.findIndex(row => Math.abs(row.fields.time.value - time) < 1e-8);
        if (at >= 0) {
            index = at;
            inputs();
        }
        request();
    }

    function submit(values, i = index) {
        awaiting = i;
        send('apply', {index: i, values});
    }
    function release(cancel = true) {
        const current = drag;
        drag = undefined;
        if (cancel && rig && current) choose(index);
        if (rig?.track) ruler();
    }
    $('pose').onpointerdown = e => {
        const handle = e.target.closest('[data-handle]')?.dataset.handle;
        if (!handle || drag || e.button || !pose || playing || !atKey() || displayed !== sequence) return;
        stop();
        const start = mouse($('pose'), e);
        const origin = handle === 'target' ? pose.target : pose.pole;
        drag = {kind: 'handle', handle, start, origin, id: e.pointerId, at: index};
        $('pose').setPointerCapture(e.pointerId);
    };
    function moveHandle(e) {
        if (drag?.kind !== 'handle' || drag.id !== e.pointerId) return;
        const p = mouse($('pose'), e);
        const [a, b] = axes();
        const point = [...drag.origin];
        const amount = $('snap').checked ? (rig.spatial ? 0.05 : 1) : 0;
        const quantize = v => round(amount ? Math.round(v / amount) * amount : v, rig.spatial ? 5 : 2);
        const dx = p.x - drag.start.x, dy = p.y - drag.start.y;
        if (!drag.point && Math.hypot(dx, dy) < 1.5) return;
        if (Math.abs(dx) > 0.001) point[a] = quantize(point[a] + dx / scale);
        if (Math.abs(dy) > 0.001) point[b] = quantize(point[b] + dy / scale * (rig.spatial ? -1 : 1));
        drag.point = point;
        $(drag.handle).querySelectorAll('input').forEach((input, i) => input.value = String(point[i]));
        request(2 * drag.at + Number(drag.handle !== 'target'), point);
    }
    $('pose').onpointermove = moveHandle;
    $('pose').onpointerup = e => {
        if (drag?.kind !== 'handle' || drag.id !== e.pointerId) return;
        moveHandle(e);
        const {point, handle, at} = drag;
        release(false);
        if (point) submit({[handle]: point.slice(0, rig.spatial ? 3 : 2)}, at);
    };
    $('pose').addEventListener('wheel', e => {
        if (!pose || drag) return;
        e.preventDefault();
        scale = clamp(scale * Math.exp(-e.deltaY * 0.0015), 0.00001, 1e6);
        draw();
    }, {passive: false});
    $('ruler').onpointerdown = e => {
        if (drag || e.button) return;
        const entry = e.target.closest('[data-key]');
        const start = mouse($('ruler'), e);
        const i = entry ? Number(entry.dataset.key) : -1;
        stop();
        if (i < 0) {
            setTime((start.x - 24) * duration / 712);
            return;
        }
        choose(i);
        if (i === 0 || !writable(rows[i].fields.time)) return;
        drag = {kind: 'key', start, id: e.pointerId, at: i, entry};
        $('ruler').setPointerCapture(e.pointerId);
    };
    $('ruler').onpointermove = e => {
        if (drag?.kind !== 'key' || drag.id !== e.pointerId) return;
        const dx = mouse($('ruler'), e).x - drag.start.x;
        if (Math.abs(dx) < 2 && drag.next == null) return;
        const at = rows[index].fields.time.value;
        const left = rows[index - 1].fields.time.value;
        const right = rows[index + 1]?.fields.time.value ?? Infinity;
        const t = round(at + dx * duration / 712, 3);
        if (!(t > left && t < right)) return;
        drag.next = t;
        drag.entry.setAttribute('transform', 'translate(' + keyX(t) + ' 39)');
        $('time').value = String(t);
    };
    $('ruler').onpointerup = e => {
        if (drag?.kind !== 'key' || drag.id !== e.pointerId) return;
        const {next, at} = drag;
        release(false);
        if (next != null) submit({time: next}, at);
    };
    for (const view of [$('ruler'), $('pose')]) {
        view.onpointercancel = view.onlostpointercapture = e => {
            if (drag?.id === e.pointerId) release();
        };
    }
    document.addEventListener('keydown', event => {
        if (event.key === 'Escape') release();
    });
    document.addEventListener('visibilitychange', () => {
        if (document.hidden && rig) {
            stop();
            release();
        }
    });
    function configure(data) {
        const same = rig?.label === data.rig.label;
        drag = undefined;
        token = data.token;
        rig = data.rig;
        rows = rig.track ? rig.keys.rows : [{fields: rig.fields}];
        pose = undefined;
        playing = false;
        if (!same) {
            center = undefined;
            $('plane').value = 'xy';
        }
        duration = rig.track ? rows.at(-1)?.fields.time.value ?? 0 : 0;
        for (const id of ['plane', 'pole-field', 'pole-label']) $(id).hidden = !rig.spatial;
        for (const id of ['timeline', 'timing', 'event-field', 'remove']) $(id).hidden = !rig.track;
        $('flip').hidden = rig.spatial;
        $('unit').textContent = '';
        $('scene-name').textContent = rig.component;
        $('reach').textContent = 'Preparing scene…';
        $('gap').textContent = '';
        $('skeleton').replaceChildren();
        $('grid').replaceChildren();
        if (!same) $('render').hidden = true;
        document.querySelector('main').hidden = false;
        for (const group of ['target', 'bend-direction']) {
            const region = $(group);
            region.replaceChildren();
            for (const axis of rig.spatial ? 'XYZ' : 'XY') {
                const label = document.createElement('label');
                const span = document.createElement('span');
                span.textContent = axis;
                const input = document.createElement('input');
                input.type = 'number';
                input.step = 'any';
                input.setAttribute('aria-label', group + ' ' + axis);
                input.id = group + '-' + axis;
                label.append(span, input);
                region.append(label);
            }
        }
        const i = same ? Math.min(awaiting ?? index, rows.length - 1) : 0;
        awaiting = undefined;
        if (rows.length) {
            notifySelection(i);
            inputs();
        } else {
            index = 0;
            time = 0;
            notice('Add the first key at zero seconds.');
        }
        ruler();
        request();
    }
    window.addEventListener('message', event => {
        const data = event.data;
        if (data.names) {
            $('rig').replaceChildren(...data.names.map((n, i) => new Option(n, String(i))));
            $('rig').value = String(data.selected);
            $('rig').disabled = data.names.length < 2;
        }
        if (data.type === 'history') {
            $('undo').disabled = !data.undo;
            $('redo').disabled = !data.redo;
        }
        if (data.type === 'empty') {
            token = data.token;
            rig = undefined;
            playing = false;
            pendingFrame = undefined;
            document.querySelector('main').hidden = true;
            notice(data.message);
        }
        if (data.type === 'model') configure(data);
        if (data.token !== token) return;
        if (data.type === 'frame') frame(data);
        if (data.type === 'notice') {
            awaiting = undefined;
            if (rig) {
                inputs();
                request();
            }
            notice(data.message);
        }
        if (data.type === 'error') {
            if (rig) stop();
            $('pose').setAttribute('aria-busy', 'false');
            $('reach').textContent = 'Scene unavailable';
            $('render').hidden = true;
            notice(data.message);
        }
    });
    $('data').onsubmit = e => {
        e.preventDefault();
        if (!atKey() || playing) return;
        const values = {};
        for (const [name, field] of Object.entries(rows[index].fields)) {
            if (!writable(field)) continue;
            if (name === 'target' || name === 'bend-direction') {
                values[name] = Array.from($(name).querySelectorAll('input'), i => i.valueAsNumber);
            } else if (name === 'clockwise')
                values[name] = $('clockwise').checked;
            else if (name === 'time')
                values[name] = $('time').valueAsNumber;
            else
                values[name] = $(name).value;
        }
        submit(values);
    };
    $('rig').onchange = () => send('select', {index: Number($('rig').value)});
    $('fit').onclick = fit;
    $('plane').onchange = draw;
    $('undo').onclick = () => send('undo');
    $('redo').onclick = () => send('redo');
    $('refresh').onclick = () => send('refresh');
    $('live').onclick = () => send('live');
    $('locate').onclick = () => send('locate', {index});
    $('remove').onclick = () => {
        awaiting = Math.max(0, index - 1);
        send('remove', {index});
    };
    $('add').onclick = () => {
        if (!pose || displayed !== sequence) return;
        const at = rows.length && atKey() ? duration + 0.5 : time;
        const values = {
            time: at,
            target: pose.target.slice(0, rig.spatial ? 3 : 2).map(n => round(n, 6)),
            curve: 'Linear',
            event: ''
        };
        if (rig.spatial)
            values['bend-direction'] = pose.pole.map(n => round(n, 6));
        else
            values.clockwise = pose.clockwise;
        awaiting = rows.filter(r => r.fields.time.value < at).length;
        send('add', {values});
    };
    $('scrub').oninput = () => {
        const t = Number($('scrub').value) * duration / 10000;
        stop();
        setTime(t);
    };
    $('prev').onclick = () => choose(rows.findLastIndex(row => row.fields.time.value < time));
    $('next').onclick = () => choose(rows.findIndex(row => row.fields.time.value > time));
    $('play').onclick = () => {
        if (playing) {
            stop();
            setTime(time);
        } else if (duration > 0) {
            playing = true;
            lastTime = performance.now();
            request();
        }
    };
    send('ready');
})();
