const vscode = acquireVsCodeApi();
const gamepads = typeof navigator.getGamepads === 'function' && typeof PreviewGamepads === 'function'
    ? new PreviewGamepads(message => vscode.postMessage(message), () => navigator.getGamepads(),
        callback => window.requestAnimationFrame(callback), frame => window.cancelAnimationFrame(frame))
    : undefined;
if (gamepads) {
    const syncFocus = () => gamepads.setFocused(document.hasFocus() && !document.hidden);
    window.addEventListener('focus', syncFocus);
    window.addEventListener('blur', () => gamepads.setFocused(false));
    window.addEventListener('pagehide', () => gamepads.setFocused(false));
    document.addEventListener('visibilitychange', syncFocus);
    syncFocus();
}
const select = document.getElementById('component');
const windowPicker = document.getElementById('window-picker');
const windowSelect = document.getElementById('window');
const status = document.getElementById('status');
const gameFileControls = document.getElementById('game-file-controls');
const openReplay = document.getElementById('open-replay');
const saveReplay = document.getElementById('save-replay');
const openGameSave = document.getElementById('open-game-save');
const writeGameSave = document.getElementById('write-game-save');
const keepGame = document.getElementById('keep-game');
keepGame.onclick = () => {
    if (inputView !== undefined) vscode.postMessage({
        type: 'keep_game', enabled: keepGame.getAttribute('aria-pressed') !== 'true', inputView,
    });
};
const openStage = document.getElementById('open-stage');
const saveStage = document.getElementById('save-stage');
const gameFileButtons = [openReplay, saveReplay, openGameSave, writeGameSave, keepGame, openStage, saveStage];
openReplay.addEventListener('click', () => vscode.postMessage({ type: 'open_replay_file' }));
saveReplay.addEventListener('click', () => vscode.postMessage({ type: 'save_replay_file' }));
openGameSave.addEventListener('click', () => vscode.postMessage({ type: 'open_game_save_file' }));
writeGameSave.addEventListener('click', () => vscode.postMessage({ type: 'write_game_save_file' }));
openStage.addEventListener('click', () => vscode.postMessage({ type: 'open_stage_file' }));
saveStage.addEventListener('click', () => vscode.postMessage({ type: 'save_stage_file' }));
const simulation = createSimulationControls(document, message => vscode.postMessage(message), () => inputView);
const inspect = document.getElementById('inspect');
const viewportStatsToggle = document.getElementById('viewport-stats-toggle');
const viewportStats = document.getElementById('viewport-stats');
const viewportStatsData = document.getElementById('viewport-stats-data');
const sceneTree = document.getElementById('scene-tree');
const sceneElements = document.getElementById('scene-elements');
const sceneProperties = document.getElementById('scene-properties');
const inspectHighlight = document.getElementById('inspect-highlight');
const sceneEditToggle = document.getElementById('scene-edit-toggle');
const sceneEdit = document.getElementById('scene-edit');
const sceneEditStatus = document.getElementById('scene-edit-status');
const frameSceneSelection = document.getElementById('frame-scene-selection');
const useSceneCamera = document.getElementById('use-scene-camera');
const navigateSceneCamera = document.getElementById('navigate-scene-camera');
const resetSceneCamera = document.getElementById('reset-scene-camera');
const sceneBrowser = document.getElementById('scene-browser-views');
const sceneBrowserNote = document.getElementById('scene-browser-note');
const sceneNodeProperties = document.getElementById('scene-node-properties');
const sceneInstanceForm = document.getElementById('scene-instance');
const sceneInstanceCount = document.getElementById('scene-instance-count');
const sceneInstanceMesh = document.getElementById('scene-instance-mesh');
const sceneInstanceIndex = document.getElementById('scene-instance-index');
const sceneAsset = document.getElementById('scene-asset');
const sceneAssetPath = document.getElementById('scene-asset-path');
const sceneAssetReveal = document.getElementById('scene-asset-reveal');
const sceneAssetReplace = document.getElementById('scene-asset-replace');
const transformForm = document.getElementById('scene-transform');
const transformFields = document.getElementById('scene-transform-fields');
const sceneApply = document.getElementById('scene-apply');
const sceneSource = document.getElementById('scene-source');
const sceneOutline = document.getElementById('scene-outline');
const measureToggle = document.getElementById('scene-measure-toggle');
const measureFollow = document.getElementById('scene-measure-follow');
const measureUndo = document.getElementById('scene-measure-undo');
const measureClear = document.getElementById('scene-measure-clear');
const measureStatus = document.getElementById('scene-measure-status');
const measureOverlay = document.getElementById('scene-measure-overlay');
const measureMask = document.getElementById('scene-measure-mask');
const measureLines = document.getElementById('scene-measure-lines');
const measureAngle = document.getElementById('scene-measure-angle');
const measureMarkers = document.getElementById('scene-measure-markers');
const sceneOutlinePolygon = sceneOutline.querySelector('polygon');
const scenePickPoint = document.getElementById('scene-pick-point');
const sceneTranslation = document.getElementById('scene-translation');
const sceneMode = document.getElementById('scene-transform-mode');
const sceneModeLabel = document.getElementById('scene-mode-label');
const sceneAxisFields = {
    move: ['x', 'y', 'z'], rotate: ['pitch', 'yaw', 'roll'],
    scale: ['scale-x', 'scale-y', 'scale-z'],
};
sceneMode.onchange = () => showSceneObject(sceneSelection, sceneEditStatus.textContent);
let editingScene = false;
let sceneSelection;
let cameraNavigation;
let measuringScene = false;
let measurePress;
let sceneMeasurement;
let navigatingCamera = false;
let cameraDrag;
let finishCameraWheel;
let translationDrag;
const translationHandles = [];
const handleLength = 54;
const ringCanvasSize = 164;
const ringColors = ['#df596c', '#36b17b', '#5e9cf2'];
let rotationCanvas;
const closedSceneBranches = new Set();
let sceneBrowserFrame;
let sceneButtons = new Map();
const sceneNodeKey = (path, id, row) => JSON.stringify([path, id, row ?? null]);
function requestSceneBrowser() {
    if (!editingScene || frame === undefined || image.hidden || sceneBrowserFrame === frame) return;
    sceneBrowserFrame = frame;
    vscode.postMessage({ type: 'scene_tree', frame });
}
function markSceneNode(selection) {
    for (const [key, { button, expand }] of sceneButtons) {
        const selected = selection?.treeKey === key;
        button.setAttribute('aria-pressed', String(selected));
        if (selected) expand();
    }
}
function showSceneBrowser(tree, treeFrame) {
    sceneButtons = new Map();
    const viewports = tree.viewports.map(view => {
        const root = document.createElement('details');
        const viewportKey = JSON.stringify(view.path);
        root.open = !closedSceneBranches.has(viewportKey);
        root.ontoggle = () => {
            if (root.open) closedSceneBranches.delete(viewportKey);
            else closedSceneBranches.add(viewportKey);
        };
        const title = document.createElement('summary');
        title.textContent = view.id || 'SceneView3D';
        root.append(title);
        const children = new Map();
        for (const [index, node] of view.nodes.entries()) {
            const parent = node.parent != null && view.nodes[node.parent] ? node.parent : null;
            if (!children.has(parent)) children.set(parent, []);
            children.get(parent).push(index);
        }
        function render(index, expandParents) {
            const node = view.nodes[index];
            const key = sceneNodeKey(view.path, node.id, node.row);
            const branch = document.createElement('div');
            const line = document.createElement('div');
            line.className = 'spatial-tree-line';
            const button = document.createElement('button');
            button.type = 'button';
            button.className = 'spatial-tree-node';
            button.title = node.id;
            button.classList.toggle('inactive', !node.visible);
            const label = document.createElement('span');
            label.textContent = node.id.split('/').at(-1);
            const kind = document.createElement('span');
            kind.className = 'spatial-tree-kind';
            kind.textContent = node.kind;
            button.append(label, kind);
            button.onclick = () => vscode.postMessage({
                type: 'select_scene_node', frame: treeFrame,
                viewport_path: view.path, row: node.row, id: node.id,
            });
            sceneButtons.set(key, { button, expand: expandParents });
            const descendants = children.get(index) ?? [];
            const toggle = document.createElement('button');
            toggle.type = 'button';
            toggle.className = 'spatial-tree-disclosure';
            line.append(toggle, button);
            branch.append(line);
            if (descendants.length) {
                const body = document.createElement('div');
                body.className = 'spatial-tree-children';
                const setOpen = open => {
                    body.hidden = !open;
                    toggle.textContent = open ? '▾' : '▸';
                    toggle.setAttribute('aria-expanded', String(open));
                    toggle.setAttribute('aria-label', (open ? 'Collapse ' : 'Expand ') + node.id);
                    if (open) closedSceneBranches.delete(key);
                    else closedSceneBranches.add(key);
                };
                setOpen(!closedSceneBranches.has(key));
                toggle.onclick = () => setOpen(body.hidden);
                const expand = () => { expandParents(); setOpen(true); };
                body.append(...descendants.map(child => render(child, expand)));
                branch.append(body);
            } else {
                toggle.classList.add('empty');
                toggle.disabled = true;
            }
            return branch;
        }
        root.append(...(children.get(null) ?? []).map(index => render(index, () => { root.open = true; })));
        return root;
    });
    sceneBrowser.replaceChildren(...viewports);
    sceneBrowserNote.textContent = tree.truncated ? 'Showing part of this scene.'
        : viewports.length ? '' : 'No visible 3D viewports.';
    sceneBrowserNote.hidden = !sceneBrowserNote.textContent;
    markSceneNode(sceneSelection);
}
function showSceneObject(selection, message) {
    translationDrag = undefined;
    sceneSelection = selection;
    sceneEditStatus.textContent = message ?? 'Select a node in the tree or preview.';
    markSceneNode(selection);
    showViewportStatistics(lastViewportStatistics);
    const instances = selection?.instances;
    sceneInstanceForm.hidden = !instances;
    if (instances) {
        sceneInstanceCount.textContent = instances.count + ' drawable ' + (instances.count === 1 ? 'instance' : 'instances');
        sceneInstanceMesh.value = String(instances.mesh_node);
        sceneInstanceIndex.value = String(instances.index);
    }
    sceneNodeProperties.replaceChildren();
    for (const [name, value] of selection?.properties ?? []) {
        const label = document.createElement('dt');
        const text = document.createElement('dd');
        label.textContent = name;
        text.textContent = value;
        sceneNodeProperties.append(label, text);
    }
    sceneNodeProperties.hidden = !sceneNodeProperties.childElementCount;
    sceneAsset.hidden = !selection?.asset;
    sceneAssetPath.textContent = selection?.asset?.path || 'Mesh';
    sceneAssetPath.title = sceneAssetPath.textContent;
    sceneAssetReveal.hidden = !selection?.asset?.fromFile;
    transformFields.replaceChildren();
    sceneSource.hidden = !selection?.source;
    sceneApply.hidden = !selection?.fields?.length;
    for (const {name, value} of selection?.fields ?? []) {
        const label = document.createElement('label');
        label.textContent = name;
        const field = document.createElement('input');
        field.type = 'number';
        field.name = name;
        field.value = String(value);
        field.step = 'any';
        field.required = true;
        label.append(field);
        transformFields.append(label);
    }
    sceneTranslation.replaceChildren();
    translationHandles.length = 0;
    const section = selection?.section;
    const availableModes = Object.entries(sceneAxisFields).filter(([, fields]) =>
        selection?.fields?.some(entry => fields.includes(entry.name)));
    sceneModeLabel.hidden = Boolean(section) || !selection?.translation || !availableModes.length;
    for (const option of sceneMode.options) {
        option.disabled = !availableModes.some(([mode]) => mode === option.value);
    }
    if (sceneMode.selectedOptions[0]?.disabled && availableModes.length) {
        sceneMode.value = availableModes[0][0];
    }
    const mode = section ? 'move' : sceneMode.value;
    sceneTranslation.dataset.mode = mode;
    const transform = selection?.translation;
    const transforms = globalThis.sceneTransforms;
    rotationCanvas = undefined;
    if (mode === 'rotate' && transform) {
        rotationCanvas = document.createElement('canvas');
        rotationCanvas.className = 'scene-rotation-rings';
        sceneTranslation.append(rotationCanvas);
    }
    const basis = mode === 'scale' ? transform?.scale_axes : transform?.axes;
    const fieldValue = name => selection.fields?.find(entry => entry.name === name)?.value;
    for (const [index, axis] of (basis ?? []).entries()) {
        const name = section ? 'offset' : sceneAxisFields[mode][index];
        const axisName = section ? 'z' : ['x', 'y', 'z'][index];
        const field = transformFields.querySelector('input[name="' + name + '"]');
        const initial = fieldValue(name);
        if (!field || !Number.isFinite(initial)) continue;
        const length = Math.hypot(...axis.screen_delta);
        const plane = mode === 'rotate'
            ? transforms.rotationPlane(transform, index, fieldValue('yaw'), fieldValue('roll'))
            : undefined;
        if (mode === 'rotate' ? !plane : !(length > 1e-5)) continue;
        const stem = mode === 'rotate' ? undefined : document.createElement('span');
        if (stem) {
            stem.className = 'scene-axis-stem scene-axis-' + axisName;
            sceneTranslation.append(stem);
        }
        const handle = document.createElement('button');
        handle.type = 'button';
        handle.className = 'scene-axis scene-axis-' + axisName;
        handle.textContent = section ? 'N'
            : (mode === 'rotate' ? '↻' : mode === 'scale' ? '◇' : '') + axisName.toUpperCase();
        handle.title = section ? 'Drag section plane along its normal'
            : mode === 'rotate' ? 'Rotate ' + name
            : mode === 'scale' ? 'Scale local ' + axisName.toUpperCase()
            : 'Drag along local ' + axisName.toUpperCase();
        handle.setAttribute('aria-label', handle.title);
        const control = {
            name, field, stem, handle, plane, index,
            direction: stem ? axis.screen_delta.map(value => value / length) : undefined,
            preferredAngle: [0.6, 2.1, -0.7][index],
        };
        translationHandles.push(control);
        sceneTranslation.append(handle);
        handle.addEventListener('pointerdown', event => {
            if (event.button !== 0 || translationDrag || sceneSelection !== selection
                || selection.point?.frame !== frame) return;
            const origin = sceneTranslation.getBoundingClientRect();
            const ring = mode === 'rotate' ? control.ring : undefined;
            const angle = ring?.angle([(event.clientX - origin.left) / zoom, (event.clientY - origin.top) / zoom]);
            if (mode === 'rotate' && angle === undefined) return;
            if (mode === 'scale' && (!(control.length > 0) || !transform.scale_limits)) return;
            event.preventDefault();
            event.stopPropagation();
            handle.setPointerCapture(event.pointerId);
            translationDrag = {
                control, axis, initial, previous: field.value,
                pointer: [event.clientX, event.clientY], id: event.pointerId, scale: zoom,
                selection, value: undefined, displacement: [0, 0],
                rotation: ring && { ring, angle, total: 0, origin: [origin.left, origin.top] },
            };
        });
        handle.addEventListener('pointermove', event => {
            const drag = translationDrag;
            if (drag?.id !== event.pointerId || drag.control !== control) return;
            const dx = event.clientX - drag.pointer[0];
            const dy = event.clientY - drag.pointer[1];
            if (drag.value === undefined && Math.hypot(dx, dy) < 2) return;
            const displacement = [dx / drag.scale, dy / drag.scale];
            if (drag.rotation) {
                const rotation = drag.rotation;
                const angle = rotation.ring.angle([
                    (event.clientX - rotation.origin[0]) / drag.scale,
                    (event.clientY - rotation.origin[1]) / drag.scale,
                ]);
                if (angle === undefined) return;
                rotation.total = transforms.dragRotation(rotation.angle, angle, rotation.total);
                rotation.angle = angle;
                drag.value = transforms.rotationValue(drag.initial, rotation.total);
            } else if (mode === 'scale') {
                const moved = transforms.scaleAxis(
                    drag.axis, displacement, drag.initial, control.length, transform.scale_limits,
                );
                if (!moved) return;
                drag.value = moved.value;
                drag.handleLength = moved.handleLength;
            } else {
                const moved = transforms.translateAxis(
                    drag.axis, displacement, drag.initial, transform.local_limit,
                );
                if (!moved) return;
                drag.value = moved.value;
                drag.displacement = moved.displacement;
            }
            field.value = String(drag.value);
            positionScenePick();
        });
        handle.addEventListener('pointerup', event => finishSceneTranslation(event, true));
        handle.addEventListener('pointercancel', event => finishSceneTranslation(event, false));
        handle.addEventListener('lostpointercapture', event => finishSceneTranslation(event, false));
    }
    positionScenePick();
}
function finishSceneTranslation(event, commit) {
    const drag = translationDrag;
    if (drag?.id !== event.pointerId) return;
    translationDrag = undefined;
    drag.control.field.value = drag.previous;
    if (commit && drag.value !== undefined && drag.value !== drag.initial
        && sceneSelection === drag.selection && frame === drag.selection.point.frame) {
        vscode.postMessage({
            type: 'apply_scene_transform', selection: sceneSelection.token, frame,
            values: { [drag.control.name]: drag.value },
        });
    }
    positionScenePick();
}
function positionScenePick() {
    positionSceneOutline();
    positionSceneMeasurement();
    const point = sceneSelection?.point;
    const unavailable = !editingScene || measuringScene || !point || point.frame !== frame || image.hidden;
    if (translationDrag && (unavailable || translationDrag.scale !== zoom)) {
        translationDrag.control.field.value = translationDrag.previous;
        translationDrag = undefined;
    }
    sceneTranslation.hidden = unavailable || !translationHandles.length;
    scenePickPoint.hidden = unavailable;
    if (scenePickPoint.hidden) return;
    const shown = image.getBoundingClientRect();
    const viewport = canvas.getBoundingClientRect();
    const [px, py] = sceneTranslation.hidden ? [point.x, point.y] : sceneSelection.translation.origin;
    const [dx, dy] = translationDrag?.displacement ?? [0, 0];
    const x = shown.left - viewport.left + (px + dx) * zoom;
    const y = shown.top - viewport.top + (py + dy) * zoom;
    scenePickPoint.style.left = x + 'px';
    scenePickPoint.style.top = y + 'px';
    sceneTranslation.style.left = x + 'px';
    sceneTranslation.style.top = y + 'px';
    if (rotationCanvas) {
        paintRotationRings();
        return;
    }
    const scaling = sceneTranslation.dataset.mode === 'scale';
    for (const control of translationHandles) {
        const { direction: [u, v], stem, handle, index } = control;
        const axis = sceneSelection.translation.scale_axes?.[index];
        control.length = scaling && axis
            ? globalThis.sceneTransforms.scaleHandleLength(axis, handleLength / zoom)
            : handleLength / zoom;
        const drag = translationDrag?.control === control ? translationDrag : undefined;
        const length = (drag?.handleLength ?? control.length) * zoom;
        handle.hidden = stem.hidden = control.length * zoom < 12;
        stem.style.transform = 'rotate(' + Math.atan2(v, u) + 'rad)';
        stem.style.width = length + 'px';
        handle.style.left = u * length + 'px';
        handle.style.top = v * length + 'px';
    }
}

