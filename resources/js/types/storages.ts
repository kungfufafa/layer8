import type { Destination } from '@/types/backups';

/** A storage with what the person who looks at it may do there. */
export interface Storage extends Destination {
    /** Its files may be looked through: everything there is shown, it answered, and it was given to them. */
    may_browse: boolean;
    may_manage: boolean;
}

/** A file or folder in a storage. */
export interface StorageEntry {
    name: string;
    /** From where the storage is looked through, with `/` between the names. */
    path: string;
    is_folder: boolean;
    /** Nothing for folders, and for files whose size the place doesn't tell. */
    size: number | null;
    modified_at: string | null;
    /** A backup or a folder of them, which only admins see, and nobody changes here. */
    is_backup: boolean;
    /** A folder with backups inside, which stay when it's deleted. */
    holds_backups: boolean;
}

/** What a folder holds, a page at a time, or what a search below it found, or why neither could be read. */
export type Listing =
    | { entries: StorageEntry[]; total: number; page: number; pages: number; may_upload: boolean }
    | { entries: StorageEntry[]; is_complete: boolean }
    | { failure: string };
