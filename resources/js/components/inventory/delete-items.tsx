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
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import type { EntityType, Item } from '@/types/inventory';

/** How many names fit in the question before the rest is only counted. */
const MAX_NAMES = 5;

function namesOf(items: Item[]) {
    const names = items.slice(0, MAX_NAMES).map(({ label }) => label);
    const rest = items.length - names.length;

    return names.join(', ') + (rest > 0 ? `, dan ${rest} lainnya` : '');
}

interface Props {
    type: EntityType;
    items: Item[];
    onClose: () => void;
    onDeleted: () => void;
}

/** Asks before deleting items, and once more when other items still use them. */
export function DeleteItems({ type, items, onClose, onDeleted }: Props) {
    const [errors, setErrors] = useState<Record<string, string>>({});
    const [isDeleting, setIsDeleting] = useState(false);
    const [shouldPublish, setShouldPublish] = useState(false);
    const findDnsHost = useDnsHost();
    const { isAdmin } = useRole();
    const [item] = items;
    const isSingle = items.length === 1;
    const subject = isSingle ? item.label : `${items.length} item`;
    const dnsHost =
        type === 'dns_record'
            ? items.map(({ values }) => findDnsHost(values.subdomain_id, values.record_type)).find(Boolean)
            : undefined;
    const isRestricted = Boolean(errors.restricted);
    const problem = Object.values(errors).join(' ');

    const options = {
        preserveScroll: true,
        onStart: () => setIsDeleting(true),
        onFinish: () => setIsDeleting(false),
        onError: setErrors,
        onSuccess: onDeleted,
    };

    const destroy = () => {
        const shouldForce = Boolean(errors.usage);

        if (isSingle) {
            const query = new URLSearchParams({
                ...(shouldForce && { force: '1' }),
                ...(shouldPublish && { publish: '1' }),
            });

            router.delete(`${entities[type].path}/${item.id}?${query}`, options);
        } else {
            router.post(
                '/deletions',
                { entity_type: type, ids: items.map(({ id }) => id), force: shouldForce },
                options,
            );
        }
    };

    return (
        <AlertDialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>
                        {isRestricted ? `${subject} belum bisa dihapus` : `Hapus ${subject}?`}
                    </AlertDialogTitle>
                    <AlertDialogDescription>
                        {!isSingle && !isRestricted && (
                            <span className="mb-2 block wrap-anywhere text-foreground">{namesOf(items)}</span>
                        )}
                        {problem || 'Setelah dihapus, Anda masih bisa memulihkannya dari Riwayat.'}
                        {errors.usage &&
                            ' Kalau tetap dihapus, yang tidak bisa berdiri sendiri ikut terhapus, dan sisanya dilepas.'}
                        {!problem &&
                            !dnsHost &&
                            items.some(({ confirmed }) => confirmed) &&
                            ' Di akun aslinya tidak ikut terhapus, dan tidak ditambahkan lagi saat sinkronisasi.'}
                        {!isSingle &&
                            !isRestricted &&
                            dnsHost &&
                            ' DNS aslinya tetap jalan. Untuk menghapusnya juga di akun aslinya, hapus satu per satu.'}
                    </AlertDialogDescription>
                </AlertDialogHeader>
                {isSingle && dnsHost && isAdmin && !isRestricted && (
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
