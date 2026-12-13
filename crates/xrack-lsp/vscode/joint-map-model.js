const {appendRows, removeRow} = require('./literal-edits');
// The editor only emits selectors from the current rig catalogs. Keep the
// renderer independent of the user's running application and its callbacks.
const SIDES = ['source', 'target'];

function resolve(nodes, name) {
    const candidates = nodes.filter(node => {
        if (/^#\d+$/.test(name)) return node.id === Number(name.slice(1));
        return name.startsWith('/') ? node.path === name : node.name === name;
    });
    return candidates.length === 1 ? candidates[0] : undefined;
}

function modelFor(map) {
    const rows = map.mapping.rows.map((row, index) => {
        const entry = {index, scale: row.scale.value};
        for (const side of SIDES) {
            entry[side] = resolve(map[side].joints, row[side].value)?.id;
            if (entry[side] === undefined) entry.problem = 'Unknown ' + side + ' joint “' + row[side].value + '”';
        }
        return entry;
    });
    validate(map, rows);
    return rows;
}

function validate(map, rows) {
    const parents = [];
    for (const side of SIDES) {
        const ancestors = new Map(map[side].joints.map(node => [node.id, node.parent]));
        const links = new Map();
        for (const row of rows) {
            const joint = row[side];
            if (joint === undefined) continue;
            if (links.has(joint)) {
                row.problem = 'Duplicate ' + side + ' joint';
                links.get(joint).problem = row.problem;
            }
            links.set(joint, row);
        }
        parents.push(rows.map(row => {
            let id = ancestors.get(row[side]);
            for (let i = 0; i < ancestors.size && id != null; i++) {
                if (links.has(id)) return links.get(id).index;
                id = ancestors.get(id);
            }
            return -1;
        }));
    }
    if (rows.some(row => row.problem)) return;
    rows.forEach((row, i) => {
        if (parents[0][i] !== parents[1][i]) row.problem = 'Different mapped ancestors';
    });
}

function scaleText(n) {
    if (typeof n !== 'number' || !Number.isFinite(n) || n < 0) throw Error('Enter a finite, nonnegative scale.');
    return String(n);
}

// Edit only the literals that changed. Keep comments, paths, record aliases,
// blank lines and the user's choice of trailing comma.
function planEdits(map, action, textAt, indentAt, eol) {
    const {mapping} = map;
    const entries = modelFor(map);
    if (action.type !== 'match' &&
        (!Number.isInteger(action.index) || action.index < -1 || action.index >= entries.length))
        throw Error('Select a mapping.');
    const row = mapping.rows[action.index];
    if (action.type === 'remove') {
        if (!row) throw Error('Select a mapping to remove.');
        return removeRow(mapping, row, textAt);
    }
    if (action.type === 'match') {
        const pairs = [];
        const usedLeft = new Set(entries.map(entry => entry.source));
        const usedRight = new Set(entries.map(entry => entry.target));
        for (const joint of map.source.joints) {
            if (joint.mesh || !joint.name || joint.selector !== joint.name || usedLeft.has(joint.id)) continue;
            const peer = map.target.joints.find(
                node => !node.mesh && node.selector === joint.name && node.name === joint.name);
            if (!peer || usedRight.has(peer.id)) continue;
            pairs.push({source: joint.id, target: peer.id, index: entries.length + pairs.length});
        }
        if (!pairs.length) throw Error('No unused joints with matching unique names.');
        const combined = [...entries, ...pairs];
        validate(map, combined);
        if (combined.some(item => item.problem))
            throw Error('Matching these joints would leave an invalid hierarchy.');
        const records = pairs.map(
            pair => recordText(
                mapping.kind, JSON.stringify(map.source.joints.find(item => item.id === pair.source).selector),
                JSON.stringify(map.target.joints.find(item => item.id === pair.target).selector), '0'));
        return appendRows(mapping, records, textAt, indentAt, eol);
    }
    if (action.type !== 'apply') throw Error('Unknown mapping command.');
    const scale = scaleText(action.scale);
    const candidate = {index: row ? action.index : entries.length};
    const fields = {};
    for (const side of SIDES) {
        const joint = map[side].joints.find(j => j.id === action[side]);
        if (!joint) throw Error('Select a source and a target joint.');
        candidate[side] = joint.id;
        fields[side] = JSON.stringify(joint.selector);
    }
    const next = entries.map(({index, source, target}) => ({index, source, target}));
    next[candidate.index] = candidate;
    validate(map, next);
    const introduced =
        next.find(item => item.problem && (item.index === candidate.index || !entries[item.index]?.problem));
    if (introduced) throw Error(introduced.problem + '. Choose a compatible pair or unlink the conflicting row.');
    if (row) {
        const edits = [];
        for (const side of SIDES) {
            if (entries[action.index][side] !== candidate[side]) edits.push({...row[side], text: fields[side]});
        }
        if (row.scale.value !== action.scale) edits.push({...row.scale, text: scale});
        return edits;
    }
    return appendRows(
        mapping, [recordText(mapping.kind, fields.source, fields.target, scale)], textAt, indentAt, eol);
}

function recordText(kind, source, target, scale) {
    return kind + ' { source-node: ' + source + ', target-node: ' + target + ', translation-scale: ' + scale +
        ' }';
}

function axesExpression(spec) {
    if (!spec || spec.kind === 'identity') return 'Quaternion3D.identity()';
    if (spec.values?.length !== 4 || !spec.values.every(Number.isFinite)) throw Error('Invalid rotation.');
    const [x, y, z, w] = spec.values;
    return spec.kind === 'axis' ?
        'Quaternion3D.from-axis-angle(Vector3D.new(' + [x, y, z].join(',') + '),' + w + ')' :
        'Quaternion3D.new(' + spec.values.join(',') + ')';
}

function previewSource(map) {
    const url = file => {
        if (typeof file !== 'string' || /[\u0000-\u001f":]/.test(file) || /^(?:\/|\\)/.test(file) ||
            !/\.gl(?:tf|b)$/i.test(file))
            throw Error('Use a relative glTF or GLB asset path.');
        return '@mesh-url(' + JSON.stringify(file) + ')';
    };
    const rows = modelFor(map);
    const links = rows.filter(row => !row.problem)
                      .map(
                          row => 'JointMap3D { source-node: "#' + row.source + '", target-node: "#' + row.target +
                              '", translation-scale: ' + scaleText(row.scale) + ' }')
                      .join(',\n');
    return `import { AnimationRetarget3D, JointMap3D, RetargetPose3D } from "xrack/ui/animation_retarget3d.xr";
struct RigActor {
    id: string, mesh: string, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
    orientation: quaternion3d, color: color, animation: string, animation-time: float,
    animation-loop: bool, animation-node-overrides: [RetargetPose3D],
}
export component XrackJointPreview inherits Window {
    width: 760px; height: 304px; background: #101a2b;
    in-out property <string> clip-name;
    in-out property <float> time;
    in-out property <float> strength: 1;
    in-out property <float> yaw: 0;
    in-out property <float> pitch: 8;
    private property <string> source <- ${url(map.source.file)};
    private property <string> target <- ${url(map.target.file)};
    private property <quaternion3d> axes: ${axesExpression(map.alignment)};
    out property <float> duration <- player.duration;
    out property <bool> valid <- player.valid;
    player := AnimationRetarget3D {
        source <- root.source; target <- root.target;
        clip-name <- root.clip-name; time <- root.time;
        looping: false; weight <- root.strength; alignment <- root.axes;
        mapping: [${links}];
    }
    private property <RigActor> base <- RigActor {
        id: "actor", mesh: root.source, x: 0, y: 0, z: 0,
        scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0, color: #ffffff,
        orientation: Quaternion3D.identity(), animation: root.clip-name, animation-time: root.time,
        animation-loop: false, animation-node-overrides: [],
    };
    private property <scenemodel3d> left <- Scene3D.prepare([root.base]);
    private property <scenemodel3d> right <- Scene3D.prepare([
        RigActor { mesh: root.target, orientation: Quaternion3D.inverse(root.axes), animation: "",
            animation-node-overrides: player.overrides, ..root.base }
    ]);
    from-view := SceneView3D {
        width: 380px; height: 304px; model <- root.left;
        camera-yaw <- root.yaw; camera-pitch <- root.pitch; camera-fit <- Scene3D.bounds(root.left);
        scene-background: #132435; ambient-intensity: 1.25; scene-tone-map: none; multisampling: true;
    }
    to-view := SceneView3D {
        x: 380px; width: 380px; height: 304px; model <- root.right;
        camera-yaw <- root.yaw; camera-pitch <- root.pitch; camera-fit <- Scene3D.bounds(root.right);
        scene-background: #221f32; ambient-intensity: 1.25; scene-tone-map: none; multisampling: true;
    }
    public function joint-at(target: bool, index: int) -> projectedpoint3d {
        let node = Scene3D.scene-node(target ? root.right : root.left, "actor", "#" + index);
        target ? to-view.project(node.origin) : from-view.project(node.origin)
    }
}`;
}

module.exports = {
    modelFor,
    planEdits,
    previewSource,
};
