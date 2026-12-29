import { router } from '@inertiajs/react';
import { IconClock, IconDotsVertical, IconHistory, IconPlayerPlay, IconRestore, IconTrash } from '@tabler/icons-react';
import { useState } from 'react';

import { PlanForm } from '@/components/backups/plan-form';
import { StorageLinks } from '@/components/backups/storage-links';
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
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useRole } from '@/hooks/use-role';
import {
    describeCopy,
    describeSchedule,
    encryptionOf,
    isBusy,
    planStatuses,
    sourceIcons,
    statusOf,
    storagesOf,
    triedAs,
} from '@/lib/backups';
import { formatDateTime } from '@/lib/inventory';
import type { Destination, Plan } from '@/types/backups';

interface Props {
    plan: Plan;
    destinations: Destination[];
    onOpen: () => void;
}

export function PlanRow({ plan, destinations, onOpen }: Props) {
    const [action, setAction] = useState<'edit' | 'remove' | null>(null);
    const { id, name, last_succeeded_at, backups } = plan;
    const [latest] = backups;
    const newest = backups.find(({ status }) => status === 'succeeded');
    const { label, color } = planStatuses[statusOf(plan)];
    const destination = destinations.find(({ id }) => id === plan.backup_destination_id);
    const storages = storagesOf(plan, destinations);
    const storageNames = storages.map(({ name }) => name).join(' dan ');
    const copyFailure = latest?.copy?.status === 'failed' && describeCopy(latest.copy, destinations);
    const canTestCopy = newest?.copy?.status === 'succeeded' && destination?.failure != null;
    const test = (side: 'first' | 'copy') =>
        router.post(`/backups/${newest?.id}/test`, { side }, { preserveScroll: true, only: ['plans'] });
    const close = () => setAction(null);
    const { isAdmin } = useRole();
    const Icon = sourceIcons[plan.source.kind];

    return (
        <li aria-label={name} className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 pr-2 pl-3">
            <Icon className="size-5 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1 basis-48">
                <button
                    type="button"
                    onClick={onOpen}
                    className="block max-w-full truncate font-medium hover:underline"
                >
                    {name}
                </button>
                {latest && (latest.failure ?? latest.test_failure) && (
                    <p className="text-xs whitespace-pre-line wrap-anywhere text-destructive">
                        {latest.failure ?? `Gagal ${triedAs(plan.source)}: ${latest.test_failure}`}
                    </p>
                )}
                {copyFailure && (
                    <p className="text-xs whitespace-pre-line wrap-anywhere text-destructive">{copyFailure}</p>
                )}
                <p className="text-xs text-muted-foreground">
                    {describeSchedule(plan)}
                    {storages.length > 0 && (
                        <>
                            {' ke '}
                            <StorageLinks storages={storages} />
                        </>
                    )}
                    {[
                        encryptionOf(plan, destinations),
                        last_succeeded_at && `terakhir berhasil ${formatDateTime(last_succeeded_at)}`,
                    ]
                        .filter(Boolean)
                        .map((part) => ` · ${part}`)}
                </p>
            </div>
            <div className="ml-auto flex items-center gap-3">
                <Badge variant={color}>{label}</Badge>
                <DropdownMenu>
                    <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}>
                        <IconDotsVertical />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end" className="w-auto">
                        {isAdmin && (
                            <>
                                <DropdownMenuItem
                                    disabled={isBusy(plan)}
                                    onClick={() =>
                                        router.post(
                                            '/backups',
                                            { backup_plan_id: id },
                                            { preserveScroll: true, only: ['plans'] },
                                        )
                                    }
                                >
                                    <IconPlayerPlay /> Backup sekarang
                                </DropdownMenuItem>
                                <DropdownMenuItem disabled={!newest || isBusy(plan)} onClick={() => test('first')}>
                                    <IconRestore /> Coba restore
                                </DropdownMenuItem>
                                {canTestCopy && (
                                    <DropdownMenuItem disabled={isBusy(plan)} onClick={() => test('copy')}>
                                        <IconRestore /> Coba restore dari salinan kedua
                                    </DropdownMenuItem>
                                )}
                            </>
                        )}
                        <DropdownMenuItem onClick={onOpen}>
                            <IconHistory /> Lihat isi backup
                        </DropdownMenuItem>
                        {isAdmin && (
                            <>
                                <DropdownMenuItem onClick={() => setAction('edit')}>
                                    <IconClock /> Ubah jadwal
                                </DropdownMenuItem>
                                <DropdownMenuItem variant="destructive" onClick={() => setAction('remove')}>
                                    <IconTrash /> Berhenti backup
                                </DropdownMenuItem>
                            </>
                        )}
                    </DropdownMenuContent>
                </DropdownMenu>
            </div>
            {action === 'edit' && <PlanForm plan={plan} destinations={destinations} onClose={close} />}
            {action === 'remove' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Berhenti mem-backup {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                File yang sudah tersimpan tetap ada di {storageNames || 'penyimpanannya'}, tapi
                                daftarnya hilang dari Layer8. Kunci enkripsinya tetap disimpan, jadi file yang
                                terenkripsi masih bisa dibuka dengan &ldquo;Tampilkan kunci&rdquo;.{' '}
                                {plan.source.kind === 'database'
                                    ? 'Databasenya sendiri tidak berubah.'
                                    : 'File di servernya sendiri tidak berubah.'}
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction
                                variant="destructive"
                                onClick={() =>
                                    router.delete(`/backup-plans/${id}`, { preserveScroll: true, onSuccess: close })
                                }
                            >
                                Berhenti
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </li>
    );
}
