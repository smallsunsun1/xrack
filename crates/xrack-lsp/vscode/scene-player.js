const vscode = require('vscode');
const path = require('node:path');
const {createRenderer} = require('./visual-editor');

// Keep preview traffic on its own renderer. Each frame and its inspection
// sample must be read together, before accepting another click or frame.
function playScene(context, doc, controller, post, probe) {
    const renderer = createRenderer(context, doc);
    let timer;
    let stopped = false;
    let ready = false;
    let busy = false;
    let size;
    let revision, overlay = probe?.overlay, resample = false, previous;
    let dependencies = new Set();
    const clicks = [];
    function stop() {
        if (stopped) return;
        stopped = true;
        clearTimeout(timer);
        void renderer.stop();
    }
    function fail(error) {
        if (!stopped) post({type: 'stopped', message: error.message});
        stop();
    }
    async function request(query) {
        const reply = await renderer.request(query);
        if (stopped) throw Error('Scene stopped.');
        if (reply.error || reply.unsupported || reply.window_closed)
            throw Error(
                reply.error ?? (reply.window_closed ? 'Scene closed.' : 'This scene needs the AOT backend.'));
        return reply;
    }
    async function render(initial) {
        if (busy || !ready || stopped) return;
        busy = true;
        clearTimeout(timer);
        try {
            const click = initial ? undefined : clicks.shift();
            const reply = initial ??
                await request(click ? {type: 'click', x: click.x * size[0], y: click.y * size[1]} :
                                      {type: 'frame'});
            previous = reply;
            const sample = await request(probe ?
                {type: probe.type, id: controller.id, since: revision, views: probe.views ?? overlay} :
                {type: 'animation_graph', id: controller.id});
            revision = sample.world_revision;
            size = reply.size ?? size;
            post({
                type: 'frame',
                image: reply.image,
                size,
                snapshot: probe ? sample[probe.type] : sample.animation_graph
            });
            if (!probe?.views && (clicks.length || reply.next_frame_ms != null)) {
                timer = setTimeout(() => void render(), clicks.length ? 0 : Math.max(16, reply.next_frame_ms));
            }
        } catch (error) {
            fail(error);
        } finally {
            busy = false;
            if (resample && !stopped) {
                resample = false;
                void render(previous);
            }
        }
    }
    // Pointer frames are absolute poses. Coalesce queued events so the owner
    // of an expensive GPU frame can always catch up with the latest pointer.
    let dragging = false;
    const pending = new Map();
    async function updatePlacement() {
        if (dragging || !pending.size || stopped) return;
        dragging = true;
        const [key, message] = pending.entries().next().value;
        const {sample, index, ticket, center, position, transform} = message;
        pending.delete(key);
        try {
            const frame = await request(message.edits ? {type: 'world_batch', edits: message.edits} :
                {type: 'world_frame', index, ticket, center, position, transform});
            if (!stopped && frame.image) post({type: 'projection', sample, image: frame.image});
        } catch (error) {
            if (!stopped) post({type: 'notice', message: error.message});
        } finally {
            dragging = false;
            if (pending.size) void updatePlacement();
        }
    }
    const start = async () => {
        const buffers = Object.fromEntries(
            vscode.workspace.textDocuments
                .filter(d => d !== doc && d.isDirty && d.uri.scheme === 'file' && d.languageId === 'xrack')
                .map(d => [d.fileName, d.getText()]));
        const initial = await request({
            type: 'load',
            filename: doc.fileName,
            text: probe ? probe.text : doc.getText(),
            buffers,
            component: controller.component,
            startup: probe?.views ? 'xrack-world-begin' : undefined,
            scale: 1.5
        });
        if (initial.component !== controller.component || !initial.size || !initial.image)
            throw Error('Run a named controller inside an exported window component.');
        dependencies = new Set(initial.inputs?.map(file => path.resolve(file)));
        await request({type: 'activate'});
        ready = true;
        await render(initial);
    };
    void start().catch(fail);
    return {
        stop,
        overlay(views) {
            overlay = views;
            // Project the current frame without advancing the simulation or
            // restarting Play. Pointer input stays queued behind the sample.
            if (!views || !ready) return;
            if (busy) resample = true;
            else void render(previous);
        },
        dependsOn: file => dependencies.has(path.resolve(file)),
        async physics(message) {
            if (!probe?.views || !ready || busy || stopped || dragging || pending.size)
                throw Error('Wait for the current scene sample.');
            busy = true;
            let frame;
            try {
                const {index, ticket, amount, steps, threshold, drive} = message;
                frame = await request(drive ? {type:'world_drive',id:drive.id,target:drive.target,
                    first_ticket:drive.first,second_ticket:drive.second} :
                    amount ? {type:'world_impulse', index, ticket, amount} :
                    {type:'world_step', steps, threshold});
            } finally {
                busy = false;
            }
            if (!stopped) await render(frame);
            return frame.world_advance;
        },
        async offset(child, ticket, parent, parentTicket) {
            if (!probe?.views || !ready || busy || stopped || dragging || pending.size)
                throw Error('Wait for the layout preview to finish updating.');
            const result = await request({type: 'world_offset', child, ticket, parent, parent_ticket: parentTicket});
            if (!result.world_offset) throw Error('The preview did not return a relative pose.');
            return result.world_offset;
        },
        sample(message) {
            if (probe?.views && ready && !busy && !stopped) {
                // A pending reset must survive switching between translation
                // and rotation/scale, even when dragging the same placement.
                const key = message.edits ? 'batch:' + message.edits.map(edit => edit.index).join(',') :
                    message.index + (message.transform ? ':transform' : ':position');
                pending.set(key, message);
                void updatePlacement();
            }
        },
        click(x, y) {
            if (!ready || !size || ![x, y].every(n => Number.isFinite(n) && n >= 0 && n <= 1) ||
                clicks.length >= 32)
                return;
            clicks.push({x, y});
            void render();
        }
    };
}

module.exports = {playScene};
