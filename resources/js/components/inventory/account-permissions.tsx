import { router } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import { useState } from 'react';

import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { edgePermissions, listUnread } from '@/lib/differences';
import type { LinkedAccount } from '@/types/inventory';

interface Props {
    account: LinkedAccount;
    onClose: () => void;
}

/** How to let the token of an account read more. */
export function AccountPermissions({ account: { name, unread }, onClose }: Props) {
    const [isChecking, setIsChecking] = useState(false);
    const [wasChecked, setWasChecked] = useState(false);

    const check = () =>
        router.post(
            '/syncs',
            {},
            {
                preserveScroll: true,
                onStart: () => setIsChecking(true),
                onSuccess: () => setWasChecked(true),
                onFinish: () => setIsChecking(false),
            },
        );

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>Tambah izin {name}</DialogTitle>
                    <DialogDescription>
                        Supaya {listUnread(unread)} ikut tercatat. Tokennya tetap sama, jadi tidak perlu diisi ulang.
                    </DialogDescription>
                </DialogHeader>
                <ol className="flex list-decimal flex-col gap-2 pl-5">
                    <li>
                        Buka{' '}
                        <a
                            href="https://dash.cloudflare.com/profile/api-tokens"
                            target="_blank"
                            rel="noreferrer"
                            className="inline-flex items-center gap-0.5 text-primary hover:underline"
                        >
                            API Tokens di Cloudflare <IconExternalLink className="size-3.5" />
                        </a>
                        , klik titik tiga di token ini, lalu Edit.
                    </li>
                    <li>
                        Tambahkan izin berikut:
                        <ul className="mt-1.5 flex flex-col divide-y rounded-md border bg-background-secondary">
                            {unread.map((part) => {
                                const { scope, name: permission } = edgePermissions[part];

                                return (
                                    <li key={part} className="flex gap-2 px-2.5 py-1.5 text-xs">
                                        <span className="w-14 shrink-0 text-muted-foreground">{scope}</span>
                                        <span className="min-w-0 flex-1">{permission}</span>
                                        <span className="text-muted-foreground">Read</span>
                                    </li>
                                );
                            })}
                        </ul>
                    </li>
                    <li>Simpan di sana, lalu cek dari sini.</li>
                </ol>
                {wasChecked && !isChecking && (
                    <p role="status" className="text-xs text-destructive">
                        Sudah dicek, tapi yang di atas masih belum boleh dibaca.
                    </p>
                )}
                <DialogFooter>
                    <Button variant="outline" onClick={onClose}>
                        Tutup
                    </Button>
                    <Button disabled={isChecking} onClick={check}>
                        {isChecking ? 'Mengecek...' : 'Cek sekarang'}
                    </Button>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
