import { router } from '@inertiajs/react';
import { IconChevronRight, IconFolder } from '@tabler/icons-react';
import { useEffect, useState } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { request } from '@/lib/http';
import { formatSize } from '@/lib/inventory';
import { foldersUrl, namesOf, pathIn, sizeUrl } from '@/lib/storages';
import type { CopyTarget, Measured, Storage, StorageEntry } from '@/types/storages';

interface Props {
    storage: Storage;
    entry: StorageEntry;
    targets: CopyTarget[];
    onClose: () => void;
}

/** Chooses where a file or folder is copied to, and says how much it is before it starts. */
export function CopyDialog({ storage, entry, targets, onClose }: Props) {
    const [target, setTarget] = useState(String((targets.find(({ id }) => id !== storage.id) ?? targets[0]).id));
    const [folder, setFolder] = useState('');
    const [replaces, setReplaces] = useState(false);
    const [failure, setFailure] = useState<string | null>(null);
    const [isWorking, setIsWorking] = useState(false);
    const chosen = targets.find(({ id }) => String(id) === target);
    const copy = () =>
        router.post(
            '/storage-transfers',
            {
                source_destination_id: storage.id,
                source_path: entry.path,
                target_destination_id: Number(target),
                target_folder: folder,
                replaces,
            },
            {
                preserveScroll: true,
                onStart: () => setIsWorking(true),
                onFinish: () => setIsWorking(false),
                onSuccess: onClose,
                onError: (errors) => setFailure(Object.values(errors).join(' ')),
            },
        );

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && !isWorking && onClose()}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle className="wrap-anywhere">Salin {entry.name}</DialogTitle>
                    <DialogDescription>
                        Salinannya ditaruh di folder yang Anda pilih. Tidak ada yang dihapus, dan file yang sudah ada di
                        sana dilewati kecuali Anda memilih untuk menggantinya.
                    </DialogDescription>
                </DialogHeader>
                <div className="flex flex-col gap-4">
                    <FormField id="copy-target" label="Penyimpanan tujuan">
                        <Choice
                            id="copy-target"
                            value={target}
                            choices={Object.fromEntries(targets.map(({ id, name }) => [String(id), name]))}
                            onChange={(choice) => {
                                setTarget(choice);
                                setFolder('');
                            }}
                        />
                    </FormField>
                    {chosen && <FolderPicker target={chosen} folder={folder} onChoose={setFolder} />}
                    <label className="flex items-center gap-2 text-sm">
                        <Checkbox checked={replaces} onCheckedChange={(checked) => setReplaces(checked)} />
                        Ganti file bernama sama yang sudah ada di tujuan
                    </label>
                    <Size storage={storage} entry={entry} target={chosen} />
                </div>
                {failure && (
                    <p role="alert" className="text-sm wrap-anywhere text-destructive">
                        {failure}
                    </p>
                )}
                <DialogFooter>
                    <Button variant="outline" disabled={isWorking} onClick={onClose}>
                        Batal
                    </Button>
                    <Button disabled={isWorking} onClick={copy}>
                        {isWorking ? 'Memulai...' : 'Salin'}
                    </Button>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}

interface PickerProps {
    target: CopyTarget;
    folder: string;
    onChoose: (folder: string) => void;
}

/** What the target answered, and for which folder, so that a late answer for another one is never shown. */
type Folders = { at: string } & ({ folders: StorageEntry[] } | { failure: string });