function positionSceneOutline() {
    frameSceneSelection.disabled = !editingScene || !sceneSelection?.frameable || sceneSelection.frame !== frame;
    useSceneCamera.disabled = !editingScene || !sceneSelection?.cameraAvailable || sceneSelection.frame !== frame;
    const outline = sceneSelection?.outline;
    const corners = outline?.corners;
    const available = editingScene && !measuringScene && !image.hidden && outline?.frame === frame
        && Number.isFinite(logicalWidth) && logicalWidth > 0
        && Number.isFinite(logicalHeight) && logicalHeight > 0
        && Array.isArray(corners) && corners.length === 4
        && corners.every(point => Array.isArray(point) && point.length === 2
            && point.every(Number.isFinite));
    sceneOutline.toggleAttribute('hidden', !available);
    if (!available) return;
    placeSceneSvg(sceneOutline);
    sceneOutlinePolygon.setAttribute('points', corners.map(point => point.join(',')).join(' '));
}

function placeSceneSvg(svg) {
    const shown = image.getBoundingClientRect();
    const viewport = canvas.getBoundingClientRect();
    svg.style.left = (shown.left - viewport.left) + 'px';
    svg.style.top = (shown.top - viewport.top) + 'px';
    svg.style.width = shown.width + 'px';
    svg.style.height = shown.height + 'px';
    svg.setAttribute('viewBox', '0 0 ' + logicalWidth + ' ' + logicalHeight);
}

