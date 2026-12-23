import { router } from '@inertiajs/react';
import { IconDotsVertical, IconPencil, IconUnlink } from '@tabler/icons-react';
import { useState } from 'react';

import { AccountForm } from '@/components/inventory/account-form';
import { EntityChip } from '@/components/inventory/entity-chip';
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
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { sources, syncFailures } from '@/lib/differences';
import { formatDateTime } from '@/lib/inventory';
import type { LinkedAccount } from '@/types/inventory';

function countsOf({ domains, records, servers, subscriptions }: LinkedAccount) {
    return [
        [domains, 'domain'],
        [records, 'DNS record'],
        [servers, 'server'],
        [subscriptions, 'langganan'],
    ]
        .filter(([count]) => count)
        .map(([count, name]) => `${count} ${name}`)
        .join(', ');
}

interface Props {
    account: LinkedAccount;
    accounts: LinkedAccount[];
}

export function LinkedAccountCard({ account, accounts }: Props) {
    const [action, setAction] = useState<'edit' | 'unlink' | null>(null);
    const { id, name, source, provider, failure, synced_at } = account;
    const { label } = sources[source];
    const close = () => setAction(null);

    return (
        <section aria-label={name} className="flex flex-col gap-1 rounded-md border bg-background-secondary p-3">
            <div className="flex items-center gap-2">
                <h2 className="truncate font-medium">{name}</h2>
                <Badge variant={failure ? 'red' : 'green'}>{failure ? 'Gagal dicek' : 'Terhubung'}</Badge>
                <DropdownMenu>
                    <DropdownMenuTrigger
                        render={
                            <Button variant="ghost" size="icon-sm" className="ml-auto" aria-label={`Atur ${name}`} />
                        }
                    >
                        <IconDotsVertical />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end" className="w-auto">
                        <DropdownMenuItem onClick={() => setAction('edit')}>
                            <IconPencil /> Ubah nama atau token
                        </DropdownMenuItem>
                        <DropdownMenuItem variant="destructive" onClick={() => setAction('unlink')}>
                            <IconUnlink /> Putuskan
                        </DropdownMenuItem>
                    </DropdownMenuContent>
                </DropdownMenu>
            </div>
            {failure && <p>{syncFailures[failure]}</p>}
            <p className="text-xs text-muted-foreground">
                {synced_at
                    ? `Terakhir dibaca ${formatDateTime(synced_at)}: ${countsOf(account) || 'masih kosong'}`
                    : 'Belum pernah dibaca.'}
            </p>
            <p className="flex min-w-0 items-center gap-1 text-xs text-muted-foreground">
                Akun {label}
                {provider && (
                    <>
                        , dicatat sebagai <EntityChip entity={provider} />
                    </>
                )}
            </p>
            {action === 'edit' && <AccountForm account={account} accounts={accounts} onClose={close} />}
            {action === 'unlink' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Putuskan {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                Tokennya dihapus dari Layer8 dan akun ini tidak dicek lagi. Data yang sudah dicatat dan
                                isi akun {label} itu sendiri tidak berubah.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction
                                variant="destructive"
                                onClick={() =>
                                    router.delete(`/linked-accounts/${id}`, { preserveScroll: true, onSuccess: close })
                                }
                            >
                                Putuskan
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </section>
    );
}
