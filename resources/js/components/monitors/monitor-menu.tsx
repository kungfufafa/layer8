import { router, usePage } from '@inertiajs/react';
import {
    IconDotsVertical,
    IconPencil,
    IconPlayerPause,
    IconPlayerPlay,
    IconRefresh,
    IconTrash,
} from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';
import { toast } from 'sonner';

import { IncidentItems } from '@/components/incident-items';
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
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { incidentOfMonitor, questionAbout } from '@/lib/incidents';
import { windowHref, windowTargetOf } from '@/lib/maintenance';
import type { WatchedMonitor } from '@/types/monitors';

export function MonitorMenu({ monitor }: { monitor: WatchedMonitor }) {
    const [action, setAction] = useState<'edit' | 'remove' | null>(null);
    const [isChecking, setIsChecking] = useState(false);
    const { id, name, entity, is_paused, changeable } = monitor;
    const close = () => setAction(null);
    const { url } = usePage();
    const { find } = useDirectory();
    const { canEdit } = useRole();
    const mayChange = canEdit && changeable;
    const incident = incidentOfMonitor(monitor);

    const check = () =>
        router.post(
            `/monitors/${id}/check`,
            {},
            {
                preserveScroll: true,
                only: ['monitors', 'checked_at'],
                onStart: () => setIsChecking(true),
                onFinish: () => setIsChecking(false),
                onError: (errors) => toast.error(Object.values(errors).join(' ') || 'Gagal mengecek sekarang.'),
            },
        );

    const togglePause = () => {
        const url = `/monitors/${id}/pause`;
        const options = { preserveScroll: true, only: ['monitors'] };

        if (is_paused) {
            router.delete(url, options);
        } else {
            router.post(url, {}, options);
        }
    };

    return (
        <>
            <DropdownMenu>
                <DropdownMenuTrigger
                    render={
                        <Button
                            variant="ghost"
                            size="icon-sm"
                            aria-label={`Aksi untuk ${name}`}
                            aria-busy={isChecking}
                        />
                    }
                >
                    {isChecking ? <IconRefresh className="animate-spin" /> : <IconDotsVertical />}
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-auto">
                    <IncidentItems
                        incident={incident}
                        question={incident ? questionAbout(incident) : `Seberapa sering ${name} mati belakangan ini?`}
                        windowHref={
                            mayChange
                                ? windowHref({
                                      target: windowTargetOf(entity, find),
                                      reason: incident ? `Menangani ${incident.title}` : `Pemeliharaan ${name}`,
                                      back: url,
                                  })
                                : undefined
                        }
                    />
                    {mayChange && (
                        <>
                            <DropdownMenuSeparator />
                            {!is_paused && (
                                <DropdownMenuItem disabled={isChecking} onClick={check}>
                                    <IconRefresh className={cn(isChecking && 'animate-spin')} />
                                    {isChecking ? 'Mengecek...' : 'Cek sekarang'}
                                </DropdownMenuItem>
                            )}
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
                        </>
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
