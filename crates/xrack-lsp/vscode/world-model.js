// Compile an inspection adapter into a private scene copy. Application
// payload strings never cross the preview protocol.
function inspectionSource(source, entry, offset) {
    if (/\bxrack-world-snapshot\b|\bXrackWorld(?:Report|Part)\b/.test(source))
        throw Error('A reserved preview name is already in use.');
    const owner = entry.id;
    if (!/^[A-Za-z_][A-Za-z0-9_-]*$/.test(owner)) throw Error('Invalid world ID.');
    const method = [
        '',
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
        '                center: live.active ? live.center : item.pose.center,',
        '                position: live.active ? live.position : item.pose.position });',
        '        }',
        '        XrackWorldReport { room: ' + owner + '.room, visit: ' + owner + '.visit, rows: rows }',
        '    }',
        '',
    ].join('\n');
    const schema = [
        '',
        'struct XrackWorldPart { id:string, part:string, kind:string, prefab:string, parent:int,',
        '   scope:string, home:string, slot:int, ticket:int, removed:bool, value:int, center:point2d, position:point3d }',
        'struct XrackWorldReport { room:string, visit:int, rows:[XrackWorldPart] }',
        '',
    ].join('\n');
    return source.slice(0, offset) + method + source.slice(offset) + schema;
}

function definition(entry, id, part, placement, runtimePrefab) {
    const origin = entry.placements.find(row => row.name === id);
    if (placement) return origin && {uri: entry.scene, range: origin.range};
    const asset = entry.prefabs.find(row => row.name === (origin?.prefab ?? runtimePrefab));
    const selected = asset?.parts.find(row => row.name === part);
    if (selected) return {uri: entry.library, range: selected.range};
}

module.exports = {
    inspectionSource,
    definition
};
