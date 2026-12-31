import { router, usePage } from '@inertiajs/react';
import { IconAlertTriangle, IconCategory, IconCircleCheck, IconLink, IconX } from '@tabler/icons-react';
import { useMemo, useState } from 'react';

import { OperationalLinks } from '@/components/inventory/operational-links';
import { ProblemAction } from '@/components/inventory/problem-action';
import { EntityChip } from '@/components/inventory/entity-chip';
import { AdminProblems, SeverityIcon } from '@/components/inventory/problem-list';
import { Interruptions } from '@/components/interruptions';
import { MutedNote } from '@/components/maintenance/muted-note';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import {
    DataTable,
    type DataTableColumnDef,
    DataTableFilter,
    type DataTableGroup,
    DataTableViewOptions,
} from '@/components/ui/data-table';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useDirectory } from '@/hooks/use-directory';
import { useAbilities } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { entities } from '@/lib/entities';
import { keyOf, severities } from '@/lib/inventory';
import { queryOf } from '@/lib/navigation';
import { kindsOf } from '@/lib/overview';
import { describeAdminProblem, describeProblem, kindNameOf } from '@/lib/problems';
import type { Interruption } from '@/types/interruptions';
import type { AdminProblem, Problem, Severity } from '@/types/inventory';

const matches = (needle: string, texts: string[]) =>
    !needle || texts.some((value) => value.toLowerCase().includes(needle));

/** Kinds with more problems than this start closed, so the others still show without scrolling. */
const OPEN_KIND = 10;

const severityOrder: Record<Severity, number> = {
    error: 0,
    warning: 1,
    info: 2,
};

interface Props {
    problems: Problem[];
    interruptions: Interruption[];
    /** Apart from the inventory, so in no scope. Empty for anyone but admins. */
    admin_problems: AdminProblem[];
}

