import { router } from '@inertiajs/react';
import { IconCheck, IconUpload, IconX } from '@tabler/icons-react';
import { useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';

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
import { upload } from '@/lib/http';
import { formatSize } from '@/lib/inventory';
import { fileUrl, pathIn } from '@/lib/storages';

interface Upload {
    id: number;
    file: File;
    /** Where it goes, which stays when someone opens another folder meanwhile. */
    path: string;
    replaces: boolean;
    sent: number;
    state: 'waiting' | 'sending' | 'done' | 'failed';
    failure?: string;
    stop: AbortController;
}

interface Options {
    storage: number;
    folder: string;
    /** How large a file may be, in bytes. */
    limit: number;
    /** The names in the open folder as far as they're known, which a new file only replaces when asked to. */
    names: string[];
}

/**
 * Sends files one after another, and asks before one replaces another. `choose` lets someone pick them, `add`
 * takes dropped ones, and `progress` shows how far each one is.
 */
export function useUploads({ storage, folder, limit, names }: Options) {
    const [uploads, setUploads] = useState<Upload[]>([]);
    const [taken, setTaken] = useState<File[]>([]);
    const input = useRef<HTMLInputElement>(null);
    const nextId = useRef(0);
    const isSending = uploads.some(({ state }) => state === 'sending' || state === 'waiting');
    const update = (id: number, change: Partial<Upload>) =>
        setUploads((current) => current.map((one) => (one.id === id ? { ...one, ...change } : one)));
    const queue = (files: File[], replaces: boolean) =>
        setUploads((current) => [
            ...current,
            ...files.map((file) => ({
                id: nextId.current++,
                file,
                path: pathIn(folder, file.name),
                replaces,
                sent: 0,
                state: 'waiting' as const,
                stop: new AbortController(),
            })),
        ]);
    const add = (files: File[]) => {
        const fitting = files.filter((file) => {
            if (file.size > limit) {
                toast.error(`${file.name} lebih besar dari ${formatLimit(limit)}.`);
            }

            return file.size <= limit;
        });

        queue(
            fitting.filter((file) => !names.includes(file.name)),
            false,
        );
        setTaken(fitting.filter((file) => names.includes(file.name)));
    };

    useEffect(() => {
        const next = uploads.find(({ state }) => state === 'waiting');

        if (uploads.some(({ state }) => state === 'sending') || !next) {
            return;
        }

        update(next.id, { state: 'sending' });
        upload(
            fileUrl(storage, next.path, next.replaces),
            next.file,
            (sent) => update(next.id, { sent }),
            next.stop.signal,
        )
            .then(() => {
                update(next.id, { state: 'done', sent: next.file.size });
                router.reload({ only: ['listing'] });
            })
            .catch((error: Error) =>
                update(next.id, {
                    state: 'failed',
                    failure: error.name === 'AbortError' ? 'Dibatalkan.' : error.message,
                }),
            );
    }, [uploads]);

    // Leaving Layer8 would break off what is still being sent...
    useEffect(() => {
        if (!isSending) {
            return;
        }

        const warn = (event: BeforeUnloadEvent) => event.preventDefault();
        window.addEventListener('beforeunload', warn);

        return () => window.removeEventListener('beforeunload', warn);
    }, [isSending]);

    const [asked] = taken;
    const stop = ({ id, state, stop }: Upload) =>
        state === 'waiting' ? update(id, { state: 'failed', failure: 'Dibatalkan.' }) : stop.abort();

    const progress = (
        <>
            <input
                ref={input}
                type="file"
                multiple
                hidden
                onChange={(event) => {
                    add([...(event.target.files ?? [])]);
                    event.target.value = '';
                }}
            />
            {uploads.length > 0 && (
                <div className="flex flex-col gap-1.5 border-b border-border-light px-3 py-2">
                    {uploads.map((one) => (
                        <UploadRow key={one.id} upload={one} onStop={() => stop(one)} />
                    ))}
                    {!isSending && (
                        <Button variant="ghost" size="sm" className="self-end" onClick={() => setUploads([])}>
                            Tutup
                        </Button>
                    )}
                </div>
            )}
            {asked && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && setTaken(taken.slice(1))}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Ganti {asked.name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                Sudah ada {asked.name} di folder ini. File yang lama diganti dengan yang baru.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Lewati</AlertDialogCancel>
                            <AlertDialogAction
                                onClick={() => {
                                    queue([asked], true);
                                    setTaken(taken.slice(1));
                                }}
                            >
                                Ganti
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </>
    );

    return { choose: () => input.current?.click(), add, progress };
}

function UploadRow({ upload: { file, sent, state, failure }, onStop }: { upload: Upload; onStop: () => void }) {
    const share = file.size > 0 ? Math.min(sent / file.size, 1) : 1;

    return (
        <div className="flex items-center gap-2 text-xs">
            <IconUpload className="size-3.5 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1">
                <p className="truncate">
                    {file.name}
                    <span className="text-muted-foreground">
                        {' · '}
                        {state === 'sending'
                            ? `${formatSize(sent)} dari ${formatSize(file.size)}`
                            : formatSize(file.size)}
                    </span>
                </p>
                {failure ? (
                    <p role="alert" className="wrap-anywhere text-destructive">
                        {failure}
                    </p>
                ) : (
                    state !== 'done' && (
                        <div className="mt-1 h-1 overflow-hidden rounded-full bg-muted">
                            <div className="h-full bg-primary" style={{ width: `${share * 100}%` }} />
                        </div>
                    )
                )}
            </div>
            {state === 'done' && <IconCheck aria-label="Selesai" className="size-4 text-tag-green-foreground" />}
            {(state === 'sending' || state === 'waiting') && (
                <Button variant="ghost" size="icon-sm" aria-label={`Batalkan ${file.name}`} onClick={onStop}>
                    <IconX />
                </Button>
            )}
        </div>
    );
}

/** The largest size of a file, as the server says it, such as 1 GB. */
function formatLimit(bytes: number) {
    const megabytes = bytes / 1024 / 1024;

    return megabytes % 1024 === 0 ? `${megabytes / 1024} GB` : `${Math.floor(megabytes)} MB`;
}
