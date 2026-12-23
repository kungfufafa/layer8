import { router } from '@inertiajs/react';
import { IconArrowBackUp, IconHistory } from '@tabler/icons-react';
import { toast } from 'sonner';

import { EntityChip } from '@/components/inventory/entity-chip';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { useDirectory } from '@/hooks/use-directory';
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

    return (
        <Page icon={IconHistory} title="Riwayat">
            <Toolbar label="Perubahan terakhir" count={changes.length} />

            <div className="min-h-0 flex-1 overflow-y-auto pl-3">
                {changes.length > 0 ? (
                    <Table className="border-t border-border-light">
                        <TableHeader>
                            <TableRow>
                                <TableHead>Waktu</TableHead>
                                <TableHead>Aksi</TableHead>
                                <TableHead>Ringkasan</TableHead>
                                <TableHead>Item</TableHead>
                                <TableHead>Oleh</TableHead>
                                <TableHead />
                            </TableRow>
                        </TableHeader>
                        <TableBody>
                            {changes.map((change) => {
                                const action = changeActions[change.action];
                                const { entity_type, entity_id } = change;
                                const entity = entity_id ? { entity_type, id: entity_id } : null;

                                return (
                                    <TableRow key={change.id}>
                                        <TableCell className="text-muted-foreground">
                                            {formatDateTime(change.changed_at)}
                                        </TableCell>
                                        <TableCell>
                                            <Badge variant={action.color}>{action.label}</Badge>
                                        </TableCell>
                                        <TableCell className="max-w-md truncate" title={change.summary}>
                                            {change.summary}
                                        </TableCell>
                                        <TableCell className="max-w-64">
                                            {entity && find(entity) ? (
                                                <EntityChip entity={entity} />
                                            ) : (
                                                <span className="text-muted-foreground">
                                                    {entities[entity_type].label}
                                                </span>
                                            )}
                                        </TableCell>
                                        <TableCell>{change.changed_by || 'Sistem'}</TableCell>
                                        <TableCell>
                                            {restorable.includes(change.id) && (
                                                <Button variant="outline" size="sm" onClick={() => restore(change)}>
                                                    <IconArrowBackUp /> Pulihkan
                                                </Button>
                                            )}
                                            {change.restored_at && (
                                                <span className="text-muted-foreground">Sudah dipulihkan</span>
                                            )}
                                        </TableCell>
                                    </TableRow>
                                );
                            })}
                        </TableBody>
                    </Table>
                ) : (
                    <Empty>
                        <p>Belum ada perubahan yang tercatat.</p>
                    </Empty>
                )}
            </div>
        </Page>
    );
}