/** The folders of the target, opened one at a time. The open folder is where the copy goes. */
function FolderPicker({ target, folder, onChoose }: PickerProps) {
    const [answer, setAnswer] = useState<Folders | null>(null);
    const names = namesOf(folder);
    const at = foldersUrl(target.id, folder);
    const found = answer?.at === at ? answer : null;

    useEffect(() => {
        const stop = new AbortController();
        request('GET', at, undefined, stop.signal)
            .then((response) => response.json())
            .then(({ folders }: { folders: StorageEntry[] }) => setAnswer({ at, folders }))
            .catch((error: Error) => !stop.signal.aborted && setAnswer({ at, failure: error.message }));

        return () => stop.abort();
    }, [at]);

    return (
        <div className="flex min-w-0 flex-col gap-1.5">
            <p className="text-sm font-medium">Folder tujuan</p>
            <nav aria-label="Folder tujuan" className="flex flex-wrap items-center gap-1 text-sm">
                <button type="button" className="font-medium hover:underline" onClick={() => onChoose('')}>
                    {target.name}
                </button>
                {names.map((name, index) => (
                    <span key={index} className="flex items-center gap-1">
                        <span aria-hidden className="text-muted-foreground">
                            /
                        </span>
                        <button
                            type="button"
                            className="wrap-anywhere hover:underline"
                            onClick={() => onChoose(names.slice(0, index + 1).join('/'))}
                        >
                            {name}
                        </button>
                    </span>
                ))}
            </nav>
            <div className="max-h-44 overflow-y-auto rounded-lg border border-border-light">
                {found === null ? (
                    <p className="px-3 py-2 text-xs text-muted-foreground">Memuat folder...</p>
                ) : 'failure' in found ? (
                    <p role="alert" className="px-3 py-2 text-xs wrap-anywhere text-destructive">
                        {found.failure}
                    </p>
                ) : found.folders.length === 0 ? (
                    <p className="px-3 py-2 text-xs text-muted-foreground">Tidak ada subfolder di sini.</p>
                ) : (
                    <ul className="divide-y divide-border-light">
                        {found.folders.map(({ name, is_backup }) => (
                            <li key={name}>
                                <button
                                    type="button"
                                    disabled={is_backup}
                                    className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-accent disabled:cursor-not-allowed disabled:opacity-60"
                                    onClick={() => onChoose(pathIn(folder, name))}
                                >
                                    <IconFolder className="size-4 shrink-0 text-foreground-secondary" />
                                    <span className="min-w-0 flex-1 truncate">{name}</span>
                                    {is_backup ? (
                                        <Badge variant="purple">Backup</Badge>
                                    ) : (
                                        <IconChevronRight className="size-4 shrink-0 text-muted-foreground" />
                                    )}
                                </button>
                            </li>
                        ))}
                    </ul>
                )}
            </div>
            <p className="text-xs text-foreground-light">
                Disalin ke {folder ? `${target.name}/${folder}` : target.name}.
            </p>
        </div>
    );
}

interface SizeProps {
    storage: Storage;
    entry: StorageEntry;
    target?: CopyTarget;
}

/** How much the copy is, and whether the target had room for it when it was last checked. */
function Size({ storage, entry, target }: SizeProps) {
    const [measured, setMeasured] = useState<Measured | string | null>(null);

    useEffect(() => {
        const stop = new AbortController();
        request('GET', sizeUrl(storage.id, entry.path), undefined, stop.signal)
            .then((response) => response.json())
            .then((size: Measured) => setMeasured(size))
            .catch((error: Error) => !stop.signal.aborted && setMeasured(error.message));

        return () => stop.abort();
    }, [storage.id, entry.path]);

    if (measured === null) {
        return <p className="text-xs text-muted-foreground">Menghitung ukurannya...</p>;
    }
    if (typeof measured === 'string') {
        return <p className="text-xs wrap-anywhere text-muted-foreground">Ukurannya tidak bisa dihitung: {measured}</p>;
    }

    const free = target?.free_bytes ?? null;
    const isTooLarge = free !== null && measured.bytes > free;
    const parts = [
        `${measured.files.toLocaleString('id')} file`,
        `${formatSize(measured.bytes)}${measured.is_complete ? '' : ' atau lebih'}`,
        measured.unknown > 0 &&
            `${measured.unknown.toLocaleString('id')} di antaranya tanpa ukuran, misalnya Google Docs`,
    ].filter(Boolean);

    return (
        <div className="flex flex-col gap-1 text-xs">
            <p className="text-muted-foreground">Ukuran salinan: {parts.join(', ')}.</p>
            {isTooLarge && target && (
                <p role="alert" className="text-destructive">
                    Ruang kosong di {target.name} tinggal {formatSize(free)} saat terakhir dicek, lebih kecil dari
                    salinan ini. Penyalinan berhenti begitu ruangnya habis.
                </p>
            )}
        </div>
    );
}
