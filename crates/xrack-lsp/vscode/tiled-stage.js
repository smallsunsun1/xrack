const { constants } = require('node:fs');
const { execFile } = require('node:child_process');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { promisify } = require('node:util');
const { gunzipSync, inflateSync } = require('node:zlib');

const maxMapBytes = 2 * 1024 * 1024;
const maxAtlasBytes = 16 * 1024 * 1024;
const maxCells = 4096;
const maxAtlasSide = 4096;
const horizontal = 0x80000000;
const vertical = 0x40000000;
const diagonal = 0x20000000;
const gidMask = 0x0fffffff;

function requireFormat(condition, message) {
    if (!condition) throw new Error(message);
}

function unsigned(value, limit) {
    return Number.isSafeInteger(value) && value >= 0 && value <= limit;
}

function slug(name, fallback) {
    return name.replace(/[^A-Za-z0-9_-]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 48) || fallback;
}

async function readFile(filename, maxBytes) {
    const file = await fs.open(filename, constants.O_RDONLY | constants.O_NONBLOCK);
    try {
        const info = await file.stat();
        requireFormat(info.isFile() && info.size <= maxBytes,
            path.basename(filename) + ' must be a regular file within the import size limit.');
        const bytes = Buffer.alloc(Math.min(info.size + 1, maxBytes + 1));
        let offset = 0;
        while (offset < bytes.length) {
            const { bytesRead } = await file.read(bytes, offset, bytes.length - offset, offset);
            if (!bytesRead) break;
            offset += bytesRead;
        }
        requireFormat(offset <= info.size, path.basename(filename) + ' changed while it was being imported.');
        return bytes.subarray(0, offset);
    } finally {
        await file.close();
    }
}

function decodeJson(contents, filename) {
    try {
        const text = typeof contents === 'string' ? contents : new TextDecoder('utf-8', { fatal: true }).decode(contents);
        requireFormat(Buffer.byteLength(text) <= maxMapBytes, 'JSON exceeds the import size limit.');
        return JSON.parse(text.replace(/^\uFEFF/, ''));
    } catch (error) {
        throw new Error(path.basename(filename) + ': ' + error.message);
    }
}

async function runTiledCompiler(compiler, args, action) {
    try {
        return (await promisify(execFile)(compiler, args,
            { windowsHide: true, timeout: 60000, maxBuffer: maxMapBytes })).stdout;
    } catch (error) {
        throw new Error(error.code === 'ENOENT'
            ? action + ' needs xrackc. Set XRACKC or use the bundled compiler.'
            : error.stderr?.trim() || error.message);
    }
}

async function decodeTiled(contents, filename, compiler) {
    const extension = path.extname(filename).toLowerCase();
    if (extension !== '.tmx' && extension !== '.tsx') return decodeJson(contents, filename);
    requireFormat(Buffer.byteLength(contents) <= maxMapBytes,
        path.basename(filename) + ': XML exceeds the import size limit.');
    const temp = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-tiled-xml-'));
    try {
        const input = path.join(temp, 'input' + extension);
        await fs.writeFile(input, contents);
        const json = await runTiledCompiler(compiler, ['--emit', 'tiled-xml', input], 'Reading Tiled XML')
            .catch(error => { throw new Error(path.basename(filename) + ': ' + error.message); });
        return decodeJson(json, filename);
    } finally {
        await fs.rm(temp, { recursive: true, force: true });
    }
}

function referencedPath(filename, relative, extensions) {
    requireFormat(typeof relative === 'string' && relative.length > 0 && !path.isAbsolute(relative)
        && !relative.includes(':') && !relative.includes('\\') && !relative.includes('\0')
        && extensions.includes(path.extname(relative).toLowerCase()),
    'Expected a relative ' + extensions.join(' or ') + ' path referenced from ' + path.basename(filename) + '.');
    return path.resolve(path.dirname(filename), relative);
}

