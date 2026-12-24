import { router } from '@inertiajs/react';
import { IconCircleCheck, IconPlugConnected, IconPlus, IconRefresh } from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { AccountForm } from '@/components/inventory/account-form';
import { DifferenceRow } from '@/components/inventory/difference-row';
import { LinkedAccountRow } from '@/components/inventory/linked-account-row';
import { PublishDifference } from '@/components/inventory/publish-difference';
import { ServerConnectionForm } from '@/components/inventory/server-connection-form';
import { ServerConnectionRow } from '@/components/inventory/server-connection-row';
import { SourceIcon } from '@/components/inventory/source-icon';
import { Empty, Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { applyDifferences, differenceKinds, ignoreDifferences, sources } from '@/lib/differences';
import type { Difference, DifferenceKind, LinkedAccount, ServerConnection, Source } from '@/types/inventory';

interface Props {
    accounts: LinkedAccount[];
    connections: ServerConnection[];
    differences: Difference[];
}

type View = 'all' | DifferenceKind | 'ignored';

const views: Record<View, { label: string; includes: (difference: Difference) => boolean }> = {
    all: { label: 'Semua', includes: ({ ignored_id }) => ignored_id === null },
    missing: {
        label: differenceKinds.missing.label,
        includes: (it) => it.ignored_id === null && it.kind === 'missing',
    },
    changed: {
        label: differenceKinds.changed.label,
        includes: (it) => it.ignored_id === null && it.kind === 'changed',
    },
    gone: { label: differenceKinds.gone.label, includes: (it) => it.ignored_id === null && it.kind === 'gone' },
    ignored: { label: 'Diabaikan', includes: ({ ignored_id }) => ignored_id !== null },
};

export default function Index({ accounts, connections, differences }: Props) {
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
            parents={[{ label: 'Ringkasan' }]}
            actions={
                (accounts.length > 0 || connections.length > 0) && (
                    <Button size="sm" disabled={isChecking} onClick={check}>
                        <IconRefresh className={cn(isChecking && 'animate-spin')} />
                        {isChecking ? 'Mengecek...' : 'Cek sekarang'}
                    </Button>
                )
            }
        >
            <Sections>
                <Section
                    title="Akun terhubung"
                    description="Domain, DNS, server, dan langganannya dibaca otomatis tiap jam, dan DNS-nya bisa diatur dari Layer8."
                >
                    <Accounts accounts={accounts} />
                </Section>
                <Section
                    title="Server lewat SSH"
                    description="CPU, RAM, disk, dan sistemnya dibaca langsung dari servernya tiap jam, di penyedia mana pun."
                >
                    <Connections connections={connections} />
                </Section>
                {accounts.length > 0 && (
                    <Section
                        title="Perbedaan"
                        description="Yang tercatat di Layer8 dibandingkan dengan isi akun aslinya."
                    >
                        {differences.length > 0 ? (
                            <Differences differences={differences} />
                        ) : (
                            <Card>
                                <CardContent>
                                    <AllSettled wasRead={accounts.some(({ synced_at }) => synced_at !== null)} />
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
    const [linking, setLinking] = useState<Source | null>(null);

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
    const [isConnecting, setIsConnecting] = useState(false);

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

function Differences({ differences }: { differences: Difference[] }) {
    const [view, setView] = useState<View>('all');
    const [selected, setSelected] = useState<string[]>([]);
    const [publishing, setPublishing] = useState<Difference | null>(null);

    const rows = differences.filter(views[view].includes);
    const selectedKeys = rows.filter(({ key }) => selected.includes(key)).map(({ key }) => key);
    const allSelected = rows.length > 0 && selectedKeys.length === rows.length;
    const clearSelection = () => setSelected([]);

    return (
        <div>
            <Tabs
                value={view}
                onValueChange={(value) => {
                    setView(value as View);
                    clearSelection();
                }}
                className="[scrollbar-width:none] overflow-x-auto overflow-y-hidden"
            >
                <TabsList variant="line" className="min-w-max">
                    {Object.entries(views).map(([key, { label, includes }]) => (
                        <TabsTrigger key={key} value={key}>
                            {label}
                            <span className="text-foreground-light">{differences.filter(includes).length}</span>
                        </TabsTrigger>
                    ))}
                </TabsList>
            </Tabs>
            {rows.length === 0 && <Empty>Tidak ada perbedaan di sini.</Empty>}
            {rows.length > 0 && view !== 'ignored' && (
                <div className="flex h-10 items-center gap-2.5 border-b border-border-light px-2 text-muted-foreground">
                    <Checkbox
                        aria-label="Pilih semua"
                        checked={allSelected}
                        indeterminate={selectedKeys.length > 0 && !allSelected}
                        onCheckedChange={(checked) => setSelected(checked ? rows.map(({ key }) => key) : [])}
                    />
                    {selectedKeys.length > 0 ? (
                        <>
                            <span className="text-primary">{selectedKeys.length} dipilih</span>
                            <Button
                                size="sm"
                                className="ml-auto"
                                onClick={() => applyDifferences(selectedKeys, clearSelection)}
                            >
                                Samakan Layer8
                            </Button>
                            <Button
                                variant="outline"
                                size="sm"
                                onClick={() => ignoreDifferences(selectedKeys, clearSelection)}
                            >
                                Abaikan
                            </Button>
                        </>
                    ) : (
                        'Pilih semua'
                    )}
                </div>
            )}
            <ul>
                {rows.map((difference) => (
                    <DifferenceRow
                        key={difference.key}
                        difference={difference}
                        isSelected={selected.includes(difference.key)}
                        onPublish={() => setPublishing(difference)}
                        onSelect={(isSelected) =>
                            setSelected((current) =>
                                isSelected
                                    ? [...current, difference.key]
                                    : current.filter((key) => key !== difference.key),
                            )
                        }
                    />
                ))}
            </ul>
            {publishing && <PublishDifference difference={publishing} onClose={() => setPublishing(null)} />}
        </div>
    );
}
