import type { EntityKey, SyncFailure } from '@/types/inventory';

export type DestinationKind = 'drive' | 'onedrive' | 's3' | 'sftp' | 'ftp' | 'other';
/** What Layer8 may do there besides keeping backups. */
export type Access = 'backups_only' | 'all_files';
export type Frequency = 'hourly' | 'daily' | 'weekly';
export type Engine = 'postgres' | 'mysql';
/** What a plan backs up, which is always exactly one of these. */
export type Source =
    | { kind: 'database'; engine: Engine; container: string | null }
    | { kind: 'paths'; paths: string[]; leave_out: string[] }
    | { kind: 'volume'; name: string };

export interface Destination {
    id: number;
    name: string;
    kind: DestinationKind;
    access: Access;
    settings: {
        client_id?: string;
        endpoint?: string;
        region?: string | null;
        access_key_id?: string;
        host?: string;
        port?: number | null;
        username?: string;
        uses_tls?: boolean;
        type?: string;
    };
    folder: string;
    /** The latest check, or nothing while it waits for a login. */
    checked_at: string | null;
    failure: string | null;
    /** When the checks that keep failing began to. */
    failing_since: string | null;
    /** Nothing for what the place doesn't tell. */
    used_bytes: number | null;
    free_bytes: number | null;
    total_bytes: number | null;
    /** When the space above was read, which can be before the latest check. */
    usage_read_at: string | null;
    /** The key that new backups are encrypted with there, or nothing while they're kept as they are. */
    encryption_key_id: number | null;
}

/** How the installation of rclone that an admin started is going, until it is done. */
export type RcloneInstallation = { state: 'queued' } | { state: 'running' } | { state: 'failed'; failure: string };

/** The dump of one database, or the one archive of the files of a plan. */
export type BackupFile =
    | { database: string; path: string; size: number }
    | {
          path: string;
          size: number;
          entries: number;
          /** Which files changed while they were read, which it may hold halfway. */
          remark: string | null;
      };

/** A backup of files that was unpacked into a new folder on a server, which only admins get. */
export interface FileRestore {
    id: number;
    from_copy: boolean;
    /** Nothing for a server that was deleted since. */
    server: string | null;
    folder: string;
    status: 'running' | 'succeeded' | 'failed';
    entries: number | null;
    failure: string | null;
    started_at: string;
    finished_at: string | null;
}

/** The second copy of a backup, at another storage than the first. */
export interface BackupCopy {
    id: number;
    backup_destination_id: number;
    status: 'waiting' | 'running' | 'succeeded' | 'failed';
    /** Why the latest try failed, which a waiting copy keeps until the next one. */
    failure: string | null;
    /** When a waiting copy is tried again. */
    retry_at: string | null;
    encryption_key_id: number | null;
}

export interface Backup {
    id: number;
    backup_destination_id: number;
    status: 'running' | 'succeeded' | 'failed';
    files: BackupFile[];
    failure: string | null;
    started_at: string;
    finished_at: string | null;
    is_testing: boolean;
    tested_at: string | null;
    test_failure: string | null;
    /** Nothing for one that is kept as it is. */
    encryption_key_id: number | null;
    copy: BackupCopy | null;
    /** The latest first, which only admins get. */
    restores: FileRestore[];
}

export interface Schedule {
    backup_destination_id: number | null;
    /** Where every backup that succeeded is copied to as well. */
    copy_destination_id: number | null;
    frequency: Frequency;
    hour: number;
    timezone: string;
    keep_days: number;
    tests_restores: boolean;
}

export interface Plan extends Schedule {
    id: number;
    name: string;
    kind: string;
    store: EntityKey;
    server: string;
    source: Source;
    last_succeeded_at: string | null;
    /** Whether there should have been a newer one by now. */
    is_overdue: boolean;
    /** The latest one first. */
    backups: Backup[];
}

/** When Layer8 backs up its own database, and where to. */
export type SelfSchedule = Omit<Schedule, 'tests_restores'>;

/** One copy of Layer8's own database. */
export interface SelfBackup {
    id: number;
    backup_destination_id: number;
    status: Backup['status'];
    /** Where it's kept, inside the folder of the storage. */
    path: string | null;
    size: number | null;
    /** Of the APP_KEY that the logins and keys in it need, which isn't in it. */
    key_fingerprint: string;
    failure: string | null;
    /** Made before a restore, by the Layer8 whose backup that was. It isn't deleted from the storage. */
    is_inherited: boolean;
    started_at: string;
    /** Unknown for the one that made the copy that was restored. */
    finished_at: string | null;
    encryption_key_id: number | null;
    copy: BackupCopy | null;
}

/** What removing a storage does to the backups kept there that succeeded. */
export interface Removal {
    /** Whose copy arrived, which stay known at the storage of the copy. */
    kept: number;
    /** Without a copy, which Layer8 forgets, although their files stay. */
    forgotten: number;
}

/** The encryption keys that Layer8 keeps, which only admins get. */
export interface StorageKeys {
    /** How many each storage keeps, by its id. */
    counts: Record<number, number>;
    /** The names of the removed storages whose keys are kept. */
    removed: string[];
    /** Of each key by its id, as "Tampilkan kunci" names it. */
    fingerprints: Record<number, string>;
}

/** The keys of a storage, under its name, which may be one that was removed. */
export interface ShownKeys {
    storage_name: string;
    keys: DisclosedKey[];
}

/** A key that a storage encrypts backups with, which opens them with rclone alone. */
export interface DisclosedKey {
    fingerprint: string;
    password: string;
    salt: string;
    is_current: boolean;
    /** rclone settings that open what the key encrypted, unless rclone is missing. */
    settings: string | null;
}

/** The backups of Layer8 itself, which only admins get. */
export interface SelfBackups {
    plan: SelfSchedule | null;
    /** The latest one first. */
    backups: SelfBackup[];
    /** Whether the latest one runs, and not for longer than it may. */
    is_running: boolean;
    is_overdue: boolean;
    /** Of the APP_KEY that new backups need. */
    key_fingerprint: string;
}

export interface FoundStore {
    engine: Engine;
    container: string | null;
    kind: string;
    /** Nothing when the databases didn't let Layer8 in. */
    version: string | null;
    databases: { name: string; size: number }[];
    is_planned: boolean;
}

/** A server that Layer8 reaches over SSH, where files are backed up from and restored to. */
export interface Server {
    id: number;
    name: string;
}

export interface FoundServer {
    compute_node_id: number;
    server: string;
    stores: FoundStore[];
    failure?: SyncFailure;
}
