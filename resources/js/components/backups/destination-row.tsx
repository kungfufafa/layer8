import { router } from '@inertiajs/react';
import {
    IconDotsVertical,
    IconHeartbeat,
    IconKey,
    IconLock,
    IconLockOpen,
    IconLogin2,
    IconPencil,
    IconTrash,
} from '@tabler/icons-react';
import { useState } from 'react';

import { DestinationForm } from '@/components/backups/destination-form';
import { EncryptionDialog, type EncryptionChange, KeysDialog } from '@/components/backups/encryption';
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
import {
    accesses,
    addressOf,
    choiceOf,
    describeRemoval,
    healthOf,
    logins,
    storageChoices,
    trashes,
    usageOf,
} from '@/lib/backups';
import { formatDateTime } from '@/lib/inventory';
import type { Destination, Plan, Removal, SelfSchedule } from '@/types/backups';

interface Props {
    destination: Destination;
    destinations: Destination[];
    /** The server showed another key than when it was first connected. */
    hasNewHostKey: boolean;
    plans: Plan[];
    callbacks: Callbacks;
    /** How many encryption keys the storage keeps, for admins. */
    keyCount: number;
    /** What removing it does to the backups kept there, for admins. */
    removal: Removal | null;
    /** Where Layer8 backs up its own database, for admins. */
    selfPlan: SelfSchedule | null;
}

/** Where Google and Microsoft send people back to after they log in. */
export interface Callbacks {
    google: string;
    microsoft: string;
}

