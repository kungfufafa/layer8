import { Link } from '@inertiajs/react';
import {
    IconCircleCheck,
    IconDatabaseExport,
    IconHeartbeat,
    IconRefresh,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import { SeverityIcon } from '@/components/inventory/problem-list';
import { useNow } from '@/hooks/use-now';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { hasStopped } from '@/lib/interruptions';
import { keyOf } from '@/lib/inventory';
import { formatDuration, isStale } from '@/lib/monitors';
import type { Interruption } from '@/types/interruptions';
import type { AdminProblem, EntityKey, Problem } from '@/types/inventory';
import type { Monitor } from '@/types/monitors';

export type Monitored = Pick<Monitor, 'status' | 'is_paused' | 'checked_at'> & { entity: EntityKey | null };

/** Whether the linked accounts and servers could be read, with the time of the one that was read the longest ago. */
export interface Sync {
    sources: number;
    failures: number;
    checked_at: string | null;
    differences: number;
}

interface Glance {
    icon: TablerIcon;
    label: string;
    href: string;
    tone: 'good' | 'warning' | 'error';
    value: string;
    note: string;
}

interface Props {
    /** Those in the scope. */
    problems: Problem[];
    admin_problems: AdminProblem[];
    interruptions: Interruption[];
    monitors: Monitored[];
    backed_up: EntityKey[];
    sync: Sync;
}

/** How the things that run by themselves are doing: monitors, backups, and syncs. */
export function Glances({ problems, admin_problems, interruptions, monitors, backed_up, sync }: Props) {
    const now = useNow();
    const { scope, includes } = useScope();
    const { canOpen } = useRole();
    const glances: Glance[] = [];

    const watched = monitors.filter(({ entity, is_paused }) => !is_paused && (entity ? includes(entity) : !scope));
    const down = watched.filter(({ status }) => status === 'down').length;
    const pending = watched.filter(({ status }) => status === 'pending').length;
    const checked_at = monitors.reduce<string | null>(
        (latest, { checked_at }) => (checked_at && (!latest || checked_at > latest) ? checked_at : latest),
        null,
    );

    if (watched.length > 0) {
        const isUnwatched = isStale(checked_at, now);

        glances.push({
            icon: IconHeartbeat,
            label: 'Status',
            href: '/monitors',
            tone: down > 0 ? 'error' : isUnwatched || pending > 0 ? 'warning' : 'good',
            value:
                down > 0
                    ? `${down} mati`
                    : isUnwatched
                      ? 'Tidak dipantau'
                      : pending > 0
                        ? `${pending} belum dicek`
                        : 'Semua nyala',
            note: isUnwatched
                ? `Terakhir ${formatDuration(now - Date.parse(checked_at!))} lalu`
                : `${watched.length} dipantau`,
        });
    }

    const stores = backed_up.filter(includes);
    const countStores = (...codes: string[]) =>
        new Set(problems.filter(({ code }) => codes.includes(code)).map(({ entity }) => keyOf(entity))).size;
    const countApart = (code: AdminProblem['code']) => admin_problems.filter((problem) => problem.code === code).length;
    const failed = countStores('backup_failed', 'restore_failed') + countApart('backup_failed');
    // A backup whose copy failed is still there, at one storage...
    const uncopied = countStores('backup_copy_failed') + countApart('backup_copy_failed');
    const overdue = countStores('backup_overdue') + countApart('backup_overdue');

    if (stores.length + failed + uncopied + overdue > 0) {
        const isStopped = hasStopped(interruptions, 'scheduler', 'worker');

        glances.push({
            icon: IconDatabaseExport,
            label: 'Backup',
            href: '/backups',
            tone: failed + overdue > 0 ? 'error' : uncopied > 0 || isStopped ? 'warning' : 'good',
            value:
                failed > 0
                    ? `${failed} gagal`
                    : overdue > 0
                      ? `${overdue} terlambat`
                      : uncopied > 0
                        ? `${uncopied} salinan gagal`
                        : isStopped
                          ? 'Tidak jalan'
                          : 'Terjadwal',
            note: stores.length > 0 ? `${stores.length} database` : 'Database Layer8',
        });
    }

    if (sync.sources > 0 && canOpen('/syncs')) {
        const isStopped = hasStopped(interruptions, 'scheduler');
        const unread = interruptions.filter(({ kind }) => kind !== 'process').length;

        glances.push({
            icon: IconRefresh,
            label: 'Sinkronisasi',
            href: '/syncs',
            tone: sync.failures + unread > 0 ? 'error' : isStopped || sync.differences > 0 ? 'warning' : 'good',
            value:
                sync.failures + unread > 0
                    ? `${Math.max(sync.failures, unread)} gagal dibaca`
                    : isStopped
                      ? 'Tidak jalan'
                      : sync.differences > 0
                        ? `${sync.differences} perbedaan`
                        : 'Semua cocok',
            note: sync.checked_at ? `${formatDuration(now - Date.parse(sync.checked_at))} lalu` : 'Belum pernah dicek',
        });
    }

    return (
        glances.length > 0 && (
            <ul aria-label="Kondisi" className="grid grid-cols-[repeat(auto-fit,minmax(10rem,1fr))] gap-2">
                {glances.map(({ icon: Icon, label, href, tone, value, note }) => (
                    <li key={href} className="min-w-0">
                        <Link
                            href={href}
                            className="flex h-full flex-col gap-1 rounded-xl border bg-background-secondary p-3 hover:bg-background-tertiary focus-visible:outline-2 focus-visible:outline-ring"
                        >
                            <span className="flex items-center gap-1 text-xs text-muted-foreground">
                                <Icon className="size-3.5 shrink-0" /> {label}
                            </span>
                            <span className="flex items-center gap-1.5 font-medium">
                                {tone === 'good' ? (
                                    <IconCircleCheck className="size-4 shrink-0 text-tag-green-foreground" />
                                ) : (
                                    <SeverityIcon severity={tone} />
                                )}
                                <span className="truncate">{value}</span>
                            </span>
                            <span className="truncate text-xs text-muted-foreground" title={note}>
                                {note}
                            </span>
                        </Link>
                    </li>
                ))}
            </ul>
        )
    );
}
