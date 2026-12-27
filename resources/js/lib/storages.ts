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

/** Which of these names are taken in a folder, asked before an upload. */
export function namesUrl(storage: number, folder: string, names: string[]) {
    const query = new URLSearchParams([['path', folder], ...names.map((name) => ['names[]', name])]);

    return `/backup-destinations/${storage}/names?${query}`;
}

/** What someone besides the admins may do at a storage that was given to them. */
export type Ability = 'view' | 'manage';

export const abilities: Record<Ability, string> = { view: 'Lihat', manage: 'Lihat dan tulis' };

export const abilitiesMeaning = 'Lihat dan tulis juga boleh mengunggah dan menghapus file di sana.';

/** How much a copy of a file or folder would be. */
export const sizeUrl = (storage: number, path: string) =>
    `/backup-destinations/${storage}/size?path=${encodeURIComponent(path)}`;

/** The folders in a folder, for choosing where a copy goes. */
export const foldersUrl = (storage: number, path: string) =>
    `/backup-destinations/${storage}/folders?path=${encodeURIComponent(path)}`;
