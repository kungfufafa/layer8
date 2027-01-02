import { router } from '@inertiajs/react';
import { IconAlertTriangle } from '@tabler/icons-react';
import { type ReactNode, useState } from 'react';

import { summaryOf } from '@/components/inventory/attributes';
import { EntityIcon } from '@/components/inventory/entity-icon';
import { countsOf } from '@/components/inventory/linked-account-row';
import { SourceIcon } from '@/components/inventory/source-icon';
import { UnlinkAccount } from '@/components/inventory/unlink-account';
import { ScreenActions } from '@/components/onboarding/screen';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { useDirectory } from '@/hooks/use-directory';
import { connectionFailures, listUnread, syncFailures } from '@/lib/differences';
import type { LinkedAccount, Listing, ServerConnection } from '@/types/inventory';

/** What tells whether an account is the one that was meant. */
export interface Contents {
    account_id: number;
    /** The first few by name. */
    domains: string[];
    servers: string[];
    is_recorded: boolean;
}

interface Props {
    accounts: LinkedAccount[];
    contents: Contents[];
    connections: ServerConnection[];
    onAddMore: () => void;
    onDone: () => void;
}

/** Shows what was found before it's recorded, because a wrong account is easier to take back now than later. */
export function CheckStep({ accounts, contents, connections, onAddMore, onDone }: Props) {
    const { listings } = useDirectory();
    const [isRecording, setIsRecording] = useState(false);

    const hasAccounts = accounts.length > 0;

    // Either way on says that the accounts are right, because whatever is connected next records them too...
    const agree = (goOn: () => void) => {
        if (!hasAccounts) {
            return goOn();
        }

        router.post(
            '/onboarding/records',
            {},
            {
                onStart: () => setIsRecording(true),
                onSuccess: goOn,
                onFinish: () => setIsRecording(false),
            },
        );
    };

    return (
        <>
            <ul aria-label="Yang ditemukan" className="flex flex-col gap-3">
                {accounts.map((account) => (
                    <FoundAccount
                        key={account.id}
                        account={account}
                        contents={contents.find(({ account_id }) => account_id === account.id)}
                        onUnlinked={accounts.length + connections.length === 1 ? onAddMore : undefined}
                    />
                ))}
                {connections.map((connection) => (
                    <FoundServer key={connection.id} connection={connection} />
                ))}
                {accounts.length + connections.length === 0 && <Recorded listings={listings} />}
            </ul>
            <ScreenActions>
                <Button variant="outline" disabled={isRecording} onClick={() => agree(onAddMore)}>
                    {hasAccounts ? 'Ya, dan tambah yang lain' : 'Tambah yang lain'}
                </Button>
                <Button disabled={isRecording} onClick={() => agree(onDone)}>
                    {isRecording ? 'Mencatat...' : hasAccounts ? 'Ya, lanjut' : 'Lanjut'}
                </Button>
            </ScreenActions>
        </>
    );
}

function Found({
    icon,
    name,
    action,
    children,
}: {
    icon: ReactNode;
    name: string;
    action?: ReactNode;
    children: ReactNode;
}) {
    return (
        <li aria-label={name}>
            <Card>
                <CardContent className="flex flex-wrap items-start gap-3">
                    {icon}
                    <div className="flex min-w-0 flex-1 basis-48 flex-col gap-2">
                        <p className="truncate font-medium">{name}</p>
                        {children}
                    </div>
                    {action}
                </CardContent>
            </Card>
        </li>
    );
}

function Warning({ children }: { children: ReactNode }) {
    return (
        <p className="flex items-start gap-2 rounded-md bg-tag-orange px-3 py-2 text-tag-orange-foreground">
            <IconAlertTriangle className="mt-0.5 size-4 shrink-0" /> <span>{children}</span>
        </p>
    );
}

interface FoundAccountProps {
    account: LinkedAccount;
    contents?: Contents;
    /** What to do once it's gone, when there is nothing else left to look at. */
    onUnlinked?: () => void;
}

