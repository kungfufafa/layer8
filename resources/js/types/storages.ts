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

/** A storage that someone may copy into, with the room that it had when it was last checked. */
export interface CopyTarget {
    id: number;
    name: string;
    free_bytes: number | null;
}

/** How much a copy would be, as far as it was counted. */
export interface Measured {
    files: number;
    bytes: number;
    /** Files whose size the storage doesn't tell, such as a Google Doc. */
    unknown: number;
    is_complete: boolean;
}

export type TransferStatus = 'waiting' | 'running' | 'succeeded' | 'failed' | 'cancelled';

/** A copy from or to a storage, as its page shows it. */
export interface Transfer {
    id: number;
    source: string;
    target: string;
    source_path: string;
    target_folder: string;
    is_folder: boolean;
    replaces: boolean;
    status: TransferStatus;
    bytes_done: number;
    bytes_total: number | null;
    files_done: number;
    files_total: number | null;
    files_skipped: number;
    /** Bytes a second. */
    speed: number;
    failure: string | null;
    /** What the storages answered, which only admins read. */
    detail: string | null;
    left_out: { path: string; reason: string }[];
    left_out_count: number;
    is_stopping: boolean;
    may_cancel: boolean;
    may_retry: boolean;
    created_at: string;
    finished_at: string | null;
}

export interface Transfers {
    transfers: Transfer[];
    /** Copies wait for a while because no worker works on them. */
    waits_for_worker: boolean;
}