function layerData(layer, columns, rows) {
    const size = columns * rows;
    requireFormat(layer.width === columns && layer.height === rows && !layer.chunks,
        'Tile layer "' + layer.name + '" must cover the finite map.');
    let tiles = layer.data;
    if (typeof tiles === 'string' && layer.encoding === 'base64') {
        const encoded = tiles.replace(/\s/g, '');
        requireFormat(encoded.length % 4 === 0 && /^[A-Za-z0-9+/]*={0,2}$/.test(encoded),
            'Invalid base64 in tile layer "' + layer.name + '".');
        let bytes = Buffer.from(encoded, 'base64');
        if (layer.compression === 'gzip') bytes = gunzipSync(bytes, { maxOutputLength: size * 4 });
        else if (layer.compression === 'zlib') bytes = inflateSync(bytes, { maxOutputLength: size * 4 });
        else requireFormat(!layer.compression, 'Use CSV, uncompressed base64, gzip or zlib for "' + layer.name + '".');
        requireFormat(bytes.length === size * 4, 'Invalid tile data length in "' + layer.name + '".');
        tiles = Array.from({ length: size }, (_, index) => bytes.readUInt32LE(index * 4));
    }
    requireFormat(Array.isArray(tiles) && tiles.length === size && tiles.every(tile => unsigned(tile, 0xffffffff)),
        'Invalid global tile IDs in "' + layer.name + '".');
    return tiles;
}

function tileTransform(tile) {
    const x = (tile & horizontal) !== 0;
    const y = (tile & vertical) !== 0;
    // Tiled applies the diagonal before the flips. XRack maps the destination
    // back into the source atlas, so transposing exchanges the flip axes.
    if (tile & diagonal) return 4 | (y ? 1 : 0) | (x ? 2 : 0);
    return (x ? 1 : 0) | (y ? 2 : 0);
}

async function readTilesets(map, filename, compiler) {
    const sets = await Promise.all((map.tilesets ?? []).map(async entry => {
        requireFormat(entry && unsigned(entry.firstgid, gidMask) && entry.firstgid > 0, 'Invalid tileset firstgid.');
        const source = entry.source ? referencedPath(filename, entry.source, ['.tsx', '.tsj', '.json']) : filename;
        const data = entry.source ? await decodeTiled(await readFile(source, maxMapBytes), source, compiler) : entry;
        requireFormat(data && unsigned(data.tilecount, gidMask) && data.tilecount > 0
            && entry.firstgid + data.tilecount <= gidMask + 1, 'Invalid tile count in ' + path.basename(source) + '.');
        const animated = new Set((data.tiles ?? []).filter(tile => tile.animation?.length).map(tile => tile.id));
        return { first: entry.firstgid, last: entry.firstgid + data.tilecount - 1, source, data, animated };
    }));
    sets.sort((left, right) => left.first - right.first);
    requireFormat(!sets.some((set, index) => index > 0 && set.first <= sets[index - 1].last), 'Overlapping tileset IDs.');
    return sets;
}

function atlasDescriptor(set) {
    const { data, source } = set;
    const margin = data.margin ?? 0;
    const spacing = data.spacing ?? 0;
    requireFormat(unsigned(data.columns, 4096) && data.columns > 0 && data.tilecount <= 4096
        && unsigned(data.tilewidth, 8192) && data.tilewidth > 0
        && unsigned(data.tileheight, 8192) && data.tileheight > 0
        && unsigned(spacing, 8192) && unsigned(margin, 8192)
        && !(data.tileoffset?.x || data.tileoffset?.y) && !data.transparentcolor,
    'Visible layers need a grid-based PNG tileset with at most 4096 frames and no tile offset or color key.');
    const rows = Math.ceil(data.tilecount / data.columns);
    return {
        path: referencedPath(source, data.image, ['.png']),
        columns: data.columns, rows, margin, spacing,
        tileWidth: data.tilewidth, tileHeight: data.tileheight,
        width: data.columns * data.tilewidth + (data.columns - 1) * spacing,
        height: rows * data.tileheight + (rows - 1) * spacing,
    };
}

function property(owner, name) {
    return owner.properties?.find(entry => entry.name === name)?.value;
}

function reachedCells(walls, columns, start) {
    const seen = new Set([start]);
    const open = [start];
    for (let index = 0; index < open.length; index += 1) {
        const cell = open[index];
        for (const next of [cell - columns, cell + columns,
            cell % columns ? cell - 1 : -1, cell % columns + 1 < columns ? cell + 1 : -1]) {
            if (walls[next] === false && !seen.has(next)) {
                seen.add(next);
                open.push(next);
            }
        }
    }
    return seen;
}

