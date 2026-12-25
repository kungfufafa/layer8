import { router } from '@inertiajs/react';
import { IconCircleCheck, IconPlugConnected, IconPlus, IconRefresh } from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { AccountForm } from '@/components/inventory/account-form';
import { DifferencesTable } from '@/components/inventory/differences-table';
import { LinkedAccountRow } from '@/components/inventory/linked-account-row';
import { ServerConnectionForm } from '@/components/inventory/server-connection-form';
import { ServerConnectionRow } from '@/components/inventory/server-connection-row';
import { SourceIcon } from '@/components/inventory/source-icon';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useConnecting } from '@/hooks/use-connecting';
import { sources } from '@/lib/differences';
import type { Difference, LinkedAccount, ServerConnection, Source } from '@/types/inventory';

interface Props {
    accounts: LinkedAccount[];
    connections: ServerConnection[];
    differences: Difference[];
    auto_apply_sync?: boolean;
}

export default function Index({ accounts, connections, differences, auto_apply_sync = true }: Props) {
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
                    description="Domain, DNS, server, dan langganannya dibaca otomatis tiap jam, dan DNS-nya bisa diatur dari Layer8."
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
    const [isAsked] = useConnecting('account');
    const [linking, setLinking] = useState<Source | null>(isAsked ? 'hostinger' : null);

    return (
        <Card>
            {accounts.length > 0 ? (
                <>
                    <CardContent className="p-0">
                        <ul className="divide-y">
                            {accounts.map((account) => (
                                <LinkedAccountRow key={account.id} account={account} accounts={accounts} />
                            ))}
                        </ul>
                    </CardContent>
                    <CardFooter className="px-2 py-1.5">
                        <Button variant="ghost" size="sm" onClick={() => setLinking('hostinger')}>
                            <IconPlus /> Hubungkan akun
                        </Button>
                    </CardFooter>
                </>
            ) : (
                <>
                    <CardContent className="px-4 py-2.5 text-muted-foreground">Belum ada akun terhubung</CardContent>
                    <CardFooter className="flex-wrap justify-center gap-2 py-4">
                        {(Object.keys(sources) as Source[]).map((source) => (
                            <Button key={source} variant="outline" onClick={() => setLinking(source)}>
                                <SourceIcon source={source} className="size-4" /> Hubungkan {sources[source].label}
                            </Button>
                        ))}
                    </CardFooter>
                </>
            )}
            {linking && <AccountForm initialSource={linking} accounts={accounts} onClose={() => setLinking(null)} />}
        </Card>
    );
}

function Connections({ connections }: { connections: ServerConnection[] }) {
    const [isConnecting, setIsConnecting] = useConnecting('server');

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
            <CardFooter className="px-2 py-1.5">
                <Button variant="ghost" size="sm" onClick={() => setIsConnecting(true)}>
                    <IconPlugConnected /> Hubungkan server
                </Button>
            </CardFooter>
            {isConnecting && <ServerConnectionForm onClose={() => setIsConnecting(false)} />}
        </Card>
    );
}

function AllSettled({ wasRead }: { wasRead: boolean }) {
    if (!wasRead) {
        return (
            <p className="text-center text-muted-foreground">Belum pernah dicek. Klik “Cek sekarang” untuk mulai.</p>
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
