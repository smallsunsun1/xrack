// XRack's positional mask differs from the Standard Gamepad button order.
const xrackGamepadButtons = [0, 1, 2, 3, 4, 5, 10, 11, 9, 8, 12, 13, 14, 15, 6, 7];
const maxGamepadSamples = 128;

function gamepadSnapshot(pad) {
    const clamp = (value, min) => Number.isFinite(value) ? Math.max(min, Math.min(1, value)) : 0;
    return {
        device: pad.index + 1,
        connected: true,
        // The Standard Gamepad Y axes and XRack both increase downwards.
        left: [clamp(pad.axes[0], -1), clamp(pad.axes[1], -1)],
        right: [clamp(pad.axes[2], -1), clamp(pad.axes[3], -1)],
        buttons: xrackGamepadButtons.reduce((mask, index, flag) =>
            mask | (pad.buttons[index]?.pressed ? 1 << flag : 0), 0),
        triggers: [clamp(pad.buttons[6]?.value, 0), clamp(pad.buttons[7]?.value, 0)],
    };
}

function sameSnapshot(a, b) {
    return a && a.buttons === b.buttons && a.left.every((value, index) => value === b.left[index])
        && a.right.every((value, index) => value === b.right[index])
        && a.triggers.every((value, index) => value === b.triggers[index]);
}

class PreviewGamepads {
    constructor(send, read, requestFrame, cancelFrame) {
        this.send = send;
        this.read = read;
        this.requestFrame = requestFrame;
        this.cancelFrame = cancelFrame;
        this.target = null;
        this.focused = false;
        this.known = new Map();
        this.samples = [];
        this.reset = false;
        this.serial = 0;
    }

    setTarget(target) {
        if (target === this.target) return;
        this.stopPolling();
        this.target = target;
        this.known.clear();
        this.samples = [];
        this.reset = false;
        this.inFlight = undefined;
        this.blocked = false;
        this.schedule();
    }

    setFocused(focused) {
        if (focused === this.focused) return;
        this.focused = focused;
        if (focused) {
            this.schedule();
        } else {
            this.stopPolling();
            this.release();
        }
    }

    stopPolling() {
        if (this.frame !== undefined) this.cancelFrame(this.frame);
        this.frame = undefined;
    }

    release() {
        if (this.known.size || this.samples.length) {
            this.known.clear();
            this.samples = [];
            this.reset = true;
            this.flush();
        }
    }

    schedule() {
        if (this.target === null || !this.focused || this.blocked || this.frame !== undefined) return;
        this.frame = this.requestFrame(() => {
            this.frame = undefined;
            this.poll();
            this.schedule();
        });
    }

    poll() {
        let pads;
        try {
            pads = this.read();
        } catch {
            // The browser can deny Gamepad API access for this webview.
            this.blocked = true;
            this.release();
            return;
        }
        const current = new Map();
        for (const pad of pads) {
            if (!pad?.connected || pad.mapping !== 'standard' || !Number.isInteger(pad.index)
                || pad.index < 0 || pad.index >= 32) continue;
            const sample = gamepadSnapshot(pad);
            current.set(sample.device, sample);
            if (!sameSnapshot(this.known.get(sample.device), sample)) this.samples.push(sample);
        }
        for (const device of this.known.keys()) {
            if (!current.has(device)) this.samples.push({ device, connected: false });
        }
        this.known = current;
        if (this.samples.length > maxGamepadSamples) {
            // After a long stall resynchronize to the current controls.
            this.reset = true;
            this.samples = [...current.values()];
        }
        this.flush();
    }

    flush() {
        if (this.target === null || this.inFlight !== undefined || !(this.reset || this.samples.length)) return;
        this.inFlight = ++this.serial;
        const input = { reset: this.reset, samples: this.samples };
        this.reset = false;
        this.samples = [];
        this.send({ type: 'gamepad', target: this.target, batch: this.inFlight, input });
    }

    acknowledge(target, batch) {
        if (target !== this.target || batch !== this.inFlight) return;
        this.inFlight = undefined;
        this.flush();
    }
}

if (typeof module !== 'undefined') module.exports = { PreviewGamepads };
