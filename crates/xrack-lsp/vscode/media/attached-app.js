(() => {
    const vscode = acquireVsCodeApi();
    const byId = id => document.getElementById(id);
    const tree = byId('tree');
    const properties = byId('properties');
    const source = byId('source');
    const componentSource = byId('component-source');
    const pick = byId('pick');
    const saved = vscode.getState() ?? {};
    const collapsed = new Set(saved.collapsed);
    let selected = saved.selected ?? 'root';
    let snapshot;
    let structure;
    let propertyState;
    let buttons = new Map();
    let pickRevision;
    let callsState;
    let selectedCall;
    let updateState;
    let diagnosticState;

    function element(tag, text, className) {
        const node = document.createElement(tag);
        if (text !== undefined) node.textContent = text;
        if (className) node.className = className;
        return node;
    }

    function saveState() {
        vscode.setState({ selected, collapsed: [...collapsed] });
    }

    function showTree(nodes) {
        const levels = nodes.map(({ key, parent, kind, name }) => ({ key, parent, kind, name }));
        const signature = JSON.stringify(levels);
        if (signature === structure) return;
        structure = signature;
        buttons = new Map();
        const lists = new Map();
        const parents = new Set(levels.map(node => node.parent));
        const fragment = document.createDocumentFragment();
        for (const [index, node] of levels.entries()) {
            const li = element('li');
            const row = element('div', undefined, 'tree-row');
            const children = parents.has(index) ? element('ul') : undefined;
            if (children) {
                const toggle = element('button', undefined, 'toggle');
                toggle.type = 'button';
                const update = () => {
                    const open = !collapsed.has(node.key);
                    toggle.textContent = open ? '▾' : '▸';
                    toggle.setAttribute('aria-expanded', String(open));
                    toggle.setAttribute('aria-label', (open ? 'Collapse ' : 'Expand ') + (node.name ?? node.kind));
                    children.hidden = !open;
                };
                toggle.addEventListener('click', () => {
                    if (collapsed.has(node.key)) collapsed.delete(node.key);
                    else collapsed.add(node.key);
                    update();
                    saveState();
                });
                update();
                row.append(toggle);
                lists.set(index, children);
            }
            const button = element('button', undefined, 'select');
            button.type = 'button';
            button.append(element('span', node.parent === null ? snapshot.app : node.name ?? node.kind));
            if (node.name || node.parent === null) button.append(element('small', node.kind));
            button.addEventListener('click', () => {
                selected = node.key;
                select();
                saveState();
                vscode.postMessage({ type: 'select', key: node.key });
            });
            buttons.set(node.key, button);
            row.append(button);
            li.append(row);
            if (children) li.append(children);
            (lists.get(node.parent) ?? fragment).append(li);
        }
        tree.replaceChildren(fragment);
    }

    function openButton(label, message) {
        const button = element('button', label, 'source-link');
        button.type = 'button';
        button.addEventListener('click', () => vscode.postMessage({ type: 'source', ...message }));
        return button;
    }

    function values(rows, nodeKey) {
        const list = element('dl');
        for (const property of rows) {
            const label = element('dt', property.name);
            label.append(element('small', [property.kind, property.visibility].filter(Boolean).join(' · ')));
            if (nodeKey && property.source) label.append(openButton('Definition', { key: nodeKey, property: property.name }));
            const value = element('dd');
            if (property.error) value.textContent = property.error;
            else if (Array.isArray(property.fields)) {
                value.append(values(property.fields));
                if (property.truncated) value.append(element('small', 'More fields omitted'));
            } else if (Array.isArray(property.items)) {
                value.textContent = property.count + (property.count === 1 ? ' row' : ' rows');
                if (property.items.length) {
                    const items = element('ol');
                    for (const item of property.items) {
                        const row = element('li', Array.isArray(item) ? undefined : String(item));
                        if (Array.isArray(item)) row.append(values(item));
                        items.append(row);
                    }
                    value.append(items);
                }
                if (property.count > property.items.length) {
                    value.append(element('small', '+' + (property.count - property.items.length) + ' more'));
                }
            } else value.textContent = Object.hasOwn(property, 'value') ? String(property.value) : (property.status ?? '—');
            if (property.alias) value.append(element('small', 'Linked to ' + property.alias, 'value-meta'));
            list.append(label, value);
        }
        return list;
    }

    function showCalls(trace) {
        byId('calls-section').hidden = !trace;
        if (!trace) return;
        const signature = JSON.stringify(trace);
        if (signature === callsState) return;
        callsState = signature;
        const eventsOnly = byId('signals-only').checked;
        const frames = (trace.frames ?? []).filter(frame => !eventsOnly || frame.kind === 'signal');
        if (!frames.some(frame => frame.id === selectedCall)) selectedCall = undefined;
        const selector = byId('calls');
        selector.replaceChildren(...frames.slice().sort((a, b) => b.id - a.id).map(frame => {
            const kind = frame.kind === 'signal' ? 'emit ' : '';
            const option = element('option', '#' + frame.id + ' ' + kind + frame.component + '.' + frame.name);
            option.value = String(frame.id);
            return option;
        }));
        byId('calls-picker').hidden = !frames.length;
        byId('calls-status').textContent = frames.length
            ? (trace.captureValues ? '' : 'Launch with XRACK_DEBUG_VALUES=1 to capture argument and return values.')
            : eventsOnly ? 'No signals in the recent calls.' : 'Interact with the running app to record calls.';
        renderStack();
    }

    function renderStack() {
        const trace = snapshot.trace;
        const frames = trace?.frames ?? [];
        const byFrame = new Map(frames.map(frame => [frame.id, frame]));
        const calls = byId('calls');
        let frame = byFrame.get(selectedCall) ?? byFrame.get(Number(calls.options[0]?.value));
        calls.value = frame ? String(frame.id) : '';
        const stack = [];
        for (; frame; frame = byFrame.get(frame.parentId)) {
            stack.unshift(frame);
            if (frame.parentId >= frame.id) break;
        }
        const content = document.createDocumentFragment();
        if (stack[0]?.parentId != null) content.append(element('p', 'Earlier caller no longer retained.'));
        for (const frame of stack) {
            const card = element('div', undefined, 'call-frame');
            const title = frame.component + '.' + frame.name;
            card.append(element('h3', title));
            if (frame.kind === 'signal') {
                const slots = frames.filter(child => child.parentId === frame.id && child.kind === 'slot');
                card.append(element('small', frame.hostListeners + ' host listeners · ' + slots.length + ' recorded slots'));
                for (const slot of slots.sort((a, b) => a.id - b.id)) {
                    const location = slot.source;
                    const line = location ? location.file.split(/[\\/]/).at(-1) + ':' + location.line : slot.component;
                    const text = '#' + slot.id + '  ' + line + '  ·  ' + slot.elapsedMicros + ' μs';
                    const row = element('p', undefined, 'frame-location');
                    row.append(location && slot.generation === trace.generation
                        ? openButton(text, { frame: slot.id, callSite: false })
                        : element('small', text));
                    card.append(row);
                }
            }
            const prior = frame.generation !== trace.generation;
            card.append(element('small', frame.status + ' · ' + (frame.elapsedMicros / 1000).toFixed(2) + ' ms'
                + (prior ? ' · Earlier source version' : '')));
            for (const [label, source, callSite] of [
                ['Called at', frame.callSite, true], ['Defined at', frame.source, false],
            ]) {
                if (!source) continue;
                const line = element('p', undefined, 'frame-location');
                const location = source.file.split(/[/\\]/).at(-1) + ':' + source.line + ':' + source.column;
                if (prior) line.textContent = label + ' ' + location;
                else {
                    const button = openButton(label + ' ' + location, { frame: frame.id, callSite });
                    button.title = source.file;
                    line.append(button);
                }
                card.append(line);
            }
            if (frame.error) card.append(element('p', frame.error, 'call-error'));
            const rows = [...(frame.parameters ?? [])];
            if (frame.result) rows.push({ name: 'Return', ...frame.result });
            if (rows.length) card.append(values(rows));
            if (frame.parametersTruncated) card.append(element('small', 'More parameters omitted'));
            content.append(card);
        }
        byId('call-stack').replaceChildren(content);
    }

    byId('signals-only').addEventListener('change', () => {
        callsState = undefined;
        showCalls(snapshot?.trace);
    });

    byId('calls').addEventListener('change', event => {
        selectedCall = Number(event.target.value);
        renderStack();
    });

    function requestIds(event) {
        if (Number.isSafeInteger(event.request_id)) return [String(event.request_id)];
        return typeof event.requests === 'string' ? event.requests.match(/\d+/g) ?? [] : [];
    }

    function showDiagnostics(records) {
        const events = Array.isArray(records) ? records.filter(record => typeof record?.event === 'string') : [];
        const section = byId('diagnostics-section');
        section.hidden = !events.length;
        const selector = byId('diagnostic-request');
        const signature = JSON.stringify([events, selector.value]);
        if (diagnosticState === signature) return;
        diagnosticState = signature;
        const selected = selector.value;
        const requests = [...new Set(events.flatMap(requestIds))];
        const option = id => {
            const item = element('option', id || 'All requests');
            item.value = id;
            return item;
        };
        selector.replaceChildren(...['', ...requests].map(option));
        selector.value = requests.includes(selected) ? selected : '';
        const list = events.filter(event => !selector.value || requestIds(event).includes(selector.value));
        byId('diagnostic-events').replaceChildren(...list.slice().reverse().map(({ event, ...fields }) => {
            const item = element('li', event.replaceAll('_', ' '));
            item.append(values(Object.entries(fields).map(([name, value]) => ({ name, value }))));
            return item;
        }));
    }

    byId('diagnostic-request').addEventListener('change', () => showDiagnostics(snapshot?.diagnostics));

    const renderInput = byId('render-input');
    let inputOptions;
    renderInput.addEventListener('change', () => select());

    let pickedFrame;
    const ms = value => (value / 1000).toFixed(3) + ' ms';
    function showFrameHistory(rows, generation, node, content) {
        const history = byId('frame-history');
        const pinned = pickedFrame?.generation === generation
            && rows.find(row => row.frame === pickedFrame.frame);
        if (!pinned) pickedFrame = undefined;
        const current = pinned || rows.at(-1);
        if (!current) {
            history.replaceChildren(element('p', 'Waiting for a submitted frame'));
            return;
        }
        const previous = rows.find(row => row.frame === current.frame - 1);
        const controls = element('div', undefined, 'history-controls');
        const follow = element('button', 'Latest');
        follow.setAttribute('aria-pressed', String(!pinned));
        follow.onclick = () => { pickedFrame = undefined; select(); };
        controls.append(follow);
        const scale = Math.max(1, ...rows.map(r => (r.updateUs ?? 0) + (r.drawUs ?? 0)));
        for (const row of rows) {
            const label = '#' + row.frame + (row.click ? ' · ' + row.click : '');
            const button = element('button', undefined, 'history-frame');
            button.setAttribute('aria-pressed', String(current === row));
            button.setAttribute('aria-label', label);
            const meter = element('progress');
            meter.max = scale;
            meter.value = (row.updateUs ?? 0) + (row.drawUs ?? 0);
            button.title = label + ' · ' + ms(meter.value) + ' captured UI work';
            button.append(meter, element('small', (row.click ? '● ' : '') + row.frame));
            button.onclick = () => { pickedFrame = {generation, frame: row.frame}; select(); };
            controls.append(button);
        }
        const heading = element('h3', 'Frame ' + current.frame + (current.click ? ' · ' + current.click : ''));
        history.replaceChildren(controls, heading);
        const stages = [['updateUs', 'Update'], ['drawUs', 'Draw'], ['workerUs', 'Worker encode + submit'],
            ['pressureUs', 'Redraw deferred'], ['inputUs', 'Input to handoff']];
        const limit = Math.max(1, ...stages.map(([key]) => current[key] ?? 0));
        const grid = element('div', undefined, 'frame-stages');
        for (const [key, title] of stages) {
            if (current[key] == null) continue;
            const meter = element('progress');
            meter.setAttribute('aria-label', title);
            meter.max = limit;
            meter.value = current[key];
            const diff = previous?.[key] == null ? null : current[key] - previous[key];
            grid.append(element('span', title), meter, element('span', ms(current[key])),
                element('small', diff == null ? '—' : (diff > 0 ? '+' : '') + ms(diff)));
        }
        history.append(grid, element('small', 'Last column compares the previous frame. Worker and UI intervals can overlap.'));
        const render = current.render;
        if (render?.sceneSync) {
            const sync = render.sceneSync;
            history.append(element('p', 'Scene · ' + sync.compared + ' visited · ' + sync.reused +
                ' unchanged · ' + sync.reconciled + ' keyed reconciliations'));
            if (render.sceneChanges) history.append(element('small', 'Identities · ' +
                (sync.compared + sync.reused - render.sceneChanges.inserted) + ' retained · ' +
                render.sceneChanges.inserted + ' inserted · ' + render.sceneChanges.removed + ' removed'));
        }
        if (render?.worker) {
            const worker = render.worker;
            history.append(element('p', 'Worker · queued ' + ms(worker.queueUs) + ' · overlap ' +
                ms(worker.overlapUs) + ' · ' + worker.deferredRedraws + ' deferred redraws'));
        }
        if (render) history.append(element('p', current.bytes + ' B image / geometry / batch uploads · ' +
            (render.geometryReuses ?? 0) + ' geometry reuses'));
        const sum = key => current.changes.reduce((n, s) => n + (s[key] ?? 0), 0);
        if (current.changes.length) {
            content.append(element('p', sum('propertyEvaluations') + ' property evaluations · ' +
                sum('propertyCacheHits') + ' cache hits · ' + sum('layoutRuns') + ' layouts · ' +
                sum('layoutReuses') + ' reuses · ' + sum('layoutReprojections') + ' reprojections · ' +
                sum('materializedRows') + ' rows materialized'));
            const reasons = current.changes.flatMap(s => s.layoutReasons ?? []);
            if (reasons.length) content.append(element('p', 'Layout decisions · ' +
                reasons.map(r => r.reason + ' × ' + r.count).join(', ')));
            const views = current.changes.flatMap(s => s.viewRows ?? []).filter(r => r.id === node?.name);
            if (views.length) content.append(element('p', node.name + ' · ' +
                views.reduce((n, r) => n + r.rows, 0) + ' rows materialized'));
            const reads = current.changes.flatMap(s => s.visualBindingReads ?? []).filter(r => r.id === node?.name);
            if (reads.length) content.append(element('p', 'Visual binding reads · ' +
                reads.map(r => r.property + ' × ' + r.reads).join(', ')));
        }
        const linked = xrackFrames.links(current.events);
        if (linked.length) content.append(element('h4', 'Reads after writes'));
        for (const {write, binding} of linked) {
            const line = element('p', write.target + ' ' + (write.before ?? '?') + ' → ' + (write.after ?? '?') + '  ›  ');
            const candidates = snapshot.updatePlan.entries.map((e, index) => ({e,index}))
                .filter(({e}) => e.source && e.element + '.' + e.property === binding);
            if (candidates.length === 1) line.append(openButton(binding, {planIndex:candidates[0].index, generation}));
            else line.append(element('span', binding));
            content.append(line);
        }
        const details = element('details');
        details.append(element('summary', 'Observed events · ' + current.events.length + (current.truncated ? ' (truncated)' : '')));
        const list = element('ol', undefined, 'cause-events');
        for (const e of current.events) {
            let label = e.kind + ' ' + e.target;
            if (e.kind === 'write') label += ' ' + (e.before ?? '?') + ' → ' + (e.after ?? '?');
            if (e.source) label += (e.kind === 'dirty' ? ' · ' : e.kind === 'invalidate' ? ' from ' : ' during ') + e.source;
            if (e.nanos != null) label += ' · ' + (e.nanos / 1e6).toFixed(4) + ' ms';
            if (e.bytes != null) label += ' · ' + e.bytes + ' B';
            const relevant = node?.name && (e.target === node.name || e.target.startsWith(node.name + '.'));
            list.append(element('li', label, relevant ? 'selected-cause' : ''));
        }
        details.append(list);
        content.append(details);
    }

    function showUpdates(node) {
        const plan = snapshot.updatePlan;
        byId('update-section').hidden = !plan;
        if (!plan) return;
        const all = plan.entries.map((entry, index) => ({ ...entry, index }))
            .filter(entry => node?.parent == null || (node.name && entry.element === node.name));
        const inputs = [...new Set(all.flatMap(e => e.decisions.renderInputs ?? []))].sort();
        const options = JSON.stringify(inputs);
        if (inputOptions !== options) {
            inputOptions = options;
            const previous = renderInput.value;
            const option = (value, label) => {
                const item = element('option', label);
                item.value = value;
                return item;
            };
            renderInput.replaceChildren(option('', 'All decisions'), ...inputs.map(name => option(name, name)));
            renderInput.value = inputs.includes(previous) ? previous : '';
            byId('render-filter').hidden = !inputs.length;
        }
        const filter = renderInput.value;
        const entries = filter ? all.filter(e => e.decisions.renderInputs?.includes(filter)) : all;
        const generation = snapshot.trace?.generation ?? snapshot.renderSamples?.at(-1)?.generation
            ?? snapshot.updates?.at(-1)?.generation;
        const rows = xrackFrames.summarize(snapshot, generation);
        const signature = JSON.stringify([node?.key, entries, snapshot.updates, snapshot.renderSamples,
            generation, filter, plan.truncated, pickedFrame]);
        if (signature === updateState) return;
        updateState = signature;
        const content = document.createDocumentFragment();
        showFrameHistory(rows, generation, node, content);
        content.append(element('h3', filter ? 'Branches reading ' + filter : 'Compiler plan'));
        for (const entry of entries.slice(0, 20)) {
            const item = element('p', undefined, 'frame-location');
            const label = [entry.element ?? entry.kind ?? entry.component, entry.property].filter(Boolean).join('.');
            const {renderSlot, renderInputs, ...other} = entry.decisions;
            const decisions = [
                ...(renderSlot == null ? [] : [
                    (entry.component ?? 'Component') + ' · slot ' + renderSlot,
                    'reads ' + (renderInputs ?? []).join(', '),
                ]),
                ...Object.entries(other).map(([key, value]) => key + ' = ' + value),
            ].join(' · ');
            if (entry.source) item.append(openButton(label, { planIndex: entry.index, generation }));
            else item.append(element('span', label));
            item.append(element('small', ' · ' + decisions));
            content.append(item);
        }
        if (entries.length > 20 || plan.truncated) content.append(element('small', 'More decisions available through the update plan.'));
        byId('update-details').replaceChildren(content);
    }

    function select() {
        const nodes = snapshot.tree?.nodes ?? [];
        const node = nodes.find(node => node.key === selected) ?? nodes[0];
        for (const [key, button] of buttons) button.setAttribute('aria-pressed', String(key === node?.key));
        byId('property-title').textContent = node && node.parent !== null
            ? (node.name ?? node.kind) + ' properties' : 'Properties';
        source.hidden = !node?.source;
        componentSource.hidden = !node?.componentSource;
        showUpdates(node);
        const groups = [];
        const component = node?.parent == null ? snapshot.properties : node.componentProperties;
        if (component?.length) groups.push(['Component properties', component, node?.key ?? 'root']);
        if (node?.properties.length) groups.push([node.kind + ' properties', node.properties]);
        const signature = JSON.stringify([node?.key, groups]);
        if (signature === propertyState) return;
        propertyState = signature;
        const content = document.createDocumentFragment();
        for (const [label, rows, nodeKey] of groups) {
            if (groups.length > 1 || node?.parent == null) content.append(element('h3', label));
            content.append(values(rows, nodeKey));
        }
        properties.replaceChildren(content);
    }

    function open(component) {
        const nodes = snapshot?.tree?.nodes ?? [];
        const node = nodes.find(node => node.key === selected) ?? nodes[0];
        if (node) vscode.postMessage({ type: 'source', key: node.key, component });
    }

    let spatialStructure;
    let spatialButtons = [];
    function showSpatial(tree) {
        const viewports = tree?.views ?? [];
        const section = byId('spatial-section');
        const selected = tree?.selection;
        section.hidden = !viewports.length && !selected;
        const structure = JSON.stringify(viewports);
        if (structure !== spatialStructure) {
            spatialStructure = structure;
            spatialButtons = [];
            const trees = viewports.map(view => {
                const group = document.createElement('details');
                group.open = true;
                const title = document.createElement('summary');
                title.textContent = view.name || 'SceneView3D';
                group.append(title);
                const rows = new Set(view.nodes.map(node => node.row));
                const children = new Map();
                for (const node of view.nodes) {
                    const parent = rows.has(node.parent) ? node.parent : null;
                    if (!children.has(parent)) children.set(parent, []);
                    children.get(parent).push(node);
                }
                function append(parent, row) {
                    const list = document.createElement('ul');
                    list.className = 'tree';
                    for (const node of children.get(row) ?? []) {
                        const item = document.createElement('li');
                        const button = document.createElement('button');
                        button.type = 'button';
                        button.textContent = node.id + ' · ' + node.kind + (node.visible ? '' : ' · hidden');
                        button.onclick = () => vscode.postMessage({
                            type: 'selectSpatial', viewport: view.key, object: node.id,
                        });
                        spatialButtons.push({ button, key: view.key, id: node.id });
                        item.append(button);
                        if (children.has(node.row)) append(item, node.row);
                        list.append(item);
                    }
                    parent.append(list);
                }
                append(group, null);
                return group;
            });
            byId('spatial-tree').replaceChildren(...trees);
        }
        for (const { button, key, id } of spatialButtons) {
            button.setAttribute('aria-pressed', String(selected?.viewport === key && selected?.object === id));
        }
        const detail = byId('spatial-details');
        detail.hidden = !selected;
        const row = selected?.detail;
        detail.textContent = !selected ? '' : row
            ? selected.object + ' · Row ' + row.row + ' · ' + row.position.map(axis => axis.toFixed(2)).join(', ')
                + (row.materialSlots.length ? ' · ' + row.materialSlots.join(', ') : '')
            : selected.object + ' · No row in this frame';
        const reveal = byId('spatial-source');
        reveal.hidden = !selected;
        reveal.onclick = selected ? () => vscode.postMessage({ type: 'source', key: selected.viewport }) : null;
        return viewports.find(view => view.key === selected?.viewport)?.path;
    }

    const copyRecording = byId('copy-recording');
    const saveUiTest = byId('save-ui-test');
    saveUiTest.addEventListener('click', () => vscode.postMessage({ type: 'saveUiTest' }));
    copyRecording.addEventListener('click', () => vscode.postMessage({ type: 'copyRecording' }));
    source.addEventListener('click', () => open(false));
    componentSource.addEventListener('click', () => open(true));
    pick.addEventListener('click', () => {
        vscode.postMessage({ type: 'pick', active: !snapshot.inspection.picking });
    });
    window.addEventListener('message', ({ data }) => {
        if (data?.type !== 'snapshot') return;
        snapshot = data;
        const recording = data.recording;
        copyRecording.hidden = !recording;
        copyRecording.disabled = !recording?.count;
        saveUiTest.hidden = !recording?.canSave;
        saveUiTest.disabled = !recording?.count;
        if (recording) copyRecording.textContent = 'Copy Recording (' + recording.count + (recording.truncated ? '+' : '') + ')';
        byId('app').textContent = data.app;
        byId('status').textContent = data.status;
        const error = byId('error');
        const diagnostic = data.error ?? '';
        if (diagnostic !== error.textContent) error.textContent = diagnostic;
        error.hidden = !diagnostic;
        const nodes = data.tree?.nodes ?? [];
        const inspection = data.inspection;
        pick.hidden = !inspection;
        pick.setAttribute('aria-pressed', String(inspection?.picking ?? false));
        pick.textContent = inspection?.picking ? 'Cancel Picking' : 'Pick in Window';
        const nativePick = inspection?.pickRevision !== pickRevision && inspection?.key
            && nodes.find(node => node.key === inspection.key);
        pickRevision = inspection?.pickRevision;
        if (nativePick) {
            selected = nativePick.key;
            for (let node = nativePick; node.parent != null; ) {
                node = nodes[node.parent];
                if (collapsed.delete(node.key)) structure = undefined;
            }
            saveState();
        }
        byId('tree-section').hidden = !nodes.length;
        byId('truncated').hidden = !data.tree?.truncated;
        showTree(nodes);
        select();
        const selectedViewport = showSpatial(data.spatialTree);
        showCalls(data.trace);
        showDiagnostics(data.diagnostics);
        const viewports = data.viewportStatistics;
        const viewportSection = byId('viewport-statistics-section');
        viewportSection.hidden = !viewports?.views?.length && !viewports?.gpu?.views?.length;
        if (!viewportSection.hidden) {
            const output = byId('viewport-statistics-data');
            const text = globalThis.formatViewportStatistics(viewports, selectedViewport);
            if (text !== output.textContent) output.textContent = text;
        }
        if (nativePick) buttons.get(selected)?.scrollIntoView({ block: 'nearest' });
    });
    vscode.postMessage({ type: 'ready' });
})();
