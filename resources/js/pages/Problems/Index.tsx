import { IconAlertTriangle, IconCategory, IconCircleCheck, IconLink } from '@tabler/icons-react';
import { useMemo, useState } from 'react';

import { StorageProblems } from '@/components/backups/storage-problems';
import { ProblemAction } from '@/components/inventory/problem-action';
import { EntityChip } from '@/components/inventory/entity-chip';
import { SeverityIcon } from '@/components/inventory/problem-list';
import { Interruptions } from '@/components/interruptions';
import { Empty, Page, Toolbar } from '@/components/page';
import { DataTable, type DataTableColumnDef, DataTableFilter, DataTableViewOptions } from '@/components/ui/data-table';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useDirectory } from '@/hooks/use-directory';
import { useAbilities } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { entities } from '@/lib/entities';
import { severities } from '@/lib/inventory';
import { describeProblem, describeStorageProblem } from '@/lib/problems';
import type { Interruption } from '@/types/interruptions';
import type { Problem, Severity, StorageProblem } from '@/types/inventory';

const matches = (needle: string, texts: string[]) =>
    !needle || texts.some((value) => value.toLowerCase().includes(needle));

const severityOrder: Record<Severity, number> = {
    error: 0,
    warning: 1,
    info: 2,
};

interface Props {
    problems: Problem[];
    /** Empty for anyone but admins. */
    storage_problems: StorageProblem[];
    interruptions: Interruption[];
}

export default function Index({ problems, storage_problems, interruptions }: Props) {
    const { find } = useDirectory();
    const { scope, includes } = useScope();
    const abilities = useAbilities();
    const [shown, setShown] = useState<Severity | 'all'>('all');
    const [text, setText] = useState('');

    const inScope = useMemo(() => problems.filter(({ entity }) => includes(entity)), [problems, includes]);
    const [rows, storages] = useMemo(() => {
        const needle = text.trim().toLowerCase();
        const isShown = (severity: Severity) => shown === 'all' || severity === shown;
        const rows = inScope.filter((problem) => {
            const { title, hint } = describeProblem(problem, abilities);
            const entityLabel = find(problem.entity)?.label ?? problem.label;
            const typeLabel = entities[problem.entity.entity_type].label;

            return isShown(problem.severity) && matches(needle, [title, hint, entityLabel, typeLabel]);
        });
        // Storages aren't items of the inventory, so they stand above the table, but they count with it...
        const storages = storage_problems.filter((problem) => {
            const { title, hint } = describeStorageProblem(problem);

            return isShown(problem.severity) && matches(needle, [title, hint]);
        });

        return [rows, storages];
    }, [inScope, storage_problems, shown, text, find, abilities]);
    const count = (severity: Severity) =>
        [...inScope, ...storage_problems].filter((problem) => problem.severity === severity).length;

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
            {interruptions.length + storages.length > 0 && (
                <div className="max-h-1/2 shrink-0 divide-y overflow-y-auto border-b">
                    {interruptions.length > 0 && <Interruptions interruptions={interruptions} />}
                    {storages.length > 0 && <StorageProblems problems={storages} />}
                </div>
            )}
            <DataTable
                columns={columns}
                data={rows}
                toolbar={(table) => (
                    <Toolbar label={scope ? scope.label : 'Semua'} count={rows.length + storages.length}>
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
                        <p>{storages.length > 0 ? 'Tidak ada masalah lain di sini.' : 'Tidak ada masalah di sini.'}</p>
                    </Empty>
                }
            />
        </Page>
    );
}