function positionSceneMeasurement() {
    const hasFrame = frame !== undefined && !image.hidden;
    const active = editingScene && hasFrame;
    const count = sceneMeasurement?.point_count ?? 0;
    measureFollow.disabled = !active || !measuringScene;
    measureUndo.disabled = measureClear.disabled = !active || !count;
    measureStatus.hidden = !active || (!measuringScene && !count);
    if (!measureStatus.hidden) {
        let detail = count === 1 ? '1 point' : count + ' points';
        if (count > 1) {
            if (Number.isFinite(sceneMeasurement.segment_length)) {
                detail += ' · Last ' + sceneMeasurement.segment_length.toFixed(3);
            }
            if (Number.isFinite(sceneMeasurement.total_distance)) {
                detail += ' · Total ' + sceneMeasurement.total_distance.toFixed(3) + ' world units';
            }
        }
        if (sceneMeasurement?.tracked_count) detail += ' · ' + sceneMeasurement.tracked_count + ' attached';
        if (sceneMeasurement?.unavailable_count) detail += ' · ' + sceneMeasurement.unavailable_count + ' unavailable';
        if (Number.isFinite(sceneMeasurement?.angle_degrees)) {
            detail += ' · Angle ' + sceneMeasurement.angle_degrees.toFixed(1) + '°';
        }
        const message = sceneMeasurement?.message;
        measureStatus.textContent = count ? (message ? detail + ' · ' + message : detail)
            : (message ?? 'Click a surface to start measuring.');
    }
    const overlay = sceneMeasurement?.overlay;
    const visible = hasFrame && overlay && (overlay.markers.length || overlay.segments.length || overlay.angle_arc?.length);
    measureOverlay.toggleAttribute('hidden', !visible);
    if (!visible) return;
    placeSceneSvg(measureOverlay);
    measureMask.setAttribute('points', overlay.clip.map(point => point.join(',')).join(' '));
    const segments = pairs => pairs.map(([a, b]) => 'M' + a.join(',') + 'L' + b.join(',')).join(' ');
    measureLines.setAttribute('d', segments(overlay.segments));
    measureAngle.setAttribute('d', segments(overlay.angle_arc ?? []));
    measureMarkers.setAttribute('d', overlay.markers.map(([x, y]) =>
        'M' + (x - 3) + ',' + y + 'a3,3 0 1,0 6,0 a3,3 0 1,0 -6,0').join(' '));
}

