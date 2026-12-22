// Type-check the actual wasm-bindgen package, including expected type errors.
import { BeaconRelay, HostProbe, type SearchRow, type State, type WebSubscription } from "../pkg/xrack_web_example.js";

export async function connect(canvas: HTMLCanvasElement, font: Uint8Array) {
    const view = await HostProbe.mount(canvas, font, "webgpu");
    const row: SearchRow = {label: "North", place: {name: "A", tags: ["B"]}, score: .75};
    view.rows = [row];
    const count: bigint = view.count;
    view.onSearch(async (query: string) => {
        await Promise.resolve();
        view.rows = [{...row, label: query}];
    });
    view.onEcho(input => input);
    view.aim({x: 12, y: 3});
    const selected: WebSubscription = view.onSelected((item, index) => {
        const state: State = {tag: "Ready", values: [item.place]};
        view.state = index === count ? {tag: "Idle"} : state;
    });
    view.select(row, 0n);
    // @ts-expect-error Derived properties have no setter.
    view.count = 1n;
    // @ts-expect-error The enum payload must match the discriminant.
    view.state = {tag: "Ready", values: ["oops"]};
    // @ts-expect-error Keep all 64 bits of XRack integers.
    view.select(row, 1);
    // @ts-expect-error A callback with a return value must answer synchronously.
    view.onEcho(async item => item);
    selected.disconnect();
    selected.free();
    view.free();
}

import {serveWorker, mountWorker} from "../pkg/worker.js";
import {worker_view} from "../pkg/xrack_web_example.js";

export function workerEntry() {
    serveWorker<string>((canvas, name) => worker_view(canvas, name));
}

export async function embed(canvas: HTMLCanvasElement, url: URL) {
    const view = await mountWorker(canvas, url, {data: "game"});
    view.requestRedraw();
    view.free();
}

export async function steer(canvas: HTMLCanvasElement, font: Uint8Array) {
    const game = await BeaconRelay.mount(canvas, font, "webgpu");
    game.followCamera = true;
    game.steer(1n, 0n);
    const score: bigint = game.beacons;
    // @ts-expect-error The score is owned by the simulation.
    game.beacons = score + 1n;
    game.free();
}
