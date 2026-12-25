import { router } from '@inertiajs/react';
import { IconDotsVertical, IconLogin2, IconPencil, IconTrash } from '@tabler/icons-react';
import { useState } from 'react';

import { DestinationForm } from '@/components/backups/destination-form';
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
import { Status } from '@/components/ui/status';
import { useRole } from '@/hooks/use-role';
import { addressOf, destinationKinds } from '@/lib/backups';
import type { Destination, Plan } from '@/types/backups';

interface Props {
    destination: Destination;
    destinations: Destination[];
    plans: Plan[];
    googleCallback: string;
}

export function DestinationRow({ destination, destinations, plans, googleCallback }: Props) {
    const [action, setAction] = useState<'edit' | 'remove' | null>(null);
    const { id, name, kind, checked_at, failure } = destination;
    const { icon: Icon, label } = destinationKinds[kind];
    const users = plans.filter((plan) => plan.backup_destination_id === id).map((plan) => plan.name);
    const isReady = checked_at !== null && failure === null;
    const close = () => setAction(null);
    const logIn = () => router.get(`/backup-destinations/${id}/authorization`);
    const { isAdmin } = useRole();

    return (
        <li aria-label={name} className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 pr-2 pl-3">
            <Icon className="size-5 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1 basis-48">
                <p className="truncate font-medium">{name}</p>
                {failure && <p className="text-xs wrap-anywhere text-destructive">{failure}</p>}
                <p className="truncate text-xs text-muted-foreground">
                    {[name !== label && label, addressOf(destination)].filter(Boolean).join(' · ')}
                </p>
            </div>
            <div className="ml-auto flex items-center gap-3">
                {isAdmin && kind === 'drive' && !isReady && (
                    <Button variant="outline" size="sm" className="max-md:hidden" onClick={logIn}>
                        <IconLogin2 /> Masuk ke Google
                    </Button>
                )}
                <Status color={isReady ? 'green' : 'red'}>{isReady ? 'Siap' : 'Belum bisa dipakai'}</Status>
                {isAdmin && (
                    <DropdownMenu>
                        <DropdownMenuTrigger
                            render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}
                        >
                            <IconDotsVertical />
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-auto">
                            <DropdownMenuItem onClick={() => setAction('edit')}>
                                <IconPencil /> Ubah
                            </DropdownMenuItem>
                            {kind === 'drive' && (
                                <DropdownMenuItem onClick={logIn}>
                                    <IconLogin2 /> {isReady ? 'Masuk lagi ke Google' : 'Masuk ke Google'}
                                </DropdownMenuItem>
                            )}
                            <DropdownMenuItem variant="destructive" onClick={() => setAction('remove')}>
                                <IconTrash /> Hapus
                            </DropdownMenuItem>
                        </DropdownMenuContent>
                    </DropdownMenu>
                )}
            </div>
            {action === 'edit' && (
                <DestinationForm
                    destination={destination}
                    destinations={destinations}
                    googleCallback={googleCallback}
                    onClose={close}
                />
            )}
            {action === 'remove' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>
                                {users.length > 0 ? `${name} masih dipakai` : `Hapus ${name}?`}
                            </AlertDialogTitle>
                            <AlertDialogDescription>
                                {users.length > 0
                                    ? `Pindahkan dulu backup ${users.join(', ')} ke penyimpanan lain, atau hentikan.`
                                    : 'Loginnya dihapus dari Layer8. File backup yang sudah ada di sana tidak dihapus.'}
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>{users.length > 0 ? 'Tutup' : 'Batal'}</AlertDialogCancel>
                            {users.length === 0 && (
                                <AlertDialogAction
                                    variant="destructive"
                                    onClick={() =>
                                        router.delete(`/backup-destinations/${id}`, {
                                            preserveScroll: true,
                                            onSuccess: close,
                                        })
                                    }
                                >
                                    Hapus
                                </AlertDialogAction>
                            )}
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </li>
    );
}
