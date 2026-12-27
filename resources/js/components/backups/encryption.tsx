import { router, useHttp, usePage } from '@inertiajs/react';
import { type SubmitEvent } from 'react';

import { CopyBlock } from '@/components/copy-block';
import { FormField } from '@/components/form-field';
import { PasswordInput } from '@/components/password-input';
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
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import type { Destination, ShownKeys, StorageKeys } from '@/types/backups';

/** Where Layer8's own backup is set up, on the same page. */
export const SELF_BACKUP_SECTION = 'backup-layer8';

/** Whether a backup is encrypted, and for an admin with which key, as "Tampilkan kunci" names it. */
export function EncryptionBadge({ keyId }: { keyId: number | null }) {
    const { keys } = usePage().props as { keys?: StorageKeys | null };
    const fingerprint = keyId === null ? undefined : keys?.fingerprints[keyId];

    if (keyId === null) {
        return <Badge>Tidak terenkripsi</Badge>;
    }

    return <Badge>{fingerprint ? `Terenkripsi, kunci enkripsi ${fingerprint}` : 'Terenkripsi'}</Badge>;
}

/** Turning the encryption of new backups on, giving it a new key, or turning it off. */
export type EncryptionChange = 'on' | 'renew' | 'off';

const changes: Record<EncryptionChange, { title: string; text: string; button: string }> = {
    on: {
        title: 'Enkripsi backup baru di',
        text: 'Backup baru dienkripsi dengan rclone crypt sebelum disimpan. Nama file tetap terbaca, supaya daftar dan penghapusan otomatis tetap jalan, tapi isinya hanya terbuka dengan kuncinya. Backup yang sudah ada tetap seperti sekarang.',
        button: 'Enkripsi',
    },
    renew: {
        title: 'Ganti kunci enkripsi',
        text: 'Backup baru dienkripsi dengan kunci baru. Backup lama tetap memakai kunci lamanya, yang tetap disimpan Layer8.',
        button: 'Ganti kunci',
    },
    off: {
        title: 'Berhenti mengenkripsi backup di',
        text: 'Backup baru disimpan tanpa enkripsi. Backup yang sudah terenkripsi tetap terenkripsi dan tetap bisa dipulihkan dengan kuncinya.',
        button: 'Berhenti mengenkripsi',
    },
};

interface EncryptionDialogProps {
    destination: Destination;
    change: EncryptionChange;
    /** Whether Layer8 backs up its own database, where the keys are. */
    hasSelfBackup: boolean;
    onClose: () => void;
}

export function EncryptionDialog({ destination, change, hasSelfBackup, onClose }: EncryptionDialogProps) {
    const { title, text, button } = changes[change];
    const url = `/backup-destinations/${destination.id}/encryption`;
    const options = { preserveScroll: true, onSuccess: onClose };

    return (
        <AlertDialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>
                        {title} {destination.name}?
                    </AlertDialogTitle>
                    <AlertDialogDescription>{text}</AlertDialogDescription>
                    {change !== 'off' && (
                        <AlertDialogDescription>
                            Kuncinya hanya ada di database Layer8, terenkripsi dengan APP_KEY. Jadi backup juga Layer8
                            sendiri, atau simpan kunci dari "Tampilkan kunci" di tempat lain.
                            {!hasSelfBackup && (
                                <>
                                    {' '}
                                    Layer8 belum punya jadwal backup sendiri.{' '}
                                    <a
                                        href={`#${SELF_BACKUP_SECTION}`}
                                        onClick={onClose}
                                        className="text-primary hover:underline"
                                    >
                                        Atur jadwalnya
                                    </a>
                                </>
                            )}
                        </AlertDialogDescription>
                    )}
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>Batal</AlertDialogCancel>
                    <AlertDialogAction
                        variant={change === 'off' ? 'destructive' : undefined}
                        onClick={() => (change === 'off' ? router.delete(url, options) : router.post(url, {}, options))}
                    >
                        {button}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}

/**
 * Shows the keys at `url` after the admin typed their password. They come in the answer to that request alone, so
 * that they rest neither in the session nor in the page.
 */
export function KeysDialog({ title, url, onClose }: { title: string; url: string; onClose: () => void }) {
    const { data, setData, errors, setError, processing, post, response } = useHttp<
        { current_password: string },
        ShownKeys[]
    >({ current_password: '' });
    const show = async (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        try {
            await post(url);
        } catch {
            setError('current_password', 'Kuncinya tidak bisa diambil. Coba lagi.');
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={response !== null} className={response ? 'sm:max-w-2xl' : undefined}>
                <DialogHeader>
                    <DialogTitle>{title}</DialogTitle>
                    <DialogDescription>
                        {response
                            ? 'Simpan di password manager. Untuk membuka backup tanpa Layer8, tempel pengaturan rclone-nya ke file pengaturan rclone Anda (letaknya ditunjukkan rclone config file). Ganti PENYIMPANAN dengan nama remote penyimpanan itu di rclone Anda, dan FOLDER dengan folder backup-nya kalau tertulis. Lalu salin backup-nya lewat remote layer8- dengan sidik jari kunci enkripsi yang tertulis di backup itu.'
                            : 'Dengan kunci ini backup terenkripsi bisa dibuka tanpa Layer8. Ketik password Anda dulu. Tercatat di riwayat siapa yang membukanya.'}
                    </DialogDescription>
                </DialogHeader>
                {response ? (
                    <Keys storages={response} />
                ) : (
                    <form noValidate onSubmit={show} className="flex flex-col gap-4">
                        <FormField id="current_password" label="Password Anda" error={errors.current_password}>
                            <PasswordInput
                                id="current_password"
                                autoComplete="current-password"
                                value={data.current_password}
                                aria-invalid={Boolean(errors.current_password)}
                                onChange={(event) => setData('current_password', event.target.value)}
                            />
                        </FormField>
                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={onClose}>
                                Batal
                            </Button>
                            <Button type="submit" disabled={processing || !data.current_password}>
                                Tampilkan
                            </Button>
                        </DialogFooter>
                    </form>
                )}
            </DialogContent>
        </Dialog>
    );
}

function Keys({ storages }: { storages: ShownKeys[] }) {
    return (
        <div className="flex max-h-[60vh] min-w-0 flex-col gap-4 overflow-y-auto">
            {storages.map(({ storage_name, keys }) => (
                <section key={storage_name} aria-label={storage_name} className="flex min-w-0 flex-col gap-3">
                    {storages.length > 1 && <h3 className="font-medium">{storage_name}</h3>}
                    <ul className="flex min-w-0 flex-col gap-3">
                        {keys.map(({ fingerprint, password, salt, is_current, settings }) => (
                            <li key={fingerprint} className="flex min-w-0 flex-col gap-1.5">
                                <p className="flex items-center gap-2 text-xs">
                                    <span className="font-mono">kunci enkripsi {fingerprint}</span>
                                    {is_current && <Badge variant="green">Dipakai sekarang</Badge>}
                                </p>
                                <CopyBlock
                                    label={`Kunci enkripsi ${fingerprint}`}
                                    text={`password = ${password}\nsalt = ${salt}`}
                                />
                                {settings && (
                                    <CopyBlock
                                        label={`Pengaturan rclone untuk kunci enkripsi ${fingerprint}`}
                                        text={settings}
                                    />
                                )}
                            </li>
                        ))}
                    </ul>
                </section>
            ))}
        </div>
    );
}
