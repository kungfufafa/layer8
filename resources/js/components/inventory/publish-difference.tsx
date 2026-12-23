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
import { labelOfField, reverseActionOf, sidesOf } from '@/lib/differences';
import type { Difference } from '@/types/inventory';

/** Asks before a DNS record is changed at the provider to match the inventory. */
export function PublishDifference({ difference, onClose }: { difference: Difference; onClose: () => void }) {
    const [error, setError] = useState('');
    const [isPublishing, setIsPublishing] = useState(false);
    const { key, label, field, entity_type, source } = difference;
    const [recorded, observed] = sidesOf(difference);
    const action = reverseActionOf(difference);

    const publish = () =>
        router.post(
            '/published-differences',
            { key },
            {
                preserveScroll: true,
                onStart: () => setIsPublishing(true),
                onFinish: () => setIsPublishing(false),
                onError: (errors) => setError(Object.values(errors).join(' ')),
                onSuccess: onClose,
            },
        );

    return (
        <AlertDialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>
                        {action} {label} di {source}?
                    </AlertDialogTitle>
                    <AlertDialogDescription>
                        {error ||
                            (field
                                ? `${labelOfField(entity_type, field)} diganti dari ${observed} menjadi ${recorded}. Langsung berlaku di internet.`
                                : `Record baru yang mengarah ke ${recorded}. Langsung berlaku di internet.`)}
                    </AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{error ? 'Tutup' : 'Batal'}</AlertDialogCancel>
                    {!error && (
                        <AlertDialogAction disabled={isPublishing} onClick={publish}>
                            {action} di {source}
                        </AlertDialogAction>
                    )}
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
