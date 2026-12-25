import { router } from '@inertiajs/react';
import { IconDotsVertical, IconPencil, IconUnlink } from '@tabler/icons-react';
import { useState } from 'react';

import { AccountForm } from '@/components/inventory/account-form';
import { AccountPermissions } from '@/components/inventory/account-permissions';
import { SourceIcon } from '@/components/inventory/source-icon';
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
import { Status } from '@/components/ui/status';
import { useRole } from '@/hooks/use-role';
import { listUnread, syncFailures } from '@/lib/differences';
import { entities } from '@/lib/entities';
import { formatDateTime } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import { sources } from '@/lib/sources';
import type { LinkedAccount } from '@/types/inventory';

function countsOf(account: LinkedAccount) {
    const { domains, records, servers, subscriptions, tunnels, programs, resources, forwards, firewall_rules, apps } =
        account;

    return [
        [domains, 'domain'],
        [records, 'DNS record'],
        [servers, 'server'],
        [subscriptions, 'langganan'],
        [tunnels, 'tunnel'],
        [programs, 'Worker & Pages'],
        [resources, 'penyimpanan'],
        [forwards, 'port forwarding'],
        [firewall_rules, 'aturan firewall'],
        [apps, 'aplikasi'],
    ]
        .filter(([count]) => count)
        .map(([count, name]) => `${count} ${name}`)
        .join(', ');
}

interface Props {
    account: LinkedAccount;
    accounts: LinkedAccount[];
}

export function LinkedAccountRow({ account, accounts }: Props) {
    const [action, setAction] = useState<'edit' | 'allow' | 'unlink' | null>(null);
    const { id, name, source, provider, failure, synced_at, unread, left_out, forwards, firewall_rules } = account;
    const ProviderIcon = entities.provider.icon;
    const close = () => setAction(null);
    const { isAdmin } = useRole();

    return (
        <li
            aria-label={name}
            className="grid grid-cols-[auto_minmax(0,1fr)_auto_auto] items-center gap-x-3 py-2.5 pr-2 pl-3 md:grid-cols-[auto_minmax(0,1fr)_auto_auto_auto]"
        >
            <SourceIcon source={source} className="col-start-1 row-start-1 md:row-span-2" />
            <p className="col-start-2 row-start-1 truncate font-medium">{name}</p>
            <div className="col-start-2 row-start-2 text-xs max-md:col-end-5">
                {failure && <p className="text-destructive">{syncFailures[failure]}</p>}
                <p className="text-muted-foreground">
                    {synced_at
                        ? `${countsOf(account) || 'Masih kosong'} · dibaca ${formatDateTime(synced_at)}`
                        : 'Belum pernah dibaca'}
                </p>
                {left_out > 0 && (
                    <p className="text-muted-foreground">
                        {left_out} aturan tidak dicatat, karena membuka banyak port sekaligus atau tidak menuju satu
                        server.
                    </p>
                )}
                {!failure && forwards === null && (
                    <p className="text-muted-foreground">
                        Versi routernya belum bisa memberi tahu port forwarding-nya. Di OPNsense, itu butuh versi 26.1
                        ke atas.
                    </p>
                )}
                {!failure && synced_at && sources[source].group === 'Router' && firewall_rules === null && (
                    <p className="text-muted-foreground">
                        Aturan firewall-nya belum terbaca, jadi yang sudah tercatat dibiarkan. Pastikan user-nya boleh
                        membaca aturan firewall, atau perbarui routernya.
                    </p>
                )}
                {!failure && unread.length > 0 && (
                    <p className="text-muted-foreground">
                        Tokennya belum boleh membaca {listUnread(unread)}.{' '}
                        <button
                            type="button"
                            className="cursor-pointer text-primary hover:underline"
                            onClick={() => setAction('allow')}
                        >
                            Tambah izin
                        </button>
                    </p>
                )}
            </div>
            {isAdmin && (failure === 'unauthorized' || failure === 'untrusted') && (
                <Button
                    variant="outline"
                    size="sm"
                    className="max-md:col-start-2 max-md:row-start-3 max-md:mt-2 max-md:justify-self-start md:col-start-3 md:row-span-2 md:row-start-1"
                    onClick={() => setAction('edit')}
                >
                    {failure === 'untrusted' ? 'Periksa' : 'Ganti token'}
                </Button>
            )}
            <Status color={failure ? 'red' : 'green'} className="col-start-3 row-start-1 md:col-start-4 md:row-span-2">
                {failure ? 'Gagal dicek' : 'Terhubung'}
            </Status>
            {isAdmin && (
                <DropdownMenu>
                    <DropdownMenuTrigger
                        className="col-start-4 row-start-1 md:col-start-5 md:row-span-2"
                        render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}
                    >
                        <IconDotsVertical />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end" className="w-auto">
                        <DropdownMenuItem onClick={() => setAction('edit')}>
                            <IconPencil /> Ubah
                        </DropdownMenuItem>
                        {provider && (
                            <DropdownMenuItem onClick={() => router.visit(hrefOf(provider))}>
                                <ProviderIcon /> Lihat catatan providernya
                            </DropdownMenuItem>
                        )}
                        <DropdownMenuItem variant="destructive" onClick={() => setAction('unlink')}>
                            <IconUnlink /> Putuskan
                        </DropdownMenuItem>
                    </DropdownMenuContent>
                </DropdownMenu>
            )}
            {action === 'edit' && <AccountForm account={account} accounts={accounts} onClose={close} />}
            {action === 'allow' && unread.length > 0 && <AccountPermissions account={account} onClose={close} />}
            {action === 'unlink' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Putuskan {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                Tokennya dihapus dari Layer8 dan akun ini tidak dicek lagi. Data yang sudah dicatat dan
                                isi akun {sources[source].label} itu sendiri tidak berubah.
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
        </li>
    );
}
