import { router } from '@inertiajs/react';
import { IconDotsVertical, IconPencil, IconSparkles, IconTrash } from '@tabler/icons-react';
import { useState } from 'react';

import { CardRow } from '@/components/card-row';
import { ConnectionForm, type DefaultModels } from '@/components/evaluations/connection-form';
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
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useRole } from '@/hooks/use-role';
import { aiProviders } from '@/lib/evaluations';
import type { AiConnection } from '@/types/evaluations';

interface Props {
    connection: AiConnection;
    connections: AiConnection[];
    defaultModels: DefaultModels;
}

export function ConnectionRow({ connection, connections, defaultModels }: Props) {
    const [action, setAction] = useState<'edit' | 'remove' | null>(null);
    const { id, name, provider, base_url, model, runs_weekly } = connection;
    const close = () => setAction(null);
    const { isAdmin } = useRole();

    return (
        <li aria-label={name} className="flex items-center gap-3 py-2.5 pr-2 pl-3">
            <CardRow
                icon={IconSparkles}
                title={name}
                description={
                    <p className="wrap-anywhere">
                        {[
                            base_url ? new URL(base_url).host : aiProviders[provider].label,
                            model,
                            runs_weekly ? 'otomatis tiap Senin' : 'hanya saat diminta',
                        ].join(' · ')}
                    </p>
                }
            >
                {isAdmin && (
                    <DropdownMenu>
                        <DropdownMenuTrigger
                            render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}
                        >
                            <IconDotsVertical />
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-auto">
                            <DropdownMenuItem onClick={() => setAction('edit')}>
                                <IconPencil /> Ubah API key dan model
                            </DropdownMenuItem>
                            <DropdownMenuItem variant="destructive" onClick={() => setAction('remove')}>
                                <IconTrash /> Hapus
                            </DropdownMenuItem>
                        </DropdownMenuContent>
                    </DropdownMenu>
                )}
            </CardRow>
            {action === 'edit' && (
                <ConnectionForm
                    connection={connection}
                    connections={connections}
                    defaultModels={defaultModels}
                    onClose={close}
                />
            )}
            {action === 'remove' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Hapus {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                API key-nya ikut dihapus dari Layer8. Temuan yang sudah ada tetap tersimpan.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction
                                variant="destructive"
                                onClick={() =>
                                    router.delete(`/ai-connections/${id}`, { preserveScroll: true, onSuccess: close })
                                }
                            >
                                Hapus
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </li>
    );
}
