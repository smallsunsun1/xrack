const { randomBytes } = require('node:crypto');
const { constants } = require('node:fs');
const fs = require('node:fs/promises');
const path = require('node:path');

const maxBytes = 1024 * 1024;
const maxTokens = 131072;

function validateTokens(tokens, kind) {
    if (!Array.isArray(tokens) || !tokens.length || tokens.length > maxTokens
        || !tokens.every(token => typeof token === 'string')) {
        throw new Error('A ' + kind + ' file must contain a nonempty JSON array of strings.');
    }
    return tokens;
}

function validateStageText(contents) {
    if (typeof contents !== 'string' || !contents.length) {
        throw new Error('The stage file must contain text.');
    }
    if (Buffer.byteLength(contents) > maxBytes) throw new Error('The stage file exceeds 1 MiB.');
    return contents;
}

async function readGameFile(filename, kind = 'replay') {
    const file = await fs.open(filename, constants.O_RDONLY | constants.O_NONBLOCK);
    try {
        const info = await file.stat();
        if (!info.isFile()) throw new Error('Select a ' + kind + ' file.');
        if (info.size > maxBytes) throw new Error('The ' + kind + ' file exceeds 1 MiB.');
        const bytes = Buffer.alloc(maxBytes + 1);
        let size = 0;
        while (size < bytes.length) {
            const { bytesRead } = await file.read(bytes, size, bytes.length - size, size);
            if (!bytesRead) break;
            size += bytesRead;
        }
        if (size > maxBytes) throw new Error('The ' + kind + ' file exceeds 1 MiB.');
        let text;
        try {
            text = new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(0, size));
        } catch {
            throw new Error('The ' + kind + ' file is not valid UTF-8' + (kind === 'stage' ? '.' : ' JSON.'));
        }
        if (kind === 'stage') return validateStageText(text);
        let tokens;
        try {
            tokens = JSON.parse(text);
        } catch {
            throw new Error('The ' + kind + ' file is not valid UTF-8 JSON.');
        }
        return validateTokens(tokens, kind);
    } finally {
        await file.close();
    }
}

async function writeGameFile(filename, value, kind = 'replay', canReplace = () => true) {
    const data = Buffer.from(kind === 'stage'
        ? validateStageText(value) : JSON.stringify(validateTokens(value, kind)));
    if (data.length > maxBytes) throw new Error('The ' + kind + ' file exceeds 1 MiB.');
    const temporary = path.join(path.dirname(filename), '.xrack-game-' + randomBytes(10).toString('hex'));
    const file = await fs.open(temporary, 'wx', 0o600);
    try {
        try {
            await file.writeFile(data);
            if (kind === 'stage') await file.sync();
        } finally {
            await file.close();
        }
        if (!canReplace()) return false;
        await fs.rename(temporary, filename);
        return true;
    } finally {
        await fs.rm(temporary, { force: true }).catch(() => {});
    }
}

module.exports = { readGameFile, validateStageText, writeGameFile };
