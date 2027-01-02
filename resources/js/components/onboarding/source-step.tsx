import { Link } from '@inertiajs/react';
import { IconFileSpreadsheet, IconPencil, IconTerminal2 } from '@tabler/icons-react';
import { useState } from 'react';

import { AccountForm } from '@/components/inventory/account-form';
import { ServerConnectionForm } from '@/components/inventory/server-connection-form';
import { SourceIcon } from '@/components/inventory/source-icon';
import { Facts } from '@/components/onboarding/facts';
import { Button } from '@/components/ui/button';
import { sourceGroups, sources } from '@/lib/sources';
import type { LinkedAccount, Source } from '@/types/inventory';

const known = Object.keys(sources) as Source[];

interface Props {
    accounts: LinkedAccount[];
    /** Once something was connected, to look at what was found. */
    onConnected: () => void;
}

/** Everything that fills the inventory, by the name that someone knows it by. */
export function SourceStep({ accounts, onConnected }: Props) {
    const [connecting, setConnecting] = useState<Source | 'server' | null>(null);
    const close = () => setConnecting(null);

    return (
        <>
            {sourceGroups.map((group) => (
                <section key={group} aria-label={group} className="flex flex-col gap-2">
                    <h2 className="text-xs font-medium text-muted-foreground">{group}</h2>
                    <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                        {known
                            .filter((source) => sources[source].group === group)
                            .map((source) => (
                                <Button
                                    key={source}
                                    variant="outline"
                                    size="lg"
                                    className="justify-start gap-2"
                                    onClick={() => setConnecting(source)}
                                >
                                    <SourceIcon source={source} className="size-4" />
                                    <span className="truncate">{sources[source].label}</span>
                                </Button>
                            ))}
                    </div>
                </section>
            ))}
            <section aria-label="Tidak ada di daftar?" className="flex flex-col gap-2">
                <h2 className="text-xs font-medium text-muted-foreground">Tidak ada di daftar?</h2>
                <Facts
                    label="Cara lain"
                    facts={[
                        {
                            icon: IconTerminal2,
                            title: 'Hubungkan server lewat SSH',
                            description: 'Untuk VPS atau server sendiri, disewa di mana pun.',
                            action: (
                                <Button variant="outline" size="sm" onClick={() => setConnecting('server')}>
                                    Hubungkan
                                </Button>
                            ),
                        },
                        {
                            icon: IconPencil,
                            title: 'Catat sendiri',
                            description: 'Mulai dari satu alamat web, tanpa menghubungkan apa pun.',
                            action: <PageLink href="/paths/create">Catat</PageLink>,
                        },
                        {
                            icon: IconFileSpreadsheet,
                            title: 'Impor dari spreadsheet',
                            description: 'Kalau daftarnya sudah ada di file CSV.',
                            action: <PageLink href="/imports/create">Impor</PageLink>,
                        },
                    ]}
                />
            </section>
            {connecting === 'server' ? (
                <ServerConnectionForm onClose={close} onSaved={onConnected} />
            ) : (
                connecting && (
                    <AccountForm
                        accounts={accounts}
                        initialSource={connecting}
                        needsReview
                        onClose={close}
                        onSaved={onConnected}
                    />
                )
            )}
        </>
    );
}

/** A page with the menu, where a button leads back here until this is over. */
function PageLink({ href, children }: { href: string; children: string }) {
    return (
        <Button variant="outline" size="sm" nativeButton={false} render={<Link href={href} />}>
            {children}
        </Button>
    );
}
