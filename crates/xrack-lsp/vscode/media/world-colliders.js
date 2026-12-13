// The private scene owns the contacts, oriented bounds and viewport camera.
// Only a tentative resize lives here, until pointer-up edits one literal.
(function(root) {
    'use strict';
    const transforms = typeof module === 'undefined' ? root.sceneTransforms : require('./scene-translation');
    const names = ['X', 'Y', 'Z'];
    function directions(box, view) {
        if (view === 'map') {
            const a = box.angle * Math.PI / 180, c = Math.cos(a), s = Math.sin(a);
            return [[c, s], [-s, c]];
        }
        const [x, y, z, w] = box.orientation;
        return [
            [1 - 2*(y*y + z*z), 2*(x*y + z*w), 2*(x*z - y*w)],
            [2*(x*y - z*w), 1 - 2*(x*x + z*z), 2*(y*z + x*w)],
            [2*(x*z + y*w), 2*(y*z - x*w), 1 - 2*(x*x + y*y)]
        ];
    }

    const dot = (a,b) => a.reduce((sum,n,i) => sum+n*b[i],0);

    // A capsule is the convex hull of its two round caps. Find a tangent
    // point for each screen normal. This works for both orthographic and
    // perspective cameras, including a capsule seen end-on.
    function roundOutline(axes, size, project) {
        const k = axes.map(a => a.perspective);
        const radius = size[0]/2, half = (size[1]-size[0])/2;
        if (half < 0 || radius <= 0 || radius*Math.hypot(...k)+half*Math.abs(k[1]) >= 1-1e-6) return;
        const edge = [];
        const ends = half > 0 ? [-half,half] : [0];
        for (let i=0; i<48; i++) {
            const angle = i*Math.PI/24;
            const normal = [Math.cos(angle),Math.sin(angle)];
            const d = axes.map(a => dot(a.screen_delta,normal));
            let best = -Infinity, point;
            for (const y of ends) {
                // (t*w - b)^2 = r^2 * |d - t*k|^2 for a tangent at screen
                // distance t. Only the outer root touches the silhouette.
                const w = 1+y*k[1], b = y*d[1], rr = radius*radius;
                const a = w*w - rr*dot(k,k), p = w*b - rr*dot(k,d);
                const t = (p+Math.sqrt(Math.max(0,p*p - a*(b*b-rr*dot(d,d)))))/a;
                if (t <= best) continue;
                const tangent = d.map((n,j) => n-t*k[j]);
                const length = Math.hypot(...tangent);
                if (!(length > 1e-10)) continue;
                best = t;
                point = project(tangent.map((v,j) => v*radius/length+(j===1 ? y : 0)));
            }
            if (!point) return;
            edge.push(point);
        }
        const loop = points => 'M' + points.map(p => p.join(',')).join('L') + 'Z';
        let guides = '';
        if (size.length === 3) {
            const ring = offset => loop(Array.from({length:32}, (_,i) => project(offset(
                radius*Math.cos(i*Math.PI/16),radius*Math.sin(i*Math.PI/16)))));
            for (const y of ends) guides += ring((x,z) => [x,y,z]);
            if (!half) guides += ring((x,y) => [x,y,0]);
        }
        return {path:loop(edge),guides};
    }

    function fit(kind, values) {
        const result = values.slice();
        if (kind === 'Sphere') return result.fill(values[0]);
        if (kind === 'Capsule') {
            result[1] = Math.max(result[0],result[1]);
            if (result.length === 3) result[2] = result[0];
        }
        return result;
    }

    function resizedShape(drag, delta) {
        const {axes,size,axis,values,kind,vertical} = drag;
        const next = values.slice();
        if (kind === 'Capsule' && axis === 1) {
            const full = resized(axes[axis],size[axis],size[axis],delta);
            if (full === undefined) return;
            next[1] = Math.min(1e6, +(values[1]+(full-size[1])/vertical).toFixed(4));
        } else {
            const n = resized(axes[axis],size[axis],values[axis],delta);
            if (n === undefined) return;
            next[axis] = n;
        }
        return fit(kind,next);
    }

    function previewDimensions({kind,values,size,vertical,next}) {
        if (kind === 'Capsule') {
            const d = size[0]*next[0]/values[0];
            return size.map((_,i) => i === 1 ? d+(next[1]-next[0])*vertical : d);
        }
        return size.map((s,i) => s*next[i]/values[i]);
    }


    function geometry(box, view) {
        const frame = box.handles?.[view];
        if (!frame) return;
        const size = view === 'map' ? box.mapSize : box.size;
        const axes = directions(box, view).map(dir => {
            const dot = field => dir.reduce((total, c, i) => total + c * field(frame.axes[i]), 0);
            return {screen_delta: [0, 1].map(j => dot(axis => axis.screen_delta[j])),
                    perspective: dot(axis => axis.perspective)};
        });
        function project(offset) {
            const w = 1 + axes.reduce((n, a, i) => n + a.perspective * offset[i], 0);
            if (!(w > 1e-6)) return;
            const point = frame.origin.map((n, j) =>
                n + axes.reduce((d, a, i) => d + a.screen_delta[j] * offset[i], 0) / w);
            if (point.every(Number.isFinite)) return point;
        }
        const faces = axes.map((_, i) => project(size.map((s, j) => i === j ? s / 2 : 0)));
        if (faces.some(p => !p)) return;
        if (box.kind === 'Sphere' || box.kind === 'Capsule') {
            const outline = roundOutline(axes,size,project);
            return outline && {origin:frame.origin, axes, size, faces, ...outline};
        }
        const corners = Array.from({length: 1 << axes.length}, (_, bits) =>
            project(size.map((s, j) => (bits & (1 << j) ? s : -s) / 2)));
        if (corners.some(point => !point)) return;
        const loop = i => 'M' + [i,i+1,i+3,i+2].map(n => corners[n].join(',')).join('L') + 'Z';
        const path = loop(0) + (view === 'map' ? '' : loop(4) +
            corners.slice(0,4).map((p,i) => 'M' + p + 'L' + corners[i+4]).join(''));
        return {origin:frame.origin, axes, size, faces, path};
    }

    // Transform the displacement at the positive face, where perspective
    // differs from the center. The opposite face moves by the same distance.
    function resized(axis, full, authored, delta) {
        const w = 1 + axis.perspective * full / 2;
        if (!(w > 0 && full > 0 && authored > 0)) return;
        const face = {screen_delta: axis.screen_delta.map(n => n / (w*w)), perspective: axis.perspective / w};
        const d = transforms.translateAxis(face, delta, 0, 1e9);
        if (!d) return;
        return Math.min(1e6, Math.max(0.0001, +(authored * (1 + 2*d.value/full)).toFixed(4)));
    }

    function changes(previous, next) {
        if (!previous?.contacts || !next.contacts) return [];
        const pairs = sample => new Map(sample.contacts.map(({sensor, body, view}) => {
            const area = sample.rows[sensor], occupant = sample.rows[body];
            return [JSON.stringify([view,area.slot,area.ticket,occupant.slot,occupant.ticket]),
                {view, area, occupant}];
        }));
        const a = pairs(previous), b = pairs(next);
        const result = [];
        for (const [from, to, entering] of [[a,b,false],[b,a,true]]) {
            for (const [key, pair] of from) {
                if (!to.has(key)) result.push({...pair, entering});
            }
        }
        return result;
    }

    function create(send, select, notice) {
        const $ = id => document.getElementById(id);
        const canvas = $('boxes');
        let drag, data, selectedPiece = 0, selection;
        const svg = (tag, attrs) => {
            const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
            for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, String(value));
            return node;
        };
        function commit(action, changes) {
            const {id, part} = data.row;
            send('collider', {id, part, action, changes, piece:data.piece, kind:$('shape-add-kind').value});
        }
        function point(e) {
            const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(canvas.getScreenCTM().inverse());
            return [p.x, p.y];
        }
        function finish(accept) {
            if (!drag) return;
            const {id, field, values, next} = drag;
            drag = undefined;
            if (canvas.hasPointerCapture(id)) canvas.releasePointerCapture(id);
            notice();
            if (!accept || next.every((v,i) => v === values[i])) return paint();
            commit('update', {[field]:next});
        }
        canvas.onpointermove = e => {
            if (e.pointerId !== drag?.id) return;
            const delta = point(e).map((p,i) => p - drag.start[i]);
            const next = resizedShape(drag,delta);
            if (!next || next.every((v,i) => v === drag.next[i])) return;
            drag.next = next;
            notice(names[drag.axis] + '  ' + next[drag.axis] + (drag.field === 'map-size' ? ' px' : ' units') +
                '   ·   Release to resize, Esc to cancel');
            paint();
        };
        canvas.onpointerup = e => { if (e.pointerId === drag?.id) finish(true); };
        canvas.onlostpointercapture = canvas.onpointercancel = e => {
            if (e.pointerId === drag?.id) finish(false);
        };
        canvas.onkeydown = e => { if (e.key === 'Escape') finish(false); };
        function paint() {
            const {snapshot, index, editing, fields, row} = data;
            const contacts = snapshot.contacts ?? [];
            const lit = {map:new Set(), scene:new Set()};
            for (const pair of contacts) {
                lit[pair.view].add(pair.sensor);
                lit[pair.view].add(pair.body);
            }
            canvas.replaceChildren();
            // Selected grips stay above other boxes, including a body
            // that is completely enclosed in a larger trigger.
            const selected = b => b.index === index && b.piece === data.piece;
            const boxes = (snapshot.boxes ?? []).slice().sort((a,b) => Number(selected(a))-Number(selected(b)));
            const anchor = row && snapshot.rows.find(r => r.parent < 0 && r.id === row.id);
            for (const view of ['map','scene']) {
                const layer = svg('g', {'data-view':view});
                const clip = snapshot.clips?.[view];
                if (clip) {
                    const path = svg('clipPath', {id:'bounds-' + view});
                    path.append(svg('polygon', {points:clip.map(p => p.join(',')).join(' ')}));
                    canvas.append(path);
                    layer.setAttribute('clip-path','url(#bounds-' + view + ')');
                }
                canvas.append(layer);
                const field = view === 'map' ? 'map-size' : 'size';
                const key = view === 'map' ? 'mapSize' : 'size';
                for (let box of boxes) {
                    const chosen = selected(box);
                    const live = lit[view].has(box.index);
                    if (chosen && drag?.field === field) {
                        box = {...box,[key]:previewDimensions(drag)};
                    }
                    const geo = geometry(box, view);
                    if (!geo) continue;
                    const path = svg('path', {d:geo.path, 'data-index':box.index,
                        class:'volume ' + (box.sensor ? 'sensor' : 'body') + (chosen ? ' chosen' : '') +
                            (live ? ' overlap' : '') + (drag && chosen ? ' resizing' : '')});
                    path.dataset.piece = box.piece;
                    path.dataset.kind = box.kind;
                    if (editing) path.onclick = () => {
                        selection = snapshot.rows[box.index];
                        selectedPiece = box.piece;
                        select(selection);
                    };
                    layer.append(path);
                    if (geo.guides) layer.append(svg('path',{d:geo.guides,class:'shape-rings'}));
                    if (!editing || !data.editable || !chosen || !fields?.[field]?.value || !fields.kind.value) continue;
                    // For a scaled, rotated descendant a single local edge
                    // may influence several rigid spans. Use the form there.
                    if (view === 'scene' && row.parent >= 0 && new Set(anchor?.scale).size > 1) continue;
                    geo.faces.forEach(([x,y], axis) => {
                        if (axis && (box.kind === 'Sphere' || (box.kind === 'Capsule' && axis === 2))) return;
                        const [cx, cy] = geo.origin;
                        const dist = Math.hypot(x-cx, y-cy);
                        if (!(dist > 0.01)) return;
                        const length = Math.max(21,dist+7);
                        const tx = cx+(x-cx)*length/dist, ty = cy+(y-cy)*length/dist;
                        const grip = svg('g', {class:'box-grip axis-' + axis, 'data-axis':axis});
                        grip.append(svg('line', {x1:x, y1:y, x2:tx, y2:ty}),
                            svg('rect', {x:tx-6, y:ty-6, width:12,height:12,rx:3}));
                        grip.onpointerdown = e => {
                            if (e.button || drag) return;
                            e.preventDefault();
                            const values = fields[field].value.map(v => v.value);
                            drag = {id:e.pointerId, start:point(e), field, axis, values, next:values,
                                kind:box.kind, vertical:anchor?.scale?.[1] ?? 1, axes:geo.axes, size:geo.size};
                            canvas.focus({preventScroll:true});
                            canvas.setPointerCapture(e.pointerId);
                        };
                        layer.append(grip);
                    });
                }
            }
        }

        function form(editable) {
            const {fields} = data;
            const panel = $('box-fields');
            panel.replaceChildren();
            if (!editable || !fields) return;
            const controls = new Map();
            const sizes = [];
            const picker = $('shape-kind');
            picker.value = fields.kind.value;
            picker.disabled = !fields.kind.value || !fields.size.value || !fields['map-size'].value || fields.kind.comment;
            function lockAxes() {
                for (const inputs of sizes) {
                    const values = fit(picker.value,inputs.map(input => input.valueAsNumber));
                    inputs.forEach((input,axis) => {
                        input.readOnly = axis > 0 && (picker.value === 'Sphere' ||
                            (picker.value === 'Capsule' && axis === 2));
                        if (Number.isFinite(values[axis])) input.value = values[axis];
                    });
                }
            }
            picker.onchange = lockAxes;
            function group(name, caption) {
                const group = document.createElement('div');
                const title = document.createElement('strong');
                title.textContent = caption;
                group.append(title);
                panel.append(group);
                const value = fields[name].value;
                const vector = Array.isArray(value);
                const inputs = [];
                for (const [i, n] of (vector ? value.map(axis => axis.value) : [value]).entries()) {
                    const item = document.createElement('label');
                    const input = document.createElement('input');
                    input.type = 'number';
                    input.disabled = n == null;
                    input.required = true;
                    input.dataset.field = name;
                    input.dataset.axis = i;
                    input.setAttribute('aria-label', caption + (vector ? ' ' + names[i] : ''));
                    input.step = vector ? 'any' : '1';
                    input.min = vector ? (name.endsWith('size') ? '0.0001' : '-1000000') : '0';
                    input.max = vector ? '1000000' : '4294967295';
                    input.value = n ?? '';
                    item.append(vector ? names[i] : '', input);
                    group.append(item);
                    inputs.push(input);
                }
                if (vector && name.endsWith('size')) {
                    sizes.push(inputs);
                    inputs[0].oninput = () => {
                        const diameter = inputs[0].value;
                        if (picker.value === 'Box') return;
                        for (const input of inputs) if (input.readOnly) input.value = diameter;
                    };
                    for (const input of inputs) input.onchange = lockAxes;
                }
                if (value != null) controls.set(name, () => vector ? inputs.map(input => input.valueAsNumber) :
                    inputs[0].valueAsNumber);
            }
            group('map-size','2D size · px');
            group('map-offset','2D offset · px');
            group('size','3D size');
            group('offset','3D offset');
            group('layer','Layer');
            group('mask','Mask');
            lockAxes();
            $('box-role').disabled = fields.sensor.value == null;
            $('box-role').value = fields.sensor.value ? 'sensor' : 'body';
            $('box-form').onsubmit = e => {
                e.preventDefault();
                const changes = Object.fromEntries([...controls].map(([key, get]) => [key, get()]));
                if (!picker.disabled) changes.kind = picker.value;
                if (!$('box-role').disabled) changes.sensor = $('box-role').value === 'sensor';
                commit('update', changes);
            };
        }
        function show(model, snapshot, row, viewport, editing) {
            if (!snapshot || !viewport) return;
            const table = model.colliders;
            const index = snapshot.rows.indexOf(row);
            const collider = row && table?.rows?.find(r => r.fields.id.value === row.id &&
                r.fields.part.value === row.part)?.fields;
            if (!row || selection?.id !== row.id || selection?.part !== row.part) selectedPiece = 0;
            selection = row;
            const authored = collider?.shapes.value?.rows;
            const mounted = snapshot.boxes?.filter(b => b.index === index) ?? [];
            const count = authored?.length ?? mounted.length;
            const piece = selectedPiece = Math.min(selectedPiece,Math.max(0,count-1));
            const record = authored?.[piece]?.fields;
            const fields = record && {...collider,...record};
            const owner = row && model.placements.find(p => p.name === row.id);
            const editable = editing && owner && table?.shape && (!collider || authored) &&
                table.rows.every(r => r.fields.part.value) && model.prefabs.find(p => p.name === owner.prefab)
                    ?.parts.some(p => p.name === row.part);
            data = {snapshot, row, index, editing, fields, piece, count, editable};
            const box = mounted[piece];
            const list = $('shape-piece');
            $('shape-tools').hidden = !editable && !count;
            list.hidden = !count;
            list.replaceChildren(...Array.from({length:count}, (_,i) => new Option(
                (i+1)+' / '+count+'   ·   '+(mounted[i]?.kind ?? authored[i].fields.kind.value ?? 'Computed'),String(i))));
            list.value = String(piece);
            list.onchange = () => {
                selectedPiece = Number(list.value);
                show(model,snapshot,row,viewport,editing);
            };
            const pairs = snapshot.contacts ?? [];
            const planar = pairs.filter(p => p.view === 'map').length;
            const label = r => r.id + ' / ' + r.part;
            $('box-id').textContent = row ? label(row) : 'Select a part';
            $('box-status').textContent = box ? (box.sensor ? 'Sensor' : 'Body') + '   ·   Layer ' + box.layer +
                '   /   Mask ' + box.mask : fields ? 'Dormant' : 'No collider';
            $('box-count').textContent = snapshot.sensing === false ? 'Physics sync failed' :
                (snapshot.boxes?.length ?? 0) + ' shapes   ·   2D ' + planar + '   /   3D ' + (pairs.length - planar);
            $('box-count').classList.toggle('hit', pairs.length > 0);
            const contacts = $('box-contacts');
            contacts.replaceChildren();
            for (const pair of pairs.filter(p => p.sensor === index || p.body === index).slice(0, 32)) {
                const other = snapshot.rows[pair.sensor === index ? pair.body : pair.sensor];
                const chip = document.createElement('button');
                chip.textContent = (pair.view === 'map' ? '2D' : '3D') + '  ·  ' + label(other);
                chip.onclick = () => select(other);
                contacts.append(chip);
            }
            $('box-add').hidden = $('shape-add-kind').hidden = !editable;
            $('box-remove').textContent = count === 1 ? 'Remove collider' : 'Remove shape';
            $('box-form').hidden = !editable || !fields?.kind.value;
            $('box-help').textContent = !editing ? 'Play   ·   Cyan body, amber sensor, green overlap' :
                !editable ? 'Read only   ·   Use a literal collider list and an authored placement.' :
                !fields ? 'Add a shape to this part.' : 'Drag a square to resize   ·   All shapes share the layer and mask';
            form(editable && fields?.kind.value);
            canvas.setAttribute('viewBox', '0 0 ' + viewport.join(' '));
            canvas.classList.toggle('editing', editing);
            paint();
        }
        $('box-add').onclick = () => {
            selectedPiece = data.count;
            commit('add');
        };
        $('box-remove').onclick = () => commit('remove');
        return {show, cancel() { finish(false); }};
    }
    const api = {geometry, resized, changes, fit, resizedShape, previewDimensions, create};
    if (typeof module !== 'undefined') module.exports = api;
    else root.worldColliders = api;
})(globalThis);
