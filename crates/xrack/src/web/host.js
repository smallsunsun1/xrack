// DOM ownership stays here. XRack owns the scene, editing, hit testing and drawing.
const mounted = new WeakSet();

export function reserve(canvas) {
    if (mounted.has(canvas)) return false;
    mounted.add(canvas);
    return true;
}

export function release(canvas) {
    mounted.delete(canvas);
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
    let scale = 1;
    const active = new Set();
    // Give the browser an editable target for IME and virtual-keyboard events.
    // Never mirror the application buffer (including passwords) into the DOM.
    const input = document.createElement("textarea");
    input.tabIndex = -1;
    input.setAttribute("aria-label", canvas.getAttribute("aria-label") || "XRack input");
    input.autocomplete = "off";
    input.spellcheck = false;
    input.style.cssText = "position:fixed;opacity:0;pointer-events:none;width:1px;height:1px;left:0;top:0;font-size:16px";
    let composing = false;
    const ownsFocus = element => element === canvas || element === input;
    function syncEditor() {
        if (!ownsFocus(document.activeElement) || composing) return;
        const target = session.editing() ? input : canvas;
        if (document.activeElement !== target) target.focus({ preventScroll: true });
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
        if (!width || !height) return false;
        scale = window.devicePixelRatio || 1;
        const w = Math.max(1, Math.round(width * scale));
        const h = Math.max(1, Math.round(height * scale));
        if (canvas.width !== w) canvas.width = w;
        if (canvas.height !== h) canvas.height = h;
        session.resize(w, h, scale);
        return true;
    }

    function draw() {
        raf = null;
        if (!resize()) return;
        const delay = session.frame();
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
        return [(e.clientX - rect.left) * canvas.width / rect.width / scale,
                (e.clientY - rect.top) * canvas.height / rect.height / scale];
    }

    const observer = new ResizeObserver(schedule);
    function detach() {
        if (abort.signal.aborted) return;
        abort.abort();
        cancel();
        resolution?.removeEventListener("change", watchResolution);
        observer.disconnect();
        for (const id of active) if (canvas.hasPointerCapture(id)) canvas.releasePointerCapture(id);
        canvas.style.touchAction = oldTouch;
        if (oldTab === null) canvas.removeAttribute("tabindex");
        input.remove();
        session.free();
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
            session.pointer(e.type, e.pointerId, touch, ...point(e));
            if (e.type === "pointerup") syncEditor();
            if (e.cancelable) e.preventDefault();
            schedule();
        }
        for (const type of ["pointerdown", "pointerup", "pointermove", "pointercancel", "pointerleave"])
            listen(canvas, type, pointer);
        listen(canvas, "lostpointercapture", e => {
            if (active.delete(e.pointerId)) {
                session.pointer("pointercancel", e.pointerId, e.pointerType === "touch", 0, 0);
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
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "v") return;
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
        listen(input, "paste", e => {
            const text = e.clipboardData?.getData("text/plain");
            if (text) { session.insert(text); e.preventDefault(); schedule(); }
        });
        // Report initialization errors through the caller's promise.
        cancel();
        draw();
        return { schedule, detach };
    } catch (error) {
        detach();
        throw error;
    }
}
