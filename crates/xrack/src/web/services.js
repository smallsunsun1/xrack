export function timer(ms, signal) {
    return new Promise((resolve, reject) => {
        const id = setTimeout(resolve, ms);
        signal.addEventListener("abort", () => {
            clearTimeout(id);
            reject(signal.reason);
        }, {once: true});
    });
}

export async function request(url, data, type, limit, signal) {
    const response = await fetch(url, data == null ? {signal} :
        {method: "POST", headers: {"Content-Type": type}, body: data, signal});
    if (!response.ok) throw new Error("HTTP " + response.status);
    if (!response.body) return new Uint8Array();
    const reader = response.body.getReader();
    const chunks = [];
    let length = 0;
    try {
        for (;;) {
            const {done, value} = await reader.read();
            if (done) break;
            length += value.length;
            if (length > limit) {
                await reader.cancel();
                throw new RangeError("response exceeds the requested byte limit");
            }
            chunks.push(value);
        }
    } finally {
        reader.releaseLock();
    }
    const output = new Uint8Array(length);
    let offset = 0;
    for (const chunk of chunks) {
        output.set(chunk, offset);
        offset += chunk.length;
    }
    return output;
}

export function pickFile(accept, signal) {
    return new Promise((resolve, reject) => {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = accept;
        input.hidden = true;
        const finish = file => { input.remove(); resolve(file); };
        input.onchange = () => finish(input.files.item(0));
        input.oncancel = () => finish(null);
        signal.addEventListener("abort", () => { input.remove(); reject(signal.reason); }, {once: true});
        document.body.append(input);
        try {
            if (typeof input.showPicker === "function") input.showPicker();
            else input.click();
        }
        catch (error) { input.remove(); reject(error); }
    });
}

export function download(name, type, data) {
    const link = document.createElement("a");
    const url = URL.createObjectURL(new Blob([data], {type}));
    try {
        link.href = url;
        link.download = name;
        link.click();
    } finally {
        setTimeout(() => URL.revokeObjectURL(url), 0);
    }
}

export function local(key, value, remove) {
    if (remove) return localStorage.removeItem(key);
    if (value == null) return localStorage.getItem(key);
    localStorage.setItem(key, value);
}

export function stored(database, key, bytes, remove) {
    return new Promise((resolve, reject) => {
        const open = indexedDB.open(database, 1);
        open.onupgradeneeded = () => open.result.createObjectStore("files");
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
            const db = open.result;
            try {
                const write = remove || bytes != null;
                const tx = db.transaction("files", write ? "readwrite" : "readonly");
                const store = tx.objectStore("files");
                const op = remove ? store.delete(key) : write ? store.put(bytes, key) : store.get(key);
                tx.onabort = () => reject(tx.error || new Error("IndexedDB transaction aborted"));
                // A successful request alone does not guarantee a committed write.
                tx.oncomplete = () => resolve(op.result);
            } catch (e) {
                reject(e);
            } finally {
                db.close();
            }
        };
    });
}
