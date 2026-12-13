// Compile an inspection adapter into a private scene copy. Application
// payload strings never cross the preview protocol.
function inspectionSource(source, entry, offset, room) {
    if (/\bxrack-world-(?:snapshot|begin|drag|transform|batch|offset|step|impulse|drive)\b|\bXrackWorld(?:Report|Part|Basis|Offset|Box|Contact|Motion|Impact|Point|Joint)\b/.test(source))
        throw Error('A reserved preview name is already in use.');
    const owner = entry.id;
    if (!/^[A-Za-z_][A-Za-z0-9_-]*$/.test(owner)) throw Error('Invalid world ID.');
    const editing = room !== undefined;
    if (editing && (!room || !entry.rooms.some(r => r.name === room)))
        throw Error('Choose a declared room to edit.');
    const spaces = [...new Set(entry.table?.rows.map(r => r.fields.pose.value?.space).filter(Boolean))];
    const basis = editing ? spaces.map(id => {
        if (!/^[A-Za-z_][A-Za-z0-9_-]*$/.test(id)) throw Error('Invalid space ID.');
        return 'XrackWorldBasis { name: ' + JSON.stringify(id) + ', x: ' + id + '.x-axis, y: ' + id +
            '.y-axis, z: ' + id + '.z-axis }';
    }) : [];
    const edit = editing && entry.edit?.kind;
    if (edit && !/^[A-Za-z_][A-Za-z0-9_-]*$/.test(edit)) throw Error('Invalid edit record.');
    const physics = entry.colliders === null || Boolean(entry.colliders?.rows?.length);
    const contacts = physics ? [
        '        let mut boxes: [XrackWorldBox] = [];',
        '        let mut contacts: [XrackWorldContact] = [];',
        '        for v in ' + owner + '.volumes {',
        '            let kind = match v.kind { Box => "Box", Sphere => "Sphere", Capsule => "Capsule" };',
        '            Model.append(boxes, XrackWorldBox { index:' + owner + '.index(v.handle), sensor:v.sensor,',
        '                piece:v.piece, kind:kind,',
        '                layer:v.layer, mask:v.mask, center:v.center, map-size:v.map-size, angle:v.angle,',
        '                position:v.position, size:v.size, orientation:v.orientation });',
        '        }',
        ...['map', 'scene'].map(view =>
            '        for pair in ' + owner + '.' + view + '-overlaps {' +
            ' Model.append(contacts, XrackWorldContact { planar:' + (view === 'map') +
            ', sensor:' + owner + '.index(pair.sensor), body:' + owner + '.index(pair.body) }); }')
    ] : [];
    const dynamics = entry.bodies === null || Boolean(entry.bodies?.rows?.length);
    const motions = dynamics ? [
        '        let mut motion: [XrackWorldMotion] = [];',
        '        for m in ' + owner + '.motions {',
        '            let mode = match m.mode { Fixed => "Fixed", Planar => "Planar", Spatial => "Spatial" };',
        '            Model.append(motion, XrackWorldMotion { index:' + owner + '.index(m.handle),',
        '                ticket:m.handle.ticket, mode:mode, mass:m.mass, sleeping:m.sleeping,',
        '                velocity:m.velocity, spin:m.angular-velocity, map-speed:' + owner + '.map-motion(m.velocity) });',
        '        }',
        '        let mut impacts: [XrackWorldImpact] = [];',
        '        for pair in ' + owner + '.contacts {',
        '            let base = ' + owner + '.spatial(pair.body);',
        '            let mut samples: [XrackWorldPoint] = [];',
        '            for p in pair.points {',
        '                let d = ' + owner + '.map-motion(Vector3D.new(p.position.x - base.position.x,',
        '                    p.position.y - base.position.y, p.position.z - base.position.z));',
        '                Model.append(samples, XrackWorldPoint { position:p.position, normal:p.normal,',
        '                    impulse:p.impulse, strength:p.normal-impulse, map-normal:' + owner + '.map-motion(p.normal),',
        '                    center:Point2D.new(base.center.x+d.x,base.center.y+d.y) });',
        '            }',
        '            Model.append(impacts, XrackWorldImpact { body:' + owner + '.index(pair.body),',
        '                other:' + owner + '.index(pair.other), ticket:pair.body.ticket, other-ticket:pair.other.ticket,',
        '                touching:pair.touching, points:samples });',
        '        }'
    ] : [];
    const rig = entry.joints === null || Boolean(entry.joints?.rows?.length);
    const joints = rig ? [
        '        let mut links: [XrackWorldJoint] = [];',
        '        for j in ' + owner + '.joint-states {',
        '            let a = ' + owner + '.spatial(j.first); let b = ' + owner + '.spatial(j.second);',
        '            let first = ' + owner + '.map-motion(Vector3D.new(j.first-anchor.x - a.position.x,',
        '                j.first-anchor.y - a.position.y,j.first-anchor.z - a.position.z));',
        '            let second = ' + owner + '.map-motion(Vector3D.new(j.second-anchor.x - b.position.x,',
        '                j.second-anchor.y - b.position.y,j.second-anchor.z - b.position.z));',
        '            let kind = match j.kind { Prismatic => "Prismatic", Revolute => "Revolute",',
        '                Fixed => "Fixed", Spherical => "Spherical", Distance => "Distance" };',
        '            Model.append(links,XrackWorldJoint { id:j.id,kind:kind,first:' + owner + '.index(j.first),',
        '                second:' + owner + '.index(j.second), first-ticket:j.first.ticket,second-ticket:j.second.ticket,',
        '                a:j.first-anchor,b:j.second-anchor,axis:j.axis,map-axis:' + owner + '.map-motion(j.axis),',
        '                map-a:Point2D.new(a.center.x+first.x,a.center.y+first.y),',
        '                map-b:Point2D.new(b.center.x+second.x,b.center.y+second.y),',
        '                min:j.min,max:j.max,position:j.position,motor:j.motor,target:j.target,',
        '                linear:j.linear-impulse,angular:j.angular-impulse });',
        '        }'
    ] : [];
    const method = [
        '',
        editing ? '    public function xrack-world-begin() -> bool { ' + owner + '.start(' +
            JSON.stringify(room) + ') }' : '',
        editing ? '    public function xrack-world-drag(index: int, ticket: int, center: point2d, position: point3d) -> bool {' +
            ' let h = ' + owner + '.handle-at(index); h.ticket == ticket && ' + owner +
            '.set-local-position(h, center, position) }' : '',
        editing ? '    public function xrack-world-transform(index: int, ticket: int, angles: vector3d, factors: vector3d) -> bool {' +
            ' let h = ' + owner + '.handle-at(index); h.ticket == ticket && ' + owner +
            '.set-transform(h, angles, factors) }' : '',
        edit ? '    public function xrack-world-batch(edits: [' + edit + ']) -> bool { ' +
            owner + '.apply-edits(edits) }' : '',
        editing ? '    public function xrack-world-offset(i: int, t: int, p: int, u: int) -> XrackWorldOffset {' +
            ' let a = ' + owner + '.handle-at(i); let b = ' + owner + '.handle-at(p);' +
            ' let pose = ' + owner + '.relative-pose(a,b);' +
            ' XrackWorldOffset { valid:a.ticket == t && b.ticket == u && ' + owner + '.can-reparent(a,b),' +
            ' center:pose.center,position:pose.position,orientation:pose.orientation } }' : '',
        dynamics && editing ? '    public function xrack-world-step() -> float {' +
            ' if !' + owner + '.step-physics() { return -1.0; } let mut peak = 0.0;' +
            ' for pair in ' + owner + '.contacts { peak = Math.max(peak,pair.normal-impulse); } peak }' : '',
        dynamics && editing ? '    public function xrack-world-impulse(i:int,t:int,v:vector3d) -> bool {' +
            ' let h = ' + owner + '.handle-at(i); h.ticket == t && ' + owner + '.apply-impulse(h,v) }' : '',
        rig && editing ? '    public function xrack-world-drive(id:string,a:int,b:int,target:float) -> bool {' +
            ' let j = ' + owner + '.joint-of(id); j.first.ticket == a && j.second.ticket == b && ' +
            owner + '.drive-joint(id,target) }' : '',
        '    public function xrack-world-snapshot() -> XrackWorldReport {',
        '        let mut rows: [XrackWorldPart] = [];',
        '        for index in ' + owner + '.part-count {',
        '            let item = ' + owner + '.part-at(index);',
        '            let handle = ' + owner + '.handle-at(index);',
        '            let live = ' + owner + '.spatial(handle);',
        '            let lifetime = match item.lifetime { World => "World", Room => "Room", Visit => "Visit" };',
        '            Model.append(rows, XrackWorldPart { id: item.id, part: item.part, kind: item.kind,',
        '                prefab: item.prefab, parent: item.parent, scope: lifetime, home: item.room,',
        '                slot: handle.slot, ticket: handle.ticket, removed: item.removed, value: item.value,',
        '                rotation: item.rotation, scale: item.scale,',
        '                center: live.active ? live.center : item.pose.center,',
        '                position: live.active ? live.position : item.pose.position });',
        '        }',
        ...contacts,
        ...motions,
        ...joints,
        '        XrackWorldReport { room: ' + owner + '.room, visit: ' + owner + '.visit, rows: rows' +
            (rig ? ', joints:links' : '') +
            (dynamics ? ', motions:motion, impacts:impacts, reporting:' + owner +
                '.report-contacts, physics-ready:' + owner + '.physics-ready' : '') +
            (physics ? ', boxes: boxes, contacts: contacts, sensing: ' + owner + '.collisions-ready' : '') +
            (editing ? ', spaces: [' + basis.join(', ') + ']' : '') + ' }',
        '    }',
        '',
    ].join('\n');
    const schema = [
        '',
        editing ? 'struct XrackWorldOffset {valid:bool,center:point2d,position:point3d,orientation:quaternion3d}' : '',
        'struct XrackWorldPart { id:string, part:string, kind:string, prefab:string, parent:int,',
        '   scope:string, home:string, slot:int, ticket:int, removed:bool, value:int, center:point2d, position:point3d, rotation:vector3d, scale:vector3d }',
        editing ? 'struct XrackWorldBasis { name:string, x:vector2d, y:vector2d, z:vector2d }' : '',
        physics ? 'struct XrackWorldBox { index:int, piece:int, kind:string, sensor:bool, layer:int, mask:int, center:point2d, ' +
            'map-size:vector2d, angle:float, position:point3d, size:vector3d, orientation:quaternion3d }' : '',
        physics ? 'struct XrackWorldContact { planar:bool, sensor:int, body:int }' : '',
        dynamics ? 'struct XrackWorldMotion { index:int, ticket:int, mode:string, mass:float, sleeping:bool, ' +
            'velocity:vector3d, spin:vector3d, map-speed:vector2d }' : '',
        dynamics ? 'struct XrackWorldPoint { position:point3d, center:point2d, normal:vector3d, ' +
            'map-normal:vector2d, impulse:vector3d, strength:float }' : '',
        dynamics ? 'struct XrackWorldImpact { body:int, other:int, ticket:int, other-ticket:int, ' +
            'touching:bool, points:[XrackWorldPoint] }' : '',
        rig ? 'struct XrackWorldJoint {id:string,kind:string,first:int,second:int,first-ticket:int,second-ticket:int,' +
            'a:point3d,b:point3d,map-a:point2d,map-b:point2d,axis:vector3d,map-axis:vector2d,' +
            'min:float,max:float,position:float,motor:bool,target:float,linear:float,angular:float}' : '',
        'struct XrackWorldReport { room:string, visit:int, rows:[XrackWorldPart]' +
            (rig ? ', joints:[XrackWorldJoint]' : '') +
            (dynamics ? ', motions:[XrackWorldMotion], impacts:[XrackWorldImpact], reporting:bool, physics-ready:bool' : '') +
            (physics ? ', boxes:[XrackWorldBox], contacts:[XrackWorldContact], sensing:bool' : '') +
            (editing ? ', spaces:[XrackWorldBasis]' : '') + ' }',
        '',
    ].join('\n');
    const result = source.slice(0, offset) + method + source.slice(offset) + schema;
    if (!edit || !entry.edit.import) return result;
    const {line, character} = entry.edit.import.range.start;
    const lines = source.split('\n');
    const before = lines.slice(0, line).reduce((total, text) => total + text.length + 1, 0) + character;
    if (before >= offset || !source.startsWith('GameWorld', before))
        throw Error('The world import changed. Restart the layout editor.');
    return result.slice(0, before) + entry.edit.import.text + result.slice(before);
}

