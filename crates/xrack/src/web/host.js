// DOM ownership stays here. XRack owns the scene, editing, hit testing and drawing.
// The package and wasm-bindgen snippet may be loaded as separate ES modules.
const mounted = Symbol.for("xrack.canvas.host");

export function reserve(canvas) {
    if (canvas[mounted]) return false;
    canvas[mounted] = true;
    return true;
}

export function release(canvas) {
    delete canvas[mounted];
}

function modifiers(e) {
    const apple = /Mac|iPhone|iPad|iPod/.test(navigator.platform);
    return +e.ctrlKey | (e.altKey << 1) | (e.shiftKey << 2) | (e.metaKey << 3)
        | ((apple ? e.metaKey : e.ctrlKey) << 4);
}

export function attach(canvas, session) {
    const abort = new AbortController();
    const listen = (target, type, listener) =>
        target.addEventListener(type, listener, { signal: abort.signal, passive: false });
    const oldTouch = canvas.style.touchAction;
    const oldTab = canvas.getAttribute("tabindex");
    if (oldTab === null) canvas.tabIndex = 0;
    canvas.style.touchAction = "none";
    let raf = null, timer = null, resolution = null;
    let scale = 1, pixelWidth = 1, pixelHeight = 1;
    const active = new Set();
    // Give the browser an editable target for IME and virtual-keyboard events.
    // Never mirror the application buffer (including passwords) into the DOM.
    const input = document.createElement("textarea");
    input.tabIndex = -1;
    input.hidden = true;
    input.setAttribute("aria-label", canvas.getAttribute("aria-label") || "XRack input");
    input.autocomplete = "off";
    input.spellcheck = false;
    input.style.cssText = "position:fixed;opacity:0;pointer-events:none;width:1px;height:1px;left:0;top:0;font-size:16px";
    let composing = false;
    const ownsFocus = element => element === canvas || element === input;
    function syncEditor() {
        if (abort.signal.aborted || !ownsFocus(document.activeElement) || composing) return;
        const target = session.editing() ? input : canvas;
        if (target === input) input.hidden = false;
        if (document.activeElement !== target) target.focus({ preventScroll: true });
        if (target !== input) input.hidden = true;
    }

    function cancel() {
        if (raf !== null) cancelAnimationFrame(raf);
        if (timer !== null) clearTimeout(timer);
        raf = timer = null;
    }

    function schedule() {
        if (abort.signal.aborted || document.hidden || raf !== null) return;
        if (timer !== null) clearTimeout(timer);
        timer = null;
        raf = requestAnimationFrame(draw);
    }

    function resize() {
        const width = canvas.clientWidth, height = canvas.clientHeight;
        tree.setHidden(!width || !height);
        if (!width || !height) {
            session.pause();
            return false;
        }
        scale = window.devicePixelRatio || 1;
        const w = Math.max(1, Math.round(width * scale));
        const h = Math.max(1, Math.round(height * scale));
        pixelWidth = w;
        pixelHeight = h;
        // A transferred canvas can only be resized by its owning worker.
        if (!session.remote) {
            if (canvas.width !== w) canvas.width = w;
            if (canvas.height !== h) canvas.height = h;
        }
        session.resize(w, h, scale);
        return true;
    }

    function draw() {
        raf = null;
        if (!resize()) return;
        const delay = session.frame();
        if (abort.signal.aborted) return;
        tree.update(session.semantics());
        syncEditor();
        if (delay < 0) return;
        if (delay <= 16) schedule();
        else timer = setTimeout(schedule, Math.min(delay, 2147483647));
    }

    function watchResolution() {
        resolution?.removeEventListener("change", watchResolution);
        resolution = matchMedia("(resolution: " + window.devicePixelRatio + "dppx)");
        resolution.addEventListener("change", watchResolution);
        schedule();
    }

    function point(e) {
        const rect = canvas.getBoundingClientRect();
        // Account for page scroll, layout offsets, device scale and CSS scaling.
        return [(e.clientX - rect.left) * pixelWidth / rect.width / scale,
                (e.clientY - rect.top) * pixelHeight / rect.height / scale];
    }

    const observer = new ResizeObserver(schedule);
    const tree = semanticTree(canvas, input, session, listen, schedule, syncEditor);
    function detach() {
        if (abort.signal.aborted) return;
        abort.abort();
        cancel();
        resolution?.removeEventListener("change", watchResolution);
        observer.disconnect();
        for (const id of active) if (canvas.hasPointerCapture(id)) canvas.releasePointerCapture(id);
        canvas.style.touchAction = oldTouch;
        if (oldTab === null) canvas.removeAttribute("tabindex");
        tree.detach();
        input.remove();
        // A JS callback may unmount the app while Rust is handling an event.
        // Release the session after that mutable borrow has ended.
        queueMicrotask(() => session.free());
    }

    try {
        document.body.append(input);
        observer.observe(canvas);
        watchResolution();
        listen(document, "visibilitychange", () => {
            if (document.hidden) {
                cancel();
                session.pause();
            } else schedule();
        });
        for (const target of [canvas, input]) {
            listen(target, "focus", e => {
                if (!ownsFocus(e.relatedTarget)) { session.focus(true); schedule(); }
            });
            listen(target, "blur", e => {
                if (ownsFocus(e.relatedTarget)) return;
                if (composing) session.composition("cancel", "");
                composing = false;
                active.clear();
                input.hidden = true;
                session.focus(false);
                schedule();
            });
        }
        function pointer(e) {
            const touch = e.pointerType === "touch";
            if (e.type === "pointerdown") {
                if (e.button !== 0 || !resize()) return;
                if (!ownsFocus(document.activeElement)) canvas.focus({ preventScroll: true });
                canvas.setPointerCapture(e.pointerId);
                active.add(e.pointerId);
            } else if (e.type === "pointerup" || e.type === "pointercancel") {
                if (!active.delete(e.pointerId)) return;
            } else if (touch && !active.has(e.pointerId)) return;
            session.pointer(e.type, e.pointerId, touch, ...point(e), modifiers(e));
            if (e.type === "pointerup") syncEditor();
            if (e.cancelable) e.preventDefault();
            schedule();
        }
        for (const type of ["pointerdown", "pointerup", "pointermove", "pointercancel", "pointerleave"])
            listen(canvas, type, pointer);
        listen(canvas, "lostpointercapture", e => {
            if (active.delete(e.pointerId)) {
                session.pointer("pointercancel", e.pointerId, e.pointerType === "touch", 0, 0, modifiers(e));
                schedule();
            }
        });
        listen(canvas, "wheel", e => {
            if (e.ctrlKey || e.metaKey) return;
            const page = e.deltaMode === WheelEvent.DOM_DELTA_PAGE;
            const handled = session.wheel(...point(e), e.deltaX * (page ? canvas.clientWidth : 1),
                e.deltaY * (page ? canvas.clientHeight : 1),
                e.deltaMode === WheelEvent.DOM_DELTA_LINE, modifiers(e));
            if (handled) e.preventDefault();
            schedule();
        });
        function keyboard(e) {
            if (e.isComposing || composing || e.key === "Process") return;
            if (!e.altKey && (e.ctrlKey || e.metaKey) && ["x","c","v"].includes(e.key.toLowerCase())) return;
            const pressed = e.type === "keydown";
            const text = pressed && !e.metaKey && (!e.ctrlKey || e.getModifierState("AltGraph"))
                && [...e.key].length === 1 ? e.key : "";
            if (session.key(e.key, text, modifiers(e), e.repeat, pressed)) e.preventDefault();
            if (pressed && e.key === "Tab") syncEditor();
            schedule();
        }
        for (const target of [canvas, input]) {
            listen(target, "keydown", keyboard);
            listen(target, "keyup", keyboard);
        }
        for (const phase of ["compositionstart", "compositionupdate", "compositionend"]) {
            listen(input, phase, e => {
                composing = phase !== "compositionend";
                session.composition(phase, e.data || "");
                if (!composing) input.value = "";
                schedule();
            });
        }
        listen(input, "input", e => {
            if (composing || e.isComposing) return;
            if (e.inputType !== "insertFromComposition" && input.value) session.insert(input.value);
            input.value = "";
            schedule();
        });
        function clipboard(e) {
            if (!e.clipboardData || composing) return;
            if (session.remote) {
                // ClipboardEvent and DataTransfer cannot cross a worker port.
                if (e.type !== "paste" || !session.editing()) return;
                session.insert(e.clipboardData.getData("text/plain"));
            } else if (!session.clipboard(e.type, e.clipboardData)) return;
            e.preventDefault();
            schedule();
        }
        for (const target of [canvas, input])
            for (const event of ["copy", "cut", "paste"]) listen(target, event, clipboard);
        // Report initialization errors through the caller's promise.
        cancel();
        draw();
        return {
            schedule, detach,
            presented(update) {
                if (abort.signal.aborted) return;
                tree.update(update);
                syncEditor();
            },
        };
    } catch (error) {
        detach();
        throw error;
    }
}

