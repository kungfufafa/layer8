/** What to show of a storage: a folder, what in it has some words in its name, or what below it does. */
export interface Place {
    path: string;
    filter?: string | null;
    search?: string | null;
    page?: number;
}

export function folderUrl(storage: number, { path, filter, search, page }: Place) {
    const query = new URLSearchParams(
        Object.entries({ path, filter, search, page: page && page > 1 ? String(page) : null }).filter(
            (entry): entry is [string, string] => Boolean(entry[1]),
        ),
    ).toString();

    return `/backup-destinations/${storage}${query && `?${query}`}`;
}

export function fileUrl(storage: number, path: string, replaces = false) {
    return `/backup-destinations/${storage}/files?path=${encodeURIComponent(path)}${replaces ? '&replace=true' : ''}`;
}

export const namesOf = (path: string) => (path ? path.split('/') : []);

export const parentOf = (path: string) => namesOf(path).slice(0, -1).join('/');

export const pathIn = (folder: string, name: string) => (folder ? `${folder}/${name}` : name);