function definition(entry, id, part, placement, runtimePrefab) {
    const origin = entry.placements.find(row => row.name === id);
    if (placement) return origin && {uri: entry.scene, range: origin.range};
    const asset = entry.prefabs.find(row => row.name === (origin?.prefab ?? runtimePrefab));
    const selected = asset?.parts.find(row => row.name === part);
    if (selected) return {uri: entry.library, range: selected.range};
}

const {appendRows, removeRow} = require('./literal-edits');
const group = require('./media/world-group');
const constraints = require('./world-joint-edits');

function shapeRow(table, id) {
    const rows = table?.rows?.filter(r => r.fields.id.value === id) ?? [];
    if (rows.length > 1) throw Error('Each placement needs a unique transform.');
    return rows[0];
}

function shapeRecord(table, id, rotation, scale) {
    return table.kind + ' { id: ' + JSON.stringify(id) + ', rotation: ' + rotation + ', scale: ' + scale + ' }';
}

function appendSparse(name, table, records, textAt, indentAt, eol) {
    if (!records.length) return [];
    if (!table.insert) {
        const edits = appendRows(table, records, textAt, indentAt, eol);
        if (table.import) edits.push(table.import);
        return edits;
    }
    const indent = indentAt(table.insert.start.line) + '    ';
    const edits = [{range: table.insert, expected: '', text: eol + indent + name + ': [' + eol +
        indent + '    ' + records.join(',' + eol + indent + '    ') + ',' + eol + indent + '];'}];
    if (table.import) edits.push(table.import);
    return edits;
}

