import { Link } from '@inertiajs/react';

import { summaryOf } from '@/components/inventory/attributes';
import { Status } from '@/components/ui/status';
import { useDirectory } from '@/hooks/use-directory';
import { connectionFailures } from '@/lib/differences';
import { entities } from '@/lib/entities';
import { formatDateTime } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import type { EntityKey, ServerConnection } from '@/types/inventory';

export function ServerConnectionRow({ connection }: { connection: ServerConnection }) {
    const { compute_node_id, host, specs, discovery, read_at, failure } = connection;
    const { find } = useDirectory();
    const { icon: Icon } = entities.compute_node;
    const server: EntityKey = { entity_type: 'compute_node', id: compute_node_id };
    const facts = [
        summaryOf(specs),
        ...(discovery?.proxies.map(({ program }) => program) ?? []),
        discovery?.workloads.length && `${discovery.workloads.length} aplikasi`,
        discovery?.stores.length && `${discovery.stores.length} penyimpanan data`,
        read_at && `dibaca ${formatDateTime(read_at)}`,
    ];

    return (
        <li className="flex items-center gap-3 py-2.5 pr-3 pl-3">
            <Icon className="size-5 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1">
                <Link href={hrefOf(server)} className="block truncate font-medium hover:underline">
                    {find(server)?.label ?? host}
                </Link>
                {failure && <p className="text-xs text-destructive">{connectionFailures[failure]}</p>}
                <p className="text-xs text-muted-foreground">{facts.filter(Boolean).join(' · ')}</p>
            </div>
            <Status color={failure ? 'red' : 'green'}>{failure ? 'Gagal dibaca' : 'Terhubung'}</Status>
        </li>
    );
}
