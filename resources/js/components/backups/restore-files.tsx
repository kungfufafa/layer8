import { useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { formatDateTime } from '@/lib/inventory';
import type { Backup, Destination, Plan, Server } from '@/types/backups';

interface Props {
    plan: Plan;
    backup: Backup;
    destinations: Destination[];
    servers: Server[];
    onClose: () => void;
}

/** Unpacks a backup of files into a folder that doesn't exist yet, so that nothing is written over. */
export function RestoreFiles({ plan, backup, destinations, servers, onClose }: Props) {
    const { data, setData, errors, processing, post } = useForm({
        compute_node_id: servers.find(({ name }) => name === plan.server)?.id ?? null,
        folder: '',
        side: 'first' as 'first' | 'copy',
    });
    const nameOf = (id: number | undefined) => destinations.find((destination) => destination.id === id)?.name;
    const copyAt = backup.copy?.status === 'succeeded' ? nameOf(backup.copy.backup_destination_id) : undefined;
    const inside = plan.source.kind === 'paths' ? ' Isinya ada di dalamnya dengan path lengkapnya.' : '';

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post(`/backups/${backup.id}/restores`, { preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>Pulihkan backup {formatDateTime(backup.started_at)}</DialogTitle>
                    <DialogDescription>
                        Dibuka di folder baru, jadi tidak ada file yang ditimpa. File aslinya tetap di tempatnya.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    <FormField id="restore_server" label="Server" error={errors.compute_node_id}>
                        <Choice
                            id="restore_server"
                            value={String(data.compute_node_id ?? '')}
                            choices={Object.fromEntries(servers.map(({ id, name }) => [String(id), name]))}
                            aria-invalid={Boolean(errors.compute_node_id)}
                            onChange={(id) => setData('compute_node_id', Number(id))}
                        />
                    </FormField>
                    <FormField
                        id="folder"
                        label="Folder baru"
                        hint={`Belum boleh ada, nanti dibuat oleh Layer8.${inside}`}
                        error={errors.folder}
                    >
                        <Input
                            id="folder"
                            autoComplete="off"
                            spellCheck={false}
                            placeholder="/srv/pulihan"
                            value={data.folder}
                            aria-invalid={Boolean(errors.folder)}
                            onChange={(event) => setData('folder', event.target.value)}
                        />
                    </FormField>
                    {copyAt && (
                        <FormField id="side" label="Ambil dari" error={errors.side}>
                            <Choice
                                id="side"
                                value={data.side}
                                choices={{
                                    first: nameOf(backup.backup_destination_id) ?? 'Penyimpanan pertama',
                                    copy: `${copyAt} (salinan kedua)`,
                                }}
                                onChange={(side) => setData('side', side as 'first' | 'copy')}
                            />
                        </FormField>
                    )}
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            Pulihkan
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