function shapeEdits(table, row, key, values, additions) {
    if (!table || table.missingImport) throw Error('Import WorldTransform and use a literal transforms list.');
    if (!Array.isArray(values) || values.length !== 3 ||
        values.some(v => !Number.isFinite(v) || (key === 'scale' ? v < 0.01 || v > 100 : Math.abs(v) > 1e6)))
        throw Error('Use finite angles and scale factors between 0.01 and 100.');
    const item = shapeRow(table, row.fields.id.value);
    if (item) {
        const axes = item.fields[key]?.value;
        if (!axes || axes.length !== 3) throw Error('This transform is calculated. Edit it in source.');
        return axes.flatMap(({range, expected, value}, i) => values[i] === value ? [] :
            [{range, expected, text: String(values[i])}]);
    }
    const vector = 'Vector3D.new(' + values.join(', ') + ')';
    additions.push(shapeRecord(table, row.fields.id.value, key === 'rotation' ? vector : 'Vector3D.new(0, 0, 0)',
        key === 'scale' ? vector : 'Vector3D.new(1, 1, 1)'));
    return [];
}

function attachedBoxes(table, id) {
    if (table === null || table?.rows?.some(row => !row.fields.part.value))
        throw Error('Edit the calculated collider list in source before changing placement IDs.');
    return table?.rows?.filter(row => row.fields.id.value === id) ?? [];
}

