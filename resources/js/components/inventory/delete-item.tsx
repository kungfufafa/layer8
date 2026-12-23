import { router } from '@inertiajs/react';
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
import { entities } from '@/lib/entities';
import type { EntityType, Item } from '@/types/inventory';

interface Props {
    type: EntityType;
    item: Item;
    onClose: () => void;
    onDeleted: () => void;
}

/** Asks before deleting an item, and once more when other items still use it. */
export function DeleteItem({ type, item, onClose, onDeleted }: Props) {
    const [errors, setErrors] = useState<Record<string, string>>({});
    const [isDeleting, setIsDeleting] = useState(false);
    const isRestricted = Boolean(errors.restricted);
    const problem = Object.values(errors).join(' ');

    const destroy = () =>
        router.delete(`${entities[type].path}/${item.id}${errors.usage ? '?force=1' : ''}`, {
            preserveScroll: true,
            onStart: () => setIsDeleting(true),
            onFinish: () => setIsDeleting(false),
            onError: setErrors,
            onSuccess: onDeleted,
        });

    return (
        <AlertDialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>
                        {isRestricted ? `${item.label} belum bisa dihapus` : `Hapus ${item.label}?`}
                    </AlertDialogTitle>
                    <AlertDialogDescription>
                        {problem || 'Setelah dihapus, Anda masih bisa memulihkannya dari Riwayat.'}
                        {errors.usage &&
                            ' Kalau tetap dihapus, yang tidak bisa berdiri sendiri ikut terhapus, dan sisanya dilepas.'}
                    </AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{isRestricted ? 'Tutup' : 'Batal'}</AlertDialogCancel>
                    {!isRestricted && (
                        <AlertDialogAction variant="destructive" disabled={isDeleting} onClick={destroy}>
                            {errors.usage ? 'Tetap hapus' : 'Hapus'}
                        </AlertDialogAction>
                    )}
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