function updateCameraNavigation(token) {
    if (token !== cameraNavigation) {
        cameraDrag = undefined;
        clearTimeout(finishCameraWheel);
    }
    cameraNavigation = token;
    navigateSceneCamera.disabled = !editingScene || token === undefined;
    if (navigateSceneCamera.disabled) navigatingCamera = false;
    navigateSceneCamera.setAttribute('aria-pressed', String(navigatingCamera));
    image.classList.toggle('camera-navigating', navigatingCamera);
}

function sendCameraMotion(orbit, pan, zoomDelta) {
    if (!editingScene || cameraNavigation === undefined) return;
    vscode.postMessage({
        type: 'navigate_scene_camera', navigation: cameraNavigation, orbit, pan, zoom: zoomDelta,
    });
}

function finishCameraMotion() {
    if (editingScene && cameraNavigation !== undefined) {
        vscode.postMessage({ type: 'finish_scene_camera', navigation: cameraNavigation });
    }
}

function moveCameraDrag(event) {
    if (cameraDrag?.id !== event.pointerId) return;
    const position = [event.clientX, event.clientY];
    const delta = position.map((value, axis) => (value - cameraDrag.position[axis]) / zoom);
    cameraDrag.position = position;
    if (delta[0] || delta[1]) {
        sendCameraMotion(cameraDrag.pan ? [0, 0] : delta, cameraDrag.pan ? delta : [0, 0], 0);
    }
}
function paintRotationRings() {
    const dpr = window.devicePixelRatio || 1;
    const pixels = Math.round(ringCanvasSize * dpr);
    if (rotationCanvas.width !== pixels || rotationCanvas.height !== pixels) {
        rotationCanvas.width = rotationCanvas.height = pixels;
    }
    const context = rotationCanvas.getContext('2d');
    if (!context) return;
    context.setTransform(dpr, 0, 0, dpr, pixels / 2, pixels / 2);
    context.clearRect(-ringCanvasSize / 2, -ringCanvasSize / 2, ringCanvasSize, ringCanvasSize);
    context.lineWidth = 1.8;
    const transforms = globalThis.sceneTransforms;
    const occupied = [];
    for (const control of translationHandles) {
        const { plane, handle, index } = control;
        const ring = transforms.rotationRing(plane, 47 / zoom);
        control.ring = ring;
        handle.hidden = !ring;
        if (!ring) continue;
        const total = translationDrag?.control === control ? translationDrag.rotation?.total ?? 0 : 0;
        context.strokeStyle = ringColors[index];
        context.beginPath();
        for (let step = 0; step <= 48; step++) {
            const [x, y] = ring.project(2 * Math.PI * step / 48);
            if (step === 0) context.moveTo(x * zoom, y * zoom);
            else context.lineTo(x * zoom, y * zoom);
        }
        context.stroke();
        if (!translationDrag) {
            control.angle = transforms.rotationHandleAngle(ring, control.preferredAngle, occupied);
        }
        const [x, y] = ring.project(control.angle + total);
        occupied.push([x, y]);
        handle.style.left = x * zoom + 'px';
        handle.style.top = y * zoom + 'px';
    }
}

