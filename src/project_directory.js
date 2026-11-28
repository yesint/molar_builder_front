export function supportsDirectoryPicker() {
    return typeof window.showDirectoryPicker === 'function';
}

export function pickProjectDirectory() {
    return window.showDirectoryPicker({id: 'molar-project', mode: 'read'});
}

// Discover project names without opening files. Prefer TOMLs at the root.
export async function listProjectDocuments(root) {
    const documents = [];
    let directories = [[root, '']];
    while (directories.length) {
        const children = [];
        for (const [directory, prefix] of directories) {
            for await (const entry of directory.values()) {
                const path = prefix + entry.name;
                if (entry.kind === 'directory') children.push([entry, path + '/']);
                else if (entry.name.toLowerCase().endsWith('.toml')) documents.push(path);
            }
        }
        if (directories[0][1] === '' && documents.length) break;
        directories = children;
    }
    return documents.sort();
}

export async function openProjectFile(root, path) {
    const parts = path.split('/');
    let directory = root;
    try {
        for (const part of parts.slice(0, -1)) directory = await directory.getDirectoryHandle(part);
        const file = await directory.getFileHandle(parts.at(-1));
        return await file.getFile();
    } catch (error) {
        if (error.name === 'NotFoundError' || error.name === 'TypeMismatchError') return null;
        throw error;
    }
}
