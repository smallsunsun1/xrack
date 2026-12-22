/** Implemented by the Wasm module's generated CanvasSession. */
export interface CanvasSession {
    backend(): string;
    resize(width: number, height: number, scale: number): void;
    frame(): number;
    pause(): void;
    editing(): boolean;
    semantics(): unknown;
    focus(active: boolean): void;
    pointer(kind: string, id: number, touch: boolean, x: number, y: number, mask: number): void;
    key(key: string, text: string, mask: number, repeat: boolean, down: boolean): boolean;
    composition(phase: string, text: string): void;
    insert(text: string): void;
    wheel(x: number, y: number, dx: number, dy: number, lines: boolean, mask: number): boolean;
    access(revision: number, index: number, action: string, value: string): boolean;
}

export interface WorkerView {
    readonly backend: "webgpu" | "webgl2";
    readonly worker: Worker;
    requestRedraw(): void;
    free(): void;
}

export interface WorkerOptions<T> {
    data?: T;
    signal?: AbortSignal;
    captureWheel?: boolean;
    onError?: (error: Error) => void;
}

export function mountWorker<T>(canvas: HTMLCanvasElement, url: string | URL,
    options?: WorkerOptions<T>): Promise<WorkerView>;
export function serveWorker<T>(factory: (canvas: OffscreenCanvas, data: T, requestRedraw: () => void)
    => Promise<CanvasSession> | CanvasSession): void;