function setSceneEditing(enabled) {
    editingScene = enabled;
    if (!editingScene) {
        updateCameraNavigation(undefined);
        setMeasurementMode(false);
    }
    sceneEdit.hidden = !enabled;
    sceneEditToggle.setAttribute('aria-pressed', String(enabled));
    image.classList.toggle('scene-picking', enabled);
    showSceneObject();
    vscode.postMessage({ type: 'scene_edit_mode', enabled });
    if (enabled) requestSceneBrowser();
    else {
        sceneBrowserFrame = undefined;
        sceneButtons.clear();
        sceneBrowser.replaceChildren();
        sceneBrowserNote.hidden = true;
    }
}
sceneEditToggle.onclick = () => setSceneEditing(!editingScene);
frameSceneSelection.onclick = () => {
    if (!frameSceneSelection.disabled) vscode.postMessage({
        type: 'frame_scene_selection', selection: sceneSelection.token, frame,
    });
};
useSceneCamera.onclick = () => {
    if (!useSceneCamera.disabled) vscode.postMessage({
        type: 'use_scene_camera', selection: sceneSelection.token, frame,
    });
};
function setMeasurementMode(enabled) {
    measuringScene = enabled;
    measurePress = undefined;
    if (enabled && navigatingCamera) {
        if (cameraDrag) finishCameraMotion();
        cameraDrag = undefined;
        navigatingCamera = false;
        updateCameraNavigation(cameraNavigation);
    }
    measureToggle.setAttribute('aria-pressed', String(enabled));
    positionScenePick();
}
measureToggle.onclick = () => setMeasurementMode(!measuringScene);
measureUndo.onclick = () => {
    if (!measureUndo.disabled) vscode.postMessage({ type: 'undo_scene_measurement', frame });
};
measureClear.onclick = () => {
    if (!measureClear.disabled) vscode.postMessage({ type: 'clear_scene_measurement', frame });
};
navigateSceneCamera.onclick = () => {
    if (navigateSceneCamera.disabled) return;
    if (navigatingCamera && cameraDrag) {
        cameraDrag = undefined;
        finishCameraMotion();
    }
    navigatingCamera = !navigatingCamera;
    if (navigatingCamera) {
        setMeasurementMode(false);
        canvas.classList.remove('pan-mode');
        panMode.setAttribute('aria-pressed', 'false');
    }
    updateCameraNavigation(cameraNavigation);
};
resetSceneCamera.onclick = () => {
    if (editingScene && !resetSceneCamera.disabled) vscode.postMessage({ type: 'reset_scene_camera', frame });
};
sceneInstanceForm.onsubmit = event => {
    event.preventDefault();
    if (!editingScene || !sceneSelection?.instances || !Number.isSafeInteger(sceneSelection.row)) return;
    const meshNode = sceneInstanceMesh.valueAsNumber;
    const index = sceneInstanceIndex.valueAsNumber;
    if (!Number.isSafeInteger(meshNode) || meshNode < -1 || !Number.isSafeInteger(index) || index < 0) return;
    vscode.postMessage({
        type: 'select_scene_instance', frame,
        viewport_path: sceneSelection.viewportPath, row: sceneSelection.row,
        node_reference: sceneSelection.nodeReference, mesh_node: meshNode, index,
    });
};
transformForm.onsubmit = event => {
    event.preventDefault();
    if (!editingScene || !sceneSelection) return;
    const fields = [...transformFields.querySelectorAll('input')];
    vscode.postMessage({
        type: 'apply_scene_transform',
        selection: sceneSelection.token,
        values: Object.fromEntries(fields.map(input => [input.name, input.valueAsNumber])),
    });
};
sceneSource.onclick = () => {
    if (editingScene && sceneSelection) vscode.postMessage({
        type: 'reveal_scene_source', selection: sceneSelection.token,
    });
};
sceneAssetReveal.onclick = () => {
    if (editingScene && sceneSelection?.asset?.fromFile) vscode.postMessage({
        type: 'reveal_scene_asset', selection: sceneSelection.token,
    });
};
sceneAssetReplace.onclick = () => {
    if (editingScene && sceneSelection?.asset) vscode.postMessage({
        type: 'replace_scene_mesh', selection: sceneSelection.token,
    });
};
let inspectedBounds;
let inspectedFrame;
function clearInspection() {
    sceneTree.hidden = true;
    inspectedBounds = undefined;
    inspectedFrame = undefined;
    positionInspection();
}
function positionInspection() {
    if (!inspectedBounds || image.hidden || inspectedFrame !== frame) {
        inspectHighlight.hidden = true;
        return;
    }
    const [x, y, w, h] = inspectedBounds;
    const shown = image.getBoundingClientRect();
    const viewport = canvas.getBoundingClientRect();
    inspectHighlight.style.left = (shown.left - viewport.left + x * zoom) + 'px';
    inspectHighlight.style.top = (shown.top - viewport.top + y * zoom) + 'px';
    inspectHighlight.style.width = (w * zoom) + 'px';
    inspectHighlight.style.height = (h * zoom) + 'px';
    inspectHighlight.hidden = w <= 0 || h <= 0 || !sceneTree.open;
}
sceneTree.addEventListener('toggle', positionInspection);
inspect.onclick = () => {
    if (frame !== undefined) vscode.postMessage({ type: 'inspect', frame });
};
viewportStatsToggle.onclick = () => {
    if (frame !== undefined) vscode.postMessage({
        type: 'viewport_statistics',
        enabled: viewportStatsToggle.getAttribute('aria-pressed') !== 'true',
    });
};
let lastViewportStatistics;
function showViewportStatistics(report) {
    lastViewportStatistics = report;
    viewportStatsToggle.setAttribute('aria-pressed', String(Boolean(report)));
    viewportStats.hidden = !report;
    viewportStatsData.textContent = report
        ? globalThis.formatViewportStatistics(report, sceneSelection?.viewportPath) : '';
}
const diagnostics = document.getElementById('diagnostics');
const error = document.getElementById('error');
const waiting = document.getElementById('waiting');
const dimensions = document.getElementById('dimensions');
const image = document.getElementById('snapshot');
const editor = document.getElementById('editor');
const canvas = document.getElementById('canvas');
const viewControls = document.getElementById('view-controls');
const panMode = document.getElementById('pan-mode');
const zoomActual = document.getElementById('zoom-actual');
const restoreWindow = document.getElementById('restore-window');
restoreWindow.addEventListener('click', () => vscode.postMessage({ type: 'restore_window' }));
const edit = (action, text, select) => vscode.postMessage({ type: 'edit', action, text, select });
let nextComposition = 0;
let composition;
let compositionCommit;
const compose = (phase, id, text) => vscode.postMessage({ type: 'composition', phase, id, text });
function cancelComposition() {
    if (composition !== undefined) {
        compose('cancel', composition);
        composition = undefined;
    }
}
const isMac = navigator.platform.startsWith('Mac');
const forwardedKeys = new Map();
const keyIdentity = event => event.code || event.key;
const sendKey = (event, pressed, text = '') => vscode.postMessage({
    type: 'key', key: event.key, pressed, text, repeat: pressed && event.repeat,
    control: event.ctrlKey, shift: event.shiftKey, alt: event.altKey, meta: event.metaKey,
    primary: isMac ? event.metaKey : event.ctrlKey, macos: isMac,
});
editor.addEventListener('keydown', event => {
    // The key that starts an IME can precede compositionstart, and its
    // keyup can follow compositionend. Do not dispatch half of that pair.
    if (!dynamic || event.isComposing || event.keyCode === 229 || event.key === 'Process'
        || composition !== undefined) return;
    compositionCommit = undefined;
    const modified = event.ctrlKey || event.metaKey || event.altKey;
    const text = Array.from(event.key).length === 1
        && (!modified || event.getModifierState('AltGraph')) ? event.key : '';
    const command = !event.altKey && (event.ctrlKey || event.metaKey)
        && (['a', 'c', 'v', 'x', 'y', 'z'].includes(event.key.toLowerCase())
            || controlNavigationEnabled && !event.shiftKey && ['d', 'r'].includes(event.key.toLowerCase()));
    if (text || command || ['Enter', 'Escape', 'Backspace', 'Delete', 'ArrowLeft',
        'ArrowRight', 'Home', 'End', 'BrowserBack'].includes(event.key)
        || event.key === 'ContextMenu' || event.key === 'F10' && event.shiftKey
        || event.key === 'Tab' && !modified
        || (controlNavigationEnabled || menuOpen)
            && ['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown'].includes(event.key)) {
        event.preventDefault();
    }
    if (event.key !== 'Tab' || !modified) {
        forwardedKeys.set(keyIdentity(event), event);
        sendKey(event, true, text);
    }
});
editor.addEventListener('keyup', event => {
    const forwarded = forwardedKeys.delete(keyIdentity(event));
    if (dynamic && forwarded) sendKey(event, false);
});
function releasePreviewKeys() {
    cancelComposition();
    if (dynamic) {
        for (const event of forwardedKeys.values()) sendKey(event, false);
        vscode.postMessage({ type: 'delay_key', key: null, pressed: false });
    }
    forwardedKeys.clear();
}
editor.addEventListener('blur', releasePreviewKeys);
window.addEventListener('blur', releasePreviewKeys);
document.addEventListener('visibilitychange', () => {
    if (document.hidden) releasePreviewKeys();
});
editor.addEventListener('beforeinput', event => {
    if (event.isComposing) return;
    event.preventDefault();
    const duplicate = compositionCommit?.text === event.data;
    compositionCommit = undefined;
    if (composition !== undefined) return;
    if (event.inputType === 'insertText' && event.data && !duplicate) edit('insert', event.data);
    if (event.inputType === 'insertLineBreak') edit('insert', '\n');
});
editor.addEventListener('compositionstart', () => {
    if (!dynamic) return;
    cancelComposition();
    compositionCommit = undefined;
    composition = ++nextComposition;
    compose('start', composition);
});
editor.addEventListener('compositionupdate', event => {
    if (composition !== undefined) compose('update', composition, event.data);
});
editor.addEventListener('compositionend', event => {
    if (composition !== undefined) {
        compose(event.data ? 'commit' : 'cancel', composition, event.data);
        composition = undefined;
    }
    if (event.data) {
        const commit = compositionCommit = { text: event.data };
        setTimeout(() => {
            if (compositionCommit === commit) compositionCommit = undefined;
        }, 0);
    }
    editor.value = '';
});
editor.addEventListener('paste', event => {
    event.preventDefault();
    const text = event.clipboardData?.getData('text/plain');
    if (text) edit('paste', text);
});
let frame;
let inputView;
let dynamic = false;
let controlNavigationEnabled = false;
let menuOpen = false;
let imeArea;
let logicalWidth;
let logicalHeight;
const drags = new Map();
let skipClick = false;
let zoom = 1;
let offsetX = 0;
let offsetY = 0;
let fit = true;
let pan;
let densityTimer;
let reportedDensity;

