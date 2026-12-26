import type { EntityKey, SyncFailure } from '@/types/inventory';

export type DestinationKind = 'drive' | 'onedrive' | 's3' | 'sftp' | 'ftp' | 'other';
/** What Layer8 may do there besides keeping backups. */
export type Access = 'backups_only' | 'all_files';
export type Frequency = 'hourly' | 'daily' | 'weekly';
export type Engine = 'postgres' | 'mysql';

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
}

/** How the installation of rclone that an admin started is going, until it is done. */
export type RcloneInstallation = { state: 'queued' } | { state: 'running' } | { state: 'failed'; failure: string };

export interface BackupFile {
    database: string;
    path: string;
    size: number;
}

export interface Backup {
    id: number;
    status: 'running' | 'succeeded' | 'failed';
    files: BackupFile[];
    failure: string | null;
    started_at: string;
    finished_at: string | null;
    is_testing: boolean;
    tested_at: string | null;
    test_failure: string | null;
}

export interface Schedule {
    backup_destination_id: number | null;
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
    engine: Engine;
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

export interface FoundServer {
    compute_node_id: number;
    server: string;
    stores: FoundStore[];
    failure?: SyncFailure;
}
