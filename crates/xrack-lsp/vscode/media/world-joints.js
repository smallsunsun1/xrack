// A joint lives in two local rigid-body frames. Draw the actual anchor
// positions returned by the solver, including any loaded motor error.
(function(root) {
    'use strict';
    const transforms = typeof module === 'undefined' ? root.sceneTransforms : require('./scene-translation');
    const coords = ['X','Y','Z'];
    const frameFields = ['first-anchor','second-anchor','first-rotation','second-rotation'];
    const motorFields = ['target','stiffness','damping','max-force'];
    const rounded = n => +n.toFixed(4);
    const driven = kind => kind === 'Revolute' || kind === 'Prismatic';

    function basis(link,view) {
        const a = link.first.handles?.[view], b = link.second.handles?.[view];
        if (!a || !b) return;
        const axis = view === 'map' ? link.mapAxis : link.axis;
        const delta = [0,1].map(j => a.axes.reduce((n,u,i) => n+u.screen_delta[j]*axis[i],0));
        const perspective = a.axes.reduce((n,u,i) => n+u.perspective*axis[i],0);
        const project = x => {
            const w = 1+perspective*x;
            if (w > 1e-5) return a.origin.map((n,i) => n+delta[i]*x/w);
        };
        return {first:a.origin,second:b.origin,axis:{screen_delta:delta,perspective},project};
    }
    function trialAt(handle,link,offset) {
        const solved = transforms.translateAxis(handle.axis,offset,0,1000000);
        if (!solved) return;
        return Math.max(link.min,Math.min(link.max,solved.value));
    }

    function create(send,select,notice,request) {
        const $ = id => document.getElementById(id);
        const svg = (tag,attrs) => {
            const el = document.createElementNS('http://www.w3.org/2000/svg',tag);
            for (const [key,value] of Object.entries(attrs)) el.setAttribute(key,value);
            return el;
        };
        const board = $('boxes'), list = $('joint-list'), form = $('joint-form');
        const kind = $('joint-kind'), powered = $('joint-motor');
        const trial = $('joint-trial'), range = $('joint-range');
        let chosen, scene, creating = false, drag, testing=false, blocked=false;
        const number = (id,title) => {
            const input = document.createElement('input');
            input.id = 'joint-'+id;
            input.type = 'number';
            input.step = 'any';
            input.required = true;
            input.min = '-1000000';
            input.max = '1000000';
            input.setAttribute('aria-label',title);
            return input;
        };
        for (const key of frameFields) {
            const field = document.createElement('div');
            const caption = (key.startsWith('first') ? 'A' : 'B') + (key.endsWith('anchor') ? ' anchor' : ' XYZ °');
            const title = document.createElement('strong');
            title.textContent = caption;
            field.append(title);
            for (const axis of coords) {
                const label = document.createElement('label');
                label.append(axis,number(key+'-'+axis,caption+' '+axis));
                field.append(label);
            }
            $('joint-frames').append(field);
        }
        for (const key of motorFields) {
            const label = document.createElement('label');
            const title = {target:'Initial target',stiffness:'Stiffness',damping:'Damping','max-force':'Force limit'}[key];
            label.append(title,number(key,title));
            $('joint-settings').append(label);
        }

        function settings() {
            const limited = driven(kind.value) || kind.value === 'Distance';
            $('joint-bounds').hidden = !limited;
            for (const id of ['joint-min','joint-max']) $(id).disabled = !limited;
            powered.disabled = !driven(kind.value);
            if (powered.disabled) powered.checked = false;
            $('joint-settings').hidden = !powered.checked;
            for (const key of motorFields) $('joint-'+key).disabled = !powered.checked;
        }
        kind.onchange = settings;
        powered.onchange = settings;
        function options(id,rows,value) {
            const picker = $(id);
            picker.replaceChildren(...rows.map(name => new Option(name,name)));
            picker.value = value;
        }
        function edit(fields,motor,bodies) {
            const first = fields?.first.value ?? bodies.find(b => b.fields.mode.value === 'Fixed')?.fields.id.value ??
                bodies[0].fields.id.value;
            const second = fields?.second.value ?? bodies.find(b => b.fields.id.value !== first &&
                b.fields.mode.value !== 'Fixed')?.fields.id.value;
            const ids = bodies.map(r => r.fields.id.value);
            options('joint-first',ids,first);
            options('joint-second',ids,second);
            $('joint-id').value = fields?.id.value ?? '';
            $('joint-id').readOnly = Boolean(fields);
            kind.value = fields?.kind.value ?? 'Prismatic';
            for (const key of frameFields) coords.forEach((axis,i) => {
                $('joint-'+key+'-'+axis).value = fields?.[key].value[i].value ??
                    (key.endsWith('rotation') && i===2 ? 90 : 0);
            });
            $('joint-min').value = fields?.min.value ?? 0;
            $('joint-max').value = fields?.max.value ?? 1;
            powered.checked = Boolean(motor);
            const defaults = {target:0,stiffness:64,damping:17,'max-force':27};
            for (const key of motorFields) $('joint-'+key).value = motor?.[key].value ?? defaults[key];
            $('joint-apply').textContent = creating ? 'Create joint' : 'Apply';
            $('joint-remove').hidden = creating;
            $('joint-cancel').hidden = !creating;
            settings();
        }

        function draw() {
            for (const node of board.querySelectorAll('.joint-overlay')) node.remove();
            if (!scene) return;
            const link = scene.live;
            if (!link || creating) return;
            for (const view of ['map','scene']) {
                const layer = board.querySelector('[data-view="'+view+'"]');
                const frame = basis(link,view);
                if (!layer || !frame) continue;
                const {first:a,second:b,project} = frame;
                const group = svg('g',{class:'joint-overlay'});
                const line = (x,y,cls) => {
                    if (x && y) group.append(svg('path',{class:cls,d:'M'+x+'L'+y}));
                };
                const circle = ([cx,cy],r,cls) => group.append(svg('circle',{cx,cy,r,class:cls}));
                for (const [name,anchor] of [['first',a],['second',b]])
                    line(scene.snapshot.rows[link[name].index]?.handles?.[view]?.origin,anchor,'joint-arm');
                if (link.kind === 'Prismatic') {
                    const lo = project(link.min), hi = project(link.max);
                    if (lo && hi) {
                        line(lo,hi,'joint-track');
                        circle(lo,3,'joint-stop');
                        circle(hi,3,'joint-stop');
                    }
                } else if (link.kind === 'Revolute') {
                    line(project(-0.55),project(0.55),'joint-track');
                }
                line(a,b,'joint-span');
                circle(a,7,'joint-a');
                circle(b,4,'joint-b');
                if (link.motor && link.kind === 'Prismatic') {
                    const point = project(scene.editing ? trial.valueAsNumber : link.target);
                    if (point) {
                        const [x,y] = point;
                        const grip = svg('path',{class:'joint-goal',d:'M'+x+','+(y-9)+'l9,9 -9,9 -9,-9Z'});
                        if (scene.editing && !blocked && Math.hypot(...frame.axis.screen_delta)>0.01) {
                            grip.classList.add('draggable');
                            grip.onpointerdown = event => {
                                if (drag || event.button) return;
                                event.preventDefault();
                                drag={frame, link, id:event.pointerId, previous:trial.value};
                                board.focus({preventScroll:true});
                                board.setPointerCapture(event.pointerId);
                            };
                        }
                        group.append(grip);
                    }
                }
                layer.append(group);
            }
        }
        function propose(value) {
            trial.value = value;
            range.value = value;
            draw();
        }
        board.addEventListener('pointermove',e => {
            if (!drag || drag.id !== e.pointerId) return;
            const p = new DOMPoint(e.clientX,e.clientY).matrixTransform(board.getScreenCTM().inverse());
            const [x,y] = drag.frame.first;
            const next = trialAt(drag.frame,drag.link,[p.x-x,p.y-y]);
            if (next !== undefined) propose(next);
        });
        function finish(cancel) {
            if (!drag) return;
            const {id,previous} = drag;
            drag = undefined;
            if (board.hasPointerCapture(id)) board.releasePointerCapture(id);
            if (cancel) propose(previous);
        }
        board.addEventListener('pointerup',e => { if (drag?.id === e.pointerId) finish(false); });
        for (const type of ['lostpointercapture','pointercancel'])
            board.addEventListener(type,e => { if (drag?.id === e.pointerId) finish(true); });
        board.addEventListener('keydown',e => { if (e.key === 'Escape') finish(true); });
        range.oninput = () => propose(range.value);
        trial.oninput = () => { if (trial.validity.valid) { range.value=trial.value; draw(); } };

        $('joint-test').onsubmit = event => {
            event.preventDefault();
            const j = scene?.live;
            if (!j?.motor || blocked || !scene.editing) return;
            request({drive:{id:j.id,first:j.first.ticket,second:j.second.ticket,target:trial.valueAsNumber}});
        };
        form.onsubmit = e => {
            e.preventDefault();
            if (testing || !scene?.editing) return;
            const id = $('joint-id').value.trim();
            const values = {kind:kind.value,first:$('joint-first').value,second:$('joint-second').value};
            for (const key of frameFields)
                values[key]=coords.map(axis => $('joint-'+key+'-'+axis).valueAsNumber);
            for (const key of ['min','max'])
                values[key]=$('joint-'+key).disabled ? 0 : $('joint-'+key).valueAsNumber;
            const motor = powered.checked ?
                Object.fromEntries(motorFields.map(key => [key,$('joint-'+key).valueAsNumber])) : null;
            send('joint',{action:creating?'add':'update',id,values,motor});
            chosen = id;
        };
        $('joint-remove').onclick = () => {
            if (!testing && !creating && scene?.editing) send('joint',{action:'remove',id:chosen});
        };
        list.onchange = () => { chosen=list.value; creating=false; scene.redraw(); };
        $('joint-new').onclick = () => { creating=true; scene.redraw(); $('joint-id').focus(); };
        $('joint-cancel').onclick = () => { creating=false;scene.redraw(); };

        function status(state) {
            testing = state.testing;
            const busy = state.running || state.pending;
            const refresh = busy !== blocked;
            blocked = busy;
            if (!scene) return;
            $('joint-drive').disabled = trial.disabled = range.disabled = blocked;
            $('joint-new').hidden = testing || !scene.canCreate;
            form.hidden = testing || !scene.canEdit;
            if (refresh && !$('joint-panel').hidden) draw();
        }
        function show(model,snapshot,editing,redraw) {
            const rows = model.joints?.rows ?? [], live = snapshot.joints ?? [];
            const ids = [...new Set([...rows.map(r => r.fields.id.value),...live.map(j => j.id)])];
            if (!ids.includes(chosen)) chosen = ids[0];
            const active = live.find(j => j.id === chosen);
            const fields = rows.find(r => r.fields.id.value === chosen)?.fields;
            const motor = model.motors?.rows?.find(r => r.fields.id.value === chosen)?.fields;
            const bodies = model.bodies?.rows?.filter(r => r.fields.mode.value) ?? [];
            const literal = fields => fields && Object.values(fields).every(f => f.value != null);
            const canCreate = editing && !!model.joints?.variant && !!model.motors?.kind &&
                bodies.length>=2 && bodies.some(b => b.fields.mode.value !== 'Fixed');
            const canEdit = canCreate && (creating || (literal(fields) && (!motor || literal(motor))));
            const same = scene?.live?.id === chosen && scene?.editing === editing;
            scene = {live:active,snapshot,editing,redraw,canCreate,canEdit};
            list.hidden = creating || !ids.length;
            if (list.value !== chosen || list.options.length !== ids.length)
                options('joint-list',ids,chosen);
            for (const side of ['first','second']) {
                const row = active && snapshot.rows[active[side].index];
                const button = $('joint-'+side+'-owner');
                button.hidden = creating || !row;
                if (!row) continue;
                button.textContent = (side === 'first' ? 'A  ·  ' : 'B  ·  ') + row.id;
                button.onclick = () => select(row);
            }
            const unit = active?.kind === 'Revolute' ? '°' : ' m';
            $('joint-position').textContent = creating ? 'New joint' : !active ?
                (chosen ? 'Dormant' : 'No joints') : active.kind +
                (driven(active.kind) || active.kind === 'Distance' ? '   ·   '+rounded(active.position)+unit : '');
            $('joint-limit').textContent = !creating && active && (driven(active.kind) || active.kind === 'Distance') ?
                rounded(active.min)+' … '+rounded(active.max)+unit +
                    (active.motor ? '   ·   Target '+rounded(active.target)+unit : '') : '';
            $('joint-load').textContent = !creating && active ?
                rounded(active.linear)+' N·s   /   '+rounded(active.angular)+' N·m·s' : '';
            $('joint-test').hidden = !editing || !active?.motor || creating;
            if (!same && active?.motor) {
                for (const input of [trial,range]) {
                    input.min = active.min;
                    input.max = active.max;
                    input.value = active.target;
                }
            }
            $('joint-help').textContent = !editing ? 'Play   ·   Live anchors and joint impulses' :
                !canCreate ? 'Use two declared rigid bodies including a dynamic body.' :
                !canEdit ? (ids.length ? 'Edit calculated constraints in source.' : 'Create a joint to link two bodies.') :
                active?.motor && !creating ? 'Drive sets a temporary target. Step or Run advances the simulation.' :
                'Anchors are local to each rigid body. Rotate frame X to choose the travel or hinge axis.';
            if (canEdit && !testing) edit(creating ? null : fields,creating ? null : motor,bodies);
            draw();
        }
        return {show,status,reset() { finish(true);scene=undefined;creating=false;blocked=testing=false; }};
    }
    const api = {basis,trialAt,create};
    if (typeof module !== 'undefined') module.exports = api;
    else root.worldJoints = api;
})(globalThis);