export function DestinationRow({
    destination,
    destinations,
    hasNewHostKey,
    plans,
    callbacks,
    keyCount,
    removal,
    selfPlan,
}: Props) {
    const [action, setAction] = useState<'edit' | 'remove' | 'accept' | 'keys' | EncryptionChange | null>(null);
    const [isChecking, setIsChecking] = useState(false);
    const [refusal, setRefusal] = useState<string | null>(null);
    const { id, name, kind, access, checked_at, failure, failing_since, encryption_key_id } = destination;
    const { icon: Icon, label } = storageChoices[choiceOf(destination)];
    const health = healthOf(destination);
    const login = logins[kind];
    const uses = (plan: { backup_destination_id: number | null; copy_destination_id: number | null }) =>
        plan.backup_destination_id === id || plan.copy_destination_id === id;
    const users = [...plans.filter(uses).map((plan) => plan.name), ...(selfPlan && uses(selfPlan) ? ['Layer8'] : [])];
    const isReady = checked_at !== null && failure === null;
    const isEncrypted = encryption_key_id !== null;
    const details = [
        accesses[access],
        isEncrypted ? 'Backup baru terenkripsi' : 'Backup baru tidak terenkripsi',
        checked_at && `Dicek ${formatDateTime(checked_at)}`,
        checked_at && usageOf(destination),
    ].filter((detail) => typeof detail === 'string');
    const close = () => {
        setAction(null);
        setRefusal(null);
    };
    const remove = () =>
        router.delete(`/backup-destinations/${id}`, {
            preserveScroll: true,
            onSuccess: close,
            onError: (errors) => setRefusal(Object.values(errors).join(' ')),
        });
    const logIn = () => router.get(`/backup-destinations/${id}/authorization`);
    const checkAt = (url: string) =>
        router.post(
            url,
            {},
            {
                preserveScroll: true,
                only: ['destinations', 'new_host_keys'],
                onStart: () => setIsChecking(true),
                onFinish: () => setIsChecking(false),
            },
        );
    const check = () => checkAt(`/backup-destinations/${id}/check`);
    const acceptHostKey = () => {
        close();
        checkAt(`/backup-destinations/${id}/host-key`);
    };
    const { isAdmin } = useRole();

    return (
        <li aria-label={name} className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 pr-2 pl-3">
            <Icon className="size-5 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1 basis-48">
                <p className="truncate font-medium">{name}</p>
                {failure && (
                    <p className="text-xs wrap-anywhere text-destructive">
                        {failing_since && `Sejak ${formatDateTime(failing_since)}: `}
                        {failure}
                    </p>
                )}
                <p className="truncate text-xs text-muted-foreground">
                    {[name !== label && label, addressOf(destination)].filter(Boolean).join(' · ')}
                </p>
                <p className="text-xs text-muted-foreground">
                    {details.map((detail, index) => (
                        // A detail moves to the next line whole, rather than splitting a size from its unit...
                        <span key={detail} className="inline-block max-w-full wrap-break-word">
                            {detail}
                            {index < details.length - 1 && <span className="px-1">·</span>}
                        </span>
                    ))}
                </p>
                {checked_at && trashes[kind] && <p className="text-xs text-muted-foreground">{trashes[kind]}</p>}
            </div>
            <div className="ml-auto flex items-center gap-3">
                {isAdmin && hasNewHostKey && (
                    <Button variant="outline" size="sm" className="max-md:hidden" onClick={() => setAction('accept')}>
                        <IconKey /> Terima kunci baru
                    </Button>
                )}
                {isAdmin && login && !isReady && (
                    <Button variant="outline" size="sm" className="max-md:hidden" onClick={logIn}>
                        <IconLogin2 /> Masuk ke {login}
                    </Button>
                )}
                <Status color={isChecking ? 'gray' : health.color}>{isChecking ? 'Mengecek...' : health.label}</Status>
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
                            {checked_at && (
                                <DropdownMenuItem disabled={isChecking} onClick={check}>
                                    <IconHeartbeat /> Cek sekarang
                                </DropdownMenuItem>
                            )}
                            {hasNewHostKey && (
                                <DropdownMenuItem disabled={isChecking} onClick={() => setAction('accept')}>
                                    <IconKey /> Terima kunci baru
                                </DropdownMenuItem>
                            )}
                            {login && (
                                <DropdownMenuItem onClick={logIn}>
                                    <IconLogin2 /> {isReady ? `Masuk lagi ke ${login}` : `Masuk ke ${login}`}
                                </DropdownMenuItem>
                            )}
                            {isEncrypted ? (
                                <>
                                    <DropdownMenuItem onClick={() => setAction('renew')}>
                                        <IconLock /> Ganti kunci enkripsi
                                    </DropdownMenuItem>
                                    <DropdownMenuItem onClick={() => setAction('off')}>
                                        <IconLockOpen /> Berhenti mengenkripsi
                                    </DropdownMenuItem>
                                </>
                            ) : (
                                <DropdownMenuItem onClick={() => setAction('on')}>
                                    <IconLock /> Enkripsi backup baru
                                </DropdownMenuItem>
                            )}
                            {keyCount > 0 && (
                                <DropdownMenuItem onClick={() => setAction('keys')}>
                                    <IconKey /> Tampilkan kunci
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
                    callbacks={callbacks}
                    onClose={close}
                />
            )}
            {(action === 'on' || action === 'renew' || action === 'off') && (
                <EncryptionDialog
                    destination={destination}
                    change={action}
                    hasSelfBackup={selfPlan !== null}
                    onClose={close}
                />
            )}
            {action === 'keys' && (
                <KeysDialog
                    title={`Kunci enkripsi ${name}`}
                    url={`/backup-destinations/${id}/key-disclosure`}
                    onClose={close}
                />
            )}
            {action === 'accept' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Terima kunci baru {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                Terima hanya kalau servernya memang dipasang ulang atau diganti, bukan kalau tidak ada
                                yang tahu soal perubahan itu.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction onClick={acceptHostKey}>Terima kunci baru</AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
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
                                    : [
                                          'Loginnya dihapus dari Layer8. File backup yang sudah ada di sana tidak dihapus.',
                                          removal && describeRemoval(removal),
                                          keyCount > 0 &&
                                              `Kunci enkripsinya tetap bisa ditampilkan admin dengan nama ${name}.`,
                                      ]
                                          .filter(Boolean)
                                          .join(' ')}
                            </AlertDialogDescription>
                            {refusal && (
                                <AlertDialogDescription className="text-destructive">{refusal}</AlertDialogDescription>
                            )}
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>{users.length > 0 ? 'Tutup' : 'Batal'}</AlertDialogCancel>
                            {users.length === 0 && (
                                <AlertDialogAction variant="destructive" onClick={remove}>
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