function stageMarkers(objects, walls, columns, rows, tileWidth, tileHeight) {
    const markers = [];
    const ids = new Set();
    let entry = -1;
    let exit = -1;
    for (const object of objects) {
        const kind = object.class || object.type || object.name?.toLowerCase();
        if (!['entry', 'entrance', 'exit', 'spawn', 'pickup', 'trigger', 'waypoint'].includes(kind)) continue;
        const label = object.name || '#' + object.id;
        requireFormat(object.point === true && Number.isFinite(object.x) && Number.isFinite(object.y),
            'Marker "' + label + '" must be a point object.');
        const column = Math.floor(object.x / tileWidth);
        const row = Math.floor(object.y / tileHeight);
        const cell = row * columns + column;
        requireFormat(column >= 0 && column < columns && row >= 0 && row < rows && !walls[cell],
            'Marker "' + label + '" must be on a walkable tile.');
        if (kind === 'exit') {
            requireFormat(exit < 0, 'The map can have one exit point.');
            exit = cell;
        } else if (kind === 'entry' || kind === 'entrance') {
            requireFormat(entry < 0, 'The map can have one entry point.');
            entry = cell;
        } else {
            const id = object.name || kind + '-' + object.id;
            const tag = property(object, 'tag') ?? '';
            requireFormat(/^[^\s\u0000]{1,64}$/u.test(id) && typeof tag === 'string' && /^[^\s\u0000]{0,64}$/u.test(tag),
                'Marker "' + label + '" needs a name and optional tag without spaces.');
            requireFormat(!ids.has(id) && markers.length < 256, 'Duplicate marker or more than 256 markers: ' + id + '.');
            ids.add(id);
            markers.push([kind, id, column, row, tag].filter(word => word !== '').join(' '));
        }
    }
    if (entry < 0) {
        const component = exit < 0 ? null : reachedCells(walls, columns, exit);
        entry = walls.findIndex((wall, index) => !wall && index !== exit && (!component || component.has(index)));
    }
    const reachable = entry < 0 ? new Set() : reachedCells(walls, columns, entry);
    if (exit < 0) exit = walls.findLastIndex((wall, index) => !wall && index !== entry && reachable.has(index));
    requireFormat(entry >= 0 && exit >= 0 && entry !== exit && reachable.has(exit), 'The stage needs distinct connected entry and exit tiles.');
    return { entry, exit, markers };
}

async function buildArtworkAtlas(usedTiles, compiler) {
    const frames = new Map();
    const first = usedTiles.values().next().value?.atlas;
    if (!first) return { frames };
    const fields = Object.keys(first);
    const singleAtlas = [...usedTiles.values()].every(({ atlas }) =>
        fields.every(field => atlas[field] === first[field]));
    if (singleAtlas) {
        for (const [gid, { frame }] of usedTiles) frames.set(gid, frame);
        const image = await readFile(first.path, maxAtlasBytes);
        requireFormat(image.length >= 24 && image.subarray(0, 8).equals(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]))
            && image.toString('ascii', 12, 16) === 'IHDR'
            && image.readUInt32BE(16) >= first.margin + first.width
            && image.readUInt32BE(20) >= first.margin + first.height,
        'The art atlas PNG is smaller than the tileset grid or is invalid.');
        return { atlas: first, frames, image };
    }

    const { tileWidth, tileHeight } = first;
    const sources = new Map();
    const unique = new Map();
    for (const [gid, { atlas, frame }] of [...usedTiles].sort(([left], [right]) => left - right)) {
        requireFormat(atlas.tileWidth === tileWidth && atlas.tileHeight === tileHeight,
            'Artwork atlases must use the same tile dimensions to pack their pixels together.');
        const x = atlas.margin + frame % atlas.columns * (tileWidth + atlas.spacing);
        const y = atlas.margin + Math.floor(frame / atlas.columns) * (tileHeight + atlas.spacing);
        const key = JSON.stringify([atlas.path, x, y]);
        if (!unique.has(key)) {
            unique.set(key, unique.size);
            if (!sources.has(atlas.path)) sources.set(atlas.path, []);
            sources.get(atlas.path).push({ frame: unique.get(key), x, y });
        }
        frames.set(gid, unique.get(key));
    }
    const maxColumns = Math.floor(maxAtlasSide / tileWidth);
    const maxRows = Math.floor(maxAtlasSide / tileHeight);
    requireFormat(unique.size <= 4096 && unique.size <= maxColumns * maxRows,
        'The used tiles do not fit in a single 4096-pixel XRack atlas.');
    const preferred = Math.ceil(Math.sqrt(unique.size * tileHeight / tileWidth));
    const columns = Math.max(Math.ceil(unique.size / maxRows), Math.min(preferred, maxColumns, unique.size));
    const rows = Math.ceil(unique.size / columns);
    const atlas = {
        columns, rows, spacing: 0, margin: 0,
        width: columns * tileWidth, height: rows * tileHeight,
    };
    const manifest = {
        tile_width: tileWidth, tile_height: tileHeight, columns, rows,
        sources: [...sources].map(([path, tiles]) => ({ path, tiles })),
    };
    const temp = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-tiled-atlas-'));
    try {
        const input = path.join(temp, 'tiles.json');
        const output = path.join(temp, 'atlas.png');
        await fs.writeFile(input, JSON.stringify(manifest));
        await runTiledCompiler(compiler, ['--emit', 'tile-atlas', input, '-o', output], 'Packing PNG atlases');
        return { atlas, frames, image: await readFile(output, maxAtlasBytes) };
    } finally {
        await fs.rm(temp, { recursive: true, force: true });
    }
}

