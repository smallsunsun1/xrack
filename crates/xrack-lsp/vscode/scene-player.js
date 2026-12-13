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
    let revision;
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
            const click = clicks.shift();
            const reply = initial ??
                await request(click ? {type: 'click', x: click.x * size[0], y: click.y * size[1]} :
                                      {type: 'frame'});
            const sample = await request(probe ?
                {type: probe.type, id: controller.id, since: revision} :
                {type: 'animation_graph', id: controller.id});
            revision = sample.world_revision;
            size = reply.size ?? size;
            post({
                type: 'frame',
                image: reply.image,
                snapshot: probe ? sample[probe.type] : sample.animation_graph
            });
            if (clicks.length || reply.next_frame_ms != null) {
                timer = setTimeout(() => void render(), clicks.length ? 0 : Math.max(16, reply.next_frame_ms));
            }
        } catch (error) {
            fail(error);
        } finally {
            busy = false;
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
        dependsOn: file => dependencies.has(path.resolve(file)),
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
