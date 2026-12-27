import { router } from '@inertiajs/react';
import { IconDotsVertical, IconPencil, IconPlayerPause, IconPlayerPlay, IconTrash } from '@tabler/icons-react';
import { useState } from 'react';

import { MonitorForm } from '@/components/monitors/monitor-form';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useRole } from '@/hooks/use-role';
import type { WatchedMonitor } from '@/types/monitors';

export function MonitorMenu({ monitor }: { monitor: WatchedMonitor }) {
    const [action, setAction] = useState<'edit' | 'remove' | null>(null);
    const { id, name, entity, is_paused, changeable } = monitor;
    const close = () => setAction(null);
    const { canEdit } = useRole();

    const togglePause = () => {
        const url = `/monitors/${id}/pause`;
        const options = { preserveScroll: true, only: ['monitors'] };

        if (is_paused) {
            router.delete(url, options);
        } else {
            router.post(url, {}, options);
        }
    };

    if (!canEdit || !changeable) {
        return null;
    }

    return (
        <>
            <DropdownMenu>
                <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}>
                    <IconDotsVertical />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-auto">
                    <DropdownMenuItem onClick={togglePause}>
                        {is_paused ? <IconPlayerPlay /> : <IconPlayerPause />}
                        {is_paused ? 'Lanjutkan' : 'Jeda'}
                    </DropdownMenuItem>
                    <DropdownMenuItem onClick={() => setAction('edit')}>
                        <IconPencil /> {entity ? 'Ganti alamat yang dicek' : 'Ubah'}
                    </DropdownMenuItem>
                    {!entity && (
                        <DropdownMenuItem variant="destructive" onClick={() => setAction('remove')}>
                            <IconTrash /> Berhenti pantau
                        </DropdownMenuItem>
                    )}
                </DropdownMenuContent>
            </DropdownMenu>
            {action === 'edit' && <MonitorForm monitor={monitor} onClose={close} />}
            {action === 'remove' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Berhenti memantau {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                Riwayatnya ikut dihapus. Untuk berhenti sementara saja, pilih Jeda.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction
                                variant="destructive"
                                onClick={() =>
                                    router.delete(`/monitors/${id}`, { preserveScroll: true, onSuccess: close })
                                }
                            >
                                Berhenti
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </>
    );
}