async function convertTiledStage(filename, text, compiler = process.env.XRACKC || 'xrackc') {
    const map = await decodeTiled(text ?? await readFile(filename, maxMapBytes), filename, compiler);
    requireFormat(map?.orientation === 'orthogonal' && !map.infinite, 'Choose a finite orthogonal Tiled map.');
    const { width, height, tilewidth, tileheight } = map;
    requireFormat(unsigned(width, maxCells) && unsigned(height, maxCells) && width > 0 && height > 0
        && width * height <= maxCells && unsigned(tilewidth, 8192) && tilewidth > 0
        && unsigned(tileheight, 8192) && tileheight > 0, 'The map needs positive tile dimensions and at most 4096 cells.');
    requireFormat(Array.isArray(map.layers) && map.layers.length <= 64
        && Array.isArray(map.tilesets) && map.tilesets.length <= 32, 'Invalid layer or tileset list.');
    const sets = await readTilesets(map, filename, compiler);
    let walls = new Array(width * height).fill(false);
    let hasCollision = false;
    const objects = [];
    const layers = [];
    const names = new Set();
    const atlases = new Map();
    const usedTiles = new Map();

    for (const layer of map.layers) {
        requireFormat(layer && typeof layer.name === 'string', 'Every map layer needs a name.');
        const collision = property(layer, 'xr_role') === 'collision' || layer.name.toLowerCase() === 'collision';
        if (!collision && layer.visible === false) continue;
        requireFormat(layer.type === 'tilelayer' || layer.type === 'objectgroup', 'Unsupported visible layer "' + layer.name + '".');
        requireFormat(!(layer.x || layer.y || layer.offsetx || layer.offsety), 'Clear the offset of layer "' + layer.name + '".');
        if (layer.type === 'objectgroup') {
            requireFormat(!collision && Array.isArray(layer.objects), 'Collision must be a tile layer.');
            requireFormat(objects.length + layer.objects.length <= 4096, 'Too many map objects.');
            objects.push(...layer.objects);
            continue;
        }
        const tiles = layerData(layer, width, height);
        if (collision) {
            requireFormat(!hasCollision, 'Use a single collision tile layer.');
            walls = tiles.map(tile => (tile & gidMask) !== 0);
            hasCollision = true;
            continue;
        }
        requireFormat((layer.opacity ?? 1) === 1 && (layer.parallaxx ?? 1) === 1
            && (layer.parallaxy ?? 1) === 1 && !layer.tintcolor && (!layer.mode || layer.mode === 'normal'),
        'Layer "' + layer.name + '" uses opacity, tint, parallax or a blend mode. Use the normal layer settings.');
        requireFormat(layers.length < 8, 'A stage supports at most eight artwork layers.');
        const plane = property(layer, 'xr_plane') ?? 'below';
        requireFormat(plane === 'below' || plane === 'above', 'Set xr_plane to below or above on "' + layer.name + '".');
        let name = slug(layer.name, 'art');
        if (names.has(name)) {
            let suffix = 2;
            while (names.has(name + '-' + suffix)) suffix += 1;
            name += '-' + suffix;
        }
        names.add(name);
        for (const tile of tiles) {
            const gid = tile & gidMask;
            if (!gid || usedTiles.has(gid)) continue;
            const set = sets.find(candidate => gid >= candidate.first && gid <= candidate.last);
            requireFormat(set, 'Artwork uses unknown tile ID ' + gid + '.');
            if (!atlases.has(set)) atlases.set(set, atlasDescriptor(set));
            const frame = gid - set.first;
            requireFormat(!set.animated.has(frame),
                'Artwork tile ' + gid + ' is animated. Choose a static frame for this stage.');
            usedTiles.set(gid, { atlas: atlases.get(set), frame });
        }
        layers.push({ name, plane, tiles });
    }
    const { entry, exit, markers } = stageMarkers(objects, walls, width, height, tilewidth, tileheight);
    const base = rowsOf(walls.map((wall, index) => index === entry ? 'S' : index === exit ? 'G' : wall ? '#' : '.'), width);
    const { atlas, frames, image } = await buildArtworkAtlas(usedTiles, compiler);
    const artwork = layers.map(({ name, plane, tiles }) => {
        const cells = tiles.map(tile => {
            const frame = frames.get(tile & gidMask);
            const transform = tileTransform(tile);
            return frame === undefined ? '.' : transform ? frame + '@' + transform : String(frame);
        });
        return '[layer ' + name + ' ' + plane + ']\n' + rowsOf(cells, width);
    });
    const stage = [base, ...(markers.length ? ['[markers]\n' + markers.join('\n')] : []), ...artwork].join('\n');
    return { stage, atlas, image, tileWidth: tilewidth, tileHeight: tileheight };
}

