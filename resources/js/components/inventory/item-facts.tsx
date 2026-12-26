import { Link } from '@inertiajs/react';

import { CostText, Unknown } from '@/components/inventory/attributes';
import { EntityChip, EntityChips } from '@/components/inventory/entity-chip';
import { Facts, Row } from '@/components/inventory/facts';
import { ConnectionSection } from '@/components/inventory/server-facts';
import { MonitorStatus } from '@/components/monitors/monitor-status';
import { Badge } from '@/components/ui/badge';
import { Status } from '@/components/ui/status';
import {
    coverages,
    expiryBuckets,
    formatDate,
    formatDateTime,
    formatDaysLeft,
    formatMoney,
    tunnelStatuses,
} from '@/lib/inventory';
import { formatResponse } from '@/lib/monitors';
import type { Billing, CertificateExpiry, DomainCare, Item, Tunnel } from '@/types/inventory';
import type { MailRoute } from '@/types/mail';
import type { Monitor } from '@/types/monitors';

export function ExpiryBadge({ billing }: { billing: Pick<Billing, 'bucket' | 'days_left'> }) {
    const { label, color } = expiryBuckets[billing.bucket];

    return (
        <Badge variant={color}>
            {billing.days_left === null || billing.bucket === 'not_applicable'
                ? label
                : formatDaysLeft(billing.days_left)}
        </Badge>
    );
}

function CareFacts({ care }: { care: DomainCare }) {
    return (
        <Facts title="Domain induk">
            <Row label="Registrar">{care.registrar ?? <Unknown />}</Row>
            <Row label="DNS diatur di">{care.dns_host ?? <Unknown />}</Row>
            <Row label="Terdaftar sejak">{care.registered_on ? formatDate(care.registered_on) : <Unknown />}</Row>
            <Row label="Habis pada">{care.expires_on ? formatDate(care.expires_on) : <Unknown />}</Row>
            <Row label="Perpanjang otomatis">
                {care.auto_renew === null ? <Unknown /> : care.auto_renew ? 'Ya' : 'Tidak'}
            </Row>
        </Facts>
    );
}

/** The date that was entered is a field already, so only the date that a monitor read is shown here. */
function ExpiryFacts({ expiry }: { expiry: CertificateExpiry }) {
    return (
        <Facts title="Masa berlaku">
            {expiry.watched_by && expiry.expires_on && (
                <Row label="Habis menurut monitor">{formatDate(expiry.expires_on)}</Row>
            )}
            <Row label="Sisa waktu">
                <ExpiryBadge billing={expiry} />
            </Row>
            <Row label="Tanggal dari">
                {expiry.watched_by ? <EntityChip entity={expiry.watched_by} /> : 'Diisi sendiri'}
            </Row>
        </Facts>
    );
}

function BillingFacts({ billing, currency }: { billing: Billing; currency: string }) {
    return (
        <Facts title="Tagihan">
            <Row label="Biaya per bulan">
                {billing.monthly ? formatMoney(billing.monthly, currency) : <Unknown>Tidak bisa dihitung</Unknown>}
            </Row>
            <Row label="Sisa waktu">
                <ExpiryBadge billing={billing} />
            </Row>
            <Row label="Ditanggung">
                {billing.shares.length > 0 ? (
                    billing.shares.map(({ project_id, percent }) => (
                        <span key={project_id} className="flex min-w-0 items-center gap-1">
                            <EntityChip entity={{ entity_type: 'project', id: project_id }} />
                            {Number(percent)}%
                        </span>
                    ))
                ) : (
                    <Unknown>Belum ada project</Unknown>
                )}
            </Row>
        </Facts>
    );
}

function MonitorFacts({ monitor }: { monitor: Monitor }) {
    const { id, changed_at, failure, response_ms, certificate_expires_at } = monitor;

    return (
        <Facts title="Status">
            <Row label="Sekarang">
                <MonitorStatus monitor={monitor} />
                {changed_at && <span className="text-muted-foreground">sejak {formatDateTime(changed_at)}</span>}
            </Row>
            {failure && <Row label="Kenapa">{failure}</Row>}
            {response_ms !== null && <Row label="Waktu respons">{formatResponse(response_ms)}</Row>}
            {certificate_expires_at && <Row label="SSL habis">{formatDateTime(certificate_expires_at)}</Row>}
            <Row label="Riwayat">
                <Link href={`/monitors?monitor=${id}`} className="text-primary hover:underline">
                    Lihat uptime
                </Link>
            </Row>
        </Facts>
    );
}

