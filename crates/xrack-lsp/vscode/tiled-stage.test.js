const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const { existsSync } = require('node:fs');
const { execFile } = require('node:child_process');
const Module = require('node:module');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { promisify } = require('node:util');
const { pathToFileURL } = require('node:url');
const { convertTiledStage, platformMapFile, reimportTiledPlatformer, tiledPlatformerSource, writeTiledStageBundle } = require('./tiled-stage');

const example = path.resolve(__dirname, '../../../examples/beacon-relay');
const fixture = path.join(example, 'tiled-stage.tmj');
const multiFixture = path.join(example, 'tiled-multi.tmj');
const nativeFixture = path.join(example, 'tiled-native.tmx');
const platformFixture = path.join(example, 'tiled-platformer.tmx');
const platformObjects = path.join(example, 'tiled-platformer-objects.tmx');

function compilerPath() {
    const executable = process.platform === 'win32' ? 'xrackc.exe' : 'xrackc';
    const runfile = path.resolve(__dirname, '../../xrack-compiler', executable);
    return process.env.XRACKC || (existsSync(runfile) ? runfile
        : path.resolve(__dirname, '../../../bazel-bin/crates/xrack-compiler', executable));
}

test('converts layers, external atlas, gzip cells, and markers exactly', async () => {
    const result = await convertTiledStage(fixture);
    assert.equal(result.stage, await fs.readFile(path.join(example, 'tiled-stage.xrstage'), 'utf8'));
    assert.match(result.stage, /\[layer decals below\]\n/);
    assert.match(result.stage, /0@6 1@2/);
    assert.match(result.stage, /\[layer canopy above\]\n/);
    assert.match(result.stage, /2@7/);
    assert.match(result.stage, /pickup cell-pack 3 2 battery/);
    assert.deepEqual(result.image, await fs.readFile(path.join(example, 'rover-atlas.png')));
});