const shapeKinds = ['Box','Sphere','Capsule'];
const vectors = ['size','offset','map-size','map-offset'];

function shapeRecordText(table, kind) {
    if (!shapeKinds.includes(kind)) throw Error('Unknown collider shape.');
    const tall = kind === 'Capsule';
    return table.shape + ' { kind: ' + table.variant + '::' + kind +
        ', map-offset: Vector2D.new(0px, 0px), map-size: Vector2D.new(32px, ' + (tall ? 56 : 32) +
        'px), offset: Vector3D.new(0, 0, 0), size: Vector3D.new(1, ' + (tall ? 2 : 1) + ', 1) }';
}

// A legacy list can contain calculated offsets. Reuse each exact expression.
// If comments would be lost, leave the document intact for a manual upgrade.
function migrateColliders(table, textAt) {
    if (!table?.legacy || !table.shape || !table.variant) throw Error('No flat collider list to upgrade.');
    const edits = table.rows.map(({fields,range}) => {
        const expected = textAt(range);
        if (expected.includes('//') || expected.includes('/*'))
            throw Error('Move comments outside the old collider records before upgrading.');
        const record = keys => keys.map(name => name + ': ' + fields[name].expected).join(', ');
        const text = table.kind + ' { ' + record(['id','part','sensor','layer','mask']) +
            ', shapes: [' + table.shape + ' { kind: ' + table.variant + '::Box, ' +
            record(['map-offset','map-size','offset','size']) + ' }] }';
        return {range,expected,text};
    });
    if (table.import) edits.push(table.import);
    return edits;
}

