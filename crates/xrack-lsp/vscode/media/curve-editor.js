(() => {
    'use strict';
    const vscode = acquireVsCodeApi();
    const $ = id => document.getElementById(id);
    const node = (tag, text) => {
        const el = document.createElement(tag);
        if (text != null) el.textContent = text;
        return el;
    };
    function svg(parent, tag, attrs, text) {
        const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
        for (const [name, value] of Object.entries(attrs)) el.setAttribute(name, String(value));
        if (text != null) el.textContent = text;
        parent.append(el);
        return el;
    }
    const send = (type, fields = {}) => vscode.postMessage({type, token, ...fields});
    const writable = f => f?.value != null && !f.comment;
    const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
    const round = (v, d = 5) => Number(v.toFixed(d));
    const valuesOf = row => Object.fromEntries(Object.entries(row.fields).map(([k, v]) => [k, v.value]));
    const palette = document.body.classList.contains('vscode-light') ?
        ['#00785d', '#b65015', '#285dbd', '#a2348e', '#9d7200'] :
        ['#56e4c2', '#ffa46f', '#83b6ff', '#eb99ec', '#f1da76'];
    const color = i => palette[i % palette.length];
    let token = 0, model, lane = 0, selected, duration = 1, scaleEnd = 1, low = -1, high = 1;
    let time = 0, drag, queued = false, pending, sequence = 0, displayed = -1, playing = false, last;
    let values = {}, awaiting;
    const tracks = () => model.tracks;
    const keys = () => tracks()[lane]?.table?.rows ?? [];
    const events = () => model.cues?.rows ?? [];
    const rows = () => selected?.lane === 'cues' ? events() : keys();
    const chosen = () => selected ? rows()[selected.index] : undefined;
    const x = t => 54 + t * 683 / scaleEnd;
    const y = n => 229 - 181 * (n - low) / (high - low);
    const local = e => new DOMPoint(e.clientX, e.clientY).matrixTransform($('graph').getScreenCTM().inverse());
    const seconds = v => clamp((v - 54) * scaleEnd / 683, 0, scaleEnd);
    const warn = (message = '') => {
        $('notice').textContent = message;
        $('notice').hidden = !message;
    };
    function list(i) {
        return (tracks()[i].table?.rows ?? []).map((row, index) => {
            const key = valuesOf(row);
            return drag?.lane === i && drag.index === index ? {...key, ...drag.edit} : key;
        });
    }
    function fit() {
        const samples = [0];
        scaleEnd = duration;
        tracks().forEach((_, i) => {
            const points = list(i);
            points.forEach((a, j) => {
                scaleEnd = Math.max(scaleEnd, a.time);
                if ($('solo').checked && i !== lane) return;
                if (Number.isFinite(a.value)) samples.push(a.value);
                const b = points[j + 1];
                if (!b || a.curve !== 'Cubic') return;
                const width = (b.time - a.time) / 3;
                if (Number.isFinite(a.outgoing) && Number.isFinite(a.value))
                    samples.push(a.value + width * a.outgoing);
                if (Number.isFinite(b.incoming) && Number.isFinite(b.value))
                    samples.push(b.value - width * b.incoming);
            });
        });
        high = Math.max(...samples);
        low = Math.min(...samples);
        const pad = (high - low || 1) * 0.17;
        if (high === low) high += 1;
        high += pad;
        low -= pad;
        scaleEnd = Math.max(scaleEnd, 0.001);
    }
    function grid() {
        const grid = $('grid');
        grid.replaceChildren();
        for (let i = 0; i <= 12; i++) {
            const t = scaleEnd * i / 12, px = x(t);
            svg(grid, 'line', {x1: px, x2: px, y1: 39, y2: 232});
            if (i % 2 === 0) svg(grid, 'text', {x: px, y: 251, 'text-anchor': 'middle'}, round(t, 3) + 's');
        }
        const step = (high - low) / 4;
        for (let i = 0; i <= 4; i++) {
            const level = low + step * i;
            const py = y(level);
            svg(grid, 'line', {x1: 53, x2: 737, y1: py, y2: py});
            svg(grid, 'text', {x: 45, y: py + 4, 'text-anchor': 'end'}, Number(level.toPrecision(3)));
        }
        svg(grid, 'line', {class: 'zero', x1: 53, x2: 737, y1: y(0), y2: y(0)});
    }
    function pickable(el, kind, index, label, enabled = true) {
        el.dataset.handle = kind;
        el.dataset.index = index;
        el.setAttribute('role', 'button');
        el.setAttribute('aria-label', label);
        el.setAttribute('tabindex', '0');
        el.classList.toggle('readonly', !enabled);
        svg(el, 'title', {}, label);
        el.onkeydown = e => {
            if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                choose(kind === 'cue' ? 'cues' : lane, index);
            }
        };
    }
    function line(i) {
        const data = list(i);
        const path = [];
        data.forEach((a, j) => {
            if (!Number.isFinite(a.value)) return;
            const px = x(a.time), py = y(a.value);
            if (!j && a.time > 0) path.push('M' + x(0) + ' ' + py + ' H' + px);
            path.push('M' + px + ' ' + py);
            const b = data[j + 1];
            if (!b) {
                path.push('H' + x(scaleEnd));
                return;
            }
            if (!Number.isFinite(b.value) || b.time <= a.time) return;
            const dt = (b.time - a.time) / 3;
            const end = x(b.time) + ' ' + y(b.value);
            if (a.curve === 'Hold') path.push('H' + x(b.time) + ' V' + y(b.value));
            if (a.curve === 'Linear') path.push('L' + end);
            const out = a.curve === 'Smooth' ? 0 : a.outgoing, inside = a.curve === 'Smooth' ? 0 : b.incoming;
            if (['Cubic', 'Smooth'].includes(a.curve) && Number.isFinite(out) && Number.isFinite(inside)) {
                path.push(
                    'C' + x(a.time + dt) + ' ' + y(a.value + out * dt) + ' ' + x(b.time - dt) + ' ' +
                    y(b.value - inside * dt) + ' ' + end);
            }
        });
        svg($('lines'), 'path',
            {d: path.join(' '), stroke: color(i), class: i === lane ? 'selected' : 'other', 'data-lane': i});
        if (i !== lane) return;
        data.forEach((a, j) => {
            if (!Number.isFinite(a.value)) return;
            const active = selected?.lane === i && selected.index === j;
            const px = x(a.time), py = y(a.value);
            const dot = svg($('dots'), 'circle', {
                cx: px,
                cy: py,
                r: active ? 6 : 4.6,
                stroke: color(i),
                fill: active ? color(i) : 'var(--paper)',
                'stroke-width': 2.3
            });
            pickable(
                dot, 'key', j, 'Key ' + (j + 1) + ' · ' + a.time + 's / ' + a.value,
                writable(keys()[j].fields.value));
            if (!active) return;
            function handle(side, dt) {
                const slope = a[side];
                if (!Number.isFinite(slope) || !dt) return;
                const tx = x(a.time + dt), ty = y(a.value + dt * slope);
                const limit = ty < 40 ? (py - 40) / (py - ty) : ty > 236 ? (236 - py) / (ty - py) : 1;
                const cx = px + (tx - px) * limit, cy = py + (ty - py) * limit;
                svg($('tangents'), 'line', {x1: px, y1: py, x2: cx, y2: cy});
                const h = svg($('tangents'), 'circle', {cx, cy, r: 5.5});
                pickable(h, side, j, side + ' tangent · ' + slope, writable(keys()[j].fields[side]));
            }
            if (data[j - 1]?.curve === 'Cubic') handle('incoming', (data[j - 1].time - a.time) / 3);
            if (a.curve === 'Cubic' && data[j + 1]) handle('outgoing', (data[j + 1].time - a.time) / 3);
        });
    }
    function draw() {
        for (const name of ['lines', 'dots', 'tangents', 'cues']) $(name).replaceChildren();
        grid();
        if (!$('solo').checked)
            tracks().forEach((_, i) => {
                if (i !== lane) line(i);
            });
        line(lane);
        events().forEach(({fields}, index) => {
            const px =
                x(drag?.lane === 'cues' && drag.index === index ? drag.edit.time ?? fields.time.value :
                                                                  fields.time.value);
            const active = selected?.lane === 'cues' && selected.index === index;
            const el =
                svg($('cues'), 'g', {transform: 'translate(' + px + ' 0)', class: active ? 'selected' : ''});
            svg(el, 'line', {x1: 0, y1: 31, x2: 0, y2: 230, 'pointer-events': 'none'});
            svg(el, 'polygon', {points: '-5,23 5,23 0,32'});
            const label = fields.name.value ?? 'ƒ';
            svg(el, 'text',
                {x: 0,
                 y: 17,
                 'text-anchor': px > 660 ? 'end' :
                     px < 92             ? 'start' :
                                           'middle'},
                label.length > 16 ? label.slice(0, 15) + '…' : label);
            pickable(el, 'cue', index, 'Cue ' + label, writable(fields.time));
        });
        transport();
    }
    function transport() {
        if (!model) return;
        const px = x(time);
        const indicator = $('playhead');
        indicator.replaceChildren();
        svg(indicator, 'line', {x1: px, x2: px, y1: 36, y2: 235, stroke: 'var(--ink)', 'stroke-width': 1.4});
        const v = values['track' + lane];
        if (Number.isFinite(v) && displayed === sequence)
            svg(indicator, 'circle', {cx: px, cy: y(v), r: 3.5, fill: 'var(--ink)'});
        $('position').textContent = time.toFixed(2) + ' / ' + scaleEnd.toFixed(2) + ' s';
        $('scrub').value = String(10000 * time / scaleEnd);
        $('play').textContent = playing ? 'Ⅱ Pause' : '▶ Play';
        $('add').disabled = playing || !tracks()[lane].table || !model.curve ||
            keys().some(k => Math.abs(k.fields.time.value - time) < 1e-8);
        $('mark').disabled = playing || !model.cues;
        $('previous').disabled = !keys().some(k => k.fields.time.value < time);
        $('next').disabled = !keys().some(k => k.fields.time.value > time);
    }
    function inspector() {
        const cue = selected?.lane === 'cues';
        const row = chosen();
        $('selection').textContent = row ? (cue ? 'Cue ' : 'Key ') + (selected.index + 1) : tracks()[lane].id;
        $('hint').textContent = !tracks()[lane].table ? 'Computed keys · edit in source.' :
            cue                                       ? 'Cues fire during gameplay. Seeking is silent.' :
                  'Drag points or tangent handles. Release to edit .xr. Escape cancels.';
        $('form').hidden = $('locate').disabled = !row;
        if (!row) return;
        $('event-label').hidden = !cue;
        document.querySelectorAll('.key').forEach(el => el.hidden = cue);
        for (const [name, field] of Object.entries(row.fields)) {
            const input = $(name);
            input.value = field.value ?? '';
            input.disabled = !writable(field);
            input.title = field.expected;
        }
        $('remove').disabled = !cue && keys().length === 1;
    }
    function request(slot = -1, override = [0, 0, 0, 0]) {
        if (!model) return;
        pending = {time, slot, sequence: ++sequence, values: override};
        transport();
        if (queued) return;
        queued = true;
        requestAnimationFrame(() => {
            queued = false;
            if (pending) send('frame', pending);
            pending = undefined;
        });
    }
    function stop() {
        playing = false;
        transport();
    }
    function choose(target, index) {
        stop();
        warn();
        selected = {lane: target, index};
        if (!chosen()) {
            selected = undefined;
            inspector();
            draw();
            return;
        }
        time = chosen().fields.time.value;
        inspector();
        draw();
        request();
    }
    function seek(seconds) {
        stop();
        time = clamp(round(seconds, 6), 0, scaleEnd);
        const index = keys().findIndex(k => Math.abs(k.fields.time.value - time) < 1e-8);
        selected = index < 0 ? undefined : {lane, index};
        inspector();
        draw();
        request();
    }
    function frame(data) {
        if (!model || data.sequence < displayed || (!playing && !drag && data.sequence !== sequence)) return;
        const img = new Image(), id = token;
        img.onload = () => {
            if (!model || token !== id || data.sequence < displayed ||
                (!playing && !drag && data.sequence !== sequence))
                return;
            displayed = data.sequence;
            values = data.values;
            $('render').src = img.src;
            $('render').hidden = false;
            if (values.duration > 0 && duration !== values.duration) {
                duration = values.duration;
                fit();
                draw();
            }
            for (const output of document.querySelectorAll('output[data-lane]')) {
                const n = values['track' + output.dataset.lane];
                output.textContent = Number.isFinite(n) ? String(round(n, 4)) : '—';
            }
            $('status').textContent = 'Sampled  ' + values.time.toFixed(3) + ' s   ·   Game clock paused';
            transport();
            if (playing && displayed === sequence) {
                const now = performance.now();
                time = (time + (now - last) / 1000) % duration;
                last = now;
                request();
            }
        };
        img.onerror = () => {
            if (id === token) {
                stop();
                warn('Could not decode the application frame.');
            }
        };
        img.src = 'data:image/png;base64,' + data.image;
    }

    function setLane(i) {
        lane = i;
        for (const button of $('tracks').children)
            button.setAttribute('aria-pressed', String(+button.dataset.lane === i));
        fit();
    }
    function buildLanes() {
        $('tracks').replaceChildren();
        tracks().forEach((track, i) => {
            const button = node('button');
            button.dataset.lane = i;
            const badge = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
            badge.setAttribute('width', '10');
            badge.setAttribute('height', '10');
            svg(badge, 'circle', {cx: 5, cy: 5, r: 4, fill: color(i)});
            const output = node('output', '—');
            output.dataset.lane = i;
            button.append(badge, node('span', track.id), output);
            button.onclick = () => {
                setLane(i);
                seek(time);
            };
            $('tracks').append(button);
        });
    }
    function apply(lane, index, values) {
        send('apply', {lane, index, values});
    }
    function mixerRows() {
        const list = $('mixers');
        list.replaceChildren();
        model.mixers.forEach((m, n) => {
            const i = tracks().length + n;
            const section = node('article');
            const head = node('div');
            head.className = 'bar mix-heading';
            const output = node('output', '—');
            output.dataset.lane = i;
            head.append(node('strong', m.id + '   /   Mixer'), node('span', 'Output'), output);
            section.append(head);
            list.append(section);
            if (!m.table) {
                section.append(node('span', 'Computed layers · edit in source.'));
                return;
            }
            m.table.rows.forEach(({fields: f}, j) => {
                const row = node('div');
                row.className = 'layer';
                row.dataset.layer = j;
                const enabled = node('input');
                enabled.type = 'checkbox';
                enabled.checked = f.enabled.value === true;
                enabled.indeterminate = f.enabled.value == null;
                enabled.disabled = !writable(f.enabled);
                enabled.title = f.enabled.expected;
                enabled.setAttribute('aria-label', 'Enable ' + f.name.expected);
                enabled.onchange = () => apply(i, j, {enabled: enabled.checked});
                const mode = node('select');
                for (const tag of ['Override', 'Additive', 'Multiply']) mode.add(new Option(tag, tag));
                if (!f.mode.value) mode.add(new Option(f.mode.expected, ''));
                mode.value = f.mode.value ?? '';
                mode.disabled = !writable(f.mode);
                mode.setAttribute('aria-label', 'Blend mode of ' + f.name.expected);
                mode.onchange = () => apply(i, j, {mode: mode.value});
                const percent =
                    node('output', f.weight.value == null ? 'ƒ' : round(f.weight.value * 100, 1) + '%');
                const weight = node('input');
                weight.type = 'range';
                weight.min = 0;
                weight.max = 1;
                weight.step = 0.01;
                weight.value = String(f.weight.value ?? 0);
                weight.disabled = !writable(f.weight);
                weight.setAttribute('aria-label', 'Weight of ' + f.name.expected);
                weight.title = f.weight.expected;
                weight.oninput = () => {
                    stop();
                    percent.textContent = round(+weight.value * 100, 1) + '%';
                    request(i * 512 + j, [0, +weight.value, 0, 0]);
                };
                weight.onchange = () => apply(i, j, {weight: +weight.value});
                const jump = node('button', 'Source');
                jump.onclick = () => send('locate', {lane: i, index: j});
                const code = node('code', f.value.expected);
                code.title = code.textContent;
                row.append(
                    enabled, node('span', f.name.value ?? f.name.expected), code, mode, weight, percent, jump);
                section.append(row);
            });
        });
    }
    function configure(data) {
        const same = model?.label === data.timeline.label;
        model = data.timeline;
        token = data.token;
        drag = undefined;
        pending = undefined;
        playing = false;
        values = {};
        displayed = -1;
        duration = model.duration?.value > 0 ? model.duration.value : 1;
        if (!same) {
            lane = 0;
            time = 0;
            selected = undefined;
            $('solo').checked = false;
        }
        document.querySelector('main').hidden = false;
        $('status').textContent = 'Preparing scene…';
        $('scene-name').textContent = model.component;
        if (!same) $('render').hidden = true;
        warn();
        buildLanes();
        mixerRows();
        setLane(Math.min(lane, tracks().length - 1));
        if (awaiting && same) selected = awaiting;
        awaiting = undefined;
        if (!same) {
            const first = keys().findIndex(k => k.fields.curve.value === 'Cubic');
            if (keys().length) selected = {lane, index: Math.max(0, first)};
        }
        if (selected?.lane !== 'cues' && selected?.lane !== lane) selected = undefined;
        if (!chosen()) selected = undefined;
        if (selected) time = chosen().fields.time.value;
        time = clamp(time, 0, scaleEnd);
        inspector();
        draw();
        request();
    }
    function cancel() {
        if (!drag) return;
        time = drag.original.time;
        drag = undefined;
        inspector();
        draw();
        request();
    }
    $('graph').onpointerdown = e => {
        if (drag || e.button !== 0) return;
        const handle = e.target.closest('[data-handle]');
        const start = local(e);
        if (!handle) {
            const path = e.target.closest('[data-lane]');
            if (path) setLane(Number(path.dataset.lane));
            seek(seconds(start.x));
            return;
        }
        const kind = handle.dataset.handle;
        const index = Number(handle.dataset.index);
        const track = kind === 'cue' ? 'cues' : lane;
        const locked = handle.classList.contains('readonly');
        choose(track, index);
        if (locked) return;
        const original = valuesOf(chosen());
        drag = {start, original, kind, lane: track, index, edit: {}, id: e.pointerId};
        $('graph').setPointerCapture(e.pointerId);
    };
    function move(e) {
        if (drag?.id !== e.pointerId) return;
        const {kind, index, start, original} = drag;
        const p = local(e);
        const dx = p.x - start.x, dy = p.y - start.y;
        if (Math.hypot(dx, dy) < 2 && !drag.moved) return;
        drag.moved = true;
        const f = chosen().fields;
        const snapped = $('snap').checked;
        const edit = drag.edit;
        let inspectTime;
        if (kind === 'key' || kind === 'cue') {
            if (writable(f.time)) {
                const before = kind === 'cue' ? 0 : (keys()[index - 1]?.fields.time.value ?? -0.001) + 0.001;
                const after = kind === 'cue' ?
                    scaleEnd :
                    Math.min(scaleEnd, (keys()[index + 1]?.fields.time.value ?? Infinity) - 0.001);
                const desired = original.time + dx * scaleEnd / 683;
                if (before <= after && Math.abs(dx) > 1)
                    edit.time = clamp(round(desired, snapped ? 1 : 3), before, after);
                else
                    delete edit.time;
            }
            if (kind === 'key' && writable(f.value)) {
                if (Math.abs(dy) > 1)
                    edit.value = round(original.value - dy * (high - low) / 181, snapped ? 1 : 5);
                else
                    delete edit.value;
            }
        } else {
            const adjacent = keys()[index + (kind === 'outgoing' ? 1 : -1)].fields.time.value;
            const delta = (adjacent - original.time) / 3;
            if (!Number.isFinite(delta) || delta === 0) return;
            // A key's value is independent of its slopes. Show the actual
            // scene one third into the interval where the tangent has an effect.
            inspectTime = original.time + delta;
            // Keep tangent time at one third of the adjacent segment. Its
            // vertical handle coordinate is the derivative times that span.
            edit[kind] = round(original[kind] - dy * (high - low) / (181 * delta), snapped ? 1 : 5);
        }
        const sample = {...original, ...edit};
        time = inspectTime ?? sample.time;
        for (const key of ['time', 'value', 'incoming', 'outgoing'])
            if (typeof sample[key] === 'number') $(key).value = String(sample[key]);
        draw();
        if (kind === 'cue')
            request();
        else
            request(
                lane * 512 + index,
                [sample.time, sample.value, sample.incoming, sample.outgoing].map(v => v ?? 0));
    }
    $('graph').onpointermove = move;
    $('graph').onpointerup = e => {
        if (drag?.id !== e.pointerId) return;
        move(e);
        const {edit, lane, index} = drag;
        drag = undefined;
        if (Object.keys(edit).length)
            apply(lane, index, edit);
        else {
            draw();
            request();
        }
    };
    $('graph').onlostpointercapture = $('graph').onpointercancel = e => {
        if (drag?.id === e.pointerId) cancel();
    };
    document.addEventListener('keydown', e => {
        if (e.key === 'Escape') cancel();
    });
    document.addEventListener('visibilitychange', () => {
        if (document.hidden && model) {
            stop();
            cancel();
        }
    });
    $('form').onsubmit = e => {
        e.preventDefault();
        if (!chosen()) return;
        const data = {};
        for (const [key, field] of Object.entries(chosen().fields)) {
            if (!writable(field)) continue;
            const input = $(key);
            data[key] = input.type === 'number' ? input.valueAsNumber : input.value;
        }
        apply(selected.lane, selected.index, data);
    };
    function add(track) {
        const at = (track === 'cues' ? events() : keys()).findIndex(row => row.fields.time.value > time);
        awaiting = {lane: track, index: at < 0 ? (track === 'cues' ? events() : keys()).length : at};
        send('add', {lane: track, values: {time, name: 'cue', value: values['track' + lane] ?? 0}});
    }
    $('add').onclick = () => add(lane);
    $('mark').onclick = () => add('cues');
    $('remove').onclick = () => {
        if (!selected) return;
        awaiting = {lane: selected.lane, index: Math.max(0, selected.index - 1)};
        send('remove', selected);
    };
    $('locate').onclick = () => send('locate', selected);
    $('clock').onchange = () => send('select', {index: Number($('clock').value)});
    $('refresh').onclick = () => send('refresh');
    $('live').onclick = () => send('live');
    $('undo').onclick = () => send('undo');
    $('redo').onclick = () => send('redo');
    $('solo').onchange = () => {
        fit();
        draw();
    };
    $('previous').onclick = () => choose(lane, keys().findLastIndex(k => k.fields.time.value < time));
    $('next').onclick = () => choose(lane, keys().findIndex(k => k.fields.time.value > time));
    $('scrub').oninput = () => seek(Number($('scrub').value) * scaleEnd / 10000);
    $('play').onclick = () => {
        if (playing) {
            seek(time);
            return;
        }
        if (duration <= 0) return;
        selected = undefined;
        playing = true;
        last = performance.now();
        if (time >= duration) time = 0;
        inspector();
        draw();
        request();
    };
    window.addEventListener('message', event => {
        const data = event.data;
        if (data.names) {
            $('clock').replaceChildren(...data.names.map((name, i) => new Option(name, String(i))));
            $('clock').value = String(data.selected);
            $('clock').disabled = data.names.length < 2;
        }
        if (data.type === 'history') {
            $('undo').disabled = !data.undo;
            $('redo').disabled = !data.redo;
        }
        if (data.type === 'model') configure(data);
        if (data.type === 'empty') {
            token = data.token;
            model = undefined;
            playing = false;
            pending = undefined;
            document.querySelector('main').hidden = true;
            warn(data.message);
        }
        if (token !== data.token) return;
        if (data.type === 'frame') frame(data);
        if (data.type === 'notice') {
            awaiting = undefined;
            if (model) {
                inspector();
                mixerRows();
                draw();
                request();
            }
            warn(data.message);
        }
        if (data.type === 'error') {
            stop();
            $('render').hidden = true;
            $('status').textContent = 'Scene unavailable';
            warn(data.message);
        }
    });
    send('ready');
})();
