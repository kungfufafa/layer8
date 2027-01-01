import { router } from '@inertiajs/react';
import { IconPencil, IconPlugConnected, IconUnlink } from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { CopyButton } from '@/components/copy-block';
import { Facts, Row } from '@/components/inventory/facts';
import { ServerConnectionForm } from '@/components/inventory/server-connection-form';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { useRole } from '@/hooks/use-role';
import { connectionFailures } from '@/lib/differences';
import { formatDateTime, formatSize } from '@/lib/inventory';
import type { Item, KnownSpecs, ServerConnection } from '@/types/inventory';

/** The share of a disk from which it's about to run out. */
const NEARLY_FULL = 0.9;

/** How much is used, which is only alarming for a disk: a healthy server uses all of its memory. */
function Usage({ size, used, isDisk = false }: { size: number; used: number | null; isDisk?: boolean }) {
    if (used === null) {
        return formatSize(size);
    }

    const share = Math.min(used / size, 1);
    const isNearlyFull = isDisk && share >= NEARLY_FULL;

    return (
        <>
            <span className="tabular-nums">
                {formatSize(used)} dari {formatSize(size)}
            </span>
            <span
                role="meter"
                aria-label="Terpakai"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(share * 100)}
                className="h-1 w-16 overflow-hidden rounded-full bg-muted"
            >
                <span
                    className={cn('block h-full bg-primary', isNearlyFull && 'bg-destructive')}
                    style={{ width: `${share * 100}%` }}
                />
            </span>
            <span className={cn('text-xs text-muted-foreground', isNearlyFull && 'text-destructive')}>
                {Math.round(share * 100)}%
            </span>
        </>
    );
}

export function SpecFacts({ specs }: { specs: KnownSpecs }) {
    const { is_running, cpus, memory, memory_used, disks, system, started_at, addresses, source, at } = specs;

    return (
        <div className="flex flex-col gap-1.5">
            <Facts title="Spesifikasi">
                {is_running !== null && (
                    <Row label="Keadaan">
                        <Badge variant={is_running ? 'green' : 'red'}>{is_running ? 'Menyala' : 'Mati'}</Badge>
                    </Row>
                )}
                {cpus && <Row label="CPU">{cpus} core</Row>}
                {memory && (
                    <Row label="RAM">
                        <Usage size={memory} used={memory_used} />
                    </Row>
                )}
                {disks.map(({ mount, size, used }) => (
                    <Row key={mount} label={mount && mount !== '/' ? `Disk ${mount}` : 'Disk'}>
                        <Usage size={size} used={used} isDisk />
                    </Row>
                ))}
                {system && <Row label="Sistem operasi">{system}</Row>}
                {addresses.length > 0 && (
                    <Row label="Alamat IP">
                        <ul className="flex min-w-0 flex-wrap gap-x-3">
                            {[...new Set(addresses)].map((address) => (
                                <li key={address} className="flex min-w-0 items-center gap-0.5">
                                    {address}
                                    <CopyButton label={`Salin ${address}`} text={address} />
                                </li>
                            ))}
                        </ul>
                    </Row>
                )}
                {started_at && <Row label="Menyala sejak">{formatDateTime(started_at)}</Row>}
            </Facts>
            <p className="text-xs text-muted-foreground">
                {source === 'SSH' ? 'Dibaca langsung dari servernya' : `Dari ${source}`}, {formatDateTime(at)}
            </p>
        </div>
    );
}

const sshCommandOf = ({ host, port, username }: ServerConnection) =>
    `ssh ${port === 22 ? '' : `-p ${port} `}${username}@${host}`;

function ConnectionFacts({ connection, onEdit }: { connection: ServerConnection; onEdit: () => void }) {
    const { id, host, port, username, failure } = connection;
    const { isAdmin } = useRole();

    return (
        <div className="flex flex-col gap-1.5">
            <Facts title="SSH">
                <Row label="Alamat">
                    {username}@{host}
                    {port !== 22 && <span className="text-muted-foreground">port {port}</span>}
                    <CopyButton label="Salin perintah SSH" text={sshCommandOf(connection)} />
                </Row>
                <Row label="Sambungan">
                    <Badge variant={failure ? 'red' : 'green'}>{failure ? 'Gagal dibaca' : 'Terhubung'}</Badge>
                </Row>
            </Facts>
            {failure && <p className="text-xs text-destructive">{connectionFailures[failure]}</p>}
            {isAdmin && (
                <div className="flex gap-2">
                    <Button variant="outline" size="sm" onClick={onEdit}>
                        {failure ? <IconPlugConnected /> : <IconPencil />}{' '}
                        {failure ? 'Hubungkan ulang' : 'Ubah sambungan'}
                    </Button>
                    <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => router.delete(`/server-connections/${id}`, { preserveScroll: true })}
                    >
                        <IconUnlink /> Putuskan
                    </Button>
                </div>
            )}
        </div>
    );
}

/** How Layer8 gets to know what a server has. */
export function ConnectionSection({ item }: { item: Item }) {
    const [isConnecting, setIsConnecting] = useState(false);
    const connection = item.facts?.connection;
    const { isAdmin } = useRole();
    const canConnect = isAdmin && item.values.category === 'host' && item.values.lifecycle !== 'decommissioned';

    return (
        <>
            {connection && <ConnectionFacts connection={connection} onEdit={() => setIsConnecting(true)} />}
            {!connection && canConnect && (
                <section className="flex flex-col items-start gap-1.5">
                    <h3 className="font-medium">SSH</h3>
                    <p className="text-xs text-muted-foreground">
                        Hubungkan supaya CPU, RAM, disk, dan sistemnya dibaca langsung dari server ini tiap jam.
                    </p>
                    <Button variant="outline" size="sm" onClick={() => setIsConnecting(true)}>
                        <IconPlugConnected /> Hubungkan lewat SSH
                    </Button>
                </section>
            )}
            {isConnecting && <ServerConnectionForm server={item} onClose={() => setIsConnecting(false)} />}
        </>
    );
}
