// The interpreter supplies the actual map transform and camera derivatives.
// Dragging only paints a tentative pose. Pointer-up commits a single source edit.
(function(root) {
    const transforms = typeof module === 'undefined' ? root.sceneTransforms : require('./scene-translation');
    const names = ['X', 'Y', 'Z'];

    function handlesFor(item, pose, spaces) {
        const result = [];
        if (!item?.handles || !pose) return result;
        const {map, scene} = item.handles;
        if (scene && pose.position) result.push({...scene, view: 'scene', field: 'position'});
        if (map && pose.center) result.push({...map, view: 'map', field: 'center'});
        const basis = pose.space && spaces?.[pose.space];
        if (map && Array.isArray(basis) && basis.length === 3) {
            const [u, v] = map.axes.map(axis => axis.screen_delta);
            const axes = basis.map(([x, y]) => ({
                screen_delta: [x * u[0] + y * v[0], x * u[1] + y * v[1]], perspective: 0,
            }));
            result.push({...map, axes, view: 'map', field: 'position'});
        }
        return result;
    }

    function moveAxis(axis, delta, start, snap) {
        const moved = transforms.translateAxis(axis, delta, start, 1e6);
        if (!moved) return;
        const value = snap > 0 ? Number((Math.round(moved.value / snap) * snap).toFixed(6)) : moved.value;
        if (1 + (value - start) * axis.perspective > 0) return value;
    }

    function translate(handle, index, distance) {
        const axis = handle.axes[index];
        if (!axis) return;
        const w = 1 + distance * axis.perspective;
        if (w > 0) return handle.origin.map((value, i) => value + axis.screen_delta[i] * distance / w);
    }

    // Start from the composed root, including any authored prefab offset.
    // Derive each sample from this base rather than accumulating mouse deltas.
    function poseAt(item, basis, field, axis, distance) {
        const center = item.center.slice();
        const position = item.position.slice();
        if (field === 'center') {
            center[axis] += distance;
        } else {
            position[axis] += distance;
            if (basis) {
                center[0] += basis[axis][0] * distance;
                center[1] += basis[axis][1] * distance;
            }
        }
        return {center, position};
    }

    if (typeof module !== 'undefined') {
        module.exports = {handlesFor, moveAxis, translate, poseAt};
        return;
    }

    root.createWorldLayout = (send, select, notice) => {
        const $ = id => document.getElementById(id);
        const canvas = $('handles');
        const shape = root.worldTransform;
        const group = root.worldGroup;
        const pivot = () => $('pivot').value;
        let marquee;
        function batch(field, next, reset = false) {
            if (placement.problem) throw Error(placement.problem);
            return group.plan(placement.members, field, next, pivot(), reset);
        }
        let tool = 'move', redraw;
        let model, placement, drag, groups = [], cancelRemoval, sample = 0;
        const element = (tag, props, parent = canvas) => {
            const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
            for (const [key, value] of Object.entries(props)) node.setAttribute(key, value);
            parent.append(node);
            return node;
        };
        const hint = message => { $('hint').textContent = message; };
        const values = field => placement.axes[field].map(v => v.value);
        function commit(field, next, reset = false) {
            if (field === 'scale' && next.some(n => !(n >= 0.01 && n <= 100))) {
                notice('Scale must be between 0.01 and 100.');
                return;
            }
            if (next.some(n => !Number.isFinite(n) || Math.abs(n) > 1e6)) {
                notice('Enter valid coordinates between −1,000,000 and 1,000,000.');
                return;
            }
            if (!(reset && placement.ids) && !next.some((n, i) => n !== values(field)[i])) return;
            if (placement.ids) {
                try {
                    batch(field, next, reset);
                } catch (error) {
                    notice(error.message);
                    return;
                }
            }
            send('move', {id: placement.id, ids: placement.ids, field, values: next, pivot: pivot(), reset});
        }
        function coordinates(field) {
            const list = placement.axes[field];
            if (!list) return;
            const form = document.createElement('form');
            const title = document.createElement('span');
            title.textContent = {center: 'Map · px', position: 'World', rotation: 'Euler · °', scale: 'Scale'}[field];
            form.append(title);
            const inputs = list.map((axis, i) => {
                const label = document.createElement('label');
                label.textContent = names[i];
                const input = document.createElement('input');
                input.id = field + '-' + i;
                input.type = 'number';
                input.step = 'any';
                input.required = true;
                input.min = field === 'scale' ? '0.01' : '-1000000';
                input.max = field === 'scale' ? '100' : '1000000';
                input.value = axis.value;
                label.append(input);
                form.append(label);
                return input;
            });
            const apply = document.createElement('button');
            apply.textContent = 'Apply';
            form.append(apply);
            if (field === 'rotation' || field === 'scale') {
                const reset = document.createElement('button');
                reset.type = 'button';
                reset.textContent = placement.ids ? 'Reset each' : 'Reset';
                reset.onclick = () => {
                    const next = shape.identity(field);
                    inputs.forEach((input, i) => { input.value = next[i]; });
                    commit(field, next, true);
                };
                form.append(reset);
            }
            form.onsubmit = e => {
                e.preventDefault();
                commit(field, inputs.map(input => input.valueAsNumber));
            };
            $('coordinates').append(form);
        }
        function begin(event, handle, index, control) {
            if (drag || marquee || event.button !== 0) return;
            if (placement.problem) { notice(placement.problem); return; }
            const rect = canvas.getBoundingClientRect();
            const offset = [(event.clientX - rect.left) * canvas.viewBox.baseVal.width / rect.width - handle.origin[0],
                            (event.clientY - rect.top) * canvas.viewBox.baseVal.height / rect.height - handle.origin[1]];
            const angle = control?.ring?.angle(offset);
            if (control?.ring && angle === undefined) return;
            event.preventDefault();
            event.stopPropagation();
            canvas.focus({preventScroll: true});
            canvas.setPointerCapture(event.pointerId);
            drag = {control, offset, angle, total: 0, handle, index, pointer: event.pointerId,
                    x: event.clientX, y: event.clientY, sample: ++sample, original: $('render').src,
                    start: values(handle.field)[index]};
        }

        function paintShape(handle) {
            const [x, y] = handle.origin;
            const group = element('g', {'data-view': handle.view, class: 'gizmo',
                transform: 'translate(' + x + ' ' + y + ')', 'pointer-events': 'none'});
            // Keep the rings and stems below every hit target. An oblique
            // ring often runs directly behind a different axis label.
            const guides = element('g', {class: 'guides'}, group);
            const controls = [];
            for (const control of handle.controls) {
                const {index, ring} = control;
                const cls = 'axis-' + index;
                let line;
                if (ring) {
                    const points = Array.from({length: 96}, (_, i) =>
                        ring.project(2 * Math.PI * i / 96).join(',')).join(' ');
                    const curve = element('polygon', {points, class: 'ring ' + cls, 'pointer-events': 'stroke'}, guides);
                    curve.onpointerdown = e => begin(e, handle, index, control);
                } else {
                    line = element('line', {x1: 0, y1: 0, class: cls}, guides);
                }
                const knob = element('g', {class: 'axis ' + cls, 'data-axis': names[index],
                    'pointer-events': 'all'}, group);
                if (ring) element('circle', {cx: 0, cy: 0, r: 10}, knob);
                else element('rect', {x: -10, y: -10, width: 20, height: 20, rx: 3}, knob);
                element('text', {x: 0, y: 4}, knob).textContent = names[index];
                element('title', {}, knob).textContent =
                    (control.ring ? 'Rotate around ' : 'Scale along ') + names[index];
                knob.onpointerdown = e => begin(e, handle, index, control);
                const start = values(handle.field)[index];
                const paint = value => {
                    const [dx, dy] = shape.endpoint(control, start, value);
                    knob.setAttribute('transform', 'translate(' + dx + ' ' + dy + ')');
                    line?.setAttribute('x2', dx);
                    line?.setAttribute('y2', dy);
                };
                controls[index] = paint;
                paint(start);
            }
            element('circle', {cx: 0, cy: 0, r: 5, class: 'pivot'}, group);
            groups.push({group, handle, controls});
        }

        function paint(handle) {
            const group = element('g', {'data-view': handle.view, class: 'gizmo'});
            const [x, y] = handle.origin;
            group.setAttribute('transform', 'translate(' + x + ' ' + y + ')');
            group.setAttribute('pointer-events', 'none');
            for (const [index, axis] of handle.axes.entries()) {
                const length = Math.hypot(...axis.screen_delta);
                if (!(length > 0.0001)) continue;
                const [dx, dy] = axis.screen_delta.map(n => 42 * n / length);
                const knob = element('g', {
                    'class': 'axis axis-' + index, 'data-axis': names[index], 'pointer-events': 'all',
                }, group);
                element('line', {x1: 0, y1: 0, x2: dx, y2: dy}, knob);
                element('circle', {cx: dx, cy: dy, r: 10}, knob);
                element('text', {x: dx, y: dy + 4}, knob).textContent = names[index];
                knob.onpointerdown = event => begin(event, handle, index);
            }
            element('circle', {cx: 0, cy: 0, r: 5, class: 'pivot'}, group);
            groups.push({group, handle});
        }

        function move(event) {
            if (!drag || drag.pointer !== event.pointerId) return;
            const {handle, index, x, y, start} = drag;
            const rect = canvas.getBoundingClientRect();
            const delta = [(event.clientX - x) * canvas.viewBox.baseVal.width / rect.width,
                           (event.clientY - y) * canvas.viewBox.baseVal.height / rect.height];
            const step = event.altKey ? 0 : Number($(tool === 'rotate' ? 'degrees' : 'snap').value);
            const value = Math.hypot(event.clientX - x, event.clientY - y) < 2 ? start :
                drag.control ? shape.dragValue(drag, delta, step) : moveAxis(handle.axes[index], delta, start, step);
            if (value === undefined || (value === drag.value && !drag.problem)) return;
            try {
                previewPose(drag.sample, handle.field, index, value, start);
                drag.problem = undefined;
            } catch (error) {
                drag.problem = error.message;
                hint(error.message);
                return;
            }
            drag.value = value;
            $(handle.field + '-' + index).value = value;
            hint(names[index] + '  ' + value + '   ·   Release to apply, Esc to cancel');
            for (const target of groups) {
                if (target.handle.field !== handle.field) continue;
                if (target.controls) {
                    target.controls[index]?.(value);
                    continue;
                }
                const next = translate(target.handle, index, value - start);
                if (next) target.group.setAttribute('transform', 'translate(' + next.join(' ') + ')');
            }
        }
        function previewPose(sample, field, axis, value, start) {
            const {item, index, basis} = placement;
            if (placement.ids) {
                const next = values(field);
                next[axis] = value;
                const edits = value === start ? placement.members.map(group.original) :
                    batch(field, next).map(step => step.edit);
                send('sample', {sample, edits});
                for (const [i, member] of placement.members.entries()) {
                    const edit = edits[i];
                    for (const {marker, frame, view} of member.markers) {
                        const key = view === 'map' ? 'center' : 'position';
                        const delta = edit[key].map((v, n) => v - member.item[key][n]);
                        const w = 1 + frame.axes.reduce((t, a, n) => t + delta[n] * a.perspective, 0);
                        if (w <= 0) continue;
                        for (const [dim, name] of ['cx', 'cy'].entries()) {
                            const d = frame.axes.reduce((t, a, n) => t + delta[n] * a.screen_delta[dim], 0);
                            marker.setAttribute(name, frame.origin[dim] + d / w);
                        }
                    }
                }
                if (field === 'scale' && pivot() === 'active') {
                    edits[0].scale.forEach((n, i) => { $('scale-' + i).value = n; });
                    for (const target of groups)
                        edits[0].scale.forEach((n, i) => target.controls[i]?.(n));
                }
                return;
            }
            const motion = {sample, index, ticket: item.ticket};
            if (field === 'rotation' || field === 'scale') {
                const transform = {rotation: item.rotation.slice(), scale: item.scale.slice()};
                transform[field][axis] = value;
                send('sample', {...motion, center: item.center, position: item.position, transform});
            } else {
                send('sample', {...motion, ...poseAt(item, basis, field, axis, value - start)});
            }
        }

        function end(apply) {
            if (!drag) return;
            const {pointer, handle, index, start, value, original, problem} = drag;
            drag = undefined;
            if (canvas.hasPointerCapture(pointer)) canvas.releasePointerCapture(pointer);
            if (apply && !problem && value !== undefined && value !== start) {
                const next = values(handle.field);
                next[index] = value;
                commit(handle.field, next);
            } else {
                $('render').src = original;
                if (value !== undefined) previewPose(++sample, handle.field, index, start, start);
                $(handle.field + '-' + index).value = start;
                for (const target of groups) {
                    if (target.controls) target.controls[index]?.(start);
                    else target.group.setAttribute('transform', 'translate(' + target.handle.origin.join(' ') + ')');
                }
                hint(problem || 'Drag an axis or enter coordinates');
            }
        }
        function point(event) {
            const b = canvas.getBoundingClientRect();
            return [(event.clientX - b.left) * canvas.viewBox.baseVal.width / b.width,
                    (event.clientY - b.top) * canvas.viewBox.baseVal.height / b.height];
        }
        function finishBox(commit) {
            if (!marquee) return;
            const {pointer, box, ids, add} = marquee;
            marquee = undefined;
            box.remove();
            if (canvas.hasPointerCapture(pointer)) canvas.releasePointerCapture(pointer);
            if (commit && ids.length) select(ids, add);
        }
        canvas.onpointerdown = e => {
            if (e.target !== canvas || e.button !== 0 || drag || marquee) return;
            e.preventDefault();
            canvas.focus({preventScroll: true});
            canvas.setPointerCapture(e.pointerId);
            marquee = {start: point(e), pointer: e.pointerId, ids: [], add: e.shiftKey || e.metaKey || e.ctrlKey,
                       box: element('rect', {class: 'marquee'})};
        };
        canvas.onpointermove = e => {
            if (e.pointerId !== marquee?.pointer) return move(e);
            const [x, y] = point(e);
            const [sx, sy] = marquee.start;
            const area = {x: Math.min(x, sx), y: Math.min(y, sy), width: Math.abs(x - sx), height: Math.abs(y - sy)};
            for (const [name, n] of Object.entries(area)) marquee.box.setAttribute(name, n);
            const ids = new Set();
            for (const marker of canvas.querySelectorAll('.pin')) {
                const px = Number(marker.getAttribute('cx')), py = Number(marker.getAttribute('cy'));
                if (px >= area.x && px <= area.x + area.width && py >= area.y && py <= area.y + area.height)
                    ids.add(marker.dataset.id);
            }
            marquee.ids = [...ids];
        };
        canvas.onpointerup = e => {
            if (e.pointerId === marquee?.pointer) {
                canvas.onpointermove(e);
                finishBox(true);
                return;
            }
            if (e.pointerId !== drag?.pointer) return;
            move(e);
            end(true);
        };
        canvas.onlostpointercapture = canvas.onpointercancel = e => {
            if (e.pointerId === marquee?.pointer) finishBox(false);
            if (e.pointerId === drag?.pointer) end(false);
        };
        window.addEventListener('keydown', e => {
            if ((drag || marquee) && e.key === 'Escape') {
                finishBox(false);
                e.preventDefault();
                e.stopPropagation();
                end(false);
            }
        }, true);
        window.addEventListener('blur', () => { finishBox(false); end(false); });

        function load(entry, room) {
            finishBox(false);
            // An intervening source change already discarded the old renderer.
            if (drag) {
                if (canvas.hasPointerCapture(drag.pointer)) canvas.releasePointerCapture(drag.pointer);
                drag = undefined;
            }
            model = entry;
            $('level').replaceChildren(...model.rooms.map(r => new Option(r.name, r.name)));
            $('level').value = room;
            $('asset').replaceChildren(...model.prefabs.map(p => new Option(p.name, p.name)));
        }

        function draw(snapshot, id, size, picked = []) {
            finishBox(false);
            end(false);
            groups = [];
            canvas.replaceChildren();
            $('coordinates').replaceChildren();
            clearTimeout(cancelRemoval);
            $('remove').textContent = 'Remove';
            const fields = model.table?.rows.find(row => row.fields.id.value === id)?.fields;
            const pose = fields?.pose.value;
            redraw = () => draw(snapshot, id, size, picked);
            const field = tool === 'rotate' ? 'rotation' : 'scale';
            const shapeFields = fields && shape.fieldsFor(model.transforms, id, field);
            placement = {id, axes: {...pose, [field]: shapeFields}};
            if (picked.length > 1) {
                placement.ids = picked;
                try {
                    placement.members = group.selection(model, snapshot, picked);
                    for (const member of placement.members) member.markers = [];
                } catch (error) {
                    placement.problem = error.message;
                }
            }
            $('placement-id').textContent = id ?? 'No selection';
            $('asset').hidden = Boolean(placement.ids);
            $('new-id').placeholder = placement.ids ? 'ID prefix for copies' : 'New instance ID';
            $('copy').textContent = placement.ids ? 'Copy group' : 'Place copy';
            $('remove').textContent = placement.ids ? 'Remove group' : 'Remove';
            $('asset').value = fields?.prefab.value ?? '';
            $('new-id').value = '';
            $('remove').disabled = !fields || model.transforms === null;
            $('copy').disabled = !pose || fields.pose.comment || !$('asset').value || model.transforms === null;
            if (tool === 'move') {
                coordinates('position');
                coordinates('center');
            } else coordinates(field);
            if (!size || !snapshot) return;
            canvas.setAttribute('viewBox', '0 0 ' + size.join(' '));
            const roots = snapshot.rows.filter(item => item.handles);
            for (const item of roots) {
                for (const view of ['map', 'scene']) {
                    const frame = item.handles[view];
                    if (!frame) continue;
                    const [cx, cy] = frame.origin;
                    const marker = element('circle', {class: 'pin', cx, cy, r: 8,
                        'data-id': item.id, 'data-space': view});
                    element('title', {}, marker).textContent = item.id;
                    const member = placement.members?.find(m => m.id === item.id);
                    if (member) {
                        marker.classList.add(item.id === id ? 'active-pin' : 'selected-pin');
                        member.markers.push({marker, view, frame});
                    }
                    marker.onclick = e => select(item.id, e.shiftKey || e.metaKey || e.ctrlKey);
                }
            }
            const item = roots.find(row => row.id === id);
            placement.item = item;
            placement.index = snapshot.rows.indexOf(item);
            placement.basis = pose?.space ? snapshot.spaces?.[pose.space] : undefined;
            if (tool === 'move') {
                for (const handle of handlesFor(item, pose, snapshot.spaces)) paint(handle);
            } else if (shapeFields) {
                for (const handle of shape.handlesFor(item, field)) paintShape(handle);
            }
            if (placement.problem) hint(placement.problem);
            else if (tool !== 'move' && model.transforms?.missingImport)
                hint('Import WorldTransform from game_world.xr to edit rotation and scale.');
            else if (tool === 'move' ? !pose : !shapeFields)
                hint('Calculated ' + (tool === 'move' ? 'pose' : field) + ' · edit in source');
            else if (placement.ids) hint(tool === 'scale' && pivot() === 'active' ?
                'Uniform scale around ' + id : 'Edit the active values · relative changes apply to all');
            else hint(groups.length ? 'Drag a handle · Alt bypasses snap' : 'No visible handles · use coordinates');
        }
        const tools = ['move', 'rotate', 'scale'];
        for (const name of tools) $(name).onclick = () => {
            end(false);
            tool = name;
            for (const id of tools) $(id).setAttribute('aria-pressed', String(id === name));
            $('angle-step').hidden = name !== 'rotate';
            $('position-step').hidden = name === 'rotate';
            redraw?.();
        };
        $('pivot').onchange = () => redraw?.();
        $('level').onchange = () => send('room', {name: $('level').value});
        $('undo').onclick = () => send('undo');
        $('redo').onclick = () => send('redo');
        $('copy').onclick = () => send('duplicate', {
            id: placement.id, ids: placement.ids, name: $('new-id').value.trim(), prefab: $('asset').value
        });
        $('remove').onclick = () => {
            if ($('remove').textContent === 'Confirm removal') {
                clearTimeout(cancelRemoval);
                send('remove', {id: placement.id, ids: placement.ids});
                return;
            }
            $('remove').textContent = 'Confirm removal';
            cancelRemoval = setTimeout(() => { $('remove').textContent = placement.ids ? 'Remove group' : 'Remove'; }, 3500);
        };
        function preview(data) {
            if (data.sample === drag?.sample) $('render').src = 'data:image/png;base64,' + data.image;
        }
        return {load, draw, preview};
    };
})(globalThis);