function reportDensity(type) {
    const density = Math.min(4, Math.max(1, (window.devicePixelRatio || 1) * zoom));
    if (density === reportedDensity && type !== 'ready') return;
    reportedDensity = density;
    vscode.postMessage({ type, scale: density });
}

function layoutPreview() {
    if (!logicalWidth || !logicalHeight) return;
    if (fit) {
        const style = getComputedStyle(canvas);
        const paddingX = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
        const paddingY = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
        zoom = Math.max(0.05, Math.min(1,
            (canvas.clientWidth - paddingX) / logicalWidth,
            (canvas.clientHeight - paddingY) / logicalHeight,
        ));
    }
    image.style.width = (logicalWidth * zoom) + 'px';
    image.style.height = (logicalHeight * zoom) + 'px';
    image.style.transform = 'translate(calc(-50% + ' + offsetX + 'px), calc(-50% + ' + offsetY + 'px))';
    zoomActual.textContent = Math.round(zoom * 100) + '%';
    positionEditor();
    positionInspection();
    positionScenePick();
}

function updateZoom(value, anchor) {
    const next = Math.max(0.05, Math.min(4, value));
    if (anchor) {
        const bounds = canvas.getBoundingClientRect();
        const x = anchor.clientX - bounds.left - bounds.width / 2;
        const y = anchor.clientY - bounds.top - bounds.height / 2;
        offsetX = x + (offsetX - x) * next / zoom;
        offsetY = y + (offsetY - y) * next / zoom;
    } else {
        offsetX = 0;
        offsetY = 0;
    }
    zoom = next;
    fit = false;
    layoutPreview();
    clearTimeout(densityTimer);
    densityTimer = setTimeout(() => {
        densityTimer = undefined;
        reportDensity('scale');
    }, 100);
}

panMode.addEventListener('click', () => {
    const enabled = canvas.classList.toggle('pan-mode');
    panMode.setAttribute('aria-pressed', String(enabled));
    if (enabled && navigatingCamera) {
        navigatingCamera = false;
        cameraDrag = undefined;
        clearTimeout(finishCameraWheel);
        finishCameraMotion();
        updateCameraNavigation(cameraNavigation);
    }
    if (enabled && dynamic && !drags.size) vscode.postMessage({ type: 'leave' });
});
document.getElementById('zoom-out').addEventListener('click', () => updateZoom(zoom / 1.25, canvasCenter()));
document.getElementById('zoom-in').addEventListener('click', () => updateZoom(zoom * 1.25, canvasCenter()));
zoomActual.addEventListener('click', () => updateZoom(1));
document.getElementById('zoom-fit').addEventListener('click', () => {
    fit = true;
    offsetX = 0;
    offsetY = 0;
    layoutPreview();
    reportDensity('scale');
});
function canvasCenter() {
    const bounds = canvas.getBoundingClientRect();
    return { clientX: bounds.left + bounds.width / 2, clientY: bounds.top + bounds.height / 2 };
}
new ResizeObserver(() => {
    layoutPreview();
    reportDensity('scale');
}).observe(canvas);

canvas.addEventListener('pointerdown', event => {
    if (event.button !== 0 || !event.isPrimary || pan || drags.size || image.hidden
        || event.target.closest?.('.scene-axis')
        || (!event.altKey && !canvas.classList.contains('pan-mode') && event.target === image)) return;
    event.preventDefault();
    event.stopPropagation();
    skipClick = true;
    fit = false;
    pan = { id: event.pointerId, x: event.clientX - offsetX, y: event.clientY - offsetY };
    canvas.setPointerCapture(event.pointerId);
    canvas.classList.add('panning');
    if (dynamic) vscode.postMessage({ type: 'leave' });
}, true);
canvas.addEventListener('pointermove', event => {
    if (pan?.id !== event.pointerId) return;
    offsetX = event.clientX - pan.x;
    offsetY = event.clientY - pan.y;
    layoutPreview();
});
function endPan(event) {
    if (pan?.id !== event.pointerId) return;
    pan = undefined;
    canvas.classList.remove('panning');
}
canvas.addEventListener('pointerup', endPan);
canvas.addEventListener('pointercancel', endPan);
canvas.addEventListener('lostpointercapture', endPan);
canvas.addEventListener('wheel', event => {
    if (image.hidden || pan || drags.size
        || !(event.altKey || (event.ctrlKey && canvas.classList.contains('pan-mode')))) return;
    event.preventDefault();
    event.stopPropagation();
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? canvas.clientHeight : 1;
    updateZoom(zoom * Math.exp(-event.deltaY * unit / 450), event);
}, { capture: true, passive: false });

function positionEditor() {
    const bounds = image.getBoundingClientRect();
    if (!imeArea || !logicalWidth || !logicalHeight) {
        editor.style.left = '';
        editor.style.top = '';
        editor.style.height = '';
        editor.style.lineHeight = '';
        return;
    }
    // The image already includes the preview zoom in CSS pixels. Applying
    // devicePixelRatio again would displace IME candidates on Retina screens.
    const [x, y, height] = imeArea;
    const area = canvas.getBoundingClientRect();
    const line = Math.max(1, Math.min(area.height, height * bounds.height / logicalHeight));
    const left = bounds.left + x * bounds.width / logicalWidth;
    const top = bounds.top + y * bounds.height / logicalHeight;
    editor.style.left = Math.max(area.left, Math.min(area.right - 1, left)) + 'px';
    editor.style.top = Math.max(area.top, Math.min(area.bottom - line, top)) + 'px';
    editor.style.height = editor.style.lineHeight = line + 'px';
}
window.addEventListener('resize', positionEditor);
window.addEventListener('scroll', positionEditor, true);

function imagePoint(event) {
    const bounds = image.getBoundingClientRect();
    if (!bounds.width || !bounds.height) return;
    return {
        x: (event.clientX - bounds.left) * logicalWidth / bounds.width,
        y: (event.clientY - bounds.top) * logicalHeight / bounds.height,
    };
}

function pointerMessage(drag, event, phase, extra = {}) {
    vscode.postMessage({
        type: 'pointer', phase, contact: event.pointerId, primary: drag.primary,
        inputView: drag.inputView,
        touch: drag.touch, button: drag.button, pan: drag.pan, ...drag.current,
        control: event.ctrlKey, shift: event.shiftKey, alt: event.altKey, meta: event.metaKey,
        ...extra,
    });
}

