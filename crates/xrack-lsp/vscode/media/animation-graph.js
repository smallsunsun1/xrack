(() => {
    'use strict';
    const vscode = acquireVsCodeApi();
    const $ = id => document.getElementById(id);
    const svg = (tag, attributes, parent, text) => {
        const element = document.createElementNS('http://www.w3.org/2000/svg', tag);
        for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, String(value));
        if (text != null) element.textContent = text;
        parent.append(element);
        return element;
    };
    const cropped = (text, max) => text.length > max ? text.slice(0, max - 1) + '…' : text;
    let graph, token = 0, selected, trace, dragging, playing = false;
    let positions = [], controls = {}, awaiting;
    let width = 760, height = 330;
    const states = () => graph.states.rows;
    const edges = () => graph.transitions.rows;
    const value = field => field.value ?? field.expected;
    const id = i => states()[i]?.fields.id.value;
    const send = (type, more = {}) => vscode.postMessage({type, token, ...more});
    function notify(message = '') {
        $('notice').textContent = message;
        $('notice').hidden = !message;
    }
    function trigger(fields) {
        const on = fields.on.value;
        return !on ? fields.on.expected : on.kind === 'finished' ? 'Finished' : on.signal;
    }
    function describe(table, index) {
        const f = graph[table].rows[index].fields;
        return table === 'states' ? 'State  ·  ' + value(f.id) + '   /   ' + value(f.clip) :
                                    '#' + (index + 1) + '   ' + (value(f.from) || 'Any') + ' → ' + value(f.to) +
                '    ·    ' + trigger(f) + (f.enabled.value === true ? '' : '   [' + value(f.enabled) + ']');
    }
    function arrange() {
        const n = states().length;
        const cols = n > 8 ? 3 : n > 1 ? 2 : 1;
        const rows = Math.max(1, Math.ceil(n / cols));
        width = cols === 3 ? 1040 : 760;
        height = Math.max(210, rows * 162 + 10);
        positions = states().map(
            (_, i) =>
                ({x: 137 + (i % cols) * ((width - 384) / (cols - 1 || 1)), y: 85 + Math.floor(i / cols) * 162}));
        const target = edges().find(edge => !value(edge.fields.from))?.fields.to.value;
        const first = positions[states().findIndex(state => value(state.fields.id) === target)];
        positions.push({x: width - 65, y: first?.y ?? 85});
        draw();
    }
    function paint() {
        for (const item of $('canvas').querySelectorAll('[data-table]')) {
            const i = Number(item.dataset.index);
            const table = item.dataset.table;
            const active = selected?.table === table && selected?.index === i && i >= 0;
            item.classList.toggle('selected', active);
            item.setAttribute('aria-pressed', String(active));
            item.classList.toggle(
                'running', i >= 0 && i === (table === 'states' ? trace?.state : trace?.transition));
        }
    }
    function pickable(element, table, index) {
        element.dataset.table = table;
        element.dataset.index = index;
        element.setAttribute('role', 'button');
        element.setAttribute('tabindex', '0');
        const description = index < 0 ? 'Any active state' : describe(table, index);
        element.setAttribute('aria-label', description);
        svg('title', {}, element, description);
        element.onkeydown = event => {
            if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault();
                choose(table, index);
            }
        };
    }
    function placeNode(i) {
        const wild = i === states().length;
        const f = states()[i]?.fields;
        const p = positions[i], w = wild ? 48 : 83, h = wild ? 20 : 35;
        const g = svg(
            'g',
            {class: wild ? 'node wild' : 'node', transform: 'translate(' + p.x + ' ' + p.y + ')', 'data-pos': i},
            $('nodes'));
        svg('rect', {x: -w, y: -h, width: w * 2, height: h * 2, rx: wild ? 18 : 10}, g);
        if (wild) {
            svg('text', {x: 0, y: 4, 'text-anchor': 'middle'}, g, 'Any state');
            svg('title', {}, g, 'An empty from field matches any active state');
            return;
        }
        pickable(g, 'states', i);
        svg('text', {class: 'title', x: -69, y: -9}, g, cropped(id(i) || '(empty)', 11));
        svg('text', {class: 'badge', x: 69, y: -10, 'text-anchor': 'end'}, g,
            f.looping.value == null ? 'ƒ' :
                f.looping.value     ? 'LOOP' :
                                      'ONCE');
        const rate = f.rate.value == null ? 'ƒ' : cropped(String(value(f.rate)), 6) + '×';
        svg('text', {class: 'clip', x: -69, y: 16}, g, cropped(String(value(f.clip)), 10) + '  ·  ' + rate);
        svg('circle', {class: 'port', cx: w, cy: 0, r: 6}, g);
    }
    // Fan parallel edges out on opposite sides of the same chord.
    function wire(i, a, b, offset, loop) {
        const f = edges()[i].fields;
        const start = positions[a], end = positions[b];
        let d;
        if (a === b) {
            const y = start.y - 35;
            const lift = Math.min(52 + loop * 16, Math.max(28, (y - 9) * 1.25));
            d = 'M' + (start.x - 35) + ' ' + y + ' c-41 -' + lift + ' 111 -' + lift + ' 70 0';
        } else {
            const dx = end.x - start.x, dy = end.y - start.y;
            const length = Math.hypot(dx, dy) || 1;
            const control = {
                x: (start.x + end.x) / 2 - dy * offset / length,
                y: (start.y + end.y) / 2 + dx * offset / length
            };
            function boundary(p, w, h) {
                const x = control.x - p.x, y = control.y - p.y;
                const t = 1 / Math.max(Math.abs(x) / w, Math.abs(y) / h, 0.001);
                return (p.x + x * t) + ' ' + (p.y + y * t);
            }
            d = 'M' + (a === states().length ? boundary(start, 50, 21) : boundary(start, 85, 37)) + ' Q' +
                control.x + ' ' + control.y + ' ' + boundary(end, 89, 41);
        }
        const g =
            svg('g',
                {class: 'link' +
                     (f.enabled.value == null ? ' guard' :
                          f.enabled.value     ? '' :
                                                ' disabled')},
                $('edges'));
        pickable(g, 'transitions', i);
        const line = svg('path', {d, class: 'line'}, g);
        svg('path', {d, class: 'hit'}, g);
        const diagonal = Math.abs(start.y - end.y) > 60 && Math.abs(start.x - end.x) > 170;
        const at = line.getPointAtLength(line.getTotalLength() * (diagonal ? 0.28 : 0.5));
        const compact = a === states().length || Math.abs(start.x - end.x) < 100;
        const title = cropped(trigger(f), a === states().length ? 7 : compact ? 10 : 16);
        svg('text',
            {x: at.x, y: at.y + (a === states().length ? -9 : 4), 'text-anchor': 'middle', class: 'caption'}, g,
            title);
        g.onclick = () => choose('transitions', i);
    }
    function draw() {
        $('canvas').setAttribute('viewBox', '0 0 ' + width + ' ' + height);
        $('edges').replaceChildren();
        $('nodes').replaceChildren();
        const lookup = new Map(states().map((state, i) => [value(state.fields.id), i]));
        const groups = new Map();
        let missing = 0, any = false;
        edges().forEach(({fields}, i) => {
            const a = fields.from.value === '' ? states().length : lookup.get(fields.from.value);
            const b = lookup.get(fields.to.value);
            if (a == null || b == null) {
                missing++;
                return;
            }
            if (a === states().length) any = true;
            const key = Math.min(a, b) + '/' + Math.max(a, b);
            if (!groups.has(key)) groups.set(key, []);
            groups.get(key).push({a, b, i});
        });
        for (const group of groups.values())
            group.forEach(({a, b, i}, n) => {
                const direction = a < b ? 1 : -1;
                wire(i, a, b, direction * (n - (group.length - 1) / 2) * 74, n);
            });
        states().forEach((_, i) => placeNode(i));
        if (any) placeNode(states().length);
        $('counts').textContent = states().length + ' states  /  ' + edges().length + ' transitions' +
            (missing ? '  ·  ' + missing + ' unresolved' : '');
        paint();
    }
    function point(event) {
        return new DOMPoint(event.clientX, event.clientY).matrixTransform($('canvas').getScreenCTM().inverse());
    }
    $('canvas').onpointerdown = event => {
        const node = event.target.closest('[data-pos]');
        if (!node || event.button !== 0 || dragging) return;
        const index = Number(node.dataset.pos);
        const p = point(event);
        const link = event.target.classList.contains('port');
        dragging = {index, p, link, origin: positions[index], pointer: event.pointerId};
        $('canvas').setPointerCapture(event.pointerId);
    };
    $('canvas').onpointermove = event => {
        if (dragging?.pointer !== event.pointerId) return;
        const {origin, p, index, link} = dragging;
        const next = point(event);
        const dx = next.x - p.x, dy = next.y - p.y;
        if (Math.hypot(dx, dy) < 4 && !dragging.moved) return;
        dragging.moved = true;
        if (link) {
            $('draft').setAttribute('d', 'M' + (origin.x + 83) + ' ' + origin.y + ' L' + next.x + ' ' + next.y);
        } else {
            positions[index] = {
                x: Math.max(90, Math.min(width - 90, origin.x + dx)),
                y: Math.max(44, Math.min(height - 44, origin.y + dy))
            };
            draw();
        }
    };
    function release() {
        dragging = undefined;
        $('draft').removeAttribute('d');
    }
    $('canvas').onpointerup = event => {
        if (dragging?.pointer !== event.pointerId) return;
        const {index, moved, link} = dragging;
        release();
        if (link) {
            const p = point(event);
            const target = positions.findIndex(
                (v, i) => i < states().length && Math.abs(v.x - p.x) < 84 && Math.abs(v.y - p.y) < 36);
            if (target >= 0)
                choose('transitions', -1, {from: id(index), to: id(target)});
            else
                notify('Drop the port onto a destination state.');
        } else if (!moved && index < states().length)
            choose('states', index);
    };
    $('canvas').onlostpointercapture = release;
    $('canvas').onpointercancel = release;

    function choose(table, index, initial = {}) {
        notify();
        selected = {table, index};
        const state = table === 'states';
        const fields = graph[table].rows[index]?.fields;
        const creating = !fields;
        $('row').value = table + '/' + index;
        $('locate').disabled = $('remove').disabled = creating;
        $('apply').textContent = creating ? (state ? 'Add state' : 'Add link') : 'Apply';
        $('fields').replaceChildren();
        controls = {};
        let guarded = false;
        function input(key, title, defaultValue, options, wide = false) {
            const field = fields?.[key];
            const locked = field && (field.value == null || field.comment);
            const value = locked ? field.expected : (field?.value ?? initial[key] ?? defaultValue);
            const label = document.createElement('label');
            label.textContent = title + (locked ? '  ƒ' : '');
            if (wide) label.classList.add('wide');
            const item = document.createElement(options && !locked ? 'select' : 'input');
            item.id = 'edit-' + key;
            if (locked) {
                guarded = true;
                item.readOnly = true;
                item.title = field.expected;
            } else {
                controls[key] = item;
                if (options) {
                    for (const [code, name] of options) item.add(new Option(name, code));
                    const code = key === 'on' ? value.kind : String(value);
                    if (!options.some(option => option[0] === code))
                        item.add(new Option('Unknown · ' + code, code));
                } else if (key === 'rate' || key === 'blend') {
                    item.type = 'number';
                    item.step = 'any';
                    if (key === 'blend') item.min = '0';
                }
            }
            item.value = String(key === 'on' && !locked ? value.kind : value);
            label.append(item);
            $('fields').append(label);
            return item;
        }
        const flags = [['true', 'True'], ['false', 'False']];
        if (state) {
            input('id', 'State ID', '', null, true);
            input('clip', 'Clip', '', null, true);
            input('rate', 'Rate', 1);
            input('looping', 'Loop', true, flags);
        } else {
            const names = states().map((_, i) => [id(i), id(i)]);
            input('from', 'From', '', [['', 'Any state'], ...names]);
            input('to', 'To', id(0) ?? '', names);
            const on = input('on', 'Trigger', {kind: 'signal'}, [['signal', 'Signal'], ['finished', 'Finished']]);
            if (controls.on) {
                const signal = input('signal', 'Signal', fields?.on.value.signal ?? '', null, true);
                const update = () => {
                    signal.parentElement.hidden = on.value !== 'signal';
                };
                on.onchange = update;
                update();
            }
            input('enabled', 'Enabled', true, flags);
            input('priority', 'Priority', '0');
            input('blend', 'Blend (s)', 0);
        }
        $('hint').textContent = guarded ? 'ƒ  Computed or annotated fields stay in source.' :
            state ? 'Drag a port to connect states. A rename also updates literal links and start / named calls.' :
                    'Any state matches all active states. A higher priority wins.';
        paint();
    }
    function values() {
        const result = {};
        for (const [key, input] of Object.entries(controls)) {
            if (key === 'signal') continue;
            if (key === 'on')
                result.on = input.value === 'finished' ? {kind: 'finished'} :
                                                         {kind: 'signal', signal: controls.signal.value};
            else if (key === 'enabled' || key === 'looping')
                result[key] = input.value === 'true';
            else if (input.type === 'number')
                result[key] = input.valueAsNumber;
            else
                result[key] = input.value;
        }
        return result;
    }
    function configure(message) {
        const same = graph?.label === message.current.label && graph?.id === message.current.id;
        token = message.token;
        graph = message.current;
        trace = undefined;
        release();
        $('row').replaceChildren();
        document.querySelector('main').hidden = false;
        for (const table of ['states', 'transitions']) {
            graph[table].rows.forEach((_, i) => $('row').add(new Option(describe(table, i), table + '/' + i)));
        }
        $('connect').disabled = !states().length;
        $('run').disabled = !graph.id;
        $('run').title = graph.id ? 'Restart on each edit' : 'Give the graph an ID to inspect it';
        if (!same || positions.length !== states().length + 1)
            arrange();
        else
            draw();
        const pick = same ? (awaiting ?? selected) : undefined;
        awaiting = undefined;
        if (pick && graph[pick.table].rows[pick.index])
            choose(pick.table, pick.index);
        else
            choose('states', states().length ? 0 : -1);
    }
    function running(enabled) {
        playing = enabled;
        trace = undefined;
        $('run').textContent = enabled ? '■ Stop scene' : '▶ Run scene';
        $('stage').hidden = !enabled;
        $('render').removeAttribute('src');
        $('render').hidden = true;
        $('state').textContent = 'Starting scene…';
        $('event').textContent = '';
        $('trail').replaceChildren();
        $('follow').disabled = true;
        $('detail').textContent = 'Click the scene to play. Editing the graph restarts this preview.';
        if (graph) paint();
    }
    function frame(message) {
        if (!playing || !graph) return;
        if (message.image) {
            $('render').src = 'data:image/png;base64,' + message.image;
            $('render').hidden = false;
        }
        const snapshot = message.snapshot;
        if (!snapshot) {
            $('state').textContent = 'Waiting for graph playback';
            return;
        }
        if (trace && trace.ticket === snapshot.ticket && trace.state === snapshot.state &&
            trace.transition === snapshot.transition)
            return;
        trace = snapshot;
        const edge = edges()[trace.transition];
        const name = id(trace.state);
        $('state').textContent = name ?? 'Ready';
        $('event').textContent = trace.ticket === '0' ? 'Start the scene using its controls' :
                                                        'Request ' + trace.ticket +
                (edge ? '   ·   ' + describe('transitions', trace.transition) : '   ·   Direct start');
        $('follow').disabled = !edge;
        if (name) {
            const item = document.createElement('button');
            item.textContent = '#' + trace.ticket + ' ' + name;
            item.onclick = () =>
                edge ? choose('transitions', snapshot.transition) : choose('states', snapshot.state);
            $('trail').append(item);
            while ($('trail').childElementCount > 8) $('trail').firstChild.remove();
        }
        paint();
    }
    window.addEventListener('message', event => {
        const data = event.data;
        if (data.names) {
            $('graph').replaceChildren(...data.names.map((v, i) => new Option(v, String(i))));
            $('graph').value = String(data.selected);
            $('graph').disabled = data.names.length < 2;
        }
        if (data.type === 'model') configure(data);
        if (data.type === 'empty') {
            token = data.token;
            graph = undefined;
            document.querySelector('main').hidden = true;
            notify(data.message);
        }
        if (data.type === 'history') {
            $('undo').disabled = !data.undo;
            $('redo').disabled = !data.redo;
        }
        if (data.token !== token) return;
        if (data.type === 'notice') {
            awaiting = undefined;
            notify(data.message);
        }
        if (data.type === 'running') running(true);
        if (data.type === 'stopped') {
            running(false);
            if (data.message) notify(data.message);
        }
        if (data.type === 'frame') frame(data);
    });
    $('form').onsubmit = event => {
        event.preventDefault();
        const {table, index} = selected;
        awaiting = {table, index: index < 0 ? graph[table].rows.length : index};
        send('apply', {table, index, values: values()});
    };
    $('row').onchange = () => {
        const [table, index] = $('row').value.split('/');
        choose(table, Number(index));
    };
    $('add').onclick = () => choose('states', -1);
    $('connect').onclick = () =>
        choose('transitions', -1, {from: selected?.table === 'states' ? id(selected.index) ?? '' : ''});
    $('layout').onclick = arrange;
    $('locate').onclick = () => send('locate', selected);
    $('remove').onclick = () => send('remove', selected);
    $('undo').onclick = () => send('undo');
    $('redo').onclick = () => send('redo');
    $('refresh').onclick = () => send('refresh');
    $('live').onclick = () => send('live');
    $('graph').onchange = () => send('select', {index: Number($('graph').value)});
    $('run').onclick = () => send('run', {enabled: !playing});
    $('restart').onclick = () => send('run', {enabled: true});
    $('follow').onclick = () => {
        if (trace?.transition >= 0) choose('transitions', trace.transition);
    };
    $('render').onclick = event => {
        const rect = $('render').getBoundingClientRect();
        send('click', {x: (event.clientX - rect.left) / rect.width, y: (event.clientY - rect.top) / rect.height});
    };
    send('ready');
})();
