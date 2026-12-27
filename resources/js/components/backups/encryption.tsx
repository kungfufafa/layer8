import { router, useForm } from '@inertiajs/react';
import { type SubmitEvent, useState } from 'react';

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
import type { Destination, DisclosedKey } from '@/types/backups';

/** Turning the encryption of new backups on, giving it a new key, or turning it off. */
export type EncryptionChange = 'on' | 'renew' | 'off';

const changes: Record<EncryptionChange, { title: string; text: string; button: string }> = {
    on: {
        title: 'Enkripsi backup baru di',
        text: 'Backup baru dienkripsi dengan rclone crypt sebelum disimpan. Nama file tetap terbaca, supaya daftar dan penghapusan otomatis tetap jalan, tapi isinya hanya terbuka dengan kuncinya. Kuncinya disimpan Layer8 terenkripsi dengan APP_KEY. Backup yang sudah ada tetap seperti sekarang.',
        button: 'Enkripsi',
    },
    renew: {
        title: 'Ganti kunci enkripsi',
        text: 'Backup baru dienkripsi dengan kunci baru. Backup lama tetap memakai kunci lamanya, yang disimpan sampai tidak ada backup yang membutuhkannya.',
        button: 'Ganti kunci',
    },
    off: {
        title: 'Berhenti mengenkripsi backup di',
        text: 'Backup baru disimpan tanpa enkripsi. Backup yang sudah terenkripsi tetap terenkripsi dan tetap bisa dipulihkan dengan kuncinya.',
        button: 'Berhenti mengenkripsi',
    },
};

export function EncryptionDialog({
    destination,
    change,
    onClose,
}: {
    destination: Destination;
    change: EncryptionChange;
    onClose: () => void;
}) {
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

/** Asks for the admin's password before the keys of a storage are shown. */
export function KeysDialog({ destination, onClose }: { destination: Destination; onClose: () => void }) {
    const { data, setData, errors, processing, post } = useForm({ current_password: '' });
    const show = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post(`/backup-destinations/${destination.id}/key-disclosure`, { preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>Tampilkan kunci {destination.name}</DialogTitle>
                    <DialogDescription>
                        Dengan kunci ini backup terenkripsi bisa dibuka tanpa Layer8. Ketik password Anda dulu. Tercatat
                        di riwayat siapa yang membukanya.
                    </DialogDescription>
                </DialogHeader>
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
                        <Button type="submit" disabled={processing}>
                            Tampilkan
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/** The keys of a storage, shown once after the password, with how to open a backup with rclone alone. */
export function DisclosedKeys({ destination, keys }: { destination: Destination; keys: DisclosedKey[] }) {
    const [isOpen, setIsOpen] = useState(true);

    return (
        <Dialog open={isOpen} onOpenChange={setIsOpen}>
            <DialogContent className="sm:max-w-2xl">
                <DialogHeader>
                    <DialogTitle>Kunci {destination.name}</DialogTitle>
                    <DialogDescription>
                        Simpan di password manager. Untuk membuka backup tanpa Layer8, buat remote rclone dengan
                        perintah ini, ganti PENYIMPANAN dengan nama remote penyimpanan ini di rclone Anda, lalu salin
                        file-nya dari remote layer8-kunci. Kunci ini tidak ditampilkan lagi setelah ditutup.
                    </DialogDescription>
                </DialogHeader>
                <ul className="flex min-w-0 flex-col gap-3">
                    {keys.map(({ fingerprint, password, salt, is_current }) => (
                        <li key={fingerprint} className="flex min-w-0 flex-col gap-1.5">
                            <p className="flex items-center gap-2 text-xs">
                                <span className="font-mono">kunci {fingerprint}</span>
                                {is_current ? <Badge variant="green">Dipakai sekarang</Badge> : <Badge>Lama</Badge>}
                            </p>
                            <CopyBlock
                                label={`Perintah rclone untuk kunci ${fingerprint}`}
                                text={`rclone config create layer8-kunci crypt remote=PENYIMPANAN:${destination.folder} password=${password} password2=${salt} filename_encryption=off directory_name_encryption=false suffix=.bin --obscure`}
                            />
                        </li>
                    ))}
                </ul>
            </DialogContent>
        </Dialog>
    );
}