function driveRow(table, id) {
    if (table === null) throw Error('Edit the computed rigid body list in source.');
    const matches = table?.rows?.filter(row => row.fields.id.value === id) ?? [];
    if (matches.length > 1) throw Error('A placement may have only one rigid body.');
    return matches[0];
}

function bodyEdits(entry, placement, message, additions, textAt) {
    const {action, id, part, values} = message;
    const table = entry.bodies;
    const item = driveRow(table,id);
    const prefab = entry.prefabs.find(p => p.name === placement.fields.prefab.value);
    if (!table?.variant || !part || prefab?.parts[0]?.name !== part)
        throw Error('Choose an authored placement root.');
    if (item && action === 'remove') {
        constraints.guardBody(entry,id);
        return removeRow(table,item,textAt);
    }
    const collider = attachedBoxes(entry.colliders,id).find(box => box.fields.part.value === part);
    if (collider?.fields.sensor.value !== false)
        throw Error('Add a body collider on the root first.');
    if (action === 'add' && !item) {
        additions.bodies.push(table.kind + ' { id: ' + JSON.stringify(id) + ', mode: ' + table.variant +
            '::Planar, mass: 1, gravity-scale: 1, friction: 0.5, restitution: 0, lock-rotation: false,' +
            ' velocity: Vector3D.new(0, 0, 0), angular-velocity: Vector3D.new(0, 0, 0) }');
        return [];
    }
    if (!item || action !== 'update' || !values) throw Error('Choose an existing rigid body.');
    const vector = v => Array.isArray(v) && v.length === 3 &&
        v.every(n => Number.isFinite(n) && Math.abs(n) <= 1e6);
    constraints.guardBody(entry,id,values.mode);
    const velocity = values.velocity, spin = values['angular-velocity'];
    const scalar = {mass:[0.0001,1e6], friction:[0,1e6], restitution:[0,1], 'gravity-scale':[-1e6,1e6]};
    if (!['Fixed','Planar','Spatial'].includes(values.mode) || typeof values['lock-rotation'] !== 'boolean' ||
        !vector(velocity) || !vector(spin)) throw Error('Check the rigid body mode and velocity.');
    if (values.mode === 'Planar' && (velocity[2] || spin[0] || spin[1]))
        throw Error('Planar bodies move along X and Y and rotate around Z.');
    if (values['lock-rotation'] && spin.some(n => n !== 0)) throw Error('Locked bodies need zero angular velocity.');
    for (const [key,[min,max]] of Object.entries(scalar)) {
        if (!Number.isFinite(values[key]) || values[key] < min || values[key] > max)
            throw Error('Use ' + key + ' between ' + min + ' and ' + max + '.');
    }
    const edits = [];
    function change(field, value, spelling = String(value)) {
        if (field?.value == null) throw Error('Edit calculated body settings in source.');
        if (field.value === value) return;
        if (field.comment) throw Error('Edit annotated body settings in source.');
        edits.push({range:field.range, expected:field.expected, text:spelling});
    }
    change(item.fields.mode,values.mode,table.variant + '::' + values.mode);
    for (const key of [...Object.keys(scalar),'lock-rotation']) change(item.fields[key],values[key]);
    for (const key of ['velocity','angular-velocity'])
        values[key].forEach((v,i) => change(item.fields[key].value?.[i],v));
    return edits;
}