// Keep semantic nodes outside the canvas bitmap. They follow the prepared
// frame's visible items and dispatch to XRack, including across worker ports.
// The worker adapter and wasm-bindgen load separate copies of this module.
// Their trees share one DOM id namespace, even if mounted before insertion.
const treeSequence = Symbol.for("xrack.canvas.treeSequence");
function semanticTree(canvas, input, session, listen, schedule, syncEditor) {
    const owner = canvas.ownerDocument;
    const root = owner.createElement("div");
    let next = owner[treeSequence] || 0;
    do { root.id = "xrack-semantics-" + ++next; } while (owner.getElementById(root.id));
    owner[treeSequence] = next;
    root.setAttribute("role", "group");
    root.style.cssText = "position:absolute;width:1px;height:1px;margin:-1px;clip-path:inset(50%);overflow:hidden;pointer-events:none";
    const attributes = ["role", "aria-owns", "aria-activedescendant"];
    const original = attributes.map(key => canvas.getAttribute(key));
    canvas.setAttribute("role", "application");
    canvas.setAttribute("aria-owns", root.id);
    canvas.after(root);
    const nodes = [];
    let current = null;
    const attribute = (el, key, value) => {
        if (value == null) el.removeAttribute(key);
        else if (el.getAttribute(key) !== String(value)) el.setAttribute(key, String(value));
    };
    function update(snapshot) {
        if (!root.isConnected && canvas.isConnected) canvas.after(root);
        if (!snapshot) return;
        const {revision, items} = snapshot;
        if (current !== revision) {
            // Old DOM handles must never activate a replacement row at the same index.
            root.replaceChildren();
            nodes.length = 0;
            current = revision;
        }
        let focused = null;
        for (const [index, item] of items.entries()) {
            const parent = item.parent == null ? root : nodes[item.parent];
            const isText = item.role === "text" || item.role === "heading";
            const edit = ["textbox", "searchbox"].includes(item.role);
            const tag = isText ? "span" : edit || item.role === "slider" ? "input" : "div";
            let el = nodes[index];
            if (!el || el.localName !== tag || el.parentNode !== parent) {
                const old = el;
                el = document.createElement(tag);
                el.id = root.id + "-" + index;
                nodes[index] = el;
                if (old?.parentNode === parent) old.replaceWith(el);
                else { old?.remove(); parent.append(el); }
            }
            el.dataset.index = index;
            el.dataset.revision = revision;
            attribute(el, "role", item.role === "text" ? null : item.role);
            attribute(el, "tabindex", item.focusable || item.activate ? -1 : null);
            for (const name of ["disabled", "level", "live", "checked", "selected", "pressed", "multiline"])
                attribute(el, "aria-" + name, item[name]);
            for (const name of ["min", "max", "now"])
                attribute(el, "aria-value" + name, item[name]);
            attribute(el, "aria-label", isText ? null : item.name);
            attribute(el, "aria-labelledby", item.labelledBy == null ? null : root.id + "-" + item.labelledBy);
            attribute(el, "aria-description", item.description);
            if (isText && el.textContent !== item.name) el.textContent = item.name || "";
            if (item.role === "slider") {
                el.type = "range";
                el.min = item.min;
                el.max = item.max;
                // A valid value need not lie on the step grid. Let Rust apply
                // discrete adjustments without HTML rounding the live value.
                el.step = "any";
                el.value = item.now;
            } else if (edit) {
                el.type = item.password ? "password" : "text";
                el.readOnly = !item.editable;
                el.autocomplete = "off";
                el.value = item.value || "";
            }
            if (el instanceof HTMLInputElement) el.disabled = !!item.disabled;
            if (item.focused) focused = el;
        }
        while (nodes.length > items.length) nodes.pop().remove();
        attribute(canvas, "aria-activedescendant", focused?.id);
        attribute(input, "aria-labelledby", focused?.getAttribute("aria-labelledby"));
        attribute(input, "aria-label", focused?.getAttribute("aria-label") || canvas.getAttribute("aria-label") || "XRack input");
    }
    function action(e, kind) {
        const el = e.target.closest("[data-index]");
        if (!el || !root.contains(el) || Number(el.dataset.revision) !== current ||
            el.getAttribute("aria-disabled") === "true") return;
        if (kind !== "focus" && !el.matches("input")) canvas.focus({preventScroll: true});
        if (session.access(current, Number(el.dataset.index), kind, el.value || "")) {
            schedule();
            if (kind === "focus") syncEditor();
        }
    }
    listen(root, "focusin", e => action(e, "focus"));
    listen(root, "click", e => action(e, "activate"));
    listen(root, "input", e => action(e, e.target.type === "range" ? "set" : "edit"));
    listen(root, "keydown", e => {
        if (e.target.type === "range" && !e.altKey && !e.ctrlKey && !e.metaKey) {
            const up = e.key === "ArrowUp" || e.key === "ArrowRight";
            if (up || e.key === "ArrowDown" || e.key === "ArrowLeft") {
                e.preventDefault();
                action(e, up ? "increase" : "decrease");
                return;
            }
        }
        if ((e.key === " " || e.key === "Enter") && !e.target.matches("input")) {
            e.preventDefault();
            action(e, "activate");
        }
    });
    return {
        update,
        setHidden(hidden) { root.hidden = hidden; },
        detach() {
            root.remove();
            attributes.forEach((key, i) => attribute(canvas, key, original[i]));
        }
    };
}
