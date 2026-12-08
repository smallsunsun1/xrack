const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const { existsSync } = require('node:fs');
const Module = require('node:module');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { pathToFileURL } = require('node:url');
const { convertTiledStage, writeTiledStageBundle } = require('./tiled-stage');

const example = path.resolve(__dirname, '../../../examples/beacon-relay');
const fixture = path.join(example, 'tiled-stage.tmj');
const multiFixture = path.join(example, 'tiled-multi.tmj');
const nativeFixture = path.join(example, 'tiled-native.tmx');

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
            assert.equal(id, 'xrack.importTiledStage');
            execute = handler;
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