function colliderEdits(entry, row, message, additions, textAt, indentAt, eol) {
    const {id, part, action, changes, piece} = message;
    const table = entry.colliders;
    if (!table?.shape || !table.variant || table.legacy ||
        !entry.prefabs.find(p => p.name === row.fields.prefab.value)?.parts.some(p => p.name === part))
        throw Error('Choose an authored part and a literal colliders list.');
    const matches = attachedBoxes(table, id).filter(box => box.fields.part.value === part);
    if (action === 'add' && !matches.length) {
        additions.boxes.push(table.kind + ' { id: ' + JSON.stringify(id) + ', part: ' + JSON.stringify(part) +
            ', sensor: true, layer: 1, mask: 4294967295, shapes: [' +
            shapeRecordText(table, message.kind) + '] }');
        return [];
    }
    if (matches.length !== 1) throw Error('Choose a single collider.');
    const [collider] = matches;
    const shapes = collider.fields.shapes.value;
    if (!shapes) throw Error('Edit calculated collider shapes in source.');
    if (action === 'add')
        return appendRows(shapes, [shapeRecordText(table,message.kind)], textAt, indentAt, eol);
    if (!Number.isInteger(piece) || piece < 0 || piece >= shapes.rows.length)
        throw Error('Choose an existing shape.');
    const selected = shapes.rows[piece];
    const root = entry.prefabs.find(p => p.name === row.fields.prefab.value)?.parts[0]?.name === part;
    if (action === 'remove') {
        if (shapes.rows.length > 1) return removeRow(shapes,selected,textAt);
        if (root && driveRow(entry.bodies,id)) throw Error('Remove the rigid body before removing its last shape.');
        return removeRow(table,collider,textAt);
    }
    if (changes?.sensor && root && driveRow(entry.bodies,id))
        throw Error('Remove the rigid body before switching to a sensor.');
    if (action !== 'update' || !changes || typeof changes !== 'object') throw Error('Invalid collider edit.');
    const fields = selected.fields;
    const kind = Object.hasOwn(changes,'kind') ? changes.kind : fields.kind.value;
    if (!shapeKinds.includes(kind)) throw Error('Unknown collider shape.');
    const edits = [];
    for (const [name, next] of Object.entries(changes)) {
        const shared = ['layer', 'mask', 'sensor'].includes(name);
        if (!shared && name !== 'kind' && !vectors.includes(name)) throw Error('Invalid collider vector.');
        const field = (shared ? collider.fields : fields)[name];
        if (!field || field.value == null) throw Error('Edit calculated collider fields in source.');
        if (name === 'kind') {
            if (field.value !== next) {
                if (field.comment) throw Error('Edit annotated shape kinds in source.');
                edits.push({range:field.range,expected:field.expected,text:table.variant + '::' + next});
            }
            continue;
        }
        if (shared) {
            if (field.comment || (name === 'sensor' ? typeof next !== 'boolean' :
                !Number.isInteger(next) || next < 0 || next > 4294967295))
                throw Error('Use a sensor flag and unsigned 32-bit layer and mask.');
            if (field.value !== next) edits.push({range: field.range, expected: field.expected, text: String(next)});
            continue;
        }
        const pixels = name.startsWith('map-');
        if (!Array.isArray(next) || next.length !== (pixels ? 2 : 3) || field.value.length !== next.length)
            throw Error('Invalid collider vector.');
        for (const [i, value] of next.entries()) {
            const axis = field.value[i];
            if (axis.value === value) continue;
            if (axis.comment || !Number.isFinite(value) || Math.abs(value) > 1e6 ||
                (name.endsWith('size') && value <= 0))
                throw Error('Use positive dimensions and finite coordinates up to 1,000,000.');
            edits.push({range: axis.range, expected: axis.expected, text: String(value) + (pixels ? 'px' : '')});
        }
    }
    for (const name of ['map-size','size']) {
        if (kind === 'Box' || (kind === fields.kind.value && !Object.hasOwn(changes,name))) continue;
        const size = changes[name] ?? fields[name].value?.map(axis => axis.value);
        if (!size || size[1] < size[0] || (size.length === 3 && size[2] !== size[0]) ||
            (kind === 'Sphere' && size[1] !== size[0]))
            throw Error('Round shapes need equal diameters. A capsule needs height at least its diameter.');
    }
    return edits;
}


