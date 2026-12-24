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

export function DiscardChanges({
    isOpen,
    onDiscard,
    onKeep,
}: {
    isOpen: boolean;
    onDiscard: () => void;
    onKeep: () => void;
}) {
    return (
        <AlertDialog open={isOpen} onOpenChange={(open) => !open && onKeep()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>Buang perubahan?</AlertDialogTitle>
                    <AlertDialogDescription>Yang sudah Anda isi belum disimpan.</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>Lanjut mengisi</AlertDialogCancel>
                    <AlertDialogAction variant="destructive" onClick={onDiscard}>
                        Buang
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
