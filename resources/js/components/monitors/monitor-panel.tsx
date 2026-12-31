import { Link } from '@inertiajs/react';
import { IconExternalLink, IconLink } from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { EntityIcon } from '@/components/inventory/entity-icon';
import { Facts, Row } from '@/components/inventory/facts';
import { isHttpUrl, OperationalLinks } from '@/components/inventory/operational-links';
import { MonitorMenu } from '@/components/monitors/monitor-menu';
import { MonitorStatus } from '@/components/monitors/monitor-status';
import { ResponseChart } from '@/components/monitors/response-chart';
import { UptimeBars } from '@/components/monitors/uptime-bars';
import { SidePanel } from '@/components/side-panel';
import { formatDateTime } from '@/lib/inventory';
import {
    daysUntil,
    formatDuration,
    formatResponse,
    formatUptime,
    monitorStates,
    stateOf,
    subjectOf,
    uptimeOf,
} from '@/lib/monitors';
import { hrefOf } from '@/lib/navigation';
import type { Period, WatchedMonitor } from '@/types/monitors';

function Uptime({ title, periods, unit }: { title: string; periods: (Period | null)[]; unit: 'jam' | 'hari' }) {
    return (
        <div className="flex flex-col gap-1.5">
            <div className="flex justify-between text-xs text-muted-foreground">
                {title}
                <span className="font-medium text-foreground tabular-nums">{formatUptime(uptimeOf(periods))}</span>
            </div>
            <UptimeBars periods={periods} unit={unit} className="h-8" />
        </div>
    );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="flex flex-col gap-2">
            <h3 className="font-medium">{title}</h3>
            {children}
        </section>
    );
}

interface Props {
    monitor: WatchedMonitor;
    now: number;
    onClose: () => void;
}

/** How something has been doing. */
export function MonitorPanel({ monitor, now, onClose }: Props) {
    const {
        name,
        entity,
        place,
        runbook_url,
        incident_url,
        status,
        changed_at,
        checked_at,
        failure,
        response_ms,
        hours,
        days,
        outages,
    } = monitor;
    const { certificate_expires_at: expiry } = monitor;
    const state = stateOf(monitor);
    const subject = subjectOf(monitor);

    return (
        <SidePanel
            label={`Status ${name}`}
            onClose={onClose}
            header={
                <>
                    {entity ? (
                        <EntityIcon type={entity.entity_type} size="md" />
                    ) : (
                        <IconLink className="size-4 shrink-0 text-foreground-secondary" />
                    )}
                    {entity ? (
                        <Link href={hrefOf(entity)} className="truncate font-medium hover:underline">
                            {name}
                        </Link>
                    ) : (
                        <h2 className="truncate text-sm font-medium">{name}</h2>
                    )}
                    <div className="ml-auto flex items-center gap-1">
                        <MonitorStatus monitor={monitor} />
                        <MonitorMenu monitor={monitor} />
                    </div>
                </>
            }
        >
            <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto p-3">
                {state === 'pending' && failure && (
                    <p className="rounded-md bg-background-secondary px-3 py-2 text-xs text-muted-foreground">
                        Belum pernah menjawab sejak dipantau, jadi tidak dihitung mati. Kalau memang bukan website, jeda
                        saja, atau ganti alamat yang dicek.
                    </p>
                )}
                <Facts title="Sekarang">
                    {changed_at && (
                        <Row label={`${monitorStates[status].label} sejak`}>
                            {formatDateTime(changed_at)}
                            <span className="text-muted-foreground">
                                ({formatDuration(now - Date.parse(changed_at))})
                            </span>
                        </Row>
                    )}
                    {failure && <Row label="Kenapa">{failure}</Row>}
                    {response_ms !== null && <Row label="Waktu respons">{formatResponse(response_ms)}</Row>}
                    {expiry && (
                        <Row label="SSL habis">
                            {formatDateTime(expiry)}
                            <span className="text-muted-foreground">
                                ({Math.max(0, daysUntil(expiry, now))} hari lagi)
                            </span>
                        </Row>
                    )}
                    <Row label="Yang dicek">
                        {subject.startsWith('http') ? (
                            <a
                                href={subject}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex min-w-0 items-center gap-1 hover:text-primary"
                            >
                                <span className="wrap-anywhere">{subject}</span>
                                <IconExternalLink className="size-3.5 shrink-0" />
                            </a>
                        ) : (
                            subject
                        )}
                    </Row>
                    {place && place !== name && <Row label="Ada di">{place}</Row>}
                    {isHttpUrl(runbook_url) && (
                        <Row label="Runbook">
                            <a
                                href={runbook_url}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex max-w-full min-w-0 items-center gap-1 text-primary hover:underline"
                            >
                                <span className="truncate">{runbook_url.replace(/^https?:\/\//, '')}</span>
                                <IconExternalLink className="size-3.5 shrink-0" />
                            </a>
                        </Row>
                    )}
                    {isHttpUrl(incident_url) && (
                        <Row label="Insiden">
                            <a
                                href={incident_url}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex max-w-full min-w-0 items-center gap-1 text-primary hover:underline"
                            >
                                <span className="truncate">{incident_url.replace(/^https?:\/\//, '')}</span>
                                <IconExternalLink className="size-3.5 shrink-0" />
                            </a>
                        </Row>
                    )}
                    {checked_at && <Row label="Terakhir dicek">{formatDateTime(checked_at)}</Row>}
                </Facts>
                <Section title="Uptime">
                    <Uptime title="24 jam terakhir" periods={hours} unit="jam" />
                    <Uptime title="30 hari terakhir" periods={days} unit="hari" />
                </Section>
                <Section title="Waktu respons">
                    <ResponseChart periods={hours} />
                </Section>
                <Section title="Riwayat mati">
                    <OperationalLinks runbookUrl={runbook_url} incidentUrl={incident_url} />
                    {outages.length > 0 ? (
                        <ul className="divide-y">
                            {outages.map(({ id, reason, started_at, ended_at, is_planned }) => (
                                <li key={id} className="flex flex-col py-2 first:pt-0">
                                    <p className="flex justify-between gap-3">
                                        {formatDateTime(started_at)}
                                        <span className="text-muted-foreground">
                                            {ended_at
                                                ? formatDuration(Date.parse(ended_at) - Date.parse(started_at))
                                                : 'Masih mati'}
                                        </span>
                                    </p>
                                    <p className="text-xs text-muted-foreground">
                                        {is_planned ? `Saat pemeliharaan. ${reason}` : reason}
                                    </p>
                                </li>
                            ))}
                        </ul>
                    ) : (
                        <p className="text-xs text-muted-foreground">Belum pernah mati sejak dipantau</p>
                    )}
                </Section>
            </div>
        </SidePanel>
    );
}