// The webview sends IDs and numbers only. Reconstruct every splice from the
// server's versioned source ranges, including the spelling of imported types.
function planOne(entry, message, textAt, additions, indentAt, eol) {
    const table = entry.table;
    const matches = table?.rows.filter(r => r.fields.id.value === message.id);
    if (matches?.length !== 1) throw Error('Choose a unique, authored placement.');
    const row = matches[0];
    const f = row.fields;
    if (message.type === 'body') return bodyEdits(entry,row,message,additions,textAt);
    if (message.type === 'collider') return colliderEdits(entry, row, message, additions, textAt, indentAt, eol);
    if (message.type === 'move') {
        const key = message.field;
        if (key === 'rotation' || key === 'scale')
            return shapeEdits(entry.transforms, row, key, message.values, additions.shapes);
        if (key !== 'position' && key !== 'center') throw Error('Unknown coordinate space.');
        const axes = f.pose.value?.[key];
        if (!axes || !Array.isArray(message.values) || axes.length !== message.values.length)
            throw Error('This pose is calculated. Edit its expression in source.');
        return axes.flatMap(({range, expected, value, comment}, index) => {
            const next = message.values[index];
            if (next === value) return [];
            if (comment || !Number.isFinite(next) || Math.abs(next) > 1e6)
                throw Error('Enter a finite coordinate between −1,000,000 and 1,000,000.');
            return [{range, expected, text: String(next) + (key === 'center' ? 'px' : '')}];
        });
    }
    if (entry.transforms === null)
        throw Error('Edit the computed transforms list in source before changing placement IDs.');
    const shape = shapeRow(entry.transforms, message.id);
    const boxes = attachedBoxes(entry.colliders, message.id);
    const body = driveRow(entry.bodies,message.id);
    if (message.type === 'remove') {
        const edits = removeRow(table, row, textAt);
        if (shape) edits.push(...removeRow(entry.transforms, shape, textAt));
        if (body) edits.push(...removeRow(entry.bodies,body,textAt));
        for (const box of boxes) edits.push(...removeRow(entry.colliders, box, textAt));
        return edits;
    }
    if (message.type !== 'duplicate') throw Error('Unknown layout command.');
    const {name, prefab} = message;
    if (typeof name !== 'string' || !/^[a-zA-Z_][a-zA-Z_0-9-]{0,95}$/.test(name) ||
        table.rows.some(r => r.fields.id.value === name))
        throw Error('Choose a unique identifier, such as second-lamp.');
    if (!entry.prefabs.some(p => p.name === prefab) || !f.lifetime.value || f.room.value == null ||
        !f.pose.value || f.pose.comment)
        throw Error('Copy a literal placement and select a declared prefab.');
    const record = table.kind + ' { id: ' + JSON.stringify(name) + ', prefab: ' + JSON.stringify(prefab) +
        ', room: ' + f.room.expected + ', lifetime: ' + f.lifetime.expected + ', pose: ' + f.pose.expected + ' }';
    additions.placements.push(record);
    // Colliders belong to parts of the original prefab. A different asset
    // can have entirely different parts, even if its root name matches.
    if (body && f.prefab.value === prefab) {
        const fields = Object.entries(body.fields);
        if (fields.some(([, field]) => field.value == null || field.comment))
            throw Error('Copy calculated or annotated rigid bodies in source.');
        const members = fields.map(([key, field]) => key + ': ' +
            (key === 'id' ? JSON.stringify(name) : field.expected));
        additions.bodies.push(entry.bodies.kind + ' { ' + members.join(', ') + ' }');
    }
    if (boxes.length && f.prefab.value === prefab) {
        for (const box of boxes) {
            const fields = Object.entries(box.fields);
            if (fields.some(([, field]) => field.value == null || field.comment))
                throw Error('Copy calculated or annotated colliders in source.');
            const members = fields.map(([key, field]) => key + ': ' +
                (key === 'id' ? JSON.stringify(name) : field.expected));
            additions.boxes.push(entry.colliders.kind + ' { ' + members.join(', ') + ' }');
        }
    }
    if (shape) {
        const {rotation, scale} = shape.fields;
        if (!rotation.value || !scale.value || rotation.comment || scale.comment)
            throw Error('Copy computed or annotated transforms in source.');
        additions.shapes.push(shapeRecord(entry.transforms, name, rotation.expected, scale.expected));
    }
    return [];
}

