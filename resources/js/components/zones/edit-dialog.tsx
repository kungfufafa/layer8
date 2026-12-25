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
import { RecordLine } from '@/components/zones/record-line';
import type { ZoneRecord } from '@/types/zones';

/** What happens to the DNS of a domain once someone agrees. */
export interface Plan {
    title: string;
    confirm: string;
    remove: ZoneRecord[];
    add: ZoneRecord[];
    /** What changes besides records. */
    note?: string;
    url: string;
    data: Record<string, string | number | string[] | null>;
}

interface Props {
    plan: Plan;
    domain: string;
    account: string;
    onClose: () => void;
}

const countChanges = ({ add, remove, note }: Plan) =>
    [
        add.length > 0 && `${add.length} ditambah`,
        remove.length > 0 && `${remove.length} dihapus`,
        note && add.length + remove.length === 0 && '1 pengaturan diganti',
    ]
        .filter(Boolean)
        .join(', ');

export function EditDialog({ plan, domain, account, onClose }: Props) {
    const [isSaving, setIsSaving] = useState(false);
    const { title, confirm, remove, add, note, url, data } = plan;

    const save = () =>
        router.post(url, data, {
            preserveScroll: true,
            preserveState: true,
            onStart: () => setIsSaving(true),
            onFinish: onClose,
        });

    return (
        <AlertDialog open onOpenChange={(isOpen) => !isOpen && !isSaving && onClose()}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{title}</AlertDialogTitle>
                    <AlertDialogDescription>
                        {countChanges(plan)}. Langsung berlaku di {account}, dan bisa dikembalikan lewat Riwayat.
                    </AlertDialogDescription>
                </AlertDialogHeader>
                <ul className="relative flex max-h-72 flex-col gap-1 overflow-y-auto rounded-md border bg-background-secondary p-2">
                    {note && <li className="text-xs text-muted-foreground">{note}</li>}
                    {add.map((record, index) => (
                        <li key={`add-${index}`}>
                            <RecordLine record={record} domain={domain} change="add" />
                        </li>
                    ))}
                    {remove.map((record, index) => (
                        <li key={`remove-${index}`}>
                            <RecordLine record={record} domain={domain} change="remove" />
                        </li>
                    ))}
                </ul>
                <AlertDialogFooter>
                    <AlertDialogCancel disabled={isSaving}>Batal</AlertDialogCancel>
                    <AlertDialogAction
                        variant={add.length === 0 && remove.length > 0 ? 'destructive' : 'default'}
                        disabled={isSaving}
                        onClick={save}
                    >
                        {isSaving ? 'Mengubah DNS...' : confirm}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
