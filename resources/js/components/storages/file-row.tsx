import { Link, router } from '@inertiajs/react';
import { IconCopy, IconDotsVertical, IconDownload, IconFile, IconFolder, IconTrash } from '@tabler/icons-react';
import { useState } from 'react';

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
import { CopyDialog } from '@/components/storages/copy-dialog';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { storageChoices } from '@/lib/backups';
import { formatDateTime, formatSize } from '@/lib/inventory';
import { fileUrl, folderUrl, parentOf } from '@/lib/storages';
import type { CopyTarget, Storage, StorageEntry } from '@/types/storages';

interface Props {
    storage: Storage;
    entry: StorageEntry;
    mayManage: boolean;
    /** Google and Microsoft keep what is deleted in their trash. */
    deletesToTrash: boolean;
    /** Found by a search, so the folder that it's in is told too. */
    isFound: boolean;
    /** The storages that someone may copy it into. */
    copyTargets: CopyTarget[];
}

export function FileRow({ storage, entry, mayManage, deletesToTrash, isFound, copyTargets }: Props) {
    const [isDeleting, setIsDeleting] = useState(false);
    const [isCopying, setIsCopying] = useState(false);
    const { name, path, is_folder, size, modified_at, is_backup } = entry;
    const Icon = is_folder ? IconFolder : IconFile;
    const mayDelete = mayManage && !is_backup;
    const mayCopy = copyTargets.length > 0;
    const where = isFound && (parentOf(path) || storage.name);
    const sizeText = size !== null ? formatSize(size) : '';
    const modified = modified_at ? formatDateTime(modified_at) : '';
    const details = [sizeText, modified].filter(Boolean).join(' · ');
    const download = () => window.location.assign(fileUrl(storage.id, path));

    return (
        <li className="flex items-center gap-3 px-3 py-2">
            <Icon className="size-4 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1">
                {is_folder ? (
                    <Link href={folderUrl(storage.id, { path })} className="block truncate hover:underline">
                        {name}
                    </Link>
                ) : (
                    <a href={fileUrl(storage.id, path)} download={name} className="block truncate hover:underline">
                        {name}
                    </a>
                )}
                {(where || details) && (
                    <p className="truncate text-xs text-muted-foreground">
                        {where}
                        <span className="md:hidden">
                            {where && details && ' · '}
                            {details}
                        </span>
                    </p>
                )}
            </div>
            {is_backup && <Badge variant="purple">Backup</Badge>}
            <span className="w-20 shrink-0 text-right text-xs text-muted-foreground max-md:hidden">{sizeText}</span>
            <span className="w-36 shrink-0 text-xs text-muted-foreground max-md:hidden">{modified}</span>
            {(!is_folder || mayDelete || mayCopy) && (
                <DropdownMenu>
                    <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}>
                        <IconDotsVertical />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end" className="w-auto">
                        {!is_folder && (
                            <DropdownMenuItem onClick={download}>
                                <IconDownload /> Unduh
                            </DropdownMenuItem>
                        )}
                        {mayCopy && (
                            <DropdownMenuItem onClick={() => setIsCopying(true)}>
                                <IconCopy /> Salin ke...
                            </DropdownMenuItem>
                        )}
                        {mayDelete && (
                            <DropdownMenuItem variant="destructive" onClick={() => setIsDeleting(true)}>
                                <IconTrash /> Hapus
                            </DropdownMenuItem>
                        )}
                    </DropdownMenuContent>
                </DropdownMenu>
            )}
            {isCopying && (
                <CopyDialog storage={storage} entry={entry} targets={copyTargets} onClose={() => setIsCopying(false)} />
            )}
            {isDeleting && (
                <DeleteDialog
                    storage={storage}
                    entry={entry}
                    deletesToTrash={deletesToTrash}
                    onClose={() => setIsDeleting(false)}
                />
            )}
        </li>
    );
}

interface DeleteDialogProps {
    storage: Storage;
    entry: StorageEntry;
    deletesToTrash: boolean;
    onClose: () => void;
}

/** Says before anything is deleted whether it can be brought back. */
function DeleteDialog({ storage, entry, deletesToTrash, onClose }: DeleteDialogProps) {
    const [isWorking, setIsWorking] = useState(false);
    const [failure, setFailure] = useState<string | null>(null);
    const { name, path, is_folder, holds_backups } = entry;
    const what = is_folder ? `Folder ${name} beserta semua isinya` : name;
    const outcome = deletesToTrash
        ? `${what} dipindah ke sampah ${storageChoices[storage.kind].label}, dan masih bisa dikembalikan dari sana.`
        : `${what} dihapus selamanya dari ${storage.name}, dan tidak bisa dikembalikan.`;
    const remove = () =>
        router.delete(fileUrl(storage.id, path), {
            preserveScroll: true,
            onStart: () => setIsWorking(true),
            onFinish: () => setIsWorking(false),
            onSuccess: onClose,
            onError: (errors) => setFailure(Object.values(errors).join(' ')),
        });

    return (
        <AlertDialog open onOpenChange={(isOpen) => !isOpen && !isWorking && onClose()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>Hapus {name}?</AlertDialogTitle>
                    <AlertDialogDescription>
                        {outcome}
                        {holds_backups && ' Backup di dalamnya tetap disimpan.'}
                    </AlertDialogDescription>
                </AlertDialogHeader>
                {failure && (
                    <p role="alert" className="text-sm wrap-anywhere text-destructive">
                        {failure}
                    </p>
                )}
                <AlertDialogFooter>
                    <AlertDialogCancel disabled={isWorking}>Batal</AlertDialogCancel>
                    <AlertDialogAction variant="destructive" disabled={isWorking} onClick={remove}>
                        {isWorking ? 'Menghapus...' : 'Hapus'}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
