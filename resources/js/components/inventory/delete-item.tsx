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
import { Checkbox } from '@/components/ui/checkbox';
import { useDnsHost } from '@/hooks/use-dns-host';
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
    const [shouldPublish, setShouldPublish] = useState(false);
    const findDnsHost = useDnsHost();
    const dnsHost = type === 'dns_record' ? findDnsHost(item.values.subdomain_id, item.values.record_type) : undefined;
    const isRestricted = Boolean(errors.restricted);
    const problem = Object.values(errors).join(' ');

    const destroy = () => {
        const options = new URLSearchParams({
            ...(errors.usage && { force: '1' }),
            ...(shouldPublish && { publish: '1' }),
        });

        router.delete(`${entities[type].path}/${item.id}?${options}`, {
            preserveScroll: true,
            onStart: () => setIsDeleting(true),
            onFinish: () => setIsDeleting(false),
            onError: setErrors,
            onSuccess: onDeleted,
        });
    };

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
                {dnsHost && !isRestricted && (
                    <label className="flex cursor-pointer items-start gap-2">
                        <Checkbox className="mt-0.5" checked={shouldPublish} onCheckedChange={setShouldPublish} />
                        <span>
                            Hapus juga di {dnsHost}
                            <span className="block text-xs text-muted-foreground">
                                {shouldPublish
                                    ? 'Langsung berhenti berlaku. Riwayat hanya memulihkan catatannya.'
                                    : 'DNS aslinya tetap jalan.'}
                            </span>
                        </span>
                    </label>
                )}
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
