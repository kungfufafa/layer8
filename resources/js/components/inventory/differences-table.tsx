import { router } from '@inertiajs/react';
import {
    IconBox,
    IconCheck,
    IconCircleDot,
    IconCloud,
    IconCloudUpload,
    IconDotsVertical,
    IconEyeOff,
    IconForms,
    IconPlugConnected,
    IconStack2,
} from '@tabler/icons-react';
import type { RowSelectionState } from '@tanstack/react-table';
import { cn } from 'cn';
import { useMemo, useState } from 'react';

import { EntityChip } from '@/components/inventory/entity-chip';
import { EntityIcon } from '@/components/inventory/entity-icon';
import { PublishDifference } from '@/components/inventory/publish-difference';
import { Empty, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import {
    createActionsColumn,
    createSelectColumn,
    DataTable,
    type DataTableColumnDef,
    DataTableFilter,
    DataTableViewOptions,
} from '@/components/ui/data-table';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import {
    actionOf,
    applyDifferences,
    differenceKinds,
    ignoreDifferences,
    labelOfField,
    reverseActionOf,
    sidesOf,
} from '@/lib/differences';
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import type { Difference, DifferenceKind } from '@/types/inventory';

type View = 'all' | DifferenceKind | 'ignored';

const views: Record<View, { label: string; includes: (difference: Difference) => boolean }> = {
    all: { label: 'Semua', includes: ({ ignored_id }) => ignored_id === null },
    missing: {
        label: differenceKinds.missing.label,
        includes: (it) => it.ignored_id === null && it.kind === 'missing',
    },
    changed: {
        label: differenceKinds.changed.label,
        includes: (it) => it.ignored_id === null && it.kind === 'changed',
    },
    gone: { label: differenceKinds.gone.label, includes: (it) => it.ignored_id === null && it.kind === 'gone' },
    ignored: { label: 'Diabaikan', includes: ({ ignored_id }) => ignored_id !== null },
};

/** What the two sides disagree about: one field, or the whole item. */
const subjectOf = ({ entity_type, field }: Difference) =>
    field ? labelOfField(entity_type, field) : entities[entity_type].label;

const sideClassName = 'min-w-36 max-w-72 py-1.5 whitespace-normal wrap-anywhere';

const columns: DataTableColumnDef<Difference>[] = [
    {
        id: 'item',
        accessorFn: ({ label }) => label,
        enableHiding: false,
        meta: { label: 'Item', icon: IconBox, cellClassName: 'max-w-64 max-md:max-w-44' },
        cell: ({ row }) => {
            const { entity, entity_type, label } = row.original;
            const { label: type } = entities[entity_type];

            return entity ? (
                <EntityChip entity={entity} />
            ) : (
                <Badge variant="secondary" title={`${type}: ${label}`}>
                    <EntityIcon type={entity_type} label={label} /> <span className="truncate">{label}</span>
                </Badge>
            );
        },
    },
    {
        id: 'kind',
        accessorFn: ({ kind }) => differenceKinds[kind].label,
        meta: { label: 'Perbedaan', icon: IconCircleDot },
        cell: ({ row }) => {
            const { label, color } = differenceKinds[row.original.kind];

            return <Badge variant={color}>{label}</Badge>;
        },
    },
    {
        id: 'subject',
        accessorFn: subjectOf,
        meta: { label: 'Yang dibandingkan', icon: IconForms },
        cell: ({ row }) => subjectOf(row.original),
    },
    {
        id: 'recorded',
        accessorFn: (difference) => sidesOf(difference)[0],
        meta: { label: 'Di Layer8', icon: IconStack2, cellClassName: sideClassName },
        cell: ({ row: { original: difference } }) => (
            <span
                className={cn(
                    'text-muted-foreground',
                    difference.kind === 'changed' && difference.recorded !== null && 'line-through',
                )}
            >
                {sidesOf(difference)[0]}
            </span>
        ),
    },
    {
        id: 'observed',
        accessorFn: (difference) => sidesOf(difference)[1],
        meta: { label: 'Aslinya', icon: IconCloud, cellClassName: sideClassName },
        cell: ({ row }) => sidesOf(row.original)[1],
    },
    {
        id: 'source',
        accessorFn: ({ source }) => source,
        meta: { label: 'Sumber', icon: IconPlugConnected, cellClassName: 'max-w-48 truncate' },
        cell: ({ row }) => row.original.source,
    },
];

interface ActionsProps {
    difference: Difference;
    onPublish: () => void;
}

function DifferenceActions({ difference, onPublish }: ActionsProps) {
    const { key, label, source, ignored_id } = difference;
    const reverseAction = reverseActionOf(difference);
    const { canEdit, isAdmin, canOpen } = useRole();

    if (!canEdit || !canOpen('/applied-differences')) {
        return null;
    }

    if (ignored_id !== null) {
        return (
            <Button
                variant="outline"
                size="sm"
                onClick={() => router.delete(`/ignored-differences/${ignored_id}`, { preserveScroll: true })}
            >
                Tampilkan lagi
            </Button>
        );
    }

    return (
        <>
            <Button variant="outline" size="sm" className="max-md:hidden" onClick={() => applyDifferences([key])}>
                {actionOf(difference)}
            </Button>
            <DropdownMenu>
                <DropdownMenuTrigger
                    render={<Button variant="ghost" size="icon-sm" aria-label={`Pilihan lain untuk ${label}`} />}
                >
                    <IconDotsVertical />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-auto">
                    <DropdownMenuItem className="md:hidden" onClick={() => applyDifferences([key])}>
                        <IconCheck /> {actionOf(difference)}
                    </DropdownMenuItem>
                    {reverseAction && isAdmin && (
                        <DropdownMenuItem onClick={onPublish}>
                            <IconCloudUpload /> {reverseAction} di {source}
                        </DropdownMenuItem>
                    )}
                    <DropdownMenuItem onClick={() => ignoreDifferences([key])}>
                        <IconEyeOff /> Abaikan
                    </DropdownMenuItem>
                </DropdownMenuContent>
            </DropdownMenu>
        </>
    );
}

export function DifferencesTable({ differences }: { differences: Difference[] }) {
    const { canEdit: mayEdit, canOpen } = useRole();
    const canEdit = mayEdit && canOpen('/applied-differences');
    const [view, setView] = useState<View>('all');
    const [text, setText] = useState('');
    const [selection, setSelection] = useState<RowSelectionState>({});
    const [publishing, setPublishing] = useState<Difference | null>(null);

    const rows = useMemo(() => {
        const needle = text.trim().toLowerCase();

        return differences.filter(
            (difference) =>
                views[view].includes(difference) &&
                [difference.label, difference.source, subjectOf(difference), ...sidesOf(difference)].some((value) =>
                    value.toLowerCase().includes(needle),
                ),
        );
    }, [differences, view, text]);
    const selectedKeys = rows.filter(({ key }) => selection[key]).map(({ key }) => key);
    const clearSelection = () => setSelection({});

    const viewColumns = useMemo(
        () => [
            ...(canEdit && view !== 'ignored'
                ? [createSelectColumn<Difference>({ getLabel: ({ label }) => label })]
                : []),
            ...columns,
            createActionsColumn<Difference>((difference) => (
                <DifferenceActions difference={difference} onPublish={() => setPublishing(difference)} />
            )),
        ],
        [view, canEdit],
    );

    return (
        <div className="flex flex-col gap-3">
            <Tabs
                value={view}
                onValueChange={(value) => {
                    setView(value as View);
                    clearSelection();
                }}
                className="[scrollbar-width:none] overflow-x-auto overflow-y-hidden"
            >
                <TabsList variant="line" className="min-w-max">
                    {Object.entries(views).map(([key, { label, includes }]) => (
                        <TabsTrigger key={key} value={key}>
                            {label}
                            <span className="text-foreground-light">{differences.filter(includes).length}</span>
                        </TabsTrigger>
                    ))}
                </TabsList>
            </Tabs>
            <Card>
                <DataTable
                    isEmbedded
                    columns={viewColumns}
                    data={rows}
                    getRowId={({ key }) => key}
                    rowSelection={selection}
                    onRowSelectionChange={setSelection}
                    toolbar={(table) => (
                        <Toolbar label={views[view].label} count={rows.length}>
                            {canEdit && selectedKeys.length > 0 && (
                                <span className="ml-2 flex items-center gap-1.5 text-xs font-normal text-primary">
                                    {selectedKeys.length} dipilih
                                    <Button
                                        size="sm"
                                        className="ml-1"
                                        onClick={() => applyDifferences(selectedKeys, clearSelection)}
                                    >
                                        Samakan Layer8
                                    </Button>
                                    <Button
                                        variant="outline"
                                        size="sm"
                                        onClick={() => ignoreDifferences(selectedKeys, clearSelection)}
                                    >
                                        Abaikan
                                    </Button>
                                </span>
                            )}
                            <div className="ml-auto flex items-center gap-1">
                                <DataTableFilter value={text} onChange={setText} />
                                <DataTableViewOptions table={table} />
                            </div>
                        </Toolbar>
                    )}
                    empty={
                        <Empty>
                            <p>{text ? 'Tidak ada yang cocok.' : 'Tidak ada perbedaan di sini.'}</p>
                        </Empty>
                    }
                />
            </Card>
            {publishing && <PublishDifference difference={publishing} onClose={() => setPublishing(null)} />}
        </div>
    );
}
