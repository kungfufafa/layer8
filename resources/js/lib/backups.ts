import {
    IconBrandGoogleDrive,
    IconBucket,
    IconCloud,
    IconFolderUp,
    IconServer2,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import { formatSize } from '@/lib/inventory';
import type {
    Backup,
    Destination,
    DestinationKind,
    Frequency,
    Plan,
    Schedule,
    SelfBackups,
    SelfSchedule,
} from '@/types/backups';

export const destinationKinds: Record<DestinationKind, { label: string; icon: TablerIcon }> = {
    drive: { label: 'Google Drive', icon: IconBrandGoogleDrive },
    s3: { label: 'Cloudflare R2 / S3', icon: IconBucket },
    sftp: { label: 'SFTP', icon: IconServer2 },
    ftp: { label: 'FTP', icon: IconFolderUp },
    other: { label: 'Lainnya', icon: IconCloud },
};

export const frequencies: Record<Frequency, string> = {
    hourly: 'Tiap jam',
    daily: 'Tiap hari',
    weekly: 'Tiap hari Minggu',
};

export const kinds: Record<string, string> = { postgresql: 'PostgreSQL', mysql: 'MySQL', mariadb: 'MariaDB' };

export const formatHour = (hour: number) => `${String(hour).padStart(2, '0')}.00`;

export function describeSchedule({ frequency, hour }: Schedule | SelfSchedule) {
    return frequency === 'hourly' ? frequencies.hourly : `${frequencies[frequency]} jam ${formatHour(hour)}`;
}

/** Where a destination is, as far as that may be shown. */
export function addressOf({ kind, settings, folder }: Destination) {
    const place = {
        drive: '',
        s3: settings.endpoint?.replace(/^https?:\/\//, ''),
        sftp: `${settings.username}@${settings.host}`,
        ftp: `${settings.username}@${settings.host}`,
        other: settings.type,
    }[kind];

    return [place, folder].filter(Boolean).join(' · ');
}

export function sizeOf({ files }: Backup) {
    return formatSize(files.reduce((total, { size }) => total + size, 0));
}

export type PlanStatus = 'overdue' | 'running' | 'failed' | 'succeeded' | 'waiting';

export const planStatuses = {
    overdue: { label: 'Terlambat', color: 'orange' },
    running: { label: 'Sedang berjalan', color: 'sky' },
    failed: { label: 'Gagal', color: 'red' },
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
    return latest.status === 'succeeded' && latest.test_failure ? 'failed' : latest.status;
}

export function selfStatusOf({ is_overdue, backups: [latest] }: SelfBackups): PlanStatus {
    if (!latest) {
        return 'waiting';
    }

    return is_overdue ? 'overdue' : latest.status;
}

export const isBusy = ({ backups }: Plan) =>
    backups.some(({ status, is_testing }) => status === 'running' || is_testing);

/** How to restore a file without Layer8. */
export function restoreCommand({ engine }: Plan, file: string) {
    return engine === 'postgres'
        ? `pg_restore --no-owner --dbname=NAMA_DATABASE ${file}`
        : `gunzip -c ${file} | mysql NAMA_DATABASE`;
}