function copyIds(message) {
    return message.ids?.length > 1 ? message.ids.map((_, i) => message.name + '-' + (i + 1)) : [message.name];
}

// Resolve all operands at the current source revision. Appending multiple
// records at one closing bracket needs one splice and at most one import.
function planPlacement(entry, message, textAt, indentAt, eol, snapshot) {
    const additions = {placements: [], shapes: [], boxes: [], bodies: [], joints: [], motors: []};
    const edits = [];
    const queue = command => edits.push(...planOne(entry, command, textAt, additions, indentAt, eol));
    if (message.type === 'joint') {
        edits.push(...constraints.plan(entry,message,additions,textAt));
    } else if (message.ids !== undefined) {
        const members = group.selection(entry, snapshot, message.ids);
        if (message.id !== members[0].id) throw Error('The active placement changed.');
        if (message.type === 'move') {
            const plan = group.plan(members, message.field, message.values, message.pivot, message.reset === true);
            for (const {id, changes} of plan) {
                for (const [field, values] of Object.entries(changes)) queue({type: 'move', id, field, values});
            }
        } else if (message.type === 'duplicate') {
            if (!message.name) throw Error('Enter a prefix for the new placement IDs.');
            const names = copyIds(message);
            members.forEach(({id, item}, i) => queue({type: 'duplicate', id, name: names[i], prefab: item.prefab}));
        } else if (message.type === 'remove') {
            for (const {id} of members) queue({type: 'remove', id});
        } else throw Error('Unknown group action.');
    } else queue(message);
    if (message.type === 'duplicate' || message.type === 'remove')
        edits.push(...constraints.placements(entry,message,additions,textAt,copyIds(message)));
    if (additions.placements.length)
        edits.push(...appendRows(entry.table, additions.placements, textAt, indentAt, eol));
    edits.push(...appendSparse('transforms', entry.transforms, additions.shapes, textAt, indentAt, eol));
    edits.push(...appendSparse('colliders', entry.colliders, additions.boxes, textAt, indentAt, eol));
    edits.push(...appendSparse('rigid-bodies', entry.bodies, additions.bodies, textAt, indentAt, eol));
    edits.push(...appendSparse('joints', entry.joints, additions.joints, textAt, indentAt, eol));
    edits.push(...appendSparse('motors', entry.motors, additions.motors, textAt, indentAt, eol));
    return edits;
}

module.exports = {
    migrateColliders,
    copyIds,
    planPlacement,
    inspectionSource,
    definition
};
