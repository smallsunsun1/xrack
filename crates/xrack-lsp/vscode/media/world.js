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
    const send = (type, params = {}) => vscode.postMessage({type, token, ...params});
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
    function event(text, row) {
        const el = node(row ? 'button' : 'div', text);
        if (row) {
            el.dataset.key = key(row);
            el.title = 'Reveal ' + label(row);
            el.onclick = () => {
                if (!snapshot.rows.some(item => key(item) === el.dataset.key)) return;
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
        const depth = [];
        view.replaceChildren();
        for (const [i, row] of snapshot.rows.entries()) {
            depth[i] = row.parent < 0 ? 0 : (depth[row.parent] ?? 0) + 1;
            if (!keep.has(i)) continue;
            const item = node('button', null, 'entity ' + state(row).toLowerCase());
            item.dataset.id = row.id;
            item.dataset.part = row.part;
            item.setAttribute('aria-pressed', String(key(row) === selected));
            item.title = label(row) + ' · ' + state(row);
            const title = row.parent < 0 ? row.id : ('  '.repeat(Math.min(6, depth[i] - 1)) + '└ ' + row.part);
            item.append(
                node('span', title, 'name'), node('span', row.parent < 0 ? row.prefab : row.kind, 'kind'),
                node('span', active(row) ? '#' + row.ticket : state(row), 'ticket'));
            item.onclick = () => {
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
            snapshot = next;
            for (const [i, row] of next.rows.entries()) {
                const before = previous.rows[i].value;
                if (row.value !== before) event(label(row) + '  ' + before + ' → ' + row.value, row);
            }
            if (JSON.stringify(prior) !== JSON.stringify(current())) details();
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
        tree();
    }
    window.addEventListener('message', e => {
        const data = e.data;
        if (data.type === 'model') {
            model = data.world;
            token = data.token;
            snapshot = undefined;
            $('world').replaceChildren(...data.names.map((name, i) => new Option(name, String(i))));
            $('world').value = String(data.selected);
            $('world').disabled = data.names.length < 2;
            $('events').replaceChildren();
            document.querySelector('main').hidden = true;
            notice('Starting scene…');
        }
        if (data.type === 'error') {
            token = data.token;
            document.querySelector('main').hidden = true;
            notice(data.message);
            return;
        }
        if (data.token !== token) return;
        if (data.type === 'notice' || data.type === 'stopped') notice(data.message || 'Scene stopped.');
        if (data.type === 'frame') {
            if (data.image) $('render').src = 'data:image/png;base64,' + data.image;
            notice();
            document.querySelector('main').hidden = false;
            update(data.snapshot);
        }
    });
    $('world').onchange = () => send('select', {index: Number($('world').value)});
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
        const box = $('render').getBoundingClientRect();
        send('click', {x: (e.clientX - box.left) / box.width, y: (e.clientY - box.top) / box.height});
    };
    send('ready');
})();