test('imports a TMX platformer with a TSX deck and both slope directions', async () => {
    const result = await convertTiledStage(platformFixture, undefined, compilerPath());
    assert.equal(result.columns, 12);
    assert.deepEqual(result.platformer, { entry: { x: 60, y: 144 }, exit: { x: 420, y: 144 }, objects: [] });
    assert.deepEqual([result.terrain[28], result.terrain[51], result.terrain[54]], [2, 3, 4]);
    assert.deepEqual(result.artwork.map(layer => layer.name), ['Ground']);
    assert.deepEqual([result.artwork[0].frames[51], result.artwork[0].frames[54]], [2, 2]);
    assert.deepEqual([result.artwork[0].transforms[51], result.artwork[0].transforms[54]], [0, 1]);
    assert.deepEqual(result.image, await fs.readFile(path.join(example, 'platform-tiles.png')));
    const temp = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-platformer-test-'));
    try {
        const filename = await writeTiledStageBundle(platformFixture, temp, undefined, compilerPath());
        const entry = await fs.readFile(filename, 'utf8');
        const directory = path.dirname(filename);
        const terrain = await fs.readFile(path.join(directory, platformMapFile), 'utf8');
        assert.match(entry, /ImportedPlatformStage inherits TiledPlatformMap/);
        assert.match(terrain, /entry: Point2D.new\(60px, 144px\)/);
        assert.match(terrain, /artwork: \[/);
        assert.deepEqual((await fs.readdir(directory)).sort(),
            ['.xrack-tiled.json', 'atlas.png', 'stage.xr', platformMapFile]);
        assert.equal(await tiledPlatformerSource(directory), platformFixture);
    } finally {
        await fs.rm(temp, { recursive: true, force: true });
    }
});

test('validates platformer collision transforms and point markers in drafts', async () => {
    const original = await fs.readFile(platformFixture, 'utf8');
    const convert = text => convertTiledStage(platformFixture, text, compilerPath());
    const diagonalFlip = await convert(original.replaceAll('2147483651', '536870915'));
    assert.equal(diagonalFlip.terrain[54], 3);
    assert.equal(diagonalFlip.artwork[0].transforms[54], 4);
    await assert.rejects(convert(original.replaceAll('2147483651', '1073741827')), /ceiling-facing triangle/);
    await assert.rejects(convert(original.replaceAll('0,0,0,0,2,2,0,0,0,0,0,0', '0,0,0,0,1073741826,2,0,0,0,0,0,0')),
        /one-way face at the top/);
    await assert.rejects(convert(original.replace('type="exit"', 'type="entry"')), /one "entry" point/);
    await assert.rejects(convert(original.replace('x="420"', 'x="999"')), /must be a point inside the map/);
});

test('imports stable checkpoint and pickup IDs and only rectangular hazards', async () => {
    const result = await convertTiledStage(platformObjects, undefined, compilerPath());
    assert.deepEqual(result.platformer.objects.map(object => [object.id, object.kind, object.tag]), [
        ['amber', 'Pickup', 'cell'], ['Cache', 'Checkpoint', ''], ['Breach', 'Hazard', ''], ['jade', 'Pickup', ''],
    ]);
    assert.deepEqual(result.platformer.objects[2], {
        id: 'Breach', tag: '', kind: 'Hazard', x: 311, y: 144, width: 20, height: 16,
    });
    const source = await fs.readFile(platformObjects, 'utf8');
    const convert = text => convertTiledStage(platformObjects, text, compilerPath());
    await assert.rejects(convert(source.replace('name="Cache"', 'name="amber"')), /unique name or object ID/);
    await assert.rejects(convert(source.replace('width="20" height="16"/>', 'width="20" height="16"><ellipse/></object>')),
        /must be an unrotated rectangle/);
    await assert.rejects(convert(source.replace('width="20" height="16"', 'width="20" height="16" rotation="30"')),
        /must be an unrotated rectangle/);
});

test('normalizes a collision-only Tiled JSON platformer without an atlas', async () => {
    const metadata = (name, value) => [{ name, type: 'string', value }];
    const map = {
        orientation: 'orthogonal', width: 6, height: 2, tilewidth: 40, tileheight: 32,
        properties: metadata('xr_mode', 'platformer'),
        tilesets: [{
            firstgid: 13, tilecount: 5,
            tiles: ['one-way', 'rise-left', 'rise-right', 'none'].map((shape, id) => ({
                id, properties: metadata('xr_collision', shape),
            })),
        }],
        layers: [
            { name: 'Collision', type: 'tilelayer', width: 6, height: 2,
                data: [0, 0, 0, 0, 0, 0, 17, 13, 14, 15, 16, 17] },
            { name: 'Points', type: 'objectgroup', objects: [
                { class: 'entry', point: true, x: 20, y: 32 },
                { class: 'exit', point: true, x: 220, y: 32 },
            ] },
        ],
    };
    const converted = await convertTiledStage('platformer.tmj', JSON.stringify(map));
    assert.deepEqual(converted.terrain, [-1, -1, -1, -1, -1, -1, 1, 2, 4, 3, -1, 1]);
    assert.deepEqual(converted.artwork, []);
    assert.equal(converted.atlas, undefined);
});

test('reimports a platformer draft without overwriting the application or an older atlas', async () => {
    const temp = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-platformer-reimport-'));
    const source = await fs.readFile(platformFixture, 'utf8');
    try {
        const entry = await writeTiledStageBundle(platformFixture, temp, undefined, compilerPath());
        const directory = path.dirname(entry);
        const map = path.join(directory, platformMapFile);
        const original = await fs.readFile(map, 'utf8');
        const atlas = await fs.readFile(path.join(directory, 'atlas.png'));
        const custom = (await fs.readFile(entry, 'utf8')).replace('{}', '{ stage-heading: "My platformer"; }');
        await fs.writeFile(entry, custom);
        const edited = source.replace('x="420"', 'x="380"');
        assert.equal(await reimportTiledPlatformer(platformFixture, directory, edited, compilerPath()), entry);
        const refreshed = await fs.readFile(map, 'utf8');
        assert.notEqual(refreshed, original);
        assert.match(refreshed, /exit: Point2D.new\(380px, 144px\)/);
        assert.equal(await fs.readFile(entry, 'utf8'), custom);
        assert.deepEqual(await fs.readFile(path.join(directory, 'atlas.png')), atlas);
        const revision = refreshed.match(/@image-url\("(atlas-[0-9a-f]+\.png)"\)/)?.[1];
        assert(revision);
        assert.deepEqual(await fs.readFile(path.join(directory, revision)), atlas);

        await assert.rejects(reimportTiledPlatformer(platformFixture, directory,
            edited.replaceAll('2147483651', '1073741827'), compilerPath()), /ceiling-facing triangle/);
        assert.equal(await fs.readFile(map, 'utf8'), refreshed);
        await fs.appendFile(map, '// handwritten\n');
        await assert.rejects(reimportTiledPlatformer(platformFixture, directory, source, compilerPath()),
            /terrain.generated.xr was edited/);
        assert.equal(await fs.readFile(map, 'utf8'), refreshed + '// handwritten\n');
        assert.equal(await fs.readFile(entry, 'utf8'), custom);
    } finally {
        await fs.rm(temp, { recursive: true, force: true });
    }
});

test('allows SDK search paths only for declared compiler inputs', async () => {
    const temp = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-declared-sdk-'));
    try {
        const sdk = path.join(temp, 'sdk');
        const module = path.join(sdk, 'xrack', 'ui', 'demo.xr');
        await fs.mkdir(path.dirname(module), { recursive: true });
        await fs.writeFile(module, 'export component Panel inherits Rectangle {}\n');
        const entry = path.join(temp, 'stage.xr');
        await fs.writeFile(entry, 'import { Panel } from "xrack/ui/demo.xr"; export component Demo inherits Window { Panel {} }\n');
        const check = (...args) => promisify(execFile)(compilerPath(), ['--check', '--restrict-sources', ...args, entry], {
            env: { ...process.env, XRACK_IMPORT_PATH: sdk },
        });
        await check('--source', module);
        await assert.rejects(check(), error => error.stderr.includes('xrack/ui/demo.xr'));
    } finally {
        await fs.rm(temp, { recursive: true, force: true });
    }
});

test('imports a switch targeting a door and reserves the door tile', async () => {
    const map = {
        orientation: 'orthogonal', width: 5, height: 1, tilewidth: 16, tileheight: 16, tilesets: [],
        layers: [{ type: 'objectgroup', name: 'markers', objects: [
            { id: 1, class: 'door', name: 'gate', point: true, x: 40, y: 8 },
            { id: 2, class: 'switch', name: 'plate', point: true, x: 24, y: 8,
                properties: [{ name: 'target', type: 'string', value: 'gate' }] },
        ] }],
    };
    const { stage } = await convertTiledStage(fixture, JSON.stringify(map), compilerPath());
    assert.equal(stage, 'S . . . G\n[markers]\ndoor gate 2 0\nswitch plate 1 0 gate');
    map.layers[0].objects[1].x = 56;
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(map), compilerPath()),
        /objective is unreachable with the authored switches and portals/);
    map.layers[0].objects.push({ id: 3, class: 'entry', point: true, x: 40, y: 8 });
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(map), compilerPath()), /away from the entry and exit/);
});

