// The browser can reopen a directory handle while the user still grants read access.
let projectDirectory;

async function storedDirectory(handle) {
    const db = await new Promise((resolve, reject) => {
        const request = indexedDB.open('molar-project-files', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('folders');
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
    try {
        return await new Promise((resolve, reject) => {
            const tx = db.transaction('folders', handle ? 'readwrite' : 'readonly');
            const store = tx.objectStore('folders');
            const request = handle ? store.put(handle, 'project') : store.get('project');
            tx.oncomplete = () => resolve(request.result);
            tx.onabort = () => reject(tx.error);
            tx.onerror = () => reject(tx.error);
        });
    } finally {
        db.close();
    }
}

export async function chooseProjectDirectory() {
    if (!window.showDirectoryPicker) return 'fallback';
    try {
        projectDirectory = await window.showDirectoryPicker({id: 'molar-project', mode: 'read'});
    } catch (error) {
        return error.name === 'AbortError' ? 'cancel' : 'fallback';
    }
    try { await storedDirectory(projectDirectory); } catch { /* Keep this session's handle. */ }
    return 'selected';
}

export async function findProjectFiles(names) {
    const files = [];
    try {
        projectDirectory ??= await storedDirectory();
        if (!projectDirectory || await projectDirectory.queryPermission({mode: 'read'}) !== 'granted') return files;
    } catch { return files; }
    for (const name of names) {
        const parts = name.split('/');
        if (parts.some(part => !part || part === '.' || part === '..' || part.includes('\\'))) continue;
        try {
            let dir = projectDirectory;
            for (const part of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(part);
            const handle = await dir.getFileHandle(parts.at(-1));
            files.push([name, await handle.getFile()]);
        } catch { /* Leave unavailable files in the list for the file picker. */ }
    }
    return files;
}
