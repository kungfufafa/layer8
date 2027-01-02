import { router, usePage } from '@inertiajs/react';
import { IconCircleCheck, IconPlugConnected, IconPlus, IconRefresh } from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { AccountForm } from '@/components/inventory/account-form';
import { DifferencesTable } from '@/components/inventory/differences-table';
import { LinkedAccountRow } from '@/components/inventory/linked-account-row';
import { ServerConnectionForm } from '@/components/inventory/server-connection-form';
import { ServerConnectionRow } from '@/components/inventory/server-connection-row';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useConnecting } from '@/hooks/use-connecting';
import { useRole } from '@/hooks/use-role';
import { queryOf } from '@/lib/navigation';
import { isSource } from '@/lib/sources';
import type { Difference, LinkedAccount, ServerConnection } from '@/types/inventory';

interface Props {
    accounts: LinkedAccount[];
    connections: ServerConnection[];
    differences: Difference[];
    auto_apply_sync?: boolean;
}

export default function Index({ accounts, connections, differences, auto_apply_sync = true }: Props) {
    const { canEdit } = useRole();
    const [isChecking, setIsChecking] = useState(false);

    const check = () =>
        router.post(
            '/syncs',
            {},
            {
                preserveScroll: true,
                onStart: () => setIsChecking(true),
                onFinish: () => setIsChecking(false),
            },
        );

    return (
        <Page
            icon={IconRefresh}
            title="Sinkronisasi"
            actions={
                canEdit &&
                (accounts.length > 0 || connections.length > 0) && (
                    <Button size="sm" disabled={isChecking} onClick={check}>
                        <IconRefresh className={cn(isChecking && 'animate-spin')} />
                        {isChecking ? 'Mengecek...' : 'Cek sekarang'}
                    </Button>
                )
            }
        >
            <Sections isWide>
                <Section
                    title="Akun terhubung"
                    description="Isi akun penyedia, router, dan panel aplikasi dibaca otomatis tiap jam. DNS-nya juga bisa diatur dari Layer8."
                >
                    <Accounts accounts={accounts} />
                </Section>
                <Section
                    title="Server lewat SSH"
                    description="Spesifikasi, reverse proxy, aplikasi, dan database dibaca langsung dari servernya tiap jam."
                >
                    <Connections connections={connections} />
                </Section>
                {(accounts.length > 0 || connections.length > 0) && (
                    <Section
                        title="Perbedaan"
                        description={
                            auto_apply_sync
                                ? 'Item baru dan perubahan langsung disamakan otomatis tiap jam. Penghapusan dan perubahan DNS lokal menunggu konfirmasi Anda.'
                                : 'Yang tercatat di Layer8 dibandingkan dengan isi akun dan server aslinya.'
                        }
                    >
                        {differences.length > 0 ? (
                            <DifferencesTable differences={differences} />
                        ) : (
                            <Card>
                                <CardContent>
                                    <AllSettled
                                        wasRead={
                                            accounts.some(({ synced_at }) => synced_at !== null) ||
                                            connections.some(({ read_at }) => read_at !== null)
                                        }
                                    />
                                </CardContent>
                            </Card>
                        )}
                    </Section>
                )}
            </Sections>
        </Page>
    );
}

function Accounts({ accounts }: { accounts: LinkedAccount[] }) {
    const [isLinking, setIsLinking, finish] = useConnecting('account');
    const { url } = usePage();
    const [asked] = useState(() => queryOf(url).get('source'));
    const { isAdmin } = useRole();

    return (
        <Card>
            <CardContent className="p-0">
                {accounts.length > 0 ? (
                    <ul className="divide-y">
                        {accounts.map((account) => (
                            <LinkedAccountRow key={account.id} account={account} accounts={accounts} />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">Belum ada akun terhubung</p>
                )}
            </CardContent>
            {isAdmin && (
                <CardFooter className="px-2 py-1.5">
                    <Button variant="ghost" size="sm" onClick={() => setIsLinking(true)}>
                        <IconPlus /> Hubungkan akun
                    </Button>
                </CardFooter>
            )}
            {isAdmin && isLinking && (
                <AccountForm
                    accounts={accounts}
                    initialSource={isSource(asked) ? asked : undefined}
                    onClose={() => setIsLinking(false)}
                    onSaved={finish}
                />
            )}
        </Card>
    );
}

function Connections({ connections }: { connections: ServerConnection[] }) {
    const [isConnecting, setIsConnecting, finish] = useConnecting('server');
    const { isAdmin } = useRole();

    return (
        <Card>
            <CardContent className="p-0">
                {connections.length > 0 ? (
                    <ul className="divide-y">
                        {connections.map((connection) => (
                            <ServerConnectionRow key={connection.id} connection={connection} />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">Belum ada server terhubung</p>
                )}
            </CardContent>
            {isAdmin && (
                <CardFooter className="px-2 py-1.5">
                    <Button variant="ghost" size="sm" onClick={() => setIsConnecting(true)}>
                        <IconPlugConnected /> Hubungkan server
                    </Button>
                </CardFooter>
            )}
            {isAdmin && isConnecting && (
                <ServerConnectionForm onClose={() => setIsConnecting(false)} onSaved={finish} />
            )}
        </Card>
    );
}

function AllSettled({ wasRead }: { wasRead: boolean }) {
    const { canEdit } = useRole();

    if (!wasRead) {
        return (
            <p className="text-center text-muted-foreground">
                Belum pernah dicek. {canEdit ? 'Klik “Cek sekarang” untuk mulai.' : 'Nanti dicek otomatis tiap jam.'}
            </p>
        );
    }

    return (
        <div className="flex flex-col items-center gap-1 py-4 text-center">
            <IconCircleCheck className="mb-1 size-6 text-tag-green-foreground" />
            <p className="font-medium">Semua cocok</p>
            <p className="text-muted-foreground">Tidak ada yang perlu disamakan.</p>
        </div>
    );
}
