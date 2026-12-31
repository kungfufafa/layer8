import {
    IconActivity,
    IconBolt,
    IconCertificate,
    IconCircleDot,
    IconHeartbeat,
    IconLink,
    IconMapPin,
    IconPercentage,
    IconPlus,
} from '@tabler/icons-react';
import { cn } from 'cn';
import { useMemo, useState } from 'react';

import { EntityIcon } from '@/components/inventory/entity-icon';
import { OperationalLinks } from '@/components/inventory/operational-links';
import { MonitorForm } from '@/components/monitors/monitor-form';
import { MonitorMenu } from '@/components/monitors/monitor-menu';
import { MonitorStatus } from '@/components/monitors/monitor-status';
import { UptimeBars } from '@/components/monitors/uptime-bars';
import { Empty, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import {
    createActionsColumn,
    DataTable,
    type DataTableColumnDef,
    DataTableFilter,
    DataTableViewOptions,
} from '@/components/ui/data-table';
import { useRole } from '@/hooks/use-role';
import { formatDaysLeft } from '@/lib/inventory';
import {
    daysUntil,
    formatDuration,
    formatResponse,
    formatUptime,
    monitorStates,
    sortMonitors,
    stateOf,
    uptimeOf,
} from '@/lib/monitors';
import type { WatchedMonitor } from '@/types/monitors';

/** A certificate that has less than this left should have been renewed already. */
const CERTIFICATE_WARN_DAYS = 14;

const stateOrder = Object.keys(monitorStates);

const placeOf = ({ name, place }: WatchedMonitor) => (place === name ? null : place);

function reasonOf(monitor: WatchedMonitor, now: number) {
    const { changed_at, failure } = monitor;

    switch (stateOf(monitor)) {
        case 'down':
            return [changed_at && `Sudah ${formatDuration(now - Date.parse(changed_at))}`, failure]
                .filter(Boolean)
                .join(' · ');
        case 'checking':
        case 'pending':
            return <span className="text-muted-foreground">{failure ?? 'Menunggu dicek'}</span>;
        default:
            return null;
    }
}

function columnsAt(now: number, openId?: number): DataTableColumnDef<WatchedMonitor>[] {
    return [
        {
            id: 'name',
            accessorFn: ({ name }) => name,
            enableHiding: false,
            meta: { label: 'Nama', icon: IconHeartbeat, cellClassName: 'max-w-64 max-md:max-w-44' },
            cell: ({ row }) => {
                const { id, name, entity } = row.original;

                return (
                    <Badge
                        variant="secondary"
                        title={name}
                        render={<button type="button" aria-expanded={openId === id} />}
                    >
                        {entity ? <EntityIcon type={entity.entity_type} /> : <IconLink />}{' '}
                        <span className="truncate">{name}</span>
                    </Badge>
                );
            },
        },
        {
            id: 'state',
            accessorFn: (monitor) => stateOrder.indexOf(stateOf(monitor)),
            meta: {
                label: 'Status',
                icon: IconCircleDot,
                cellClassName: 'min-w-28 max-w-80 whitespace-normal md:min-w-40',
            },
            cell: ({ row }) => {
                const monitor = row.original;
                const reason = reasonOf(monitor, now);
                const hasLinks = Boolean(monitor.runbook_url || monitor.incident_url);

                return reason || hasLinks ? (
                    <div className="flex flex-col items-start gap-1 py-1.5">
                        <MonitorStatus monitor={monitor} />
                        {reason && (
                            <span className="text-xs whitespace-pre-line wrap-anywhere text-destructive">{reason}</span>
                        )}
                        <OperationalLinks runbookUrl={monitor.runbook_url} incidentUrl={monitor.incident_url} compact />
                    </div>
                ) : (
                    <MonitorStatus monitor={monitor} />
                );
            },
        },
        {
            id: 'hours',
            enableSorting: false,
            meta: { label: '24 jam terakhir', icon: IconActivity },
            cell: ({ row }) => <UptimeBars periods={row.original.hours} unit="jam" className="w-36" />,
        },
        {
            id: 'uptime',
            accessorFn: ({ hours }) => uptimeOf(hours) ?? -1,
            meta: { label: 'Uptime', icon: IconPercentage, cellClassName: 'tabular-nums' },
            cell: ({ row }) => formatUptime(uptimeOf(row.original.hours)),
        },
        {
            id: 'response',
            accessorFn: ({ response_ms }) => response_ms ?? Infinity,
            meta: { label: 'Respons', icon: IconBolt, cellClassName: 'tabular-nums' },
            cell: ({ row: { original: monitor } }) =>
                stateOf(monitor) === 'up' && monitor.response_ms !== null && formatResponse(monitor.response_ms),
        },
        {
            id: 'certificate',
            accessorFn: ({ certificate_expires_at }) => certificate_expires_at ?? '9999',
            meta: { label: 'SSL habis', icon: IconCertificate },
            cell: ({ row }) => {
                const { certificate_expires_at, is_paused } = row.original;

                if (!certificate_expires_at) {
                    return null;
                }

                const days = daysUntil(certificate_expires_at, now);
                const isDue = !is_paused && days <= CERTIFICATE_WARN_DAYS;

                return (
                    <span
                        className={cn(
                            isDue && 'text-tag-orange-foreground',
                            isDue && days < 0 && 'text-tag-red-foreground',
                        )}
                    >
                        {formatDaysLeft(days)}
                    </span>
                );
            },
        },
        {
            id: 'place',
            accessorFn: (monitor) => placeOf(monitor) ?? '',
            meta: { label: 'Ada di', icon: IconMapPin, cellClassName: 'max-w-48 truncate' },
            cell: ({ row }) => placeOf(row.original),
        },
        createActionsColumn((monitor) => <MonitorMenu monitor={monitor} />),
    ];
}

interface Props {
    monitors: WatchedMonitor[];
    now: number;
    openId?: number;
    onOpen: (id: number) => void;
}

export function MonitorsTable({ monitors, now, openId, onOpen }: Props) {
    const [isAdding, setIsAdding] = useState(false);
    const [text, setText] = useState('');
    const { canEdit } = useRole();

    const rows = useMemo(() => {
        const needle = text.trim().toLowerCase();

        return sortMonitors(monitors).filter(({ name, place }) =>
            [name, place ?? ''].some((value) => value.toLowerCase().includes(needle)),
        );
    }, [monitors, text]);
    const columns = useMemo(() => columnsAt(now, openId), [now, openId]);

    return (
        <Card>
            <DataTable
                isEmbedded
                columns={columns}
                data={rows}
                getRowId={({ id }) => String(id)}
                isRowActive={({ id }) => id === openId}
                onRowClick={({ id }) => onOpen(id)}
                toolbar={(table) => (
                    <Toolbar label="Semua" count={rows.length}>
                        <div className="ml-auto flex items-center gap-1">
                            {monitors.length > 0 && (
                                <>
                                    <DataTableFilter value={text} onChange={setText} />
                                    <DataTableViewOptions table={table} />
                                </>
                            )}
                            {canEdit && (
                                <Button variant="outline" size="sm" onClick={() => setIsAdding(true)}>
                                    <IconPlus /> Pantau alamat lain
                                </Button>
                            )}
                        </div>
                    </Toolbar>
                )}
                empty={
                    <Empty>
                        <p className="max-w-md">
                            {monitors.length > 0
                                ? 'Tidak ada yang cocok.'
                                : 'Subdomain yang punya DNS, server yang terhubung, dan database yang di-backup muncul sendiri di sini dalam semenit.'}
                        </p>
                    </Empty>
                }
            />
            {isAdding && <MonitorForm onClose={() => setIsAdding(false)} />}
        </Card>
    );
}