test('uses the shared route checker for Tiled one-way portal puzzles', async () => {
    const point = (id, kind, name, cell, target) => ({
        id, class: kind, name, point: true, x: cell * 16 + 8, y: 8,
        properties: target ? [{ name: 'target', type: 'string', value: target }] : [],
    });
    const objects = [
        point(1, 'entry', 'start', 1), point(2, 'exit', 'finish', 10),
        point(3, 'portal', 'left', 0, 'unlock'), point(4, 'portal', 'right', 2, 'passage'),
        point(5, 'waypoint', 'unlock', 4), point(6, 'switch', 'latch', 4, 'gate'),
        point(7, 'waypoint', 'passage', 7), point(8, 'door', 'gate', 9), point(9, 'waypoint', 'home', 1),
    ];
    const map = {
        orientation: 'orthogonal', width: 11, height: 1, tilewidth: 16, tileheight: 16, tilesets: [],
        layers: [
            { type: 'tilelayer', name: 'collision', width: 11, height: 1, data: [0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0] },
            { type: 'objectgroup', name: 'markers', objects },
        ],
    };
    const convert = () => convertTiledStage(fixture, JSON.stringify(map), compilerPath());
    await assert.rejects(convert(), /objective is unreachable with the authored switches and portals/);
    objects.push(point(10, 'portal', 'return', 5, 'home'));
    assert.match((await convert()).stage, /portal return 5 0 home/);
});

test('maps every orientation from the Tiled coordinate order', async () => {
    const map = JSON.parse(await fs.readFile(fixture, 'utf8'));
    const layer = map.layers[1];
    delete layer.encoding;
    delete layer.compression;
    layer.data = [
        0, 0x80000000, 0x40000000, 0xc0000000, 0x20000000, 0xa0000000, 0x60000000, 0xe0000000,
    ].map(flags => flags + 1).concat(new Array(27).fill(0));
    const { stage } = await convertTiledStage(fixture, JSON.stringify(map));
    const art = stage.split('[layer decals below]\n')[1].split(/\s+/);
    assert.deepEqual(art.slice(0, 8), ['0', '0@1', '0@2', '0@3', '0@4', '0@6', '0@5', '0@7']);
});