function MailFacts({ id, route }: { id: number; route: MailRoute }) {
    const { arrivals, mailbox } = route;

    return (
        <Facts title="Email">
            <Row label="Masuk ke">{arrivals.length > 0 ? arrivals.join(', ') : 'Tidak menerima email'}</Row>
            {arrivals.length > 0 && <Row label="Dibaca di">{mailbox ?? <Unknown />}</Row>}
            <Row label="Rute">
                <Link href={`/mail-checks?domain=${id}`} className="text-primary hover:underline">
                    Lihat rute email
                </Link>
            </Row>
        </Facts>
    );
}

/** Where a tunnel sends requests, which can also be an answer that it gives by itself. */
const describeService = (service: string) => service.replace(/^http_status:/, 'Dijawab ');

function TunnelFacts({ tunnel }: { tunnel: Tunnel }) {
    const { status, connectors, ingress, is_private_network } = tunnel;
    const { label, color } = tunnelStatuses[status];
    const known = (values: (string | null)[]) => [...new Set(values.filter(Boolean))].join(', ');
    const addresses = known(connectors.map(({ address }) => address));
    const places = known(connectors.flatMap((connector) => connector.places));
    const versions = known(connectors.map(({ version }) => version));

    return (
        <>
            <Facts title="Tunnel">
                <Row label="Sekarang">
                    <Status color={color}>{label}</Status>
                </Row>
                {addresses && <Row label="Tersambung dari">{addresses}</Row>}
                {places && <Row label="Pusat data">{places}</Row>}
                {versions && <Row label="Versi cloudflared">{versions}</Row>}
                <Row label="Aturannya">{ingress ? 'Diatur di Cloudflare' : 'Diatur di servernya'}</Row>
                {is_private_network && <Row label="Jaringan privat">Ikut dibuka</Row>}
            </Facts>
            {ingress && ingress.length > 0 && (
                <Facts title="Diteruskan ke mana">
                    {ingress.map(({ hostname, path, service }) => (
                        <Row
                            key={`${hostname}${path}`}
                            label={<span className="truncate">{`${hostname ?? 'Host lain'}${path ?? ''}`}</span>}
                        >
                            <span className="font-mono text-xs">{describeService(service)}</span>
                        </Row>
                    ))}
                </Facts>
            )}
        </>
    );
}

/** What is worked out for an item from everything around it. */
export function ItemFacts({ item, isDomain }: { item: Item; isDomain: boolean }) {
    const { care, billing, coverage, subscriptions, cost, monitor, mail, tunnel, expiry } = item.facts ?? {};
    const { service } = item.values.attributes;

    return (
        <>
            {monitor && <MonitorFacts monitor={monitor} />}
            {tunnel && <TunnelFacts tunnel={tunnel} />}
            {typeof service === 'string' && (
                <Facts title="Tujuan">
                    <Row label="Diteruskan ke">
                        <span className="font-mono text-xs">{describeService(service)}</span>
                    </Row>
                </Facts>
            )}
            {care && !isDomain && <CareFacts care={care} />}
            {mail && <MailFacts id={item.id} route={mail} />}
            {billing && <BillingFacts billing={billing} currency={String(item.values.currency)} />}
            {expiry && <ExpiryFacts expiry={expiry} />}
            {coverage && <ConnectionSection item={item} />}
            {coverage && (
                <Facts title="Pembayaran">
                    <Row label="Status">
                        <Badge variant={coverages[coverage].color}>{coverages[coverage].label}</Badge>
                    </Row>
                    {subscriptions && subscriptions.length > 0 && (
                        <Row label="Langganan">
                            <EntityChips entities={subscriptions} />
                        </Row>
                    )}
                </Facts>
            )}
            {cost && (
                <Facts title="Biaya">
                    <Row label="Per bulan">
                        <CostText cost={cost} />
                    </Row>
                    {cost.unpriced.length > 0 && (
                        <Row label="Harga belum lengkap">
                            <EntityChips entities={cost.unpriced.map((id) => ({ entity_type: 'subscription', id }))} />
                        </Row>
                    )}
                    <Row label="Habis paling dekat">
                        {cost.nearest_expiry ? formatDate(cost.nearest_expiry) : <Unknown>Belum ada</Unknown>}
                    </Row>
                </Facts>
            )}
        </>
    );
}
