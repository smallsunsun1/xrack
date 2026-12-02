(function (root) {
    // Homogeneous projection gives the exact screen motion d*t/(1+k*t).
    // Invert it along the painted axis before applying the source bounds.
    function translateAxis(axis, displacement, initial, limit) {
        const [dx, dy] = axis.screen_delta;
        const normSquared = dx * dx + dy * dy;
        if (!(normSquared > 0)) return undefined;
        const along = (displacement[0] * dx + displacement[1] * dy) / normSquared;
        const denominator = 1 - along * axis.perspective;
        if (!(denominator > 0)) return undefined;
        const unconstrained = initial + along / denominator;
        if (!Number.isFinite(unconstrained)) return undefined;
        const rounded = Math.round(unconstrained * 10000) / 10000;
        const value = Math.max(-limit, Math.min(limit, rounded));
        const offset = value - initial;
        const w = 1 + offset * axis.perspective;
        if (!(w > 0)) return undefined;
        return { value, displacement: [dx * offset / w, dy * offset / w] };
    }

    function transformAxis(mode, axis, displacement, initial, limit) {
        if (mode === 'move') return translateAxis(axis, displacement, initial, limit);
        const [dx, dy] = axis.screen_delta;
        const length = Math.hypot(dx, dy);
        if (!(length > 1e-5)) return undefined;
        const along = (displacement[0] * dx + displacement[1] * dy) / length;
        const offset = mode === 'rotate' ? along * 0.8 : along / 54;
        const scale = Math.min(200, Math.max(0.001, Math.abs(initial) * Math.exp(offset)));
        const value = mode === 'rotate'
            ? initial + offset
            : Math.sign(initial || 1) * scale;
        if (!Number.isFinite(value)) return undefined;
        return { value: Math.round(value * 10000) / 10000, displacement: [0, 0] };
    }

    if (typeof module !== 'undefined') module.exports = { translateAxis, transformAxis };
    else root.transformSceneAxis = transformAxis;
})(globalThis);
