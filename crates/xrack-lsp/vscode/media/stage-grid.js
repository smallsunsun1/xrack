(() => {
    const vscode = acquireVsCodeApi();
    const board = document.getElementById('board');
    const status = document.getElementById('status');
    const dimensions = document.getElementById('dimensions');
    const palette = [...document.querySelectorAll('[data-tool]')];
    const objectPanel = document.getElementById('objects');
    const markerForm = document.getElementById('marker-form');
    const markerList = document.getElementById('markers');
    const markerKind = document.getElementById('marker-kind');
    const markerId = document.getElementById('marker-id');
    const markerTag = document.getElementById('marker-tag');
    const writeMarker = document.getElementById('write-marker');
    const moveMarker = document.getElementById('move-marker');
    const removeMarker = document.getElementById('remove-marker');
    const revealMarker = document.getElementById('reveal-marker');
    const cancelMove = document.getElementById('cancel-move');
    const names = { '.': 'Floor', '#': 'Wall', S: 'Entry', G: 'Objective', '?': 'Invalid tile' };
    let snapshot;
    let buttons = [];
    let tool = 'inspect';
    let active = 0;
    let stroke;
    let move;
    let preferredMarker = '';

    const painting = () => tool === '.' || tool === '#';
    const selectedMarker = () => snapshot.layout.cells[active].markers.find(marker => marker.id === markerList.value);

    function updateTagField() {
        const portal = markerKind.value === 'portal';
        const switchMarker = markerKind.value === 'switch';
        document.getElementById('marker-tag-label').textContent = portal ? 'Destination' : switchMarker ? 'Door' : 'Tag';
        markerTag.required = portal || switchMarker;
        if (portal || switchMarker) {
            markerTag.setAttribute('list', 'marker-targets');
            const targets = snapshot.layout.cells.flatMap((cell, index) => index === active ? []
                : cell.markers.filter(marker => portal
                    ? marker.kind === 'portal' || marker.kind === 'waypoint' : marker.kind === 'door'));
            document.getElementById('marker-targets').replaceChildren(...targets.map(marker => new Option(marker.id)));
        } else markerTag.removeAttribute('list');
    }

    function fillMarkerFields() {
        const marker = selectedMarker();
        markerKind.value = marker?.kind ?? snapshot.layout.markerKinds[0];
        markerId.value = marker?.id ?? '';
        markerTag.value = marker?.tag ?? '';
        updateTagField();
        writeMarker.textContent = marker ? 'Update marker' : 'Add marker';
        for (const button of [moveMarker, removeMarker, revealMarker]) button.hidden = !marker;
    }

    function updateObjects() {
        objectPanel.hidden = tool !== 'objects';
        if (objectPanel.hidden) return;
        const { markerKinds, cells } = snapshot.layout;
        const cell = cells[active];
        if (!cell) return;
        markerForm.hidden = cell.tile === '#';
        markerList.replaceChildren(new Option('New marker', ''),
            ...cell.markers.map(marker => new Option(`${marker.id} · ${marker.kind}`, marker.id)));
        markerKind.replaceChildren(...markerKinds.map(kind => new Option(kind, kind)));
        markerList.value = cell.markers.some(marker => marker.id === preferredMarker) ? preferredMarker
            : (cell.markers[0]?.id ?? '');
        fillMarkerFields();
    }

    function sendObjectEdit(action) {
        vscode.postMessage({ type: 'objects', version: snapshot.version, action });
    }

    function setMove(action, label) {
        move = action;
        cancelMove.hidden = !move;
        if (buttons[active]) status.textContent = move
            ? `Select the new cell for ${label}.` : describe(active);
    }

    function describe(index) {
        const { cells, columns } = snapshot.layout;
        const cell = cells[index];
        const position = `Column ${index % columns}, row ${Math.floor(index / columns)}`;
        const markers = cell.markers.map(({ kind, id, tag }) =>
            `${kind} ${id}${tag ? (kind === 'portal' || kind === 'switch' ? ' → ' : ' · ') + tag : ''}`);
        return [position, names[cell.tile], ...markers].join(' · ');
    }

    function select(index, focus = false) {
        if (!buttons[index]) return;
        if (buttons[active]) buttons[active].tabIndex = -1;
        if (active !== index) preferredMarker = '';
        active = index;
        buttons[active].tabIndex = 0;
        if (focus) buttons[active].focus({ preventScroll: true });
        if (!move) status.textContent = describe(index);
        updateObjects();
    }

    function updateTools() {
        for (const button of palette) {
            button.disabled = button.dataset.tool !== 'inspect' && !snapshot?.layout?.editable;
            button.setAttribute('aria-pressed', String(button.dataset.tool === tool));
        }
        board.classList.toggle('paint-mode', painting());
        updateObjects();
    }

    function render(model) {
        const focused = board.contains(document.activeElement);
        if (move) setMove(undefined);
        snapshot = model;
        const layout = snapshot.layout;
        if (!layout?.editable) tool = 'inspect';
        updateTools();
        const rows = document.createDocumentFragment();
        buttons = [];
        if (layout) {
            board.classList.toggle('condensed', layout.columns > 18);
            board.setAttribute('aria-colcount', layout.columns);
            board.setAttribute('aria-rowcount', layout.rows);
            for (let row = 0; row < layout.rows; row++) {
                const line = document.createElement('div');
                line.setAttribute('role', 'row');
                for (let column = 0; column < layout.columns; column++) {
                    const index = row * layout.columns + column;
                    const cell = layout.cells[index];
                    const button = document.createElement('button');
                    button.type = 'button';
                    button.className = 'cell';
                    button.classList.toggle('marker', cell.markers.length > 0 && cell.tile === '.');
                    const portal = cell.markers.some(marker => marker.kind === 'portal');
                    const checkpoint = cell.markers.some(marker => marker.kind === 'checkpoint');
                    const door = cell.markers.some(marker => marker.kind === 'door');
                    const switchMarker = cell.markers.some(marker => marker.kind === 'switch');
                    button.classList.toggle('portal', portal);
                    button.classList.toggle('checkpoint', checkpoint);
                    button.classList.toggle('door', door);
                    button.classList.toggle('switch', switchMarker);
                    button.setAttribute('role', 'gridcell');
                    button.setAttribute('aria-label', describe(index));
                    button.title = describe(index);
                    button.dataset.cell = index;
                    button.dataset.tile = cell.tile;
                    button.tabIndex = -1;
                    button.textContent = portal ? '↪' : ['S', 'G', '?'].includes(cell.tile) ? cell.tile
                        : checkpoint ? 'C' : door ? 'D' : switchMarker ? 'S'
                            : cell.markers.length > 0 ? cell.markers[0].kind[0].toUpperCase() : '';
                    buttons.push(button);
                    line.append(button);
                }
                rows.append(line);
            }
        }
        board.replaceChildren(rows);
        dimensions.textContent = layout ? `${layout.columns} × ${layout.rows}` : '';
        if (buttons.length) select(Math.min(active, buttons.length - 1), focused);
        if (!layout?.editable) status.textContent = 'Resolve terrain or marker diagnostics to edit.';
        else if (snapshot.diagnosticCount) status.textContent = 'This stage has diagnostics. Review them in Problems.';
    }

    function indexOf(target) {
        const data = target?.closest('.cell')?.dataset.cell;
        return data === undefined ? undefined : Number(data);
    }

    // Fill the grid cells between pointer reports so a fast stroke stays continuous.
    function extendStroke(index) {
        const columns = snapshot.layout.columns;
        let x = stroke.last % columns;
        let y = Math.floor(stroke.last / columns);
        const targetX = index % columns;
        const targetY = Math.floor(index / columns);
        const dx = Math.abs(targetX - x);
        const dy = Math.abs(targetY - y);
        const stepX = Math.sign(targetX - x);
        const stepY = Math.sign(targetY - y);
        let error = dx - dy;
        for (;;) {
            const cell = y * columns + x;
            stroke.cells.add(cell);
            buttons[cell].classList.add('in-stroke');
            if (x === targetX && y === targetY) break;
            const cross = error * 2;
            if (cross > -dy) {
                error -= dy;
                x += stepX;
            }
            if (cross < dx) {
                error += dx;
                y += stepY;
            }
        }
        stroke.last = index;
    }

    function finishStroke(apply) {
        if (!stroke) return;
        const completed = stroke;
        stroke = undefined;
        for (const index of completed.cells) buttons[index]?.classList.remove('in-stroke');
        if (board.hasPointerCapture(completed.pointer)) board.releasePointerCapture(completed.pointer);
        if (apply) vscode.postMessage({
            type: 'paint', version: completed.version, cells: [...completed.cells], tile: completed.tile,
        });
    }

    for (const button of palette) {
        button.addEventListener('click', () => {
            finishStroke(false);
            if (move) setMove(undefined);
            tool = button.dataset.tool;
            updateTools();
        });
    }
    document.getElementById('play').addEventListener('click', () => vscode.postMessage({ type: 'play' }));
    markerList.addEventListener('change', () => {
        preferredMarker = markerList.value;
        fillMarkerFields();
    });
    markerKind.addEventListener('change', updateTagField);
    markerForm.addEventListener('submit', event => {
        event.preventDefault();
        const marker = selectedMarker();
        preferredMarker = markerId.value.trim();
        sendObjectEdit({
            kind: marker ? 'updateMarker' : 'addMarker', marker: marker?.id, cell: active,
            markerKind: markerKind.value, id: preferredMarker, tag: markerTag.value.trim(),
        });
    });
    moveMarker.addEventListener('click', () => {
        const { id } = selectedMarker();
        setMove({ kind: 'moveMarker', marker: id }, id);
    });
    removeMarker.addEventListener('click', () => sendObjectEdit({ kind: 'removeMarker', marker: selectedMarker().id }));
    revealMarker.addEventListener('click', () => vscode.postMessage({
        type: 'reveal', version: snapshot.version, cell: active, marker: selectedMarker().id,
    }));
    document.getElementById('move-entry').addEventListener('click', () =>
        setMove({ kind: 'moveAnchor', anchor: 'S' }, 'the entry'));
    document.getElementById('move-objective').addEventListener('click', () =>
        setMove({ kind: 'moveAnchor', anchor: 'G' }, 'the objective'));
    cancelMove.addEventListener('click', () => setMove(undefined));
    board.addEventListener('pointerdown', event => {
        const index = indexOf(event.target);
        if (stroke || event.button !== 0 || !painting() || index === undefined || !snapshot?.layout?.editable) return;
        event.preventDefault();
        select(index, true);
        stroke = { pointer: event.pointerId, last: index, cells: new Set(), version: snapshot.version, tile: tool };
        board.setPointerCapture(event.pointerId);
        extendStroke(index);
    });
    board.addEventListener('pointermove', event => {
        if (stroke?.pointer !== event.pointerId) return;
        const index = indexOf(document.elementFromPoint(event.clientX, event.clientY));
        if (index !== undefined) extendStroke(index);
    });
    board.addEventListener('pointerup', event => {
        if (stroke?.pointer === event.pointerId) finishStroke(true);
    });
    board.addEventListener('lostpointercapture', () => finishStroke(false));
    board.addEventListener('pointercancel', () => finishStroke(false));
    board.addEventListener('click', event => {
        const index = indexOf(event.target);
        if (index === undefined) return;
        select(index, true);
        if (tool === 'inspect') vscode.postMessage({ type: 'reveal', version: snapshot.version, cell: index });
        else if (painting() && event.detail === 0) vscode.postMessage({ type: 'paint', version: snapshot.version, cells: [index], tile: tool });
        else if (move) {
            sendObjectEdit({ ...move, cell: index });
            if (move.marker) preferredMarker = move.marker;
            setMove(undefined);
        }
    });
    objectPanel.addEventListener('keydown', event => {
        if (event.key === 'Escape' && move) setMove(undefined);
    });
    board.addEventListener('keydown', event => {
        if (!snapshot?.layout) return;
        if (event.key === 'Escape' && move) {
            setMove(undefined);
            return;
        }
        const { columns, rows } = snapshot.layout;
        const x = active % columns;
        const y = Math.floor(active / columns);
        const direction = {
            ArrowLeft: [x - 1, y], ArrowRight: [x + 1, y],
            ArrowUp: [x, y - 1], ArrowDown: [x, y + 1],
        }[event.key];
        if (!direction) return;
        event.preventDefault();
        const [column, row] = direction;
        if (column >= 0 && column < columns && row >= 0 && row < rows) {
            select(row * columns + column, true);
        }
    });
    window.addEventListener('message', ({ data }) => {
        if (data.type === 'grid') {
            finishStroke(false);
            render(data.model);
        } else if (data.type === 'status') status.textContent = data.message;
    });
    updateTools();
    vscode.postMessage({ type: 'ready' });
})();
