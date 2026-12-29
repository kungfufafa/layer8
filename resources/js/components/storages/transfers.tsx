import { router, usePoll } from '@inertiajs/react';
import { IconArrowRight } from '@tabler/icons-react';
import { useEffect, useState } from 'react';

import { Button } from '@/components/ui/button';
import { Status } from '@/components/ui/status';
import { formatSize } from '@/lib/inventory';
import type { Transfer, TransferStatus, Transfers } from '@/types/storages';

const statuses: Record<TransferStatus, { label: string; color: 'green' | 'red' | 'orange' | 'gray' }> = {
    waiting: { label: 'Menunggu', color: 'gray' },
    running: { label: 'Menyalin', color: 'orange' },
    succeeded: { label: 'Selesai', color: 'green' },
    failed: { label: 'Gagal', color: 'red' },
    cancelled: { label: 'Dihentikan', color: 'gray' },
};

const isBusy = ({ status }: Transfer) => status === 'waiting' || status === 'running';

/** The latest copies from or to a storage. The page asks again every two seconds while one of them runs. */
export function TransferList({ transfers, waits_for_worker }: Transfers) {
    const isRunning = transfers.some(isBusy);
    const { start, stop } = usePoll(2000, { only: ['transfers'] }, { autoStart: false });

    useEffect(() => {
        if (isRunning) {
            start();
        }

        return stop;
    }, [isRunning]);

    if (transfers.length === 0) {
        return null;
    }

    return (
        <section aria-label="Salinan" className="max-h-72 shrink-0 overflow-y-auto border-b border-border-light">
            {waits_for_worker && (
                <p role="alert" className="px-3 pt-2 text-xs text-destructive">
                    Salinan menunggu karena proses salinan Layer8 (queue:work --queue=copies) tidak jalan. Minta admin
                    menyalakannya.
                </p>
            )}
            <ul className="divide-y divide-border-light">
                {transfers.map((transfer) => (
                    <TransferRow key={transfer.id} transfer={transfer} />
                ))}
            </ul>
        </section>
    );
}

function TransferRow({ transfer }: { transfer: Transfer }) {
    const [isWorking, setIsWorking] = useState(false);
    const [refusal, setRefusal] = useState<string | null>(null);
    const { status, failure, detail, left_out, left_out_count, is_stopping } = transfer;
    const where = transfer.target_folder ? `${transfer.target}/${transfer.target_folder}` : transfer.target;
    const send = (method: 'post' | 'delete', url: string) =>
        router.visit(url, {
            method,
            preserveScroll: true,
            preserveState: true,
            onStart: () => {
                setIsWorking(true);
                setRefusal(null);
            },
            onFinish: () => setIsWorking(false),
            onError: (errors) => setRefusal(Object.values(errors).join(' ')),
        });

    return (
        <li className="flex flex-col gap-1.5 px-3 py-2">
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                <p className="flex min-w-0 flex-1 basis-60 items-center gap-1.5 text-sm">
                    <span className="truncate" title={`${transfer.source}/${transfer.source_path}`}>
                        {transfer.source_path}
                    </span>
                    <IconArrowRight aria-label="ke" className="size-3.5 shrink-0 text-muted-foreground" />
                    <span className="truncate" title={where}>
                        {where}
                    </span>
                </p>
                <Status color={statuses[status].color}>{is_stopping ? 'Menghentikan' : statuses[status].label}</Status>
                {transfer.may_cancel && (
                    <Button
                        variant="outline"
                        size="sm"
                        disabled={isWorking || is_stopping}
                        onClick={() => send('delete', `/storage-transfers/${transfer.id}`)}
                    >
                        Hentikan
                    </Button>
                )}
                {transfer.may_retry && (
                    <Button
                        variant="outline"
                        size="sm"
                        disabled={isWorking}
                        onClick={() => send('post', `/storage-transfers/${transfer.id}/retry`)}
                    >
                        Coba lagi
                    </Button>
                )}
            </div>
            {status === 'running' && <Progress transfer={transfer} />}
            <p className="text-xs text-muted-foreground">{summary(transfer)}</p>
            {failure && <p className="text-xs wrap-anywhere text-destructive">{failure}</p>}
            {detail && <p className="text-xs wrap-anywhere text-muted-foreground">{detail}</p>}
            {(status === 'failed' || status === 'cancelled') && transfer.files_done > 0 && (
                <p className="text-xs text-muted-foreground">
                    File yang sudah tersalin tetap ada di tujuan, dan bagian file yang belum selesai dihapus.
                    {transfer.may_retry && ' Coba lagi melanjutkan dari situ.'}
                </p>
            )}
            {left_out_count > 0 && (
                <details className="text-xs">
                    <summary className="cursor-pointer text-muted-foreground">
                        {left_out_count.toLocaleString('id')} file tidak ikut tersalin
                    </summary>
                    <ul className="mt-1 flex flex-col gap-0.5">
                        {left_out.map(({ path, reason }) => (
                            <li key={path} className="wrap-anywhere">
                                {path} <span className="text-muted-foreground">· {reason}</span>
                            </li>
                        ))}
                        {left_out_count > left_out.length && (
                            <li className="text-muted-foreground">
                                dan {(left_out_count - left_out.length).toLocaleString('id')} lainnya
                            </li>
                        )}
                    </ul>
                </details>
            )}
            {refusal && (
                <p role="alert" className="text-xs wrap-anywhere text-destructive">
                    {refusal}
                </p>
            )}
        </li>
    );
}

function Progress({ transfer }: { transfer: Transfer }) {
    const { bytes_done, bytes_total } = transfer;
    const share = bytes_total ? Math.min(100, Math.floor((bytes_done / bytes_total) * 100)) : null;

    return (
        <div
            role="progressbar"
            aria-label="Kemajuan salinan"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={share ?? undefined}
            className="h-1.5 overflow-hidden rounded-full bg-accent"
        >
            <div className="h-full bg-primary transition-[width]" style={{ width: `${share ?? 0}%` }} />
        </div>
    );
}

/** How far a copy is, or how it ended, in numbers. */
function summary(transfer: Transfer) {
    const { status, bytes_done, bytes_total, files_done, files_total, files_skipped, speed } = transfer;
    const count = (number: number) => number.toLocaleString('id');
    const skipped = files_skipped > 0 && `${count(files_skipped)} dilewati karena sudah ada`;

    switch (status) {
        case 'waiting':
            return 'Menunggu giliran.';
        case 'running':
            return [
                bytes_total !== null && bytes_total > 0
                    ? `${Math.min(100, Math.floor((bytes_done / bytes_total) * 100))}%`
                    : null,
                bytes_total !== null ? `${formatSize(bytes_done)} dari ${formatSize(bytes_total)}` : 'Mendata file...',
                speed > 0 && `${formatSize(speed)}/detik`,
                files_total !== null && `${count(files_done)} dari ${count(files_total)} file`,
                skipped,
            ]
                .filter(Boolean)
                .join(' · ');
        default:
            return [`${count(files_done)} file tersalin`, files_done > 0 && formatSize(bytes_done), skipped]
                .filter(Boolean)
                .join(' · ');
    }
}
