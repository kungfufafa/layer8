import { router } from '@inertiajs/react';
import {
    IconActivity,
    IconArrowBackUp,
    IconBox,
    IconClock,
    IconFileText,
    IconHistory,
    IconUser,
} from '@tabler/icons-react';
import { useMemo, useState } from 'react';
import { toast } from 'sonner';

import { EntityChip } from '@/components/inventory/entity-chip';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
    createActionsColumn,
    DataTable,
    type DataTableColumnDef,
    DataTableFilter,
    DataTableViewOptions,
} from '@/components/ui/data-table';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import { changeActions, formatDateTime } from '@/lib/inventory';
import type { Change } from '@/types/inventory';

function restore(change: Change) {
    router.post(
        `/changes/${change.id}/restoration`,
        {},
        {
            preserveScroll: true,
            onError: (errors) => toast.error(Object.values(errors).join(' ')),
        },
    );
}

export default function Index({ changes, restorable }: { changes: Change[]; restorable: number[] }) {
    const { find } = useDirectory();
    const { canEdit } = useRole();
    const [text, setText] = useState('');

    const rows = useMemo(() => {
        const needle = text.trim().toLowerCase();

        if (!needle) {
            return changes;
        }

        return changes.filter((change) => {
            const action = changeActions[change.action].label;
            const entity = change.entity_id ? { entity_type: change.entity_type, id: change.entity_id } : null;
            const itemLabel = entity
                ? (find(entity)?.label ?? entities[change.entity_type].label)
                : entities[change.entity_type].label;

            return [change.summary, action, change.changed_by || 'Sistem', itemLabel].some((value) =>
                value.toLowerCase().includes(needle),
            );
        });
    }, [changes, text, find]);

    const columns = useMemo<DataTableColumnDef<Change>[]>(
        () => [
            {
                id: 'changed_at',
                enableHiding: false,
                accessorFn: (change) => change.changed_at,
                meta: { label: 'Waktu', icon: IconClock, cellClassName: 'text-muted-foreground' },
                cell: ({ row }) => formatDateTime(row.original.changed_at),
            },
            {
                id: 'action',
                accessorFn: (change) => changeActions[change.action].label,
                meta: { label: 'Aksi', icon: IconActivity },
                cell: ({ row }) => {
                    const action = changeActions[row.original.action];

                    return <Badge variant={action.color}>{action.label}</Badge>;
                },
            },
            {
                id: 'summary',
                accessorFn: (change) => change.summary,
                meta: { label: 'Ringkasan', icon: IconFileText, cellClassName: 'max-w-md truncate' },
                cell: ({ row }) => <span title={row.original.summary}>{row.original.summary}</span>,
            },
            {
                id: 'item',
                accessorFn: (change) => {
                    const entity = change.entity_id ? { entity_type: change.entity_type, id: change.entity_id } : null;

                    return (entity && find(entity)?.label) || entities[change.entity_type].label;
                },
                meta: { label: 'Item', icon: IconBox, cellClassName: 'max-w-64' },
                cell: ({ row }) => {
                    const { entity_type, entity_id } = row.original;
                    const entity = entity_id ? { entity_type, id: entity_id } : null;

                    return entity && find(entity) ? (
                        <EntityChip entity={entity} />
                    ) : (
                        <span className="text-muted-foreground">{entities[entity_type].label}</span>
                    );
                },
            },
            {
                id: 'changed_by',
                accessorFn: (change) => change.changed_by || 'Sistem',
                meta: { label: 'Oleh', icon: IconUser },
                cell: ({ row }) => row.original.changed_by || 'Sistem',
            },
            createActionsColumn((change) => {
                if (canEdit && restorable.includes(change.id)) {
                    return (
                        <Button variant="outline" size="sm" onClick={() => restore(change)}>
                            <IconArrowBackUp /> Pulihkan
                        </Button>
                    );
                }

                return change.restored_at && <span className="text-muted-foreground">Sudah dipulihkan</span>;
            }),
        ],
        [find, restorable, canEdit],
    );

    return (
        <Page icon={IconHistory} title="Riwayat">
            <DataTable
                columns={columns}
                data={rows}
                getRowId={(change) => String(change.id)}
                toolbar={(table) => (
                    <Toolbar label="Perubahan terakhir" count={rows.length}>
                        <div className="ml-auto flex items-center gap-1">
                            <DataTableFilter value={text} onChange={setText} />
                            <DataTableViewOptions table={table} />
                        </div>
                    </Toolbar>
                )}
                empty={
                    <Empty>
                        <p>{changes.length === 0 ? 'Belum ada perubahan yang tercatat.' : 'Tidak ada yang cocok.'}</p>
                    </Empty>
                }
            />
        </Page>
    );
}