test('converts named Tiled portals and reports broken links', async () => {
    const map = JSON.parse(await fs.readFile(fixture, 'utf8'));
    const objects = map.layers.find(layer => layer.type === 'objectgroup').objects;
    const target = { id: 91, class: 'waypoint', name: 'landing', point: true, x: 4 * 16 + 8, y: 2 * 16 + 8 };
    const portal = { id: 90, class: 'portal', name: 'hatch', point: true, x: 2 * 16 + 8, y: 2 * 16 + 8,
        properties: [{ name: 'target', type: 'string', value: 'landing' }] };
    objects.push(portal, target);
    const { stage } = await convertTiledStage(fixture, JSON.stringify(map));
    assert.match(stage, /portal hatch 2 2 landing/);
    assert.match(stage, /waypoint landing 4 2/);
    objects.pop();
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(map)), /needs a portal or waypoint target/);
});

test('imports a directed portal between isolated rooms and infers the correct entry', async () => {
    const map = {
        orientation: 'orthogonal', width: 5, height: 1, tilewidth: 16, tileheight: 16, tilesets: [],
        layers: [
            { type: 'tilelayer', name: 'collision', width: 5, height: 1, data: [0, 0, 1, 0, 0] },
            { type: 'objectgroup', name: 'markers', objects: [
                { id: 1, class: 'portal', name: 'door', point: true, x: 24, y: 8,
                    properties: [{ name: 'target', type: 'string', value: 'landing' }] },
                { id: 2, class: 'waypoint', name: 'landing', point: true, x: 56, y: 8 },
                { id: 3, class: 'exit', point: true, x: 72, y: 8 },
            ] },
        ],
    };
    const { stage } = await convertTiledStage(fixture, JSON.stringify(map));
    assert.equal(stage, 'S . # . G\n[markers]\nportal door 1 0 landing\nwaypoint landing 3 0');
    map.layers[1].objects.push({ id: 4, class: 'entry', point: true, x: 56, y: 8 });
    map.layers[1].objects[2].x = 8;
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(map)), /connected entry and exit/);
});

test('imports checkpoint point objects and rejects overlapping checkpoints', async () => {
    const map = JSON.parse(await fs.readFile(fixture, 'utf8'));
    const objects = map.layers.find(layer => layer.type === 'objectgroup').objects;
    const checkpoint = { id: 100, class: 'checkpoint', name: 'dock', point: true, x: 3 * 16 + 8, y: 2 * 16 + 8,
        properties: [{ name: 'tag', type: 'string', value: 'relay' }] };
    objects.push(checkpoint);
    const { stage } = await convertTiledStage(fixture, JSON.stringify(map));
    assert.match(stage, /checkpoint dock 3 2 relay/);
    objects.push({ ...checkpoint, id: 101, name: 'second' });
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(map)), /More than one checkpoint/);
});

test('packs tiles from different PNGs into one atlas without splitting the layers', async () => {
    const result = await convertTiledStage(multiFixture, undefined, compilerPath());
    assert.equal(result.stage, await fs.readFile(path.join(example, 'tiled-multi.xrstage'), 'utf8'));
    assert.deepEqual(result.image, await fs.readFile(path.join(example, 'tiled-multi-atlas.png')));
    assert.equal(result.atlas.columns, 2);
    assert.equal(result.atlas.rows, 2);
    assert.match(result.stage, /\[layer decals below\]\n\. \. \. \. \. \. \.\n\. \. \. 0@6 2@2 \. \./);
    assert.match(result.stage, /\[layer canopy above\]/);
    assert.match(result.stage, /1@7/);

    const bad = JSON.parse(await fs.readFile(multiFixture, 'utf8'));
    bad.tilesets[1].margin = 2;
    await assert.rejects(convertTiledStage(multiFixture, JSON.stringify(bad), compilerPath()), /frame 2 is outside/);
});

test('imports TMX and external TSX with the same output as Tiled JSON', async () => {
    const expected = await convertTiledStage(multiFixture, undefined, compilerPath());
    const native = await convertTiledStage(nativeFixture, undefined, compilerPath());
    assert.deepEqual(native, expected);

    const map = JSON.parse(await fs.readFile(multiFixture, 'utf8'));
    map.tilesets[0].source = 'tilesets/rover.tsx';
    assert.deepEqual(await convertTiledStage(multiFixture, JSON.stringify(map), compilerPath()), expected);

    const source = await fs.readFile(nativeFixture, 'utf8');
    const xmlTiles = source.replace(/<data encoding="csv">([^<]+)<\/data>/, (_, csv) =>
        '<data>' + csv.trim().split(',').map(id => '<tile gid="' + id.trim() + '"/>').join('') + '</data>');
    assert.deepEqual(await convertTiledStage(nativeFixture, xmlTiles, compilerPath()), expected);
});

