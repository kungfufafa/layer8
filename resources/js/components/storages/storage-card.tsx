import { Link, router } from '@inertiajs/react';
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

import { EncryptionDialog, type EncryptionChange, KeysDialog } from '@/components/backups/encryption';
import { DestinationForm } from '@/components/storages/destination-form';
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
import { Card, CardContent } from '@/components/ui/card';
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
import type { Destination, Removal } from '@/types/backups';
import type { Storage } from '@/types/storages';

interface Props {
    storage: Storage;
    storages: Storage[];
    /** The server showed another key than when it was first connected. */
    hasNewHostKey: boolean;
    /** What it keeps backups or second copies of, which only admins are told. */
    usedBy: string[];
    /** How many encryption keys it keeps, for admins. */
    keyCount: number;
    /** What removing it does to the backups kept there, for admins. */
    removal: Removal | null;
    /** Whether Layer8 backs up its own database, where the keys are. */
    hasSelfBackup: boolean;
    callbacks: Callbacks;
    /** It stands on its own page, which shows why it fails and what fixes it, and where it isn't removed. */
    isOwnPage?: boolean;
}

/** Where Google and Microsoft send people back to after they log in. */
export interface Callbacks {
    google: string;
    microsoft: string;
}

export function StorageCard({
    storage,
    storages,
    hasNewHostKey,
    usedBy,
    keyCount,
    removal,
    hasSelfBackup,
    callbacks,
    isOwnPage = false,
}: Props) {
    const [action, setAction] = useState<'edit' | 'remove' | 'accept' | 'keys' | EncryptionChange | null>(null);
    const [isChecking, setIsChecking] = useState(false);
    const [refusal, setRefusal] = useState<string | null>(null);
    const { id, name, kind, access, checked_at, failure, failing_since, encryption_key_id } = storage;
    const { icon: Icon, label } = storageChoices[choiceOf(storage)];
    const health = healthOf(storage);
    const login = logins[kind];
    const isReady = checked_at !== null && failure === null;
    const isEncrypted = encryption_key_id !== null;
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
                ...(!isOwnPage && { only: ['storages', 'new_host_keys'] }),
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
        <Card aria-label={name}>
            <CardContent className="flex h-full flex-col gap-3 p-4">
                <div className="flex items-start gap-3">
                    <Icon className="mt-0.5 size-5 shrink-0 text-foreground-secondary" />
                    <div className="min-w-0 flex-1">
                        {isOwnPage ? (
                            <p className="truncate font-medium">{name}</p>
                        ) : (
                            <Link
                                href={`/backup-destinations/${id}`}
                                className="block truncate font-medium hover:underline"
                            >
                                {name}
                            </Link>
                        )}
                        <p className="truncate text-xs text-muted-foreground">
                            {[name !== label && label, addressOf(storage)].filter(Boolean).join(' · ')}
                        </p>
                    </div>
                    <Status color={isChecking ? 'gray' : health.color}>
                        {isChecking ? 'Mengecek...' : health.label}
                    </Status>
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
                                {!isOwnPage && (
                                    <DropdownMenuItem variant="destructive" onClick={() => setAction('remove')}>
                                        <IconTrash /> Hapus
                                    </DropdownMenuItem>
                                )}
                            </DropdownMenuContent>
                        </DropdownMenu>
                    )}
                </div>
                {failure && (
                    <p className="text-xs wrap-anywhere text-destructive">
                        {failing_since && `Sejak ${formatDateTime(failing_since)}: `}
                        {failure}
                    </p>
                )}
                {checked_at && <Usage storage={storage} />}
                {checked_at && trashes[kind] && <p className="text-xs text-muted-foreground">{trashes[kind]}</p>}
                <div className="mt-auto flex flex-wrap items-center gap-2">
                    <Badge variant={access === 'all_files' ? 'sky' : 'gray'}>{accesses[access]}</Badge>
                    <Badge variant="gray">
                        {isEncrypted ? 'Backup baru terenkripsi' : 'Backup baru tidak terenkripsi'}
                    </Badge>
                    {usedBy.length > 0 && (
                        <span className="min-w-0 truncate text-xs text-muted-foreground">
                            Backup {usedBy.join(', ')}
                        </span>
                    )}
                    <div className="ml-auto flex gap-2">
                        {isAdmin && hasNewHostKey && (
                            <Button variant="outline" size="sm" onClick={() => setAction('accept')}>
                                <IconKey /> Terima kunci baru
                            </Button>
                        )}
                        {isAdmin && login && !isReady && (
                            <Button variant="outline" size="sm" onClick={logIn}>
                                <IconLogin2 /> Masuk ke {login}
                            </Button>
                        )}
                    </div>
                </div>
            </CardContent>
            {action === 'edit' && (
                <DestinationForm destination={storage} destinations={storages} callbacks={callbacks} onClose={close} />
            )}
            {(action === 'on' || action === 'renew' || action === 'off') && (
                <EncryptionDialog destination={storage} change={action} hasSelfBackup={hasSelfBackup} onClose={close} />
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
                                {usedBy.length > 0 ? `${name} masih dipakai` : `Hapus ${name}?`}
                            </AlertDialogTitle>
                            <AlertDialogDescription>
                                {usedBy.length > 0
                                    ? `Pindahkan dulu backup ${usedBy.join(', ')} ke penyimpanan lain, atau hentikan.`
                                    : [
                                          'Loginnya dihapus dari Layer8. File yang sudah ada di sana tidak dihapus.',
                                          'Penyimpanan lain di tempat yang sama tidak lagi menyembunyikan folder backup-nya, dan backup yang namanya diubah, misalnya oleh crypt, bisa dilihat dan dihapus dari sana.',
                                          removal && describeRemoval(removal),
                                          keyCount > 0 &&
                                              `Kunci enkripsinya tetap bisa ditampilkan admin dengan nama ${name}.`,
                                      ]
                                          .filter(Boolean)
                                          .join(' ')}
                            </AlertDialogDescription>
                            {refusal && (
                                <AlertDialogDescription role="alert" className="text-destructive">
                                    {refusal}
                                </AlertDialogDescription>
                            )}
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>{usedBy.length > 0 ? 'Tutup' : 'Batal'}</AlertDialogCancel>
                            {usedBy.length === 0 && (
                                <AlertDialogAction variant="destructive" onClick={remove}>
                                    Hapus
                                </AlertDialogAction>
                            )}
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </Card>
    );
}

/** How full a storage is, as a bar where it told its whole size. */
export function Usage({ storage }: { storage: Destination }) {
    const { used_bytes, free_bytes, total_bytes } = storage;
    const used = used_bytes ?? (total_bytes !== null && free_bytes !== null ? total_bytes - free_bytes : null);
    const share = used !== null && total_bytes ? Math.min(used / total_bytes, 1) : null;

    return (
        <div className="flex flex-col gap-1.5">
            {share !== null && (
                <div
                    role="meter"
                    aria-label="Ruang terpakai"
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={Math.round(share * 100)}
                    className="h-1.5 overflow-hidden rounded-full bg-muted"
                >
                    <div
                        className={share >= 0.9 ? 'h-full bg-tag-orange-foreground' : 'h-full bg-primary'}
                        style={{ width: `${share * 100}%` }}
                    />
                </div>
            )}
            <p className="text-xs text-muted-foreground">
                {usageOf(storage)}
                {storage.checked_at && ` · Dicek ${formatDateTime(storage.checked_at)}`}
            </p>
        </div>
    );
}
