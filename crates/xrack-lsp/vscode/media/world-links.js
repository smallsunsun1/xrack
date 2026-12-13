// The report stays in stable declaration order. Only the tree display
// follows parent edges, including edges to parts declared later.
(function(root) {
    function treeOrder(rows) {
        const children = new Map();
        for (const [index, row] of rows.entries()) {
            if (!children.has(row.parent)) children.set(row.parent, []);
            children.get(row.parent).push(index);
        }
        const stack = (children.get(-1) ?? []).map(i => [i, 0]).reverse();
        const order = [];
        while (stack.length) {
            const [i, depth] = stack.pop();
            order.push([i, depth]);
            const next = children.get(i) ?? [];
            for (let n = next.length - 1; n >= 0; n--) stack.push([next[n], depth + 1]);
        }
        return order;
    }

    function candidates(rows, index) {
        const part = rows[index];
        if (!part || part.parent < 0 || part.ticket === '0') return [];
        const blocked = new Set([index]);
        const allowed = [];
        for (const [i] of treeOrder(rows)) {
            const row = rows[i];
            if (row.id !== part.id || row.ticket === '0') continue;
            if (blocked.has(row.parent)) blocked.add(i);
            if (!blocked.has(i) && i !== part.parent) allowed.push(i);
        }
        return allowed;
    }

    function declaration(model, row) {
        const asset = model.prefabs.find(item => item.name === row?.prefab);
        const part = asset?.parts.find(piece => piece.name === row?.part);
        return {asset, part};
    }

    function request(model, rows, index, parent, keep) {
        if (!Number.isInteger(index) || !candidates(rows, index).includes(parent))
            throw Error('Choose a different parent in the same prefab, outside this subtree.');
        const row = rows[index];
        const {asset, part} = declaration(model, row);
        if (!model.library || !asset?.source || !part?.parent || part.parent.value !== rows[row.parent]?.part)
            throw Error('The parent is computed or its declaration changed. Edit it in source.');
        if (keep && !part.offset)
            throw Error('Keeping the world pose requires a literal offset. Use Keep local or edit the source.');
        return {asset, part, child: row, owner: rows[parent]};
    }

    function plan(model, rows, index, parent, keep, pose) {
        const {part, owner} = request(model, rows, index, parent, keep);
        const edits = [{...part.parent, text: JSON.stringify(owner.part)}];
        if (!keep) return edits;
        const finite = (values, n) => Array.isArray(values) && values.length === n && values.every(Number.isFinite);
        if (!finite(pose?.center, 2) || !finite(pose.position, 3) || !finite(pose.orientation, 4))
            throw Error('The preview returned an invalid part pose.');
        // Prefer a short decimal only if it is within a few ULPs. Keep
        // small non-zero values and the full quaternion spelling otherwise.
        const spelling = n => {
            const short = Number(n.toPrecision(12));
            return String(Math.abs(n - short) <= Number.EPSILON * 4 * Math.abs(n) ? short : n);
        };
        const close = (a, b) => Math.abs(a - b) <= Number.EPSILON * 8 * Math.max(Math.abs(a), Math.abs(b));
        for (const field of ['center', 'position']) {
            part.offset[field].forEach((axis, i) => {
                const value = pose[field][i];
                if (!close(axis.value, value))
                    edits.push({...axis, text: spelling(value) + (field === 'center' ? 'px' : '')});
            });
        }
        const q = part.offset.orientation;
        if (![1, -1].some(sign => q.value.every((v, i) => close(v, sign * pose.orientation[i])))) {
            if (q.comment) throw Error('The rotation contains comments. Use Keep local or edit the source.');
            const identity = pose.orientation.every((n, i) => close(n, i === 3 ? 1 : 0));
            edits.push({...q, text: identity ? 'Quaternion3D.identity()' :
                'Quaternion3D.new(' + pose.orientation.map(spelling).join(', ') + ')'});
        }
        return edits;
    }

    if (typeof module !== 'undefined') {
        module.exports = {treeOrder, candidates, request, plan};
        return;
    }

    const $ = id => document.getElementById(id);
    function create(send, notice) {
        let model, rows, selected, dragging;
        function show(entry, snapshot, index) {
            model = entry;
            rows = snapshot.rows;
            selected = index;
            dragging = undefined;
            const row = rows[index];
            const {asset, part} = declaration(model, row);
            const choices = candidates(rows, index);
            $('link-target').replaceChildren(...choices.map(i => new Option(rows[i].part, String(i))));
            $('link-target').disabled = !choices.length;
            $('reparent').disabled = !choices.length || !part?.parent || !asset?.source;
            const count = rows.filter(x => x.parent < 0 && x.prefab === row?.prefab).length;
            $('link-asset').textContent = row ? row.prefab + ' · ' + row.part : 'Select a child';
            $('link-scope').textContent = row ? 'Shared definition · ' + count + ' placement' +
                (count === 1 ? '' : 's') + ' here · ' + (model.library.split('/').pop() || 'source') : '';
            $('link-help').textContent = !row || row.parent < 0 ? 'Select a child or drag it onto a parent.' :
                row.ticket === '0' ? 'Open the room containing this part.' :
                !choices.length ? 'No other valid parent in this placement.' :
                !part?.parent ? 'The parent is computed. Edit it in source.' :
                'Current parent · ' + rows[row.parent].part + '   /   Drag the part or choose a new parent.';
        }
        function submit(index, parent) {
            const keep = $('link-space').value === 'world';
            try {
                request(model, rows, index, parent, keep);
                send('reparent', {index, parent, keep});
            } catch (error) {
                notice(error.message);
            }
        }
        function clearDrag() {
            for (const button of $('tree').children) button.classList.remove('drop-target', 'drag-source');
            dragging = undefined;
        }
        function wire(button, index) {
            const row = rows[index];
            const {asset, part} = declaration(model, row);
            button.draggable = row.ticket !== '0' && row.parent >= 0 && !!part?.parent && !!asset?.source;
            button.ondragstart = e => {
                if (!button.draggable) { e.preventDefault(); return; }
                dragging = {index, allowed: new Set(candidates(rows, index))};
                e.dataTransfer.setData('application/x-xrack-part', String(index));
                e.dataTransfer.effectAllowed = 'move';
                button.classList.add('drag-source');
            };
            button.ondragend = clearDrag;
            button.ondragover = e => {
                if (!dragging?.allowed.has(index)) return;
                e.preventDefault();
                e.dataTransfer.dropEffect = 'move';
                button.classList.add('drop-target');
            };
            button.ondragleave = () => button.classList.remove('drop-target');
            button.ondrop = e => {
                if (!dragging?.allowed.has(index)) return;
                e.preventDefault();
                const from = dragging.index;
                clearDrag();
                submit(from, index);
            };
        }
        $('reparent').onclick = () => submit(selected, Number($('link-target').value));
        return {show, wire};
    }
    root.worldLinks = {treeOrder, create};
})(globalThis);