function rowsOf(cells, columns) {
    const rows = [];
    for (let start = 0; start < cells.length; start += columns) rows.push(cells.slice(start, start + columns).join(' '));
    return rows.join('\n');
}

function stageEntry({ atlas, tileWidth, tileHeight }) {
    const lines = [
        'import { TileStagePlayer } from "xrack/ui/stage_player.xr";',
        '',
        'export component ImportedStage inherits TileStagePlayer {',
        '    stage-text: @text-file("stage.xrstage");',
        '    tile-aspect: ' + tileWidth + '.0 / ' + tileHeight + '.0;',
    ];
    if (atlas) lines.push(
        '    art-atlas: @image-url("atlas.png");',
        '    atlas-columns: ' + atlas.columns + '; atlas-rows: ' + atlas.rows + ';',
        '    atlas-spacing: ' + atlas.spacing + '; atlas-margin: ' + atlas.margin + ';',
        '    atlas-clip-width: ' + atlas.width + '; atlas-clip-height: ' + atlas.height + ';',
    );
    return lines.concat('}', '').join('\n');
}

async function writeTiledStageBundle(input, parentDirectory, text, compiler) {
    const converted = await convertTiledStage(input, text, compiler);
    const directory = path.join(parentDirectory, slug(path.basename(input, path.extname(input)), 'stage') + '-xrack');
    await fs.mkdir(directory);
    const files = [];
    async function write(name, contents) {
        const destination = path.join(directory, name);
        const file = await fs.open(destination, 'wx', 0o644);
        files.push(destination);
        try {
            await file.writeFile(contents);
        } finally {
            await file.close();
        }
    }
    try {
        await write('stage.xrstage', converted.stage);
        if (converted.image) await write('atlas.png', converted.image);
        await write('stage.xr', stageEntry(converted));
    } catch (error) {
        await Promise.allSettled(files.map(file => fs.unlink(file)));
        await fs.rmdir(directory).catch(() => {});
        throw error;
    }
    return path.join(directory, 'stage.xr');
}

module.exports = { convertTiledStage, writeTiledStageBundle };

if (require.main === module) {
    const [, , input, output] = process.argv;
    if (!input || !output || process.argv.length !== 4) {
        process.stderr.write('Usage: node tiled-stage.js MAP.tmj|MAP.tmx OUTPUT_DIRECTORY\n');
        process.exitCode = 2;
    } else {
        const cwd = process.env.BUILD_WORKING_DIRECTORY ?? process.cwd();
        writeTiledStageBundle(path.resolve(cwd, input), path.resolve(cwd, output)).then(entry => process.stdout.write(entry + '\n'), error => {
            process.stderr.write(error.message + '\n');
            process.exitCode = 1;
        });
    }
}
