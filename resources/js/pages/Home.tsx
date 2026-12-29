import { Link, usePoll } from '@inertiajs/react';
import {
    IconCalendarDue,
    IconCircleCheck,
    IconDatabaseExport,
    IconHeartbeat,
    IconHome,
    IconRefresh,
    IconTool,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import { cn } from 'cn';

import { AddMenu } from '@/components/home/add-menu';
import { isSetUp, type Setup, SetupSteps } from '@/components/home/setup-steps';
import { Interruptions } from '@/components/interruptions';
import { OperationalLinks } from '@/components/inventory/operational-links';
import { ProblemAction } from '@/components/inventory/problem-action';
import { AdminProblems, SeverityIcon } from '@/components/inventory/problem-list';
import { MutedNote } from '@/components/maintenance/muted-note';
import { Empty, Page, Section, Sections } from '@/components/page';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useDirectory } from '@/hooks/use-directory';
import { useNow } from '@/hooks/use-now';
import { useAbilities, useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { useSetupHidden } from '@/hooks/use-setup-hidden';
import { hasStopped } from '@/lib/interruptions';
import { formatDaysLeft, keyOf } from '@/lib/inventory';
import { formatMoment, targetLabel } from '@/lib/maintenance';
import { formatDuration, isStale } from '@/lib/monitors';
import { describeProblem } from '@/lib/problems';
import type { Interruption } from '@/types/interruptions';
import type { AdminProblem, EntityKey, Problem } from '@/types/inventory';
import type { MaintenanceWindow } from '@/types/maintenance';
import type { Monitor } from '@/types/monitors';

/** How many problems are listed, and how many of the same kind, so that one kind doesn't hide the others. */
const SHOWN = 8;
const SHOWN_OF_A_KIND = 3;

/** An ending within this many days is urgent. */
const URGENT_DAYS = 7;

interface Props {
    problems: Problem[];
    /** Apart from the inventory, so in no scope. Empty for anyone but admins. */
    admin_problems: AdminProblem[];
    interruptions: Interruption[];
    monitors: (Pick<Monitor, 'status' | 'is_paused' | 'checked_at'> & { entity: EntityKey | null })[];
    /** The databases with a backup schedule. */
    backed_up: EntityKey[];
    /** The subscriptions that end soon, with the first one to end at the top. */
    renewals: { id: number; label: string; days_left: number }[];
    /** With the time of the one that was read the longest ago. */
    sync: { sources: number; failures: number; checked_at: string | null; differences: number };
    setup: Setup;
    open_windows: MaintenanceWindow[];
}

export default function Home({ setup, open_windows, ...props }: Props) {
    const { listings } = useDirectory();
    const isHidden = useSetupHidden();
    const { canEdit, isAdmin } = useRole();
    const { interruptions } = props;
    const hasInventory = listings.some(({ entity_type }) => entity_type !== 'environment');
    const showsSetup = isAdmin && !isSetUp(setup) && !(isHidden && hasInventory);

    usePoll(60_000);

    return (
        <Page icon={IconHome} title="Beranda" actions={canEdit && <AddMenu />}>
            <Sections>
                {interruptions.length > 0 && (
                    <Section
                        title="Data bisa ketinggalan"
                        description="Layer8 tidak bisa memperbarui semuanya, jadi sebagian yang tampil di sini bisa sudah lama."
                    >
                        <Card>
                            <CardContent className="p-0">
                                <Interruptions interruptions={interruptions} />
                            </CardContent>
                        </Card>
                    </Section>
                )}
                <OpenWindows windows={open_windows} />
                {(hasInventory || props.admin_problems.length > 0) && <Overview {...props} />}
                {showsSetup && <SetupSteps setup={setup} canHide={hasInventory} />}
                {!hasInventory && !showsSetup && (
                    <Empty>
                        Belum ada yang tercatat.
                        {!isAdmin && ' Isinya muncul setelah admin menghubungkan akun penyedia atau servernya.'}
                    </Empty>
                )}
            </Sections>
        </Page>
    );
}

/**
 * The maintenance windows that mute alerts now, in the scope that is chosen. One for what the reader doesn't see is
 * in every scope.
 */
function OpenWindows({ windows }: { windows: MaintenanceWindow[] }) {
    const { includes } = useScope();
    const isInScope = ({ target }: MaintenanceWindow) =>
        target?.id == null || includes({ entity_type: target.entity_type, id: target.id });
    const shown = windows.filter(isInScope);

    return (
        shown.length > 0 && (
            <Section
                title="Pemeliharaan berjalan"
                description="Peringatan untuk yang dicakupnya ditahan sampai selesai."
            >
                <Card>
                    <CardContent className="p-0">
                        <ul className="divide-y">
                            {shown.map((window) => (
                                <li key={window.id} className="flex gap-2 px-3 py-2.5">
                                    <IconTool aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
                                    <div className="min-w-0">
                                        <p className="wrap-anywhere">{targetLabel(window)}</p>
                                        <p className="text-xs text-muted-foreground">
                                            Sampai {formatMoment(new Date(window.ends_at))}
                                        </p>
                                    </div>
                                </li>
                            ))}
                        </ul>
                    </CardContent>
                    <CardFooter className="px-3">
                        <Link href="/maintenance-windows" className="text-primary hover:underline">
                            Buka Pemeliharaan
                        </Link>
                    </CardFooter>
                </Card>
            </Section>
        )
    );
}

function Overview({ problems, admin_problems, ...glances }: Omit<Props, 'setup' | 'open_windows'>) {
    const { scope, includes } = useScope();
    const inScope = problems.filter(({ entity }) => includes(entity));
    const apart = scope ? [] : admin_problems;
    const urgent = inScope.filter(({ severity }) => severity !== 'info');
    const rest = inScope.length - urgent.length;

    return (
        <>
            <Glances problems={inScope} admin_problems={apart} {...glances} />
            <Section
                title="Perlu dibereskan"
                description={
                    scope ? `Yang paling penting di ${scope.label}.` : 'Yang paling penting dari semua yang tercatat.'
                }
            >
                <Attention problems={urgent} apart={apart} rest={rest} />
            </Section>
        </>
    );
}

interface Glance {
    icon: TablerIcon;
    label: string;
    href: string;
    tone: 'good' | 'warning' | 'error';
    value: string;
    note: string;
}

function Glances({
    problems,
    admin_problems,
    interruptions,
    monitors,
    backed_up,
    renewals,
    sync,
}: Omit<Props, 'setup' | 'open_windows'>) {
    const now = useNow();
    const { listings } = useDirectory();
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

    const ending = renewals.filter(({ id }) => includes({ entity_type: 'subscription', id }));
    const [first] = ending;

    if (listings.some((listing) => listing.entity_type === 'subscription' && includes(listing))) {
        glances.push({
            icon: IconCalendarDue,
            label: 'Segera habis',
            href: '/renewals',
            tone: !first ? 'good' : first.days_left <= URGENT_DAYS ? 'error' : 'warning',
            value: first ? `${ending.length} langganan` : 'Belum ada',
            note: first
                ? `${first.label}: ${formatDaysLeft(first.days_left).toLowerCase()}`
                : 'Tidak ada yang perlu diperpanjang',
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

/** The first problems, with only a few of the same kind. */
function pick(problems: Problem[]) {
    const counts = new Map<string, number>();

    return problems
        .filter(({ code }) => {
            const count = (counts.get(code) ?? 0) + 1;
            counts.set(code, count);

            return count <= SHOWN_OF_A_KIND;
        })
        .slice(0, SHOWN);
}

interface AttentionProps {
    problems: Problem[];
    apart: AdminProblem[];
    /** How many are only info. */
    rest: number;
}

function Attention({ problems, apart, rest }: AttentionProps) {
    const abilities = useAbilities();
    const shown = pick(problems);
    const hidden = problems.length - shown.length;
    const more = [hidden > 0 && `${hidden} masalah lagi`, rest > 0 && `${rest} info`].filter(Boolean).join(' dan ');

    return (
        <Card>
            <CardContent className="p-0">
                {apart.length > 0 && <AdminProblems problems={apart} />}
                {shown.length > 0 ? (
                    <ul className={cn('divide-y', apart.length > 0 && 'border-t')}>
                        {shown.map((problem) => {
                            const { title, hint } = describeProblem(problem, abilities);

                            return (
                                <li
                                    key={`${problem.code}:${keyOf(problem.entity)}:${title}`}
                                    className="flex items-center gap-2 px-3 py-2.5"
                                >
                                    <span className="self-start pt-0.5">
                                        <SeverityIcon severity={problem.severity} />
                                    </span>
                                    <div className="min-w-0 flex-1">
                                        <p className="wrap-anywhere">{title}</p>
                                        <p className="text-xs wrap-anywhere text-muted-foreground">{hint}</p>
                                        <MutedNote subject={keyOf(problem.entity)} code={problem.code} />
                                        <OperationalLinks
                                            runbookUrl={problem.runbook_url}
                                            incidentUrl={problem.incident_url}
                                            compact
                                            className="mt-1"
                                        />
                                    </div>
                                    <ProblemAction problem={problem} />
                                </li>
                            );
                        })}
                    </ul>
                ) : (
                    apart.length === 0 && (
                        <div className="flex flex-col items-center gap-1 px-4 py-6 text-center">
                            <IconCircleCheck className="size-6 text-tag-green-foreground" />
                            <p className="text-muted-foreground">Tidak ada yang mendesak.</p>
                        </div>
                    )
                )}
            </CardContent>
            {more && (
                <CardFooter className="px-3">
                    <Link href="/problems" className="text-primary hover:underline">
                        Lihat {more}
                    </Link>
                </CardFooter>
            )}
        </Card>
    );
}
