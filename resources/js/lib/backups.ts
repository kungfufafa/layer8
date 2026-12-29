import {
    IconBrandCloudflare,
    IconBrandDocker,
    IconBrandGoogleDrive,
    IconBrandOnedrive,
    IconBucket,
    IconCloud,
    IconDatabase,
    IconFolders,
    IconFolderUp,
    IconServer2,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import { formatDateTime, formatSize } from '@/lib/inventory';
import type {
    Access,
    Backup,
    BackupCopy,
    Destination,
    DestinationKind,
    FileRestore,
    Frequency,
    Plan,
    Removal,
    Schedule,
    SelfBackups,
    SelfSchedule,
    Source,
} from '@/types/backups';

/** What can be chosen when adding storage. Cloudflare R2 is kept as S3. */
export type StorageChoice = DestinationKind | 'r2';

export const storageChoices: Record<StorageChoice, { label: string; icon: TablerIcon }> = {
    drive: { label: 'Google Drive', icon: IconBrandGoogleDrive },
    onedrive: { label: 'OneDrive', icon: IconBrandOnedrive },
    r2: { label: 'Cloudflare R2', icon: IconBrandCloudflare },
    s3: { label: 'S3', icon: IconBucket },
    sftp: { label: 'SFTP', icon: IconServer2 },
    ftp: { label: 'FTP', icon: IconFolderUp },
    other: { label: 'Lainnya', icon: IconCloud },
};

const r2Address = /^https:\/\/([^.]+)\.r2\.cloudflarestorage\.com$/;

/** The account of Cloudflare R2 that an S3 address belongs to. */
export const r2AccountOf = (endpoint = '') => r2Address.exec(endpoint)?.[1];

export const r2Endpoint = (accountId: string) => `https://${accountId.trim()}.r2.cloudflarestorage.com`;

export function choiceOf({ kind, settings }: Destination): StorageChoice {
    return kind === 's3' && r2AccountOf(settings.endpoint) ? 'r2' : kind;
}

/** Where someone logs in to give Layer8 access. */
export const logins: Partial<Record<StorageChoice, string>> = { drive: 'Google', onedrive: 'Microsoft' };

export const accesses: Record<Access, string> = {
    backups_only: 'Hanya backup',
    all_files: 'Semua file',
};

/** What each access means where the login holds Layer8 to it, or doesn't. */
const accessMeanings: Partial<Record<StorageChoice, Record<Access, string>>> = {
    drive: {
        backups_only: 'Google hanya memberi Layer8 akses ke file yang dibuatnya sendiri.',
        all_files: 'Google memberi Layer8 akses ke semua file di Drive ini.',
    },
    onedrive: {
        backups_only: 'Login Microsoft tetap membuka seluruh OneDrive, tapi Layer8 hanya memakai folder backup-nya.',
        all_files: 'Layer8 boleh membuka semua file di OneDrive ini.',
    },
};

export function describeAccess(choice: StorageChoice, access: Access) {
    // A password, an SSH key, or the keys of a bucket...
    const otherLogins = {
        backups_only: 'Login ini tetap membuka semua yang diizinkan, tapi Layer8 hanya memakai folder backup-nya.',
        all_files: 'Layer8 boleh membuka semua yang diizinkan login ini.',
    };

    return (accessMeanings[choice] ?? otherLogins)[access];
}

/** How a place answered when it was last checked. */
export function healthOf({ checked_at, failure }: Destination) {
    if (!checked_at) {
        return failure
            ? ({ label: 'Belum bisa dipakai', color: 'red' } as const)
            : ({ label: 'Menunggu login', color: 'gray' } as const);
    }

    return failure
        ? ({ label: 'Gagal dicek', color: 'orange' } as const)
        : ({ label: 'Siap', color: 'green' } as const);
}

/** The space that a place told about, with when, if that was before the latest check. A place that tells nothing isn't empty. */
export function usageOf(destination: Destination) {
    const { checked_at, usage_read_at } = destination;
    const space = spaceOf(destination);
    const readAt = usage_read_at && formatDateTime(usage_read_at);

    return readAt && checked_at && readAt !== formatDateTime(checked_at) ? `${space} (per ${readAt})` : space;
}

function spaceOf({ used_bytes, free_bytes, total_bytes }: Destination) {
    if (free_bytes !== null && total_bytes !== null) {
        return `${formatSize(free_bytes)} kosong dari ${formatSize(total_bytes)}`;
    }

    if (free_bytes !== null) {
        return `${formatSize(free_bytes)} kosong`;
    }

    if (used_bytes !== null) {
        return `${formatSize(used_bytes)} terpakai, sisa ruang tidak diketahui`;
    }

    return 'Sisa ruang tidak diketahui';
}

/** Where what retention deletes waits until it's emptied, and takes space meanwhile. */
export const trashes: Partial<Record<DestinationKind, string>> = {
    drive: 'Backup yang dihapus otomatis masuk tempat sampah Google Drive dan tetap memakai ruang sampai dikosongkan, paling lama 30 hari.',
    onedrive:
        'Backup yang dihapus otomatis masuk keranjang sampah OneDrive dan tetap memakai ruang sampai dikosongkan: 30 hari untuk akun pribadi, 93 hari untuk akun kantor atau sekolah.',
};

const nameAt = (destinations: Destination[], id: number | null) =>
    destinations.find((destination) => destination.id === id)?.name;

/** The storages of a schedule that someone was given, the first one first. */
export function storagesOf(
    { backup_destination_id, copy_destination_id }: Pick<Schedule, 'backup_destination_id' | 'copy_destination_id'>,
    destinations: Destination[],
) {
    return [backup_destination_id, copy_destination_id].flatMap(
        (id) => destinations.find((destination) => destination.id === id) ?? [],
    );
}

/** Whether new backups are encrypted where a schedule keeps them, or nothing for someone not given its storage. */
export function encryptionOf(
    schedule: Pick<Schedule, 'backup_destination_id' | 'copy_destination_id'>,
    destinations: Destination[],
) {
    const [first, second] = storagesOf(schedule, destinations);
    if (first?.id !== schedule.backup_destination_id) {
        return null;
    }
    const isEncrypted = (destination: Destination) => destination.encryption_key_id != null;

    if (!second || isEncrypted(first) === isEncrypted(second)) {
        return isEncrypted(first) ? 'terenkripsi' : 'tidak terenkripsi';
    }

    return `terenkripsi di ${(isEncrypted(first) ? first : second).name}`;
}

/** What removing a storage does to the backups kept there, for the person who removes it. */
export function describeRemoval({ kept, forgotten }: Removal) {
    return [
        kept > 0 && `${kept} backup yang salinannya sudah sampai tetap tercatat di penyimpanan salinannya.`,
        forgotten > 0 && `${forgotten} backup tanpa salinan tidak tercatat lagi di Layer8.`,
    ]
        .filter(Boolean)
        .join(' ');
}

/** Where the second copy of a backup stands. */
export function describeCopy(copy: BackupCopy, destinations: Destination[]) {
    const { status, failure, retry_at, backup_destination_id } = copy;
    const name = nameAt(destinations, backup_destination_id);
    const place = name ?? 'penyimpanan kedua';
    // Someone who wasn't given the second storage hears neither its name nor why the copy failed...
    const why = name ? `: ${failure}` : '. Admin bisa melihat sebabnya.';
    const encrypted = copy.encryption_key_id ? ', terenkripsi' : '';

    return {
        waiting: failure
            ? `Salinan ke ${place} gagal, dicoba lagi ${retry_at ? formatDateTime(retry_at) : 'nanti'}${why}`
            : `Menunggu disalin ke ${place}`,
        running: `Sedang disalin ke ${place}...`,
        succeeded: name ? `Salinan kedua di ${name}${encrypted}` : `Ada salinan kedua${encrypted}`,
        failed: `Salinan ke ${place} gagal${why}`,
    }[status];
}

export const frequencies: Record<Frequency, string> = {
    hourly: 'Tiap jam',
    daily: 'Tiap hari',
    weekly: 'Tiap hari Minggu',
};

export const kinds: Record<string, string> = { postgresql: 'PostgreSQL', mysql: 'MySQL', mariadb: 'MariaDB' };

export const sourceIcons: Record<Source['kind'], TablerIcon> = {
    database: IconDatabase,
    paths: IconFolders,
    volume: IconBrandDocker,
};

/** What trying out a backup of files does, where a database is restored instead. */
export const ARCHIVE_TRY_OUT = 'Arsipnya dibaca ulang sampai habis dan isinya dihitung. Servernya tidak disentuh.';

/** What a plan of files reads on its server, or nothing for a database, which its name says. */
export function describeSource(source: Source) {
    if (source.kind === 'volume') {
        return `Volume Docker ${source.name}`;
    }

    if (source.kind === 'paths') {
        const leftOut = source.leave_out.length > 0 ? `, kecuali ${source.leave_out.join(', ')}` : '';

        return `${source.paths.join(', ')}${leftOut}`;
    }

    return null;
}

/** The values of a text box that holds one per line. */
export const linesOf = (text: string) =>
    text
        .split('\n')
        .map((line) => line.trim())
        .filter(Boolean);

/** The first message about a list that a text box holds one per line, with the line that it's about. */
export function messageOfList(messages: Partial<Record<string, string>>, field: string, text: string) {
    const lines = linesOf(text);
    const at = lines.findIndex((_, index) => messages[`${field}.${index}`]);

    return messages[field] ?? (at === -1 ? undefined : `${lines[at]}: ${messages[`${field}.${at}`]}`);
}

/** Where a restore of files went, and how it went. */
export function describeRestore({ status, folder, server, entries, failure, from_copy }: FileRestore, source: Source) {
    const place = `${folder} di ${server ?? 'server yang sudah dihapus'}${from_copy ? ' dari salinan kedua' : ''}`;
    // An archive of paths keeps each whole below the folder, and one of a volume keeps what is in it...
    const found = source.kind === 'paths' ? source.paths.map((path) => `${folder}/${path.replace(/^\/+/, '')}`) : [];

    return {
        running: `Sedang dipulihkan ke ${place}...`,
        succeeded: `Dipulihkan ke ${place}, ${entries ?? 0} entri${found.length ? `. File-nya di ${found.join(', ')}` : ''}`,
        failed: `Gagal dipulihkan ke ${place}: ${failure}`,
    }[status];
}

/** What trying out a backup does: a database is restored, and an archive is read back. */
export const triedAs = ({ kind }: Source) => (kind === 'database' ? 'dipulihkan' : 'dibaca ulang');

export const formatHour = (hour: number) => `${String(hour).padStart(2, '0')}.00`;

export function describeSchedule({ frequency, hour }: Schedule | SelfSchedule) {
    return frequency === 'hourly' ? frequencies.hourly : `${frequencies[frequency]} jam ${formatHour(hour)}`;
}

/** Where a destination is, as far as that may be shown. */
export function addressOf({ kind, settings, folder }: Destination) {
    const place = {
        drive: '',
        onedrive: '',
        s3: r2AccountOf(settings.endpoint) ? '' : settings.endpoint?.replace(/^https?:\/\//, ''),
        // Only admins are told where a storage is...
        sftp: settings.host && `${settings.username}@${settings.host}`,
        ftp: settings.host && `${settings.username}@${settings.host}`,
        other: settings.type,
    }[kind];

    return [place, folder].filter(Boolean).join(' · ');
}

export function sizeOf({ files }: Backup) {
    return formatSize(files.reduce((total, { size }) => total + size, 0));
}

export type PlanStatus = 'overdue' | 'running' | 'failed' | 'uncopied' | 'succeeded' | 'waiting';

export const planStatuses = {
    overdue: { label: 'Terlambat', color: 'orange' },
    running: { label: 'Sedang berjalan', color: 'sky' },
    failed: { label: 'Gagal', color: 'red' },
    uncopied: { label: 'Salinan gagal', color: 'orange' },
    succeeded: { label: 'Aman', color: 'green' },
    waiting: { label: 'Belum ada', color: 'gray' },
} as const satisfies Record<PlanStatus, unknown>;

export function statusOf({ is_overdue, backups: [latest] }: Plan): PlanStatus {
    if (!latest) {
        return 'waiting';
    }

    if (is_overdue) {
        return 'overdue';
    }

    // A backup that can't be restored isn't one...
    if (latest.status === 'succeeded' && latest.test_failure) {
        return 'failed';
    }

    return latest.status === 'succeeded' && latest.copy?.status === 'failed' ? 'uncopied' : latest.status;
}

export function selfStatusOf({ is_overdue, backups: [latest] }: SelfBackups): PlanStatus {
    if (!latest) {
        return 'waiting';
    }

    if (is_overdue) {
        return 'overdue';
    }

    return latest.status === 'succeeded' && latest.copy?.status === 'failed' ? 'uncopied' : latest.status;
}

export const isBusy = ({ backups }: Plan) =>
    backups.some(
        ({ status, is_testing, restores }) =>
            status === 'running' || is_testing || restores.some((restore) => restore.status === 'running'),
    );

/** How to restore a file without Layer8. */
export function restoreCommand({ source }: Plan, file: string) {
    if (source.kind !== 'database') {
        return `mkdir FOLDER_BARU && tar -xzf ${file} -C FOLDER_BARU`;
    }

    return source.engine === 'postgres'
        ? `pg_restore --no-owner --dbname=NAMA_DATABASE ${file}`
        : `gunzip -c ${file} | mysql NAMA_DATABASE`;
}
