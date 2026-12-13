'use strict';

const {removeRow} = require('./literal-edits');
const axes = ['first-anchor','second-anchor','first-rotation','second-rotation'];
const motors = ['target','stiffness','damping','max-force'];
const kinds = ['Fixed','Spherical','Revolute','Prismatic','Distance'];
const finite = x => Number.isFinite(x) && Math.abs(x) <= 1e6;
const vector = (name,v) => (name.endsWith('anchor') ? 'Point3D' : 'Vector3D') + '.new(' + v.join(', ') + ')';

function unique(table,id) {
    const rows = table?.rows?.filter(r => r.fields.id.value === id) ?? [];
    if (rows.length > 1) throw Error('Resolve the duplicate joint or motor in source.');
    return rows[0];
}
function uses(entry,ids) {
    if (entry.joints === null || entry.joints?.rows?.some(r => !r.fields.first.value || !r.fields.second.value))
        throw Error('Edit computed joint endpoints in source.');
    return (entry.joints?.rows ?? []).filter(r => ids.has(r.fields.first.value) || ids.has(r.fields.second.value));
}
function validate(entry,v,m) {
    const a = unique(entry.bodies,v.first)?.fields.mode.value;
    const b = unique(entry.bodies,v.second)?.fields.mode.value;
    if (!a || !b || v.first === v.second || (a === 'Fixed' && b === 'Fixed'))
        throw Error('Select distinct rigid bodies including at least one dynamic body.');
    for (const key of axes) {
        const value = v[key];
        if (!Array.isArray(value) || value.length !== 3 || !value.every(finite))
            throw Error('Use three finite coordinates for each frame.');
    }
    if (!kinds.includes(v.kind) || !finite(v.min) || !finite(v.max) || v.min > v.max ||
        (v.kind === 'Distance' && (v.min < 0 || v.max <= 0)) ||
        (v.kind === 'Revolute' && (v.min < -180 || v.max > 180)) ||
        (['Fixed','Spherical'].includes(v.kind) && (v.min !== 0 || v.max !== 0)))
        throw Error('Check the joint kind and lower and upper limits.');
    if (m && (!['Prismatic','Revolute'].includes(v.kind) || !motors.every(key => finite(m[key])) ||
        m.target < v.min || m.target > v.max || m.stiffness <= 0 || m.damping < 0 || m['max-force'] <= 0))
        throw Error('Use a slider or hinge with a target inside its limits, positive stiffness and force, and nonnegative damping.');
}
function jointRecord(table,id,v) {
    const fields = ['id: '+JSON.stringify(id),'kind: '+table.variant+'::'+v.kind,
        'first: '+JSON.stringify(v.first),'second: '+JSON.stringify(v.second)];
    for (const key of axes) fields.push(key + ': ' + vector(key,v[key]));
    fields.push('min: '+v.min,'max: '+v.max);
    return table.kind+' { '+fields.join(', ')+' }';
}
function motorRecord(table,id,m) {
    return table.kind+' { id: '+JSON.stringify(id)+', '+motors.map(k => k+': '+m[k]).join(', ')+' }';
}
function changes(row, values, keys, variant) {
    const edits = [];
    function replace(field,value,spelling) {
        if (field?.value == null) throw Error('Edit calculated joint fields in source.');
        if (field.value === value) return;
        if (field.comment) throw Error('Edit annotated joint fields in source.');
        edits.push({range:field.range,expected:field.expected,text:spelling});
    }
    for (const key of keys) {
        const field = row.fields[key], next = values[key];
        if (axes.includes(key)) {
            next.forEach((n,i) => replace(field.value?.[i],n,String(n)));
        } else {
            replace(field,next,key === 'kind' ? variant+'::'+next : JSON.stringify(next));
        }
    }
    return edits;
}
function plan(entry,message,additions,textAt) {
    const {id,action,values,motor} = message;
    if (typeof id !== 'string' || !id.trim() || !entry.joints?.variant || entry.motors === null)
        throw Error('Use literal joint and motor lists.');
    const existing = unique(entry.joints,id);
    const drive = unique(entry.motors,id);
    if (action === 'remove' && existing) {
        const edits = removeRow(entry.joints,existing,textAt);
        if (drive) edits.push(...removeRow(entry.motors,drive,textAt));
        return edits;
    }
    if (!values || (action !== 'add' && action !== 'update') || Boolean(existing) !== (action === 'update') ||
        (action === 'add' && !/^[a-zA-Z_][a-zA-Z_0-9-]{0,95}$/.test(id)))
        throw Error('Use a unique joint ID or select a declared joint.');
    if (motor !== null && (!motor || !entry.motors?.kind)) throw Error('Choose a valid motor.');
    validate(entry,values,motor);
    const edits = [];
    if (existing) edits.push(...changes(existing,values,['kind','first','second',...axes,'min','max'],entry.joints.variant));
    else additions.joints.push(jointRecord(entry.joints,id,values));
    if (motor && drive) edits.push(...changes(drive,motor,motors));
    else if (motor) additions.motors.push(motorRecord(entry.motors,id,motor));
    else if (drive) edits.push(...removeRow(entry.motors,drive,textAt));
    return edits;
}

function guardBody(entry,id,mode) {
    for (const {fields:f} of uses(entry,new Set([id]))) {
        if (!mode) throw Error('Remove the attached joints first.');
        const peer = f.first.value === id ? f.second.value : f.first.value;
        if (mode === 'Fixed' && unique(entry.bodies,peer)?.fields.mode.value === 'Fixed')
            throw Error('A joint requires at least one dynamic body.');
    }
}

// Handle group removal once per edge. Copy only complete, internal edges.
function placements(entry,message,additions,textAt,names) {
    const ids = message.ids ?? [message.id];
    const affected = uses(entry,new Set(ids));
    if (affected.length && entry.motors === null) throw Error('Edit calculated motors in source.');
    const edits = [];
    function literal(row) {
        const out = {};
        for (const [k,f] of Object.entries(row.fields)) {
            if (f.value == null || f.comment) throw Error('Copy computed or annotated joints in source.');
            out[k] = axes.includes(k) ? f.value.map(axis => axis.value) : f.value;
        }
        return out;
    }
    for (const {fields} of affected) {
        const id = fields.id.value;
        if (message.type === 'remove') {
            edits.push(...plan(entry,{id,action:'remove'},additions,textAt));
        } else if (ids.includes(fields.first.value) && ids.includes(fields.second.value)) {
            const newId = message.name + '-' + id;
            if (unique(entry.joints,newId)) throw Error('Choose a new prefix for the copied joints.');
            const v = literal({fields});
            v.first = names[ids.indexOf(v.first)];
            v.second = names[ids.indexOf(v.second)];
            additions.joints.push(jointRecord(entry.joints,newId,v));
            const motor = unique(entry.motors,id);
            if (motor) additions.motors.push(motorRecord(entry.motors,newId,literal(motor)));
        }
    }
    return edits;
}
module.exports = {plan,guardBody,placements};