image.addEventListener('dragover', event => {
    if (dynamic && frame !== undefined && event.dataTransfer?.types.includes('text/uri-list')) {
        event.preventDefault();
        event.dataTransfer.dropEffect = 'copy';
    }
});
image.addEventListener('drop', event => {
    event.preventDefault();
    if (!dynamic || frame === undefined) return;
    const uris = event.dataTransfer?.getData('text/uri-list');
    const point = imagePoint(event);
    if (uris && point) vscode.postMessage({ type: 'file_drop', frame, ...point, uris });
});
image.addEventListener('pointerdown', event => {
    if (editingScene) {
        if (measuringScene && event.isPrimary && event.button === 0 && frame !== undefined) {
            measurePress = { id: event.pointerId, clientX: event.clientX, clientY: event.clientY, moved: false };
            skipClick = false;
            image.setPointerCapture(event.pointerId);
            return;
        }
        if (navigatingCamera && event.isPrimary && event.button === 0 && frame !== undefined) {
            clearTimeout(finishCameraWheel);
            skipClick = true;
            cameraDrag = { id: event.pointerId, position: [event.clientX, event.clientY], pan: event.shiftKey };
            image.setPointerCapture(event.pointerId);
            event.preventDefault();
            return;
        }
        if (event.isPrimary) skipClick = false;
        return;
    }
    if (event.button < 0 || event.button > 2 || !event.isPrimary && event.pointerType !== 'touch') return;
    if (event.isPrimary) skipClick = false;
    if (!dynamic || inputView === undefined) return;
    const point = imagePoint(event);
    if (!point) return;
    if (event.isPrimary) cancelComposition();
    const drag = {
        current: point, clientX: event.clientX, clientY: event.clientY, inputView,
        moved: false, pan: event.button === 1, primary: event.isPrimary,
        touch: event.pointerType === 'touch',
        button: ['primary', 'middle', 'secondary'][event.button],
    };
    drags.set(event.pointerId, drag);
    skipClick = true;
    // Suppress the compatibility mousedown. Its default action would blur
    // the keyboard target immediately after focus(), before the first key.
    event.preventDefault();
    image.setPointerCapture(event.pointerId);
    editor.focus({ preventScroll: true });
    pointerMessage(drag, event, 'press');
});
function trackPointer(drag, event) {
    drag.moved ||= Math.hypot(event.clientX - drag.clientX, event.clientY - drag.clientY) >= 4;
    drag.current = imagePoint(event) ?? drag.current;
}
image.addEventListener('pointermove', event => {
    if (editingScene) {
        if (measurePress?.id === event.pointerId) trackPointer(measurePress, event);
        moveCameraDrag(event);
        return;
    }
    const drag = drags.get(event.pointerId);
    if (!drag) {
        if (!dynamic || frame === undefined || event.pointerType === 'touch'
            || canvas.classList.contains('pan-mode')) return;
        const point = imagePoint(event);
        if (point) vscode.postMessage({ type: 'hover', frame, ...point });
        return;
    }
    trackPointer(drag, event);
    pointerMessage(drag, event, 'move');
});
function finishPointer(event, phase) {
    if (measurePress?.id === event.pointerId) {
        trackPointer(measurePress, event);
        skipClick = measurePress.moved || phase !== 'release';
        measurePress = undefined;
        return;
    }
    if (cameraDrag?.id === event.pointerId) {
        if (phase === 'release') moveCameraDrag(event);
        cameraDrag = undefined;
        finishCameraMotion();
        return;
    }
    const drag = drags.get(event.pointerId);
    if (!drag) return;
    drags.delete(event.pointerId);
    trackPointer(drag, event);
    const click = phase === 'release' && !drag.moved && drag.button === 'primary';
    pointerMessage(drag, event, phase, { click });
    if (phase === 'release' && drag.button === 'secondary') {
        vscode.postMessage({ type: 'context_menu', inputView: drag.inputView, ...drag.current });
    }
}
image.addEventListener('pointerleave', () => {
    if (!drags.size && dynamic) vscode.postMessage({ type: 'leave' });
});
image.addEventListener('pointerup', event => finishPointer(event, 'release'));
image.addEventListener('pointercancel', event => finishPointer(event, 'cancel'));
image.addEventListener('lostpointercapture', event => finishPointer(event, 'cancel'));
select.onchange = () => vscode.postMessage({ type: 'select', component: select.value });
windowSelect.onchange = () => vscode.postMessage({
    type: 'select_window', window: windowSelect.value === '' ? null : Number(windowSelect.value),
});
image.addEventListener('wheel', event => {
    if (editingScene && navigatingCamera && !event.altKey && frame !== undefined) {
        event.preventDefault();
        event.stopPropagation();
        const unit = event.deltaMode === 1 ? 28 : event.deltaMode === 2 ? logicalHeight : 1;
        sendCameraMotion([0, 0], [0, 0], event.deltaY * unit);
        clearTimeout(finishCameraWheel);
        finishCameraWheel = setTimeout(finishCameraMotion, 140);
        return;
    }
    if (!dynamic || frame === undefined) return;
    const bounds = image.getBoundingClientRect();
    if (!bounds.width || !bounds.height) return;
    event.preventDefault();
    const scaleX = logicalWidth / bounds.width;
    const scaleY = logicalHeight / bounds.height;
    const unit = event.deltaMode === 1 ? 28 : 1;
    vscode.postMessage({
        type: 'wheel', frame, shift: event.shiftKey, control: event.ctrlKey,
        alt: event.altKey, meta: event.metaKey,
        lines: event.deltaMode === 1 ? [event.deltaX, event.deltaY] : undefined,
        x: (event.clientX - bounds.left) * scaleX,
        y: (event.clientY - bounds.top) * scaleY,
        dx: event.deltaX * (event.deltaMode === 2 ? logicalWidth : scaleX * unit),
        dy: event.deltaY * (event.deltaMode === 2 ? logicalHeight : scaleY * unit),
    });
}, { passive: false });
image.addEventListener('contextmenu', event => {
    if (dynamic) event.preventDefault();
});
image.addEventListener('click', event => {
    if (skipClick || navigatingCamera || event.button !== 0) return;
    const point = imagePoint(event);
    if (!point) return;
    if (editingScene && (!event.shiftKey || measuringScene)) {
        if (frame === undefined) return;
        vscode.postMessage(measuringScene ? { type: 'measure_scene_point', frame, ...point, follow_surface: measureFollow.checked }
            : { type: 'pick_scene_object', frame, ...point, parent: event.altKey });
        return;
    }
    if (inputView === undefined) return;
    editor.focus({ preventScroll: true });
    vscode.postMessage({ type: 'click', inputView, ...point });
});
window.addEventListener('message', ({data}) => {
    if (data.historyError && data.inputView === inputView) simulation.showNotice(data.historyError);
    if ('gamepadTarget' in data) gamepads?.setTarget(data.gamepadTarget);
    if (data.gamepadAcknowledged) {
        gamepads?.acknowledge(data.gamepadAcknowledged.target, data.gamepadAcknowledged.batch);
    }
    if ('status' in data) {
        if (data.phase !== 'live') simulation.cancel();
        status.textContent = data.status;
        status.dataset.phase = data.phase;
        diagnostics.hidden = !data.error;
        if (data.error) diagnostics.open = true;
        error.textContent = data.error || '';
    }
    if (data.components) {
        showSceneObject();
        cancelComposition();
        clearInspection();
        select.replaceChildren(...data.components.map(name => new Option(name, name)));
        select.value = data.component;
        select.disabled = false;
    }
    if (data.windows) {
        const windows = data.windows;
        const selectedWindow = String(data.window ?? '');
        if (windowSelect.value !== selectedWindow) {
            cancelComposition();
            clearInspection();
        }
        windowPicker.hidden = windows.length < 2;
        if (windows.length !== windowSelect.options.length || windows.some((window, index) => {
            const option = windowSelect.options[index];
            return option.value !== String(window.id ?? '') || option.text !== window.title;
        })) {
            windowSelect.replaceChildren(...windows.map(window => new Option(window.title, String(window.id ?? ''))));
        }
        windowSelect.value = selectedWindow;
    } else if (data.image && !data.dynamic) {
        windowPicker.hidden = true;
    }
    if (data.inspection) {
        inspectedFrame = data.inspectedFrame;
        sceneTree.hidden = false;
        sceneTree.open = true;
        inspectedBounds = undefined;
        const rows = data.inspection.elements.map(item => {
            const row = document.createElement('button');
            row.type = 'button';
            row.className = 'scene-element';
            row.style.paddingInlineStart = (8 + 12 * Math.min(10, item.path.length)) + 'px';
            const id = item.id ? ' #' + item.id : '';
            const label = item.label ? ' · ' + item.label : '';
            const state = item.focused ? ' [focused]' : item.enabled ? '' : ' [disabled]';
            const branch = item.render_branch;
            const inputs = branch ? ' · ' + branch.component + ' slot ' + branch.slot
                + ' · reads ' + branch.inputs.join(', ') : '';
            row.textContent = item.kind + id + state + label + ' (' + item.bounds.map(Math.round).join(', ') + ')' + inputs;
            if (branch) row.title = row.textContent;
            row.addEventListener('click', () => {
                sceneElements.querySelector('.selected')?.classList.remove('selected');
                row.classList.add('selected');
                inspectedBounds = item.bounds;
                positionInspection();
            });
            return row;
        });
        sceneElements.replaceChildren(...rows);
        const properties = data.inspection.properties ?? [];
        sceneProperties.textContent = (data.inspection.truncated ? 'Showing the first 512 elements.\n' : '')
            + (properties.length ? 'Public properties\n' + properties.map(property =>
                property.name + ' · ' + property.kind + (property.writable ? ' · writable' : '')
            ).join('\n') : '');
        sceneProperties.hidden = !sceneProperties.textContent;
        positionInspection();
    }
    if (editingScene && data.sceneTree && data.sceneTreeFrame === frame) {
        showSceneBrowser(data.sceneTree, data.sceneTreeFrame);
    }
    if (editingScene && data.sceneEdit) {
        showSceneObject(data.sceneEdit.selection, data.sceneEdit.message);
    }
    if (editingScene && data.sceneInstanceError && data.sceneInstanceFrame === frame) {
        sceneEditStatus.textContent = data.sceneInstanceError;
    }
    if (editingScene && frame !== undefined && data.sceneMeasurementFrame === frame && data.sceneMeasurement) {
        sceneMeasurement = data.sceneMeasurement;
        positionSceneMeasurement();
    }
    if ('replayFiles' in data) {
        openReplay.hidden = !data.replayFiles?.load;
        saveReplay.hidden = !data.replayFiles?.save;
    }
    if ('gameSaveFiles' in data) {
        openGameSave.hidden = !data.gameSaveFiles?.load;
        writeGameSave.hidden = !data.gameSaveFiles?.save;
    }
    if ('keepGame' in data) {
        keepGame.hidden = typeof data.keepGame !== 'boolean';
        keepGame.setAttribute('aria-pressed', String(data.keepGame === true));
    }
    if ('stageFiles' in data) {
        openStage.hidden = !data.stageFiles?.load;
        saveStage.hidden = !data.stageFiles?.save;
    }
    if ('replayFiles' in data || 'gameSaveFiles' in data || 'stageFiles' in data) {
        gameFileControls.hidden = gameFileButtons.every(button => button.hidden);
    }
    if ('gameFileBusy' in data) {
        for (const button of gameFileButtons) button.disabled = Boolean(data.gameFileBusy);
    }
    if (data.cameraNavigationChanged) updateCameraNavigation(data.cameraNavigation);
    if (data.windowClosed) {
        gamepads?.setTarget(null);
        cancelComposition();
        if (pan && canvas.hasPointerCapture(pan.id)) canvas.releasePointerCapture(pan.id);
        pan = undefined;
        canvas.classList.remove('panning');
        imeArea = undefined;
        positionEditor();
        windowPicker.hidden = true;
        image.onload = null;
        frame = undefined;
        inputView = undefined;
        dynamic = false;
        image.hidden = true;
        restoreWindow.hidden = true;
        viewControls.hidden = true;
        gameFileControls.hidden = true;
        simulation.show(undefined);
        inspect.hidden = true;
        sceneEditToggle.hidden = true;
        setSceneEditing(false);
        viewportStatsToggle.hidden = true;
        showViewportStatistics();
        clearInspection();
        logicalWidth = undefined;
        logicalHeight = undefined;
        waiting.textContent = 'Preview window closed';
        waiting.hidden = false;
        dimensions.textContent = 'No frame';
    }
    if (data.image) {
        // The previous image can still be hit-tested while another frame of the same view decodes.
        if (inputView !== data.inputView) inputView = undefined;
        const source = 'data:image/png;base64,' + data.image;
        const show = () => {
            [logicalWidth, logicalHeight] = data.size ?? [image.naturalWidth, image.naturalHeight];
            frame = data.frame;
            inputView = data.inputView;
            sceneMeasurement = data.sceneMeasurement;
            if (sceneSelection && data.sceneOutline?.token === sceneSelection.token) {
                sceneSelection.outline = { corners: data.sceneOutline.corners, frame };
                sceneSelection.frameable = data.sceneOutline.frameable;
                sceneSelection.cameraAvailable = data.sceneOutline.cameraAvailable;
                sceneSelection.row = data.sceneOutline.row;
                sceneSelection.treeKey = data.sceneOutline.treeKey;
                sceneSelection.frame = frame;
                sceneInstanceForm.hidden = !sceneSelection.instances || !Number.isSafeInteger(sceneSelection.row);
            }
            resetSceneCamera.disabled = !data.cameraOverridden;
            updateCameraNavigation(data.cameraNavigation);
            dynamic = Boolean(data.dynamic);
            inspect.hidden = !dynamic;
            simulation.show(dynamic && !data.windowMinimized ? data.simulation : undefined);
            sceneEditToggle.hidden = !dynamic || !data.sceneEditing || Boolean(data.windowMinimized);
            if (sceneEditToggle.hidden && editingScene) setSceneEditing(false);
            viewportStatsToggle.hidden = !dynamic || Boolean(data.windowMinimized);
            showViewportStatistics(data.viewportStatistics);
            if (!dynamic) clearInspection();
            controlNavigationEnabled = Boolean(data.controlNavigationEnabled);
            menuOpen = Boolean(data.menuOpen);
            image.dataset.cursor = data.cursor ?? "auto";
            const minimized = Boolean(data.windowMinimized);
            image.hidden = minimized;
            restoreWindow.hidden = !minimized;
            viewControls.hidden = minimized;
            waiting.hidden = true;
            imeArea = minimized ? undefined : data.imeArea;
            if (minimized) {
                cancelComposition();
                editor.blur();
            }
            layoutPreview();
            requestSceneBrowser();
            if (!densityTimer) reportDensity('scale');
            dimensions.textContent = logicalWidth + ' × ' + logicalHeight + ' px';
        };
        if (image.src === source && image.complete && image.naturalWidth) {
            show();
        } else {
            frame = undefined;
            positionSceneOutline();
            positionSceneMeasurement();
            image.onload = show;
            image.src = source;
        }
    }
});
function watchPixelRatio(type) {
    const scale = window.devicePixelRatio || 1;
    reportDensity(type);
    window.matchMedia('(resolution: ' + scale + 'dppx)').addEventListener(
        'change', () => watchPixelRatio('scale'), { once: true },
    );
}
watchPixelRatio('ready');
