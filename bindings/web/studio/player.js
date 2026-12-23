// Browser lifecycle only. Input, simulation, rendering, HUD and saves run in Rust.
import init, { start } from "./xrack_studio_web.js";

const canvas = document.getElementById("game");
const status = document.getElementById("status");
let game, context, nextSample = 0;
async function enableAudio() {
    if (!globalThis.AudioContext) return;
    try {
        context ??= new AudioContext({sampleRate: 48000, latencyHint: "interactive"});
        if (context.state !== "running") await context.resume();
    } catch (error) {
        console.warn("Web Audio unavailable", error);
    }
}
function drain() {
    if (!game) return;
    const stereo = game.take_audio();
    if (context?.state === "running" && stereo.length && !document.hidden) {
        const buffer = context.createBuffer(2, stereo.length / 2, 48000);
        for (let channel = 0; channel < 2; ++channel) {
            const out = buffer.getChannelData(channel);
            for (let i = 0; i < out.length; ++i) out[i] = stereo[i * 2 + channel];
        }
        const node = context.createBufferSource();
        node.buffer = buffer;
        node.connect(context.destination);
        const now = context.currentTime;
        if (nextSample < now || nextSample - now > 0.25) nextSample = now + 0.03;
        node.start(nextSample);
        nextSample += buffer.duration;
    }
    requestAnimationFrame(drain);
}
function suspend() {
    game?.set_active(false);
    try { game?.save(); } catch (error) { console.warn("Could not save progress", error); }
    context?.suspend().catch(() => {});
    nextSample = 0;
}
function resume() {
    game?.set_active(true);
    context?.resume().catch(() => {});
}
try {
    await init();
    const scene = new URL(location.href).searchParams.get("scene") ?? "";
    game = await start(canvas, scene);
    globalThis.xrackGame = game;
    status.hidden = true;
    canvas.focus({preventScroll: true});
    canvas.addEventListener("pointerdown", enableAudio);
    addEventListener("keydown", enableAudio);
    addEventListener("pagehide", suspend);
    addEventListener("pageshow", event => { if (event.persisted) resume(); });
    document.addEventListener("visibilitychange", () => document.hidden ? suspend() : resume());
    requestAnimationFrame(drain);
} catch (error) {
    status.querySelector("progress").remove();
    document.getElementById("message").textContent = String(error);
    console.error(error);
}