test('reports malformed and unsupported Tiled XML with the original filename', async () => {
    const source = await fs.readFile(nativeFixture, 'utf8');
    const convert = text => convertTiledStage(nativeFixture, text, compilerPath());
    await assert.rejects(convert('<map><layer></map>'), /tiled-native\.tmx:.*Invalid Tiled XML/);
    await assert.rejects(convert('<!DOCTYPE map [<!ENTITY sample SYSTEM "file:///unused">]><map>&sample;</map>'),
        /tiled-native\.tmx:.*Invalid Tiled XML/);
    await assert.rejects(convert(source.replace('infinite="0"', 'infinite="1"')), /finite orthogonal/);
    await assert.rejects(convert(source.replace('<objectgroup id="4"', '<objectgroup offsetx="5" id="4"')),
        /Clear the offset of layer "Markers"/);
    await assert.rejects(convert(source.replace('tilesets/rover.tsx', 'https://example.com/rover.tsx')),
        /relative .* path/);
});

test('diagnoses unsupported maps and disconnected exits', async () => {
    const map = JSON.parse(await fs.readFile(fixture, 'utf8'));
    const infinite = { ...map, infinite: true };
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(infinite)), /finite orthogonal/);
    const disconnected = structuredClone(map);
    for (const cell of [10, 17, 24]) disconnected.layers[0].data[cell] = 1;
    disconnected.layers[3].objects = disconnected.layers[3].objects.filter(object => object.class !== 'pickup');
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(disconnected)), /connected entry and exit/);
    const wrongAtlas = { ...map, tilesets: [{ firstgid: 1, source: 'https://example.com/art.tsj' }] };
    await assert.rejects(convertTiledStage(fixture, JSON.stringify(wrongAtlas)), /relative .* path/);
});

test('VS Code imports the open TMX draft and launches its generated entry', async () => {
    const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-tiled-import-'));
    const text = (await fs.readFile(nativeFixture, 'utf8')).replace('battery', '电芯&amp;电池');
    const uri = fsPath => ({ fsPath, scheme: 'file', toString: () => pathToFileURL(fsPath).href });
    const warnings = [];
    let execute;
    let received;
    const vscode = {
        Uri: { file: uri },
        commands: { registerCommand: (id, handler) => {
            if (id === 'xrack.importTiledStage') execute = handler;
            else assert.equal(id, 'xrack.reimportTiledStage');
        } },
        window: {
            showOpenDialog: options => {
                if (options.canSelectFolders) return [uri(directory)];
                assert(options.filters['Tiled maps'].includes('tmx'));
                return [uri(nativeFixture)];
            },
            showTextDocument: () => {},
            showErrorMessage: message => warnings.push(message),
        },
        workspace: {
            textDocuments: [{ uri: uri(nativeFixture), isDirty: true, getText: () => text }],
            openTextDocument: async uri => ({ uri }),
        },
    };
    const original = Module._load;
    let registerTiledImport;
    try {
        Module._load = (id, ...args) => id === 'vscode' ? vscode : original(id, ...args);
        ({ registerTiledImport } = require('./tiled-import'));
    } finally {
        Module._load = original;
    }
    try {
        registerTiledImport({ subscriptions: [], asAbsolutePath: compilerPath },
            document => { received = document.uri.fsPath; });
        await execute();
        assert.deepEqual(warnings, []);
        const generated = path.join(directory, 'tiled-native-xrack');
        assert.equal(received, path.join(generated, 'stage.xr'));
        const output = path.join(generated, 'stage.xrstage');
        const imported = await fs.readFile(output, 'utf8');
        assert.match(imported, /pickup cell-pack 3 2 电芯&电池/);
        const source = await fs.readFile(received, 'utf8');
        const sample = await fs.readFile(path.join(example, 'tiled-play.xr'), 'utf8');
        const multiAtlasEntry = source.replace('xrack/ui/', '../../crates/xrack/ui/')
            .replace('"atlas.png"', '"tiled-multi-atlas.png"').replace('"stage.xrstage"', '"tiled-multi.xrstage"')
            .replace('component ImportedStage', 'component ImportedMultiStage');
        const [moduleImport, component] = multiAtlasEntry.split('\n\n', 2);
        assert(sample.startsWith(moduleImport + '\n') && sample.includes(component));
        await assert.rejects(writeTiledStageBundle(nativeFixture, directory, undefined, compilerPath()), { code: 'EEXIST' });
        assert.equal(await fs.readFile(output, 'utf8'), imported);
    } finally {
        await fs.rm(directory, { recursive: true, force: true });
    }
});
