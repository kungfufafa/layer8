import type { ReactNode } from 'react';

import { CostText, Unknown } from '@/components/inventory/attributes';
import { EntityChip, EntityChips } from '@/components/inventory/entity-chip';
import { Badge } from '@/components/ui/badge';
import { coverages, expiryBuckets, formatDate, formatDaysLeft, formatMoney } from '@/lib/inventory';
import type { Billing, DomainCare, Item } from '@/types/inventory';

export function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
    return (
        <div className="flex min-h-6 gap-2">
            <dt className="flex h-6 w-40 shrink-0 items-center gap-1 text-xs text-muted-foreground">{label}</dt>
            <dd className="flex min-w-0 flex-1 flex-wrap items-center gap-1 wrap-anywhere">{children || '-'}</dd>
        </div>
    );
}

function Facts({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="flex flex-col gap-1.5">
            <h3 className="font-medium">{title}</h3>
            <dl className="flex flex-col gap-1">{children}</dl>
        </section>
    );
}

export function ExpiryBadge({ billing }: { billing: Billing }) {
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
            <Row label="Habis pada">{care.expires_on ? formatDate(care.expires_on) : <Unknown />}</Row>
            <Row label="Perpanjang otomatis">
                {care.auto_renew === null ? <Unknown /> : care.auto_renew ? 'Ya' : 'Tidak'}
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

/** What is worked out for an item from everything around it. */
export function ItemFacts({ item, isDomain }: { item: Item; isDomain: boolean }) {
    const { care, billing, coverage, subscriptions, cost } = item.facts ?? {};

    return (
        <>
            {care && !isDomain && <CareFacts care={care} />}
            {billing && <BillingFacts billing={billing} currency={String(item.values.currency)} />}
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
                    <Row label="Habis paling dekat">
                        {cost.nearest_expiry ? formatDate(cost.nearest_expiry) : <Unknown>Belum ada</Unknown>}
                    </Row>
                </Facts>
            )}
        </>
    );
}
