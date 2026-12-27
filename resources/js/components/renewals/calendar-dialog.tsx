import { router, useHttp } from '@inertiajs/react';
import { useState } from 'react';

import { CopyBlock } from '@/components/copy-block';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { formatDateTime } from '@/lib/inventory';

export interface CalendarFeed {
    created_at: string;
    read_at: string | null;
}

/** Someone who has an address, as an admin sees them. */
export interface CalendarHolder extends CalendarFeed {
    user_id: number;
    name: string;
}

interface Props {
    feed: CalendarFeed | null;
    holders: CalendarHolder[];
    onClose: () => void;
}

const readAt = (feed: CalendarFeed) =>
    feed.read_at ? `terakhir dibaca ${formatDateTime(feed.read_at)}` : 'belum pernah dibaca';

export function CalendarDialog({ feed, holders, onClose }: Props) {
    const { processing, post } = useHttp<Record<string, never>, { url: string }>({});
    /** The address that was just made, which is shown only now. */
    const [url, setUrl] = useState<string | null>(null);
    const [refusal, setRefusal] = useState<string | null>(null);
    const options = {
        preserveScroll: true,
        onStart: () => setRefusal(null),
        onError: (errors: Record<string, string>) => setRefusal(Object.values(errors).join(' ')),
    };

    const make = async () => {
        setRefusal(null);
        try {
            await post('/calendar-feed', {
                onSuccess: (made) => {
                    setUrl(made.url);
                    router.reload({ only: ['calendar_feed', 'calendar_feeds'] });
                },
                onError: (errors) => setRefusal(Object.values(errors).join(' ')),
            });
        } catch {
            setRefusal('Alamatnya gagal dibuat. Coba lagi.');
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent className="sm:max-w-[520px]">
                <DialogHeader>
                    <DialogTitle>Kalender perpanjangan</DialogTitle>
                    <DialogDescription>
                        Langganan, domain, dan sertifikat yang bisa Anda lihat muncul di kalender Anda sebagai acara
                        seharian di tanggal habisnya. Biaya, link perpanjangan, dan login tidak ikut.
                    </DialogDescription>
                </DialogHeader>
                {url ? (
                    <div className="flex min-w-0 flex-col gap-2">
                        <CopyBlock label="Alamat kalender" text={url} />
                        <p className="text-xs text-foreground-light">
                            Salin sekarang, karena alamat ini tidak ditampilkan lagi. Siapa pun yang memegangnya bisa
                            membaca kalender ini. Di Google Calendar: <b>Setelan</b>, <b>Tambahkan kalender</b>,{' '}
                            <b>Dari URL</b>. Di Outlook: <b>Tambah kalender</b>, <b>Berlangganan dari web</b>. Di Apple
                            Calendar: <b>File</b>, <b>Langganan Kalender Baru</b>.
                        </p>
                    </div>
                ) : feed ? (
                    <p>
                        Anda punya alamat kalender sejak {formatDateTime(feed.created_at)}, {readAt(feed)}. Kalau
                        alamatnya bocor, ganti dengan yang baru. Yang lama langsung tidak bisa dipakai.
                    </p>
                ) : (
                    <p>Anda belum punya alamat kalender.</p>
                )}
                {holders.length > 0 && (
                    <div className="flex min-w-0 flex-col gap-1.5">
                        <p className="font-medium">Yang punya alamat kalender</p>
                        <ul className="divide-y rounded-md border">
                            {holders.map((holder) => (
                                <li
                                    key={holder.user_id}
                                    className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2 pr-2 pl-3"
                                >
                                    <div className="min-w-0 flex-1 basis-40">
                                        <p className="truncate">{holder.name}</p>
                                        <p className="text-xs text-muted-foreground">
                                            Dibuat {formatDateTime(holder.created_at)}, {readAt(holder)}
                                        </p>
                                    </div>
                                    <Button
                                        variant="outline"
                                        size="sm"
                                        onClick={() => router.delete(`/users/${holder.user_id}/calendar-feed`, options)}
                                    >
                                        Cabut
                                    </Button>
                                </li>
                            ))}
                        </ul>
                    </div>
                )}
                {refusal && (
                    <p role="alert" className="text-sm text-destructive">
                        {refusal}
                    </p>
                )}
                <DialogFooter>
                    {feed && !url && (
                        <Button variant="outline" onClick={() => router.delete('/calendar-feed', options)}>
                            Hapus alamat
                        </Button>
                    )}
                    {url ? (
                        <Button onClick={onClose}>Selesai</Button>
                    ) : (
                        <Button disabled={processing} onClick={make}>
                            {feed ? 'Ganti alamat' : 'Buat alamat'}
                        </Button>
                    )}
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
