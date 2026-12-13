(() => {
    'use strict';
    const vscode = acquireVsCodeApi();
    const $ = id => document.getElementById(id);
    const node = (type, text, cls) => {
        const el = document.createElement(type);
        if (text != null) el.textContent = text;
        if (cls) el.className = cls;
        return el;
    };
    let model, snapshot, selected, token = 0;
    function busy(value) {
        document.querySelector('main').inert = value;
        $('tools').inert = value;
        $('selection').inert = value;
    }
    function send(type, params = {}) {
        // A source transaction invalidates every handle and edit range.
        // Block a second action immediately, including during the LSP debounce.
        if (['move', 'duplicate', 'remove', 'undo', 'redo', 'room', 'mode', 'reparent', 'collider', 'body', 'joint'].includes(type)) {
            if ($('tools').inert) return;
            busy(true);
        }
        if (type === 'restart') busy(true);
        vscode.postMessage({type, token, ...params});
    }
    const key = row => JSON.stringify([row.id, row.part]);
    const active = row => row.ticket !== '0';
    const state = row => active(row) ? 'Active' : row.removed ? 'Removed' : 'Dormant';
    const label = row => row.id + ' / ' + row.part;
    const coordinates = point => point.map(n => Number.isFinite(n) ? String(+n.toFixed(3)) : '–').join('  ·  ');
    const current = () => snapshot?.rows.find(row => key(row) === selected);
    function notice(text = '') {
        $('notice').textContent = text;
        $('notice').hidden = !text;
    }
    let layout, editing = false, focus, viewport, linkEditor;
    let volumes, dynamics;
    const inspecting = () => Boolean($('collisions').checked);
    const linking = () => editing && $('links').checked && !inspecting();
    function selectBox(row) {
        selected = key(row);
        $('filter').value = '';
        tree();
        $('tree').querySelector('[aria-pressed=true]')?.scrollIntoView({block:'nearest'});
    }
    function mode() {
        const on = linking(), boxes = inspecting();
        if (boxes && !volumes) {
            volumes = window.worldColliders.create(send, selectBox, notice);
            dynamics = window.worldDynamics.create(send, notice, details, selectBox);
        }
        volumes?.cancel();
        $('physics').hidden = !boxes;
        $('boxes').toggleAttribute('hidden', !boxes);
        if (boxes) picked = [];
        $('hierarchy').hidden = !on;
        $('selection').hidden = $('placement').hidden = !editing || on || boxes;
        $('links').disabled = !model.table || boxes;
        $('handles').toggleAttribute('hidden', !editing || on || boxes);
        for (const id of ['move', 'rotate', 'scale', 'snap', 'degrees']) $(id).disabled = on || boxes;
        if (on) {
            picked = [];
            if (!linkEditor) linkEditor = window.worldLinks.create(send, notice);
        }
    }
    $('collisions').onchange = () => {
        if (inspecting() && $('links').checked && model.table) {
            $('links').checked = false;
            send('shared', {enabled:false});
        }
        mode();
        send('collisions', {enabled:inspecting()});
        tree();
    };
    $('links').onchange = () => {
        mode();
        send('shared', {enabled: linking()});
        tree();
    };
    let picked = [];
    const modifier = event => Boolean(event?.shiftKey || event?.metaKey || event?.ctrlKey);
    function selectPlacement(input, add = false, part) {
        const many = Array.isArray(input);
        const incoming = many ? input : [input];
        if (!incoming.length) return;
        const roots = new Map(snapshot.rows.filter(r => r.parent < 0).map(r => [r.id, r]));
        let ids = [];
        const first = current();
        if (add && first && active(first)) ids = picked.length ? picked.slice() : [first.id];
        for (const id of incoming) {
            const row = roots.get(id);
            if (!row || ((add || many) && !active(row))) continue;
            if (!ids.includes(id)) ids.push(id);
            else if (!many && ids.length > 1) ids.splice(ids.indexOf(id), 1);
        }
        if (ids.length > 512) {
            notice('Select at most 512 placements.');
            return;
        }
        if (!ids.length) return;
        picked = ids.length > 1 ? ids : [];
        const primary = add && ids[0] === first?.id ? first : part?.id === ids[0] ? part : roots.get(ids[0]);
        selected = key(primary);
        if (!part) $('filter').value = '';
        tree();
        $('tree').querySelector('[aria-pressed=true]')?.scrollIntoView({block: 'nearest'});
    }
    $('single').onclick = () => {
        picked = [];
        tree();
    };
    function event(text, row) {
        const el = node(row ? 'button' : 'div', text);
        if (row) {
            el.dataset.key = key(row);
            el.title = 'Reveal ' + label(row);
            el.onclick = () => {
                if (!snapshot.rows.some(item => key(item) === el.dataset.key)) return;
                picked = [];
                selected = el.dataset.key;
                $('filter').value = '';
                if (!active(current())) $('all').checked = true;
                tree();
                $('tree').querySelector('[aria-pressed=true]')?.scrollIntoView({block: 'nearest'});
            };
        }
        $('events').prepend(el);
        while ($('events').childElementCount > 16) $('events').lastChild.remove();
    }
    function details() {
        const row = current();
        if (inspecting()) {
            volumes.show(model, snapshot, row, viewport, editing && !dynamics.visible());
            dynamics.show(model, snapshot, row, editing);
        }
        else if (linking()) linkEditor.show(model, snapshot, snapshot.rows.indexOf(row));
        else if (editing) {
            $('single').hidden = $('pivot-label').hidden = picked.length < 2;
            $('selection-count').textContent = picked.length > 1 ? picked.length + ' selected' : 'Select';
            $('selection-help').textContent = picked.length > 1 ? 'Active · ' + picked[0] :
                'Shift-click markers or tree rows, or drag a box';
            layout.draw(snapshot, row?.id, viewport, picked);
        }
        $('details').hidden = !row;
        if (!row) return;
        const parent = snapshot.rows[row.parent];
        $('title').textContent = label(row);
        $('identity').textContent = row.prefab + '  ·  ' + row.kind;
        const isActive = active(row);
        const pairs = [
            ['Status', state(row)],
            ['Lifetime', row.scope],
            ['Room', row.home || 'Across rooms'],
            ['Parent', parent ? label(parent) : 'Root'],
            ['Slot / ticket', isActive ? row.slot + ' / #' + row.ticket : 'Unloaded'],
            ['Value', row.value],
            [isActive ? '2D (px)' : 'Local (px)', coordinates(row.center)],
            [isActive ? '3D' : 'Local 3D', coordinates(row.position)],
        ];
        const root = snapshot.rows.find(r => r.id === row.id && r.parent < 0);
        if (root?.rotation && root?.scale) pairs.push(
            ['Rotation (°)', coordinates(root.rotation)], ['Scale', coordinates(root.scale)]);
        $('properties').replaceChildren(...pairs.flatMap(([title,
                                                           value]) => [node('dt', title), node('dd', value)]));
        const origin = model.placements.find(p => p.name === row.id);
        $('place').disabled = !origin;
        $('part').disabled = !model.prefabs.some(
            p => p.name === (origin?.prefab ?? row.prefab) && p.parts.some(part => part.name === row.part));
    }
    function tree() {
        if (!snapshot) return;
        const query = $('filter').value.trim().toLowerCase();
        const keep = new Set();
        for (const [i, row] of snapshot.rows.entries()) {
            if (!active(row) && !$('all').checked) continue;
            if (query &&
                ![row.id, row.part, row.kind, row.prefab, row.home, row.scope].some(
                    s => s.toLowerCase().includes(query)))
                continue;
            for (let n = i; n >= 0 && !keep.has(n) && snapshot.rows[n]; n = snapshot.rows[n].parent) keep.add(n);
        }
        const view = $('tree');
        const scroll = view.scrollTop;
        if (linking()) linkEditor.show(model, snapshot, snapshot.rows.indexOf(current()));
        view.replaceChildren();
        for (const [i, depth] of window.worldLinks.treeOrder(snapshot.rows)) {
            if (!keep.has(i)) continue;
            const row = snapshot.rows[i];
            const item = node('button', null, 'entity ' + state(row).toLowerCase());
            item.dataset.id = row.id;
            item.dataset.part = row.part;
            if (picked.includes(row.id)) item.dataset.group = 'true';
            item.setAttribute('aria-pressed', String(key(row) === selected));
            item.title = label(row) + ' · ' + state(row);
            const title = row.parent < 0 ? row.id : ('    '.repeat(Math.min(6, depth - 1)) + '└ ' + row.part);
            item.append(
                node('span', title, 'name'), node('span', row.parent < 0 ? row.prefab : row.kind, 'kind'),
                node('span', active(row) ? '#' + row.ticket : state(row), 'ticket'));
            item.dataset.depth = String(depth);
            if (linking()) linkEditor.wire(item, i);
            item.onclick = event => {
                if (editing && !linking() && !inspecting() && (modifier(event) || picked.length)) {
                    selectPlacement(row.id, modifier(event), row);
                    return;
                }
                selected = key(row);
                for (const el of view.children) el.setAttribute('aria-pressed', String(el === item));
                details();
            };
            view.append(item);
        }
        if (!view.childElementCount) view.append(node('p', 'No matching parts.'));
        view.scrollTop = scroll;
        details();
    }
    function update(next) {
        if (!next) return;
        const previous = snapshot;
        if (previous?.impacts && next.impacts) {
            for (const {body,other,entering} of window.worldDynamics.contactChanges(previous,next).slice(-16))
                event('Solid   ·   ' + label(body) + (entering ? ' touched ' : ' left ') + label(other),body);
        }
        if (previous?.contacts && next.contacts) {
            for (const {view, area, occupant, entering} of window.worldColliders.changes(previous, next).slice(-16)) {
                event((view === 'map' ? '2D' : '3D') + '  ·  ' + label(occupant) +
                    (entering ? ' entered ' : ' left ') + label(area), occupant);
            }
        }
        // Motion and value changes should leave the tree (including focus
        // and scroll position) intact. The filter also depends on scope/home.
        if (previous && previous.visit === next.visit && previous.room === next.room &&
            previous.rows.length === next.rows.length && next.rows.every((row, i) => {
                const old = previous.rows[i];
                return row.id === old.id && row.part === old.part && row.parent === old.parent &&
                    row.prefab === old.prefab && row.kind === old.kind && row.scope === old.scope &&
                    row.home === old.home && row.ticket === old.ticket && row.removed === old.removed;
            })) {
            const prior = current();
            const beforeShape = prior && previous.rows.find(r => r.id === prior.id && r.parent < 0);
            snapshot = next;
            for (const [i, row] of next.rows.entries()) {
                const before = previous.rows[i].value;
                if (row.value !== before) event(label(row) + '  ' + before + ' → ' + row.value, row);
            }
            const afterShape = prior && next.rows.find(r => r.id === prior.id && r.parent < 0);
            if (inspecting() || JSON.stringify(prior) !== JSON.stringify(current()) ||
                JSON.stringify(beforeShape?.rotation) !== JSON.stringify(afterShape?.rotation) ||
                JSON.stringify(beforeShape?.scale) !== JSON.stringify(afterShape?.scale)) details();
            return;
        }
        snapshot = next;
        const old = new Map(previous?.rows.map(row => [key(row), row]) ?? []);
        const count = next.rows.filter(active).length;
        const dormant = next.rows.filter(r => !active(r) && !r.removed).length;
        $('room').textContent = next.room || 'Waiting for entry';
        $('visit').textContent = 'Visit ' + next.visit;
        $('counts').textContent =
            count + ' active  ·  ' + dormant + ' dormant  ·  ' + (next.rows.length - count - dormant) + ' removed';
        for (const row of next.rows) {
            const prior = old.get(key(row));
            if (!prior) {
                if (previous?.room && active(row)) event(label(row) + ' created  #' + row.ticket, row);
                continue;
            }
            old.delete(key(row));
            if (active(row) && row.ticket !== prior.ticket)
                event(label(row) + ' mounted  #' + row.ticket, row);
            else if (active(prior) && !active(row))
                event(label(row) + '  #' + prior.ticket + ' → ' + state(row), row);
            else if (row.parent !== prior.parent)
                event(label(row) + ' parent · ' + (next.rows[row.parent]?.part ?? 'Root'), row);
            else if (row.scope !== prior.scope)
                event(label(row) + '  ' + prior.scope + ' → ' + row.scope + '  #' + row.ticket, row);
            else if (row.value !== prior.value)
                event(label(row) + '  ' + prior.value + ' → ' + row.value, row);
        }
        if (old.size) {
            for (const el of $('events').querySelectorAll('button')) {
                if (old.has(el.dataset.key)) el.disabled = true;
            }
            for (const row of old.values()) event(label(row) + ' left the world');
        }
        if (previous?.visit !== next.visit && next.room)
            event((previous?.room ? previous.room + ' → ' : 'Enter ') + next.room + '   ·   Visit ' + next.visit);
        if (!current() && next.rows.length) selected = key(next.rows.find(active) ?? next.rows[0]);
        if (picked.length) {
            const live = new Set(next.rows.filter(active).map(r => r.id));
            if (picked[0] !== current()?.id || picked.some(id => !live.has(id))) picked = [];
        }
        tree();
    }
    window.addEventListener('message', e => {
        const data = e.data;
        if (['model','updating','upgrade','stopped','error'].includes(data.type)) dynamics?.reset();
        if (data.type === 'upgrade') {
            token = data.token;
            busy(false);
            $('tools').hidden = true;
            $('world').disabled = true;
            $('upgrade').hidden = false;
            $('layout').disabled = true;
            document.querySelector('main').hidden = true;
            notice('World ' + data.world + ' uses flat box records. Upgrade to a shape list in one unsaved edit.');
            return;
        }
        if (data.type === 'model') {
            $('upgrade').hidden = true;
            const keep = editing && data.editing && model.id === data.world.id && snapshot?.room === data.room;
            model = data.world;
            token = data.token;
            snapshot = undefined;
            editing = Boolean(data.editing);
            if (!keep) picked = [];
            focus = data.focus;
            const hasPrefab = model.prefabs.some(p => p.source && p.parts.length > 1);
            $('layout').textContent = editing ? 'Play' : !model.table && hasPrefab ? 'Edit prefab' : 'Edit layout';
            $('layout').disabled = !model.rooms?.length || (!editing && !model.table && !hasPrefab);
            $('layout').title = $('layout').disabled ? 'Use a literal placement list or prefab and named rooms.' :
                'Switch between the running game and its initial room layout';
            $('tools').hidden = !editing;
            $('links').checked = Boolean(data.shared);
            if (data.shared && inspecting()) {
                $('collisions').checked = false;
                send('collisions', {enabled:false});
            }
            mode();
            if (editing) {
                if (!layout) layout = window.createWorldLayout(send, selectPlacement, notice);
                layout.load(model, data.room);
            }
            $('world').replaceChildren(...data.names.map((name, i) => new Option(name, String(i))));
            $('world').value = String(data.selected);
            $('world').disabled = data.names.length < 2;
            $('events').replaceChildren();
            busy(true);
            document.querySelector('main').hidden = !keep;
            notice(keep ? '' : 'Starting scene…');
        }
        if (data.type === 'error') {
            token = data.token;
            busy(false);
            document.querySelector('main').hidden = true;
            notice(data.message);
            return;
        }
        if (data.token !== token) return;
        if (data.type === 'updating') { volumes?.cancel(); busy(true); }
        if (data.type === 'notice' || data.type === 'stopped') {
            busy(false);
            if (data.type === 'stopped') document.querySelector('main').hidden = true;
            notice(data.message || 'Scene stopped.');
        }
        if (data.type === 'projection' && editing && !inspecting()) layout.preview(data);
        if (data.type === 'stepped') dynamics?.stepped(data);
        if (data.type === 'history') {
            $('undo').disabled = !data.undo;
            $('redo').disabled = !data.redo;
        }
        if (data.type === 'frame') {
            viewport = data.size;
            if (data.image) $('render').src = 'data:image/png;base64,' + data.image;
            notice();
            document.querySelector('main').hidden = false;
            busy(false);
            update(data.snapshot);
            if (focus && snapshot) {
                if (Array.isArray(focus)) selectPlacement(focus);
                else {
                    selected = key(focus);
                    tree();
                    $('tree').querySelector('[aria-pressed=true]')?.scrollIntoView({block: 'nearest'});
                }
                focus = undefined;
            }
        }
    });
    $('world').onchange = () => send('select', {index: Number($('world').value)});
    $('layout').onclick = () => send('mode', {editing: !editing});
    $('upgrade').onclick = () => send('upgrade');
    $('restart').onclick = () => send('restart');
    $('live').onclick = () => send('live');
    $('filter').oninput = tree;
    $('all').onchange = tree;
    $('clear').onclick = () => $('events').replaceChildren();
    for (const key of ['place', 'part'])
        $(key).onclick = () => {
            const row = current();
            if (row) send('locate', {id: row.id, part: row.part, prefab: row.prefab, placement: key === 'place'});
        };
    $('render').onclick = e => {
        if (editing) return;
        const box = $('render').getBoundingClientRect();
        send('click', {x: (e.clientX - box.left) / box.width, y: (e.clientY - box.top) / box.height});
    };
    send('ready');
})();
