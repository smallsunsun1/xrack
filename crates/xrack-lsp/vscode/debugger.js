const fs = require('node:fs');
const path = require('node:path');
const vscode = require('vscode');

const THREAD = 1;
const LOCALS = 1;
const PROPERTIES = 2;

function canonical(file) {
    try {
        return fs.realpathSync(file);
    } catch {
        return path.normalize(file);
    }
}

class PreviewDebugger {
    constructor(openPreview) {
        this.openPreview = openPreview;
        this.messages = new vscode.EventEmitter();
        this.onDidSendMessage = this.messages.event;
        this.sequence = 0;
        this.breakpointId = 0;
        this.breakpoints = new Map();
    }

    send(message) {
        this.messages.fire({ seq: ++this.sequence, ...message });
    }

    event(event, body) {
        this.send({ type: 'event', event, body });
    }

    async handleMessage(request) {
        const { command, seq, arguments: args = {} } = request;
        const response = { type: 'response', request_seq: seq, command };
        try {
            const body = await this.handle(command, args);
            this.send({ ...response, success: true, body });
            if (command === 'launch') this.event('initialized');
            if (command === 'disconnect' || command === 'terminate') this.dispose();
        } catch (error) {
            this.send({ ...response, success: false, message: error.message });
        }
    }

    async handle(command, args) {
        switch (command) {
            case 'initialize':
                return { supportsConfigurationDoneRequest: true, supportsTerminateRequest: true };
            case 'launch': {
                const file = args.program;
                if (typeof file !== 'string' || !path.isAbsolute(file) || path.extname(file) !== '.xr') {
                    throw new Error('Set the XRack launch program to an absolute .xr path.');
                }
                this.document = await vscode.workspace.openTextDocument(vscode.Uri.file(file));
                this.component = args.component;
                return;
            }
            case 'configurationDone':
                if (!this.document) throw new Error('XRack preview did not launch.');
                this.panel = await this.openPreview(this.document, this);
                if (this.closed) this.panel?.dispose();
                return;
            case 'setBreakpoints':
                return this.setBreakpoints(args);
            case 'threads':
                return { threads: [{ id: THREAD, name: 'XRack preview' }] };
            case 'stackTrace': {
                const frames = this.stopped?.frames ?? [];
                const start = args.startFrame ?? 0;
                const end = args.levels ? start + args.levels : frames.length;
                const stackFrames = frames.slice(start, end).map(({ name, location }, index) => ({
                    id: start + index + 1, name, line: location?.line ?? 0, column: location?.column ?? 0,
                    source: location && { path: location.file, name: path.basename(location.file) },
                }));
                return { stackFrames, totalFrames: frames.length };
            }
            case 'scopes':
                return { scopes: args.frameId === 1 && this.stopped ? [
                    { name: 'Locals', variablesReference: LOCALS, expensive: false },
                    { name: 'Cached component properties', variablesReference: PROPERTIES, expensive: false },
                ] : [] };
            case 'variables': {
                const values = args.variablesReference === LOCALS
                    ? this.stopped?.locals : args.variablesReference === PROPERTIES ? this.stopped?.properties : [];
                return { variables: (values ?? []).map(([name, value]) => ({ name, value, variablesReference: 0 })) };
            }
            case 'continue':
                await this.resume('continue');
                return { allThreadsContinued: true };
            case 'next':
                return this.resume('next');
            case 'stepIn':
                return this.resume('step_in');
            case 'stepOut':
                return this.resume('step_out');
            case 'terminate':
            case 'disconnect':
                return;
            default:
                throw new Error('XRack preview does not support ' + command);
        }
    }

    setBreakpoints({ source, breakpoints = [] }) {
        if (!source?.path) return { breakpoints: [] };
        const file = canonical(source.path);
        const requested = breakpoints.map(({ line, condition, hitCondition, logMessage }) => ({
            id: ++this.breakpointId, line, supported: !condition && !hitCondition && !logMessage,
        }));
        this.breakpoints.set(file, requested);
        if (!this.stopped && this.locations) void this.syncBreakpoints().catch(error => this.fail(error));
        return { breakpoints: requested.map(value => this.status(file, value)) };
    }

    status(file, { id, line, supported }) {
        const location = this.locations?.get(file);
        const verified = supported && Boolean(location?.lines.includes(line));
        const message = !supported ? 'Conditional breakpoints and logpoints are unavailable.'
            : verified ? undefined : this.locations ? 'No executable XR statement on this line.'
                : 'Waiting for the XRack preview to load.';
        return { id, line, verified, message };
    }

    breakpointRequest() {
        const result = Object.create(null);
        for (const [file, requested] of this.breakpoints) {
            const location = this.locations?.get(file);
            if (location) result[location.file] = requested
                .filter(item => this.status(file, item).verified).map(item => item.line);
        }
        return result;
    }

    async syncBreakpoints() {
        if (!this.renderer?.alive) return;
        const reply = await this.renderer.request({ type: 'debug_breakpoints', breakpoints: this.breakpointRequest() });
        if (reply.error) throw new Error(reply.error);
    }

    async loaded(renderer, lines) {
        if (!lines) throw new Error('The preview executable needs XRack source debugging support.');
        this.renderer = renderer;
        void renderer.exited.then(() => this.finish());
        this.locations = new Map(Object.entries(lines).map(([file, lines]) => [canonical(file), { file, lines }]));
        for (const [file, requested] of this.breakpoints) {
            for (const value of requested) {
                this.event('breakpoint', { reason: 'changed', breakpoint: this.status(file, value) });
            }
        }
        await this.syncBreakpoints();
    }

    stop(snapshot) {
        this.stopped = snapshot;
        this.event('stopped', {
            reason: snapshot.breakpoint ? 'breakpoint' : 'step', threadId: THREAD, allThreadsStopped: true,
        });
    }

    async resume(action) {
        if (!this.stopped || !this.renderer?.resumeDebug) throw new Error('XRack preview is not paused.');
        this.stopped = undefined;
        this.event('continued', { threadId: THREAD, allThreadsContinued: true });
        try {
            await this.renderer.resumeDebug(action, this.breakpointRequest());
        } catch (error) {
            this.fail(error);
            throw error;
        }
    }

    fail(error) {
        if (this.closed) return;
        this.event('output', { category: 'stderr', output: error.message + '\n' });
        this.finish();
    }

    finish() {
        if (this.closed) return;
        this.closed = true;
        this.event('terminated');
        this.panel?.dispose();
    }

    dispose() {
        this.finish();
        this.messages.dispose();
    }
}

function registerDebugger(context, openPreview) {
    context.subscriptions.push(
        vscode.debug.registerDebugAdapterDescriptorFactory('xrack', {
            createDebugAdapterDescriptor: () =>
                new vscode.DebugAdapterInlineImplementation(new PreviewDebugger(openPreview)),
        }),
        vscode.commands.registerCommand('xrack.debugPreview', async () => {
            const document = vscode.window.activeTextEditor?.document;
            if (document?.languageId !== 'xrack' || document.uri.scheme !== 'file') {
                void vscode.window.showInformationMessage('Open a saved .xr file to debug its preview.');
                return;
            }
            await vscode.debug.startDebugging(vscode.workspace.getWorkspaceFolder(document.uri), {
                name: 'XRack: Debug Preview', type: 'xrack', request: 'launch', program: document.uri.fsPath,
            });
        }),
    );
}

module.exports = { registerDebugger };
