(() => {
    'use strict';
    const vscode = acquireVsCodeApi();
    const {fields, numeric, read, layout, editable} = window.clipSchedule;
    const $ = id => document.getElementById(id);
    const send = (type, data = {}) => vscode.postMessage({type, token, ...data});
    const round = (v, n = 4) => Number(v.toFixed(n));
    const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
    const palette = document.body.classList.contains('vscode-light') ?
        ['#047866', '#ad5808', '#4054ca', '#913785'] :
        ['#54e5c4', '#ffbc73', '#9ab5ff', '#e49bed'];
    let token = 0, model, rows = [], plan, selected = 0, nextSelection;
    let time = 0, drag, playing = false, last, sequence = 0, displayed = -1, pending, queued = false;
    let width = 760, unit = 1;
    function notice(message = '') {
        $('notice').hidden = !message;
        $('notice').textContent = message;
    }
    function svg(parent, tag, attributes, content) {
        const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
        for (const [key, value] of Object.entries(attributes)) el.setAttribute(key, String(value));
        if (content != null) el.textContent = content;
        parent.append(el);
        return el;
    }
    function color(resource) {
        return palette[model.library.clips.indexOf(resource) % palette.length];
    }
    const local = e => new DOMPoint(e.clientX, e.clientY).matrixTransform($('chart').getScreenCTM().inverse());
    const x = t => 34 + t * unit;
    function transport() {
        const end = plan?.duration ?? 0;
        $('play').textContent = playing ? 'Ⅱ Pause' : '▶ Play';
        $('play').disabled = $('position').disabled = !end || !!plan?.error;
        $('position').value = String(end ? Math.round(time * 10000 / end) : 0);
        $('time').textContent = time.toFixed(2) + ' / ' + end.toFixed(2) + ' s';
        const head = $('head');
        head.replaceChildren();
        const px = x(time);
        svg(head, 'line', {x1: px, x2: px, y1: 26, y2: 181});
        svg(head, 'polygon', {points: (px - 6) + ',21 ' + (px + 6) + ',21 ' + px + ',30'});
    }
    function draw() {
        const ruler = $('ruler'), bands = $('bands'), markers = $('markers');
        for (const el of [ruler, bands, markers]) el.replaceChildren();
        if (!drag) {
            width = Math.max(760, Math.min(12000, plan.spans.length * 186));
            unit = (width - 56) / (plan.duration || 1);
            $('chart').setAttribute('viewBox', '0 0 ' + width + ' 190');
            $('chart').setAttribute('width', String(width));
            $('chart').setAttribute('height', '190');
            if (width > 760)
                $('chart').classList.add('wide');
            else
                $('chart').classList.remove('wide');
        }
        const steps = Math.max(1, Math.round(width / 83));
        for (let j = 0; j <= steps; j++) {
            const t = plan.duration * j / steps, px = x(t);
            svg(ruler, 'line', {x1: px, x2: px, y1: 24, y2: 181});
            svg(ruler, 'text', {x: px, y: 14, 'text-anchor': 'middle'}, round(t, 3) + 's');
        }
        for (let i = 0; i < 2; i++) {
            const top = 35 + 78 * i;
            svg(ruler, 'rect', {
                x: 26,
                y: top - 4,
                width: width - 35,
                height: 66,
                rx: 7,
                fill: 'var(--grid)',
                'fill-opacity': 0.26
            });
            svg(ruler, 'text', {x: 9, y: top + 34}, i ? 'B' : 'A');
        }
        for (const [i, s] of plan.spans.entries()) {
            const left = x(s.start), right = x(s.end), w = right - left, top = 35 + (i % 2) * 78;
            const shade = color(s.resource);
            const active = selected === i;
            const group = svg(bands, 'g', {
                class: 'segment',
                'data-index': i,
                role: 'button',
                tabindex: 0,
                'aria-pressed': active,
                'aria-label': 'Segment ' + (i + 1) + ', ' + s.clip
            });
            svg(group, 'title', {}, s.clip + ' · ' + round(s.start) + ' to ' + round(s.end) + ' s');
            svg(group, 'rect', {
                x: left,
                y: top,
                width: w,
                height: 57,
                rx: 6,
                fill: shade,
                'fill-opacity': active ? 0.28 : 0.13,
                stroke: shade,
                class: active ? 'selected' : ''
            });
            const overlap = s.overlap * unit;
            if (overlap > 0) {
                const other = i % 2 ? top - 20 : top + 57;
                svg(group, 'rect',
                    {x: left, y: other, width: overlap, height: 20, fill: shade, 'fill-opacity': 0.12});
                for (const slope of [0, 1]) {
                    svg(group, 'line', {
                        x1: left,
                        y1: other + 18 * slope + 1,
                        x2: left + overlap,
                        y2: other + 19 - 18 * slope,
                        stroke: shade,
                        'stroke-width': 1.3
                    });
                }
                svg(group, 'path', {
                    d: 'M' + left + ' ' + top + ' v57 l' + overlap + ' -57 Z',
                    fill: shade,
                    'fill-opacity': 0.15
                });
            }
            if (w > 45) {
                const text = (s.reverse ? '◀ ' : '▶ ') + s.clip;
                const capacity = Math.floor((w - 24) / 7);
                svg(group, 'text', {x: left + 12, y: top + 20},
                    text.length <= capacity ? text : text.slice(0, capacity - 1) + '…');
                if (w > 120)
                    svg(group, 'text', {x: left + 12, y: top + 40, class: 'meta'},
                        round(s.length, 3) + ' s   ·   ' + round(s.speed, 3) + '×');
            }
            for (const [field, px] of [['from', left], ['to', right]]) {
                if (w < 15 || !editable(model.segments.rows[i].fields[field])) continue;
                svg(group, 'rect', {
                    x: field === 'from' ? px + 1 : px - 8,
                    y: top + 8,
                    width: 7,
                    height: 41,
                    rx: 3,
                    fill: shade,
                    'fill-opacity': active ? 0.9 : 0.5,
                    'data-trim': field
                });
            }
            group.onkeydown = e => {
                if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    select(i, true);
                }
            };
            for (const marker of s.markers) {
                const px = x(marker.at);
                svg(markers, 'line',
                    {x1: px, x2: px, y1: top + 2, y2: top + 56, stroke: shade, 'stroke-dasharray': '3 4'});
                svg(markers, 'polygon', {
                    points: (px - 5) + ',' + top + ' ' + (px + 5) + ',' + top + ' ' + px + ',' + (top + 7),
                    fill: shade
                });
                if (right - px > 42)
                    svg(markers, 'text', {x: px + 5, y: top + 46},
                        marker.name.slice(0, Math.floor((right - px - 9) / 7)));
            }
        }
        transport();
    }
    function request(slot = -1, values = [0, 0, 0, 0]) {
        if (!model) return;
        pending = {time, slot, values, sequence: ++sequence};
        transport();
        if (queued) return;
        queued = true;
        requestAnimationFrame(() => {
            queued = false;
            if (pending) send('frame', pending);
            pending = undefined;
        });
    }
    function frame(data) {
        if (!model || data.sequence < displayed) return;
        const image = new Image(), id = token;
        image.onload = () => {
            if (id !== token || !model || displayed > data.sequence) return;
            if (!drag && !playing && data.sequence !== sequence) return;
            displayed = data.sequence;
            const v = data.values, left = rows[v.left], right = rows[v.right];
            $('left').textContent = left ?
                '#' + (v.left + 1) + '  ' + left.clip + '   ·   ' + v.local.toFixed(3) + ' s' :
                'No active clip';
            $('right').textContent = right ? '#' + (v.right + 1) + '  ' + right.clip + '   ·   ' +
                    v.other.toFixed(3) + ' s   /   ' + round(100 * v.weight, 1) + '%' :
                                             'Single clip';
            $('weight').value = v.weight;
            $('status').textContent = 'Sampled ' + v.time.toFixed(3) + ' s   ·   Game clock paused';
            $('render').src = image.src;
            $('render').hidden = false;
            if (playing && displayed === sequence) {
                const now = performance.now();
                time = (time + (now - last) / 1000) % plan.duration;
                last = now;
                request();
            }
        };
        image.onerror = () => {
            if (id === token) {
                playing = false;
                transport();
                notice('Frame unavailable.');
            }
        };
        image.src = 'data:image/png;base64,' + data.image;
    }
    function inspector() {
        const row = rows[selected];
        $('edit').hidden = !row;
        $('row').value = String(selected);
        for (const id of ['source', 'earlier', 'later', 'prev', 'next', 'definition']) $(id).disabled = !row;
        if (!row) {
            $('hint').textContent = 'Add a clip from the library to begin.';
            return;
        }
        $('earlier').disabled = $('prev').disabled = selected === 0;
        $('later').disabled = $('next').disabled = selected + 1 === rows.length;
        const current = model.segments.rows[selected].fields;
        for (const key of fields) {
            const item = $(key);
            item.disabled = !editable(current[key]) || key === 'overlap' && selected === 0 && row.overlap === 0;
            item.title = current[key].expected;
            item.value = row[key] ?? '';
        }
        $('flip').disabled = !editable(current.from) || !editable(current.to);
        const clip = model.library.clips.find(c => c.name === row.clip);
        $('definition').disabled = !clip;
        $('hint').textContent = clip ? clip.channels.map(c => c.name).join('  /  ') +
                '   ·   Drag ends to trim. Drag a block to blend. Escape cancels.' :
                                       'Select a clip from the library.';
    }
    function select(index, jump = false) {
        if (!rows[index]) return;
        playing = false;
        selected = index;
        const s = plan.spans[index];
        if (jump && s) time = s.start + (s.overlap ? s.overlap / 2 : s.length / 2);
        inspector();
        draw();
        if (jump) {
            $('bands').querySelector('[data-index="' + index + '"]')?.scrollIntoView({
                block: 'nearest',
                inline: 'nearest'
            });
            request();
        }
    }
    function configure(data) {
        const same = model?.label === data.entry.label;
        model = data.entry;
        token = data.token;
        drag = pending = undefined;
        playing = false;
        rows = model.segments.rows.map(read);
        plan = layout(rows, model.library);
        selected = clamp(same ? nextSelection ?? selected : 0, 0, Math.max(0, rows.length - 1));
        nextSelection = undefined;
        time = same ? clamp(time, 0, plan.duration) : 0;
        $('component').textContent = model.component;
        $('status').textContent = 'Preparing scene…';
        $('library').replaceChildren();
        $('file').textContent = decodeURIComponent(model.library.uri.split('/').pop());
        $('row').replaceChildren(...rows.map(
            (r, i) => new Option((i + 1) + '   /   ' + r.clip + (r.from > r.to ? '   ↶' : ''), String(i))));
        $('clip').replaceChildren();
        for (const clip of model.library.clips) {
            const button = document.createElement('button');
            button.textContent = '+ ' + clip.name + '   ' + round(clip.duration, 3) + ' s';
            button.title = 'Append ' + clip.name;
            button.onclick = () => {
                nextSelection = rows.length;
                send('add', {clip: clip.name});
            };
            $('library').append(button);
            $('clip').add(new Option(clip.name, clip.name));
        }
        document.querySelector('main').hidden = false;
        if (!same) $('render').hidden = true;
        notice(plan.error);
        inspector();
        draw();
        request();
    }
    function cancel() {
        if (!drag) return;
        time = drag.time;
        drag = undefined;
        plan = layout(rows, model.library);
        inspector();
        draw();
        request();
    }
    const chart = $('chart');
    chart.onpointerdown = e => {
        if (!model || drag || e.button) return;
        playing = false;
        const group = e.target.closest('.segment');
        const p = local(e);
        if (!group) {
            time = clamp((p.x - 34) / unit, 0, plan.duration);
            request();
            return;
        }
        const index = Number(group.dataset.index);
        const field = e.target.dataset.trim ?? 'overlap';
        select(index);
        const s = plan.spans[index];
        if (!s) return;
        const current = rows[index];
        const enabled = (field !== 'overlap' || index !== 0) && editable(model.segments.rows[index].fields[field]);
        drag = {id: e.pointerId, index, field, start: p.x, original: current, allowed: enabled, time, span: s};
        chart.setPointerCapture(e.pointerId);
    };
    function move(e) {
        if (drag?.id !== e.pointerId || !drag.allowed) return;
        const {field, index, original, span} = drag;
        const d = local(e).x - drag.start;
        if (Math.abs(d) < 2 && !drag.moved) return;
        drag.moved = true;
        const change = field === 'overlap' ? -d / unit : d / unit * span.speed * (span.reverse ? -1 : 1);
        const desired = round(original[field] + change, $('snap').checked ? 1 : 3);
        const upper = field === 'overlap' ? Math.min(span.available, span.length - 0.001) : span.resource.duration;
        const updated = {...original, [field]: clamp(desired, 0, upper)};
        const attempt = layout(rows.map((row, j) => j === index ? updated : row), model.library);
        if (attempt.error || (updated.from > updated.to) !== span.reverse) return;
        plan = attempt;
        const next = plan.spans[index];
        drag.update = updated;
        time = field === 'overlap' ? next.start + next.overlap / 2 : field === 'from' ? next.start : next.end;
        $(field).value = String(updated[field]);
        draw();
        request(index, numeric.map(k => updated[k]));
    }
    chart.onpointermove = move;
    chart.onpointerup = e => {
        if (drag?.id !== e.pointerId) return;
        move(e);
        const {index, field, update} = drag;
        drag = undefined;
        if (update && update[field] !== rows[index][field]) {
            send('apply', {index, values: {[field]: update[field]}});
        } else
            select(index, true);
    };
    chart.onlostpointercapture = chart.onpointercancel = e => {
        if (drag?.id === e.pointerId) cancel();
    };
    document.addEventListener('keydown', e => {
        if (e.key === 'Escape') cancel();
    });
    document.addEventListener('visibilitychange', () => {
        if (document.hidden && model) {
            playing = false;
            cancel();
            transport();
        }
    });
    $('sequence').onchange = () => send('select', {index: Number($('sequence').value)});
    $('refresh').onclick = () => send('refresh');
    $('live').onclick = () => send('live');
    $('undo').onclick = () => send('undo');
    $('redo').onclick = () => send('redo');
    $('source').onclick = () => send('locate', {index: selected});
    $('definition').onclick = () => send('library', {clip: rows[selected].clip});
    $('row').onchange = () => select(Number($('row').value), true);
    $('clip').onchange = () => {
        const clip = model.library.clips.find(c => c.name === $('clip').value);
        if (!clip) return;
        $('from').value = '0';
        $('to').value = String(clip.duration);
    };
    $('edit').onsubmit = e => {
        e.preventDefault();
        const values = {};
        for (const key of fields)
            if (!$(key).disabled) values[key] = key === 'clip' ? $(key).value : $(key).valueAsNumber;
        send('apply', {index: selected, values});
    };
    $('flip').onclick = () => {
        const row = rows[selected];
        send('apply', {index: selected, values: {from: row.to, to: row.from}});
    };
    $('remove').onclick = () => {
        nextSelection = Math.max(0, selected - 1);
        send('remove', {index: selected});
    };
    function reorder(direction) {
        nextSelection = selected + direction;
        send('apply', {index: selected, move: direction});
    }
    $('earlier').onclick = () => reorder(-1);
    $('later').onclick = () => reorder(1);
    $('prev').onclick = () => select(selected - 1, true);
    $('next').onclick = () => select(selected + 1, true);
    $('position').oninput = () => {
        playing = false;
        time = +$('position').value * plan.duration / 10000;
        request();
    };
    $('play').onclick = () => {
        playing = !playing;
        last = performance.now();
        if (time >= plan.duration) time = 0;
        request();
    };
    window.addEventListener('message', event => {
        const data = event.data;
        if (data.names) {
            $('sequence').replaceChildren(...data.names.map((s, i) => new Option(s, String(i))));
            $('sequence').value = String(data.selected);
            $('sequence').disabled = data.names.length < 2;
        }
        if (data.type === 'history') {
            $('undo').disabled = !data.undo;
            $('redo').disabled = !data.redo;
        }
        if (data.type === 'empty') {
            token = data.token;
            playing = false;
            model = pending = undefined;
            document.querySelector('main').hidden = true;
            notice(data.message);
        }
        if (data.type === 'model') configure(data);
        if (data.token !== token) return;
        if (data.type === 'frame') frame(data);
        if (data.type === 'notice' || data.type === 'error') {
            nextSelection = undefined;
            playing = false;
            notice(data.message);
            if (model) {
                inspector();
                transport();
            }
            if (data.type === 'error') {
                $('render').hidden = true;
                $('status').textContent = 'Scene unavailable';
            }
        }
    });
    send('ready');
})();