function FoundAccount({ account, contents, onUnlinked }: FoundAccountProps) {
    const [isUnlinking, setIsUnlinking] = useState(false);
    const { name, source, failure, unread } = account;
    const { domains = [], servers = [], is_recorded: isRecorded = false } = contents ?? {};
    const counts = countsOf(account);

    return (
        <Found
            icon={<SourceIcon source={source} className="size-5" />}
            name={name}
            action={
                <Button variant="outline" size="sm" onClick={() => setIsUnlinking(true)}>
                    Bukan yang ini
                </Button>
            }
        >
            {counts && <p className="text-muted-foreground">{counts}</p>}
            <Names label="Domain" names={domains} total={account.domains} />
            <Names label="Server" names={servers} total={account.servers} />
            {failure ? (
                <Warning>{syncFailures[failure]}</Warning>
            ) : (
                !counts && (
                    <Warning>
                        Akun ini kosong. Kalau seharusnya ada isinya, mungkin tokennya dari akun lain atau izinnya
                        kurang. Pilih “Bukan yang ini”, lalu hubungkan lagi.
                    </Warning>
                )
            )}
            {!failure && unread.length > 0 && (
                <Warning>
                    Tokennya belum boleh membaca {listUnread(unread)}. Izinnya bisa ditambah nanti di Sinkronisasi.
                </Warning>
            )}
            {isUnlinking && (
                <UnlinkAccount account={account} onClose={() => setIsUnlinking(false)} onUnlinked={onUnlinked}>
                    Tokennya dihapus dari Layer8.{' '}
                    {isRecorded
                        ? 'Isinya sudah telanjur dicatat, dan tetap ada di inventaris sampai Anda hapus.'
                        : 'Belum ada yang dicatat dari akun ini, jadi tidak ada yang tertinggal.'}
                </UnlinkAccount>
            )}
        </Found>
    );
}

function Names({ label, names, total }: { label: string; names: string[]; total: number }) {
    return (
        names.length > 0 && (
            <p className="wrap-anywhere">
                <span className="text-muted-foreground">{label}:</span> {names.join(', ')}
                {total > names.length && `, dan ${total - names.length} lainnya`}
            </p>
        )
    );
}

function FoundServer({ connection }: { connection: ServerConnection }) {
    const { find } = useDirectory();
    const { compute_node_id, host, specs, discovery, failure } = connection;
    const programs = discovery?.proxies.map(({ program }) => program) ?? [];
    const apps = discovery?.workloads.length ?? 0;
    const stores = discovery?.stores.length ?? 0;

    return (
        <Found
            icon={<EntityIcon type="compute_node" className="size-5" />}
            name={find({ entity_type: 'compute_node', id: compute_node_id })?.label ?? host}
        >
            <p className="text-muted-foreground">
                {[
                    host,
                    summaryOf(specs),
                    ...programs,
                    apps > 0 && `${apps} aplikasi`,
                    stores > 0 && `${stores} penyimpanan data`,
                ]
                    .filter(Boolean)
                    .join(' · ')}
            </p>
            {failure && <Warning>{connectionFailures[failure]}</Warning>}
        </Found>
    );
}

const shown = 6;

/** What someone wrote down or imported without connecting anything. */
function Recorded({ listings }: { listings: Listing[] }) {
    const own = listings.filter(({ entity_type }) => entity_type !== 'environment');

    return (
        <li>
            <Card>
                <CardContent className="p-0">
                    <ul aria-label="Yang tercatat" className="divide-y">
                        {own.slice(0, shown).map(({ entity_type, id, label }) => (
                            <li key={`${entity_type}-${id}`} className="flex items-center gap-2 px-3 py-2">
                                <EntityIcon type={entity_type} className="size-4" />
                                <span className="truncate">{label}</span>
                            </li>
                        ))}
                        {own.length > shown && (
                            <li className="px-3 py-2 text-muted-foreground">dan {own.length - shown} lainnya</li>
                        )}
                    </ul>
                </CardContent>
            </Card>
        </li>
    );
}
