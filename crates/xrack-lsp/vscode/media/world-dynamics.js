// The layout instance is paused. Request fixed physics steps only after the
// preceding image and telemetry arrived. No debug pose is written to source.
(function(root) {
    'use strict';
    const axes = ['X','Y','Z'];
    const speed = values => values.map(n => Number(n.toFixed(2))).join('  ·  ');
    function arrow(frame, velocity) {
        if (!frame || frame.axes.length !== velocity.length) return;
        const offset = velocity.map(v => v*0.2);
        const w = 1 + frame.axes.reduce((sum,a,i) => sum+a.perspective*offset[i],0);
        if (!(w > 0.001)) return;
        const move = [0,1].map(j =>
            frame.axes.reduce((sum,a,i) => sum+a.screen_delta[j]*offset[i],0)/w);
        const length = Math.hypot(...move);
        if (!(length > 1 && Number.isFinite(length))) return;
        const [dx,dy] = move.map(n => n/length);
        const [x,y] = frame.origin;
        const l = Math.min(98,length), cap = Math.min(l/2,7);
        const head = [x+dx*l,y+dy*l];
        const wing = sign => [head[0]-cap*(dx+sign*dy*0.55),head[1]-cap*(dy-sign*dx*0.55)];
        return 'M' + [x,y] + 'L' + head + 'M' + wing(-1) + 'L' + head + 'L' + wing(1);
    }

    function contactView(snapshot,index) {
        const groups = [];
        for (const pair of snapshot.impacts ?? []) {
            if (pair.body !== index && pair.other !== index) continue;
            const reverse = pair.other === index;
            const toward = vector => vector.map(n => reverse && n ? -n : n);
            const peer = snapshot.rows[reverse ? pair.body : pair.other];
            groups.push({peer,touching:pair.touching,strength:pair.strength,
                points:pair.points.map(p => ({...p, normal:toward(p.normal),
                    mapNormal:toward(p.mapNormal),impulse:toward(p.impulse)}))});
        }
        return groups;
    }

    function contactChanges(previous,next) {
        const pairs = frame => new Map((frame.impacts ?? []).filter(p => p.touching).map(p => {
            const body = frame.rows[p.body], other = frame.rows[p.other];
            return [JSON.stringify([body.ticket,other.ticket]),{body,other}];
        }));
        const a = pairs(previous), b = pairs(next);
        const result = [];
        for (const [from,to,entering] of [[a,b,false],[b,a,true]]) {
            for (const [key,pair] of from) if (!to.has(key)) result.push({...pair,entering});
        }
        return result;
    }

    // Normals are directional. Normalize their projected length so a camera
    // change cannot be mistaken for a change in impulse magnitude.
    function normalArrow(frame,normal) {
        if (!frame || frame.axes.length !== normal.length) return;
        const [x,y] = frame.origin;
        const delta = [0,1].map(j => frame.axes.reduce((sum,a,i) => sum+a.screen_delta[j]*normal[i],0));
        const len = Math.hypot(...delta);
        if (!(len > 1e-5 && Number.isFinite(len))) return;
        const [u,v] = delta.map(n => n/len);
        const end = [x+u*29,y+v*29];
        const wing = side => [x+u*22-side*v*4,y+v*22+side*u*4];
        return 'M' + [x,y] + 'L' + end + 'M' + wing(-1) + 'L' + end + 'L' + wing(1);
    }

    function drawPoint(point,highlight) {
        for (const view of ['map','scene']) {
            const frame = point.handles?.[view];
            const layer = document.querySelector('#boxes [data-view="'+view+'"]');
            if (!layer || !frame) continue;
            const svg = tag => document.createElementNS('http://www.w3.org/2000/svg',tag);
            const g = svg('g');
            g.setAttribute('class','contact-mark' + (highlight ? ' selected' : ''));
            const vector = normalArrow(frame,view === 'map' ? point.mapNormal : point.normal);
            if (vector) {
                const line = svg('path');
                line.setAttribute('d',vector);
                g.append(line);
            }
            const pin = svg('circle');
            pin.setAttribute('cx',frame.origin[0]);
            pin.setAttribute('cy',frame.origin[1]);
            pin.setAttribute('r',highlight ? '5.2' : '3.5');
            g.append(pin);
            layer.append(g);
        }
    }

    const measure = n => n > 0 && n < 0.001 ? n.toExponential(2) : String(+n.toFixed(3));
    const vectorText = v => v.map(n => +n.toFixed(4)).join('  ');
    function showContacts(snapshot,index,select,focus) {
        const $ = id => document.getElementById(id);
        const groups = contactView(snapshot,index);
        const label = row => row.id+' / '+row.part;
        const points = groups.flatMap(({points,peer}) => points.map(point => ({point,peer})));
        const total = groups.reduce((n,g) => n+g.strength,0);
        const summary = $('contact-summary');
        summary.classList.toggle('active',groups.length>0);
        summary.textContent = snapshot.reporting === false ? 'Reporting disabled' : !groups.length ?
            'None' : groups.filter(g => g.touching).length + ' active   ·   ' + points.length + ' points   ·   ' +
                measure(total) + ' N·s';
        $('contact-peers').replaceChildren(...groups.slice(0,32).map(g => {
            const link = document.createElement('button');
            link.textContent = label(g.peer);
            link.title = 'Inspect ' + label(g.peer) + '   ·   ' + measure(g.strength) + ' N·s';
            link.onclick = () => select(g.peer);
            return link;
        }));
        const rows = $('contact-points');
        rows.replaceChildren();
        if (!points.length) return;
        const best = points.reduce((a,b) => a.point.strength >= b.point.strength ? a : b);
        const chosen = points.find((p,i) => focus?.ticket === p.peer.ticket && focus.i === i) ?? best;
        for (const item of points) if (item !== chosen) drawPoint(item.point,false);
        drawPoint(chosen.point,true);
        for (const [i,{point,peer}] of points.entries()) {
            const row = document.createElement('button');
            row.className = 'contact-point';
            row.setAttribute('aria-pressed',String(point === chosen.point));
            row.title = label(peer) + '   ·   Impulse [' + vectorText(point.impulse) + '] N·s';
            for (const title of ['#'+(i+1),'P  '+vectorText(point.position),'n  '+vectorText(point.normal),
                                  measure(point.strength)+' N·s']) {
                const cell = document.createElement('span');
                cell.textContent = title;
                row.append(cell);
            }
            row.onclick = () => {
                const scroll = rows.scrollTop;
                for (const g of $('boxes').querySelectorAll('.contact-mark')) g.remove();
                showContacts(snapshot,index,select,{ticket:peer.ticket,i});
                rows.scrollTop = scroll;
            };
            rows.append(row);
        }
    }


    function create(send, notice, redraw, select) {
        const $ = id => document.getElementById(id);
        let current, open = false, testing = false, running = false, pending = false, jointMode = false;
        const joints = window.worldJoints.create(send,select,notice,request);
        let timer, started, ticks = 0, target = 0;
        const controls = {};
        function number(key, title, min, max, axis) {
            const label = document.createElement('label');
            const input = document.createElement('input');
            input.type = 'number';
            input.id = 'body-' + key;
            input.required = true;
            input.step = 'any';
            input.min = min;
            input.max = max;
            input.setAttribute('aria-label',title);
            label.append(axis ?? title,input);
            controls[key] = input;
            return label;
        }
        const list = $('body-fields');
        list.append(number('mass','Mass · kg',0.0001,1e6), number('gravity-scale','Gravity ×',-1e6,1e6),
            number('friction','Friction',0,1e6), number('restitution','Restitution',0,1));
        for (const [name,title] of [['velocity','Initial v · m/s'],['angular-velocity','Spin · rad/s']]) {
            const group = document.createElement('div');
            group.append(title,...axes.map(axis => number(name+'-'+axis, title+' '+axis,-1e6,1e6,axis)));
            list.append(group);
        }
        const mode = $('body-mode'), lock = $('body-lock');
        function constraints() {
            const fixed = mode.value === 'Fixed', flat = mode.value === 'Planar';
            controls.mass.disabled = controls['gravity-scale'].disabled = lock.disabled = fixed;
            for (const axis of axes) {
                controls['velocity-'+axis].disabled = fixed || (flat && axis === 'Z');
                controls['angular-velocity-'+axis].disabled = fixed || lock.checked || (flat && axis !== 'Z');
            }
        }
        mode.onchange = lock.onchange = constraints;
        function change(action, values) {
            if (!current || testing) return;
            const {id,part} = current.row;
            send('body',{id,part,action,values});
        }
        $('body-add').onclick = () => change('add');
        $('body-remove').onclick = () => change('remove');
        $('body-form').onsubmit = event => {
            event.preventDefault();
            const values = {mode:mode.value,'lock-rotation':lock.checked};
            for (const key of ['mass','gravity-scale','friction','restitution'])
                values[key] = controls[key].valueAsNumber;
            for (const key of ['velocity','angular-velocity']) {
                values[key] = axes.map(axis => {
                    const input = controls[key+'-'+axis];
                    return input.disabled ? 0 : input.valueAsNumber;
                });
            }
            change('update',values);
        };
        function status() {
            const m = current?.row?.motion;
            const flat = m?.mode === 'Planar';
            $('tools').classList.toggle('simulating',testing);
            $('tools').inert = testing;
            $('collisions').disabled = $('show-shapes').disabled = testing;
            $('body-run').textContent = running ? 'Pause' : 'Run';
            $('body-run').disabled = pending && !running;
            $('body-clock').textContent = ticks + ' steps   ·   ' + (ticks/60).toFixed(2) + ' s';
            $('body-step').disabled = running || pending;
            $('body-reset').disabled = !testing;
            $('push-apply').disabled = !m || m.mode === 'Fixed' || running || pending;
            $('push-z').disabled = flat;
            if (flat) $('push-z').value = 0;
            $('body-push').hidden = !m || m.mode === 'Fixed' || jointMode;
            joints.status({running,testing,pending});
        }
        function reset() {
            clearTimeout(timer);
            ticks = 0;
            running = testing = pending = false;
            current = undefined;
            joints.reset();
            $('contact-break-state').textContent = '';
            status();
        }
        function request(args) {
            if (!current?.editing || pending) return;
            $('contact-break-state').textContent = '';
            if (args.steps && $('contact-break').checked && current.snapshot.reporting) {
                const threshold = $('contact-threshold').valueAsNumber;
                if (!Number.isFinite(threshold) || threshold <= 0) {
                    running = false;
                    status();
                    return notice('Enter a positive contact threshold in N·s.');
                }
                args.threshold = threshold;
            }
            testing = pending = true;
            $('body-form').hidden = $('body-add').hidden = true;
            $('body-tip').textContent = 'Preview only   ·   Reset to edit the initial state';
            status();
            send('simulate',args);
        }
        function pump() {
            if (!running || pending) return;
            const due = Math.floor((performance.now()-started)*0.06)+target;
            if (due <= ticks) {
                timer = setTimeout(pump,Math.max(1,1000/60-(performance.now()-started)% (1000/60)));
                return;
            }
            request({steps:Math.min(4,due-ticks)});
        }
        function stepped(data) {
            if (!pending) return;
            pending = false;
            if (data.error) {
                running = false;
                notice(data.error);
            } else {
                ticks += data.steps;
                if (data.paused) {
                    running = false;
                    const {snapshot,index} = current;
                    const pair = snapshot.impacts?.reduce((a,b) => !a || b.strength > a.strength ? b : a,null);
                    if (pair) {
                        $('contact-break-state').textContent = 'Paused   ·   ' + measure(pair.strength) + ' N·s';
                        if (pair.body !== index && pair.other !== index) select(snapshot.rows[pair.body]);
                    }
                }
                if (running) timer = setTimeout(pump,0);
            }
            status();
        }
        $('body-step').onclick = () => request({steps:1});
        $('body-run').onclick = () => {
            clearTimeout(timer);
            running = !running;
            status();
            if (running) {
                started = performance.now();
                target = ticks + 1;
                pump();
            }
        };
        $('body-reset').onclick = () => { reset(); send('restart'); };
        $('body-push').onsubmit = event => {
            event.preventDefault();
            const amount = ['x','y','z'].map(axis => $('push-'+axis).valueAsNumber);
            if (!amount.every(n => Number.isFinite(n) && Math.abs(n) <= 1e6))
                return notice('Enter a finite impulse in each axis.');
            request({index:current.index,ticket:current.row.ticket,amount});
        };
        function activate(on, constraints = false) {
            if (testing && !on) return;
            jointMode = constraints;
            $('physics').classList.toggle('constraints',jointMode);
            $('joint-panel').hidden = !jointMode;
            $('show-joints').setAttribute('aria-pressed',String(jointMode));
            open = on;
            $('physics').classList.toggle('dynamics',on);
            $('dynamics').hidden = !on;
            $('show-shapes').setAttribute('aria-pressed',String(!on));
            $('show-dynamics').setAttribute('aria-pressed',String(on && !jointMode));
            redraw();
        }
        $('show-shapes').onclick = () => activate(false);
        $('show-dynamics').onclick = () => activate(true);
        $('show-joints').onclick = () => activate(true,true);
        function show(model,snapshot,row,editing) {
            if (!open || !row) return;
            const index = snapshot.rows.indexOf(row);
            const m = row.motion;
            current = {row,index,editing,snapshot};
            const table = model.bodies;
            const fields = table?.rows?.find(item => item.fields.id.value === row.id)?.fields;
            const collider = model.colliders?.rows?.find(item => item.fields.id.value === row.id &&
                item.fields.part.value === row.part)?.fields;
            const ready = snapshot.physicsReady !== false;
            const enabled = editing && !testing && ready && row.parent < 0 && table?.variant &&
                collider?.sensor.value === false && model.table?.rows.some(r => r.fields.id.value === row.id);
            const editable = enabled && fields && Object.values(fields).every(f => f.value != null);
            const live = snapshot.rows.some(r => r.motion && r.motion.mode !== 'Fixed');
            $('body-state').textContent = !ready ? 'Physics sync failed' : !m ? (fields ? 'Dormant' : 'No rigid body') :
                m.mode === 'Fixed' ? 'Fixed' : m.mode + '  ·  ' + (m.sleeping ? 'Asleep' : 'Awake') +
                    '  ·  ' + Number(m.mass.toFixed(4)) + ' kg';
            const dynamic = m && m.mode !== 'Fixed';
            $('body-speed').textContent = dynamic ? 'v   ' + speed(m.velocity) + ' m/s' : '';
            $('body-spin').textContent = dynamic ? 'ω   ' + speed(m.spin) + ' rad/s' : '';
            $('body-test').hidden = !editing || !ready || !live;
            $('contact-settings').hidden = !editing || !ready || !live || !snapshot.reporting;
            $('contact-inspector').hidden = !m;
            $('body-add').hidden = !enabled || !!fields;
            $('body-form').hidden = !editable;
            $('body-tip').textContent = testing ? 'Preview only   ·   Reset to edit the initial state' :
                !editing ? 'Play   ·   Select Edit layout to change body settings' :
                row.parent >= 0 ? 'Select the placement root for rigid body settings.' :
                !enabled ? 'Use a literal body collider on the placement root.' :
                fields && !editable ? 'Edit calculated settings in source.' :
                'One step = 1/60 s   ·   Impulse in N·s   ·   Arrows show velocity';
            if (editable) {
                mode.value = fields.mode.value;
                lock.checked = fields['lock-rotation'].value;
                for (const key of ['mass','gravity-scale','friction','restitution'])
                    controls[key].value = fields[key].value;
                for (const key of ['velocity','angular-velocity'])
                    axes.forEach((axis,i) => { controls[key+'-'+axis].value = fields[key].value[i].value; });
                constraints();
            }
            if (dynamic && !jointMode) {
                for (const view of ['map','scene']) {
                    const path = arrow(row.handles?.[view],view === 'map' ? m.mapSpeed : m.velocity);
                    const layer = $('boxes').querySelector('[data-view="'+view+'"]');
                    if (!layer || !path) continue;
                    const line = document.createElementNS('http://www.w3.org/2000/svg','path');
                    line.setAttribute('class','velocity-vector');
                    line.setAttribute('d',path);
                    layer.append(line);
                }
            }
            if (jointMode) joints.show(model,snapshot,editing,redraw);
            else if (m) showContacts(snapshot,index,select);
            status();
        }
        return {show,reset,stepped,visible:() => open};
    }
    const api = {arrow,create,normalArrow,contactView,contactChanges};
    if (typeof module !== 'undefined') module.exports = api;
    else root.worldDynamics = api;
})(globalThis);
