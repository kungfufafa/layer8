import { router } from '@inertiajs/react';
import type { ReactNode } from 'react';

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
import type { LinkedAccount } from '@/types/inventory';

interface Props {
    account: LinkedAccount;
    /** What happens to what was read from it. */
    children: ReactNode;
    onClose: () => void;
    /** Once it's gone, which closes this when nothing else is given. */
    onUnlinked?: () => void;
}

export function UnlinkAccount({ account: { id, name }, children, onClose, onUnlinked = onClose }: Props) {
    return (
        <AlertDialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>Putuskan {name}?</AlertDialogTitle>
                    <AlertDialogDescription>{children}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>Batal</AlertDialogCancel>
                    <AlertDialogAction
                        variant="destructive"
                        onClick={() =>
                            router.delete(`/linked-accounts/${id}`, { preserveScroll: true, onSuccess: onUnlinked })
                        }
                    >
                        Putuskan
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
