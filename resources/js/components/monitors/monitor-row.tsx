import { IconLink } from '@tabler/icons-react';
import { cn } from 'cn';

import { MonitorMenu } from '@/components/monitors/monitor-menu';
import { MonitorStatus } from '@/components/monitors/monitor-status';
import { UptimeBars } from '@/components/monitors/uptime-bars';
import { entities } from '@/lib/entities';
import { daysUntil, formatDuration, formatResponse, formatUptime, stateOf, uptimeOf } from '@/lib/monitors';
import type { WatchedMonitor } from '@/types/monitors';

/** A certificate that has less than this left should have been renewed already. */
const CERTIFICATE_WARN_DAYS = 14;

function describe(monitor: WatchedMonitor, now: number) {
    const { name, place, changed_at, failure, response_ms } = monitor;
    const where = place === name ? null : place;

    switch (stateOf(monitor)) {
        case 'down':
            return [changed_at && `Mati ${formatDuration(now - Date.parse(changed_at))}`, where, failure];
        case 'checking':
        case 'pending':
            return [failure ?? 'Menunggu dicek'];
        case 'up':
            return [response_ms !== null && formatResponse(response_ms), where];
        case 'paused':
            return [where];
    }
}

interface Props {
    monitor: WatchedMonitor;
    now: number;
    onOpen: () => void;
}

export function MonitorRow({ monitor, now, onOpen }: Props) {
    const { name, entity, hours, certificate_expires_at, is_paused } = monitor;
    const Icon = entity ? entities[entity.entity_type].icon : IconLink;
    const state = stateOf(monitor);
    const days = certificate_expires_at ? daysUntil(certificate_expires_at, now) : null;

    return (
        <li aria-label={name} className="flex items-center gap-x-3 py-2 pr-2 pl-3">
            <Icon className="size-5 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1">
                <button
                    type="button"
                    onClick={onOpen}
                    className="block max-w-full truncate font-medium hover:underline"
                >
                    {name}
                </button>
                <p
                    className={cn(
                        'text-xs text-muted-foreground',
                        state === 'up' && 'truncate',
                        state === 'down' && 'wrap-anywhere text-destructive',
                    )}
                >
                    {describe(monitor, now).filter(Boolean).join(' · ')}
                </p>
                {!is_paused && days !== null && days <= CERTIFICATE_WARN_DAYS && (
                    <p className="text-xs text-tag-orange-foreground">
                        {days < 0 ? 'SSL-nya sudah habis' : `SSL-nya habis dalam ${days} hari`}
                    </p>
                )}
            </div>
            <UptimeBars periods={hours} unit="jam" className="w-36 shrink-0 max-md:hidden" />
            <span className="w-14 shrink-0 text-right text-xs text-muted-foreground tabular-nums max-md:hidden">
                {formatUptime(uptimeOf(hours))}
            </span>
            <span className="flex shrink-0 justify-end md:w-38">
                <MonitorStatus monitor={monitor} />
            </span>
            <MonitorMenu monitor={monitor} />
        </li>
    );
}