export default function Index({ problems, interruptions, admin_problems }: Props) {
    const { find } = useDirectory();
    const { scope, includes } = useScope();
    const abilities = useAbilities();
    const [shown, setShown] = useState<Severity | 'all'>('all');
    const [text, setText] = useState('');
    const kind = queryOf(usePage().url).get('kind');

    const inScope = useMemo(
        () => problems.filter(({ code, entity }) => (!kind || code === kind) && includes(entity)),
        [problems, kind, includes],
    );
    const apart = useMemo(
        () => (scope ? [] : admin_problems.filter(({ code }) => !kind || code === kind)),
        [scope, admin_problems, kind],
    );
    const [rows, apartShown] = useMemo(() => {
        const needle = text.trim().toLowerCase();
        const isShown = (severity: Severity) => shown === 'all' || severity === shown;
        const rows = inScope.filter((problem) => {
            const { title, hint } = describeProblem(problem, abilities);
            const entityLabel = find(problem.entity)?.label ?? problem.label;
            const typeLabel = entities[problem.entity.entity_type].label;

            return isShown(problem.severity) && matches(needle, [title, hint, entityLabel, typeLabel]);
        });
        // What isn't in the inventory stands above the table, but it counts with it...
        const apartShown = apart.filter((problem) => {
            const { title, hint } = describeAdminProblem(problem);

            return isShown(problem.severity) && matches(needle, [title, hint]);
        });

        return [rows, apartShown];
    }, [inScope, apart, shown, text, find, abilities]);
    const isFiltered = Boolean(kind || text.trim() || shown !== 'all');
    const groups = useMemo(
        () =>
            kindsOf(rows).map(({ code, severity, problems: ofKind }): DataTableGroup<Problem> => ({
                key: code,
                label: kindNameOf(code),
                icon: <SeverityIcon severity={severity} />,
                startsClosed: !isFiltered && ofKind.length > OPEN_KIND,
                match: (problem) => problem.code === code,
            })),
        [rows, isFiltered],
    );
    const count = (severity: Severity) =>
        [...inScope, ...apart].filter((problem) => problem.severity === severity).length;

    const columns = useMemo<DataTableColumnDef<Problem>[]>(
        () => [
            {
                id: 'problem',
                enableHiding: false,
                accessorFn: (problem) =>
                    `${severityOrder[problem.severity]}:${describeProblem(problem, abilities).title}`,
                meta: {
                    label: 'Masalah',
                    icon: IconAlertTriangle,
                    cellClassName: 'min-w-72 whitespace-normal',
                },
                cell: ({ row }) => {
                    const problem = row.original;
                    const { title, hint } = describeProblem(problem, abilities);

                    return (
                        <div className="flex gap-2 py-1.5">
                            <span className="pt-0.5">
                                <SeverityIcon severity={problem.severity} />
                            </span>
                            <div className="min-w-0">
                                <p className="wrap-anywhere">{title}</p>
                                <p className="text-xs text-muted-foreground">{hint}</p>
                                <MutedNote subject={keyOf(problem.entity)} code={problem.code} />
                                <OperationalLinks
                                    runbookUrl={problem.runbook_url}
                                    incidentUrl={problem.incident_url}
                                    compact
                                    className="mt-1"
                                />
                            </div>
                            <ProblemAction problem={problem} className="ml-auto" />
                        </div>
                    );
                },
            },
            {
                id: 'entity',
                accessorFn: (problem) => find(problem.entity)?.label ?? problem.label,
                meta: { label: 'Di', icon: IconLink, cellClassName: 'max-w-64' },
                cell: ({ row }) => <EntityChip entity={row.original.entity} />,
            },
            {
                id: 'type',
                accessorFn: (problem) => entities[problem.entity.entity_type].label,
                meta: { label: 'Jenis', icon: IconCategory, cellClassName: 'text-muted-foreground' },
                cell: ({ row }) => entities[row.original.entity.entity_type].label,
            },
        ],
        [find, abilities],
    );

    return (
        <Page icon={IconAlertTriangle} title="Masalah">
            {interruptions.length + apartShown.length > 0 && (
                <div className="max-h-1/2 shrink-0 divide-y overflow-y-auto border-b">
                    {apartShown.length > 0 && <AdminProblems problems={apartShown} />}
                    {interruptions.length > 0 && <Interruptions interruptions={interruptions} />}
                </div>
            )}
            <DataTable
                columns={columns}
                data={rows}
                groups={groups}
                toolbar={(table) => (
                    <Toolbar label={scope ? scope.label : 'Semua'} count={rows.length + apartShown.length}>
                        {kind && (
                            <Badge variant="secondary" className="ml-1">
                                {kindNameOf(kind)}
                                <button
                                    type="button"
                                    aria-label="Tampilkan semua jenis masalah"
                                    onClick={() =>
                                        router.get('/problems', {}, { preserveState: true, preserveScroll: true })
                                    }
                                >
                                    <IconX className="size-3" />
                                </button>
                            </Badge>
                        )}
                        <div className="ml-auto flex flex-wrap items-center gap-1.5">
                            <DataTableFilter value={text} onChange={setText} />
                            <DataTableViewOptions table={table} />
                            <Tabs value={shown} onValueChange={(value) => setShown(value as Severity | 'all')}>
                                <TabsList>
                                    <TabsTrigger value="all">Semua</TabsTrigger>
                                    {(Object.keys(severities) as Severity[]).map((severity) => (
                                        <TabsTrigger key={severity} value={severity}>
                                            {severities[severity].label}
                                            <span className="text-foreground-light">{count(severity)}</span>
                                        </TabsTrigger>
                                    ))}
                                </TabsList>
                            </Tabs>
                        </div>
                    </Toolbar>
                )}
                empty={
                    <Empty>
                        <IconCircleCheck className="size-6 text-tag-green-foreground" />
                        <p>
                            {apartShown.length > 0 ? 'Tidak ada masalah lain di sini.' : 'Tidak ada masalah di sini.'}
                        </p>
                    </Empty>
                }
            />
        </Page>
    );
}
