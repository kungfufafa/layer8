import { IconCalendarDue, IconExternalLink } from '@tabler/icons-react';
import { useState } from 'react';

import { CostText, Unknown } from '@/components/inventory/attributes';
import { EntityChip, EntityChips } from '@/components/inventory/entity-chip';
import { ExpiryBadge } from '@/components/inventory/item-facts';
import { Empty, Page, Toolbar } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Table, TableBody, TableCell, TableFooter, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useScope } from '@/hooks/use-scope';
import { formatDate, formatMoney } from '@/lib/inventory';
import type { Billing, Cost, EntityKey, ExpiryBucket } from '@/types/inventory';

interface Renewal {
    id: number;
    label: string;
    provider_id: number | null;
    expires_on: string | null;
    auto_renew: boolean | null;
    renewal_url: string | null;
    price: string | null;
    currency: string;
    covers: EntityKey[];
    billing: Billing;
}

interface ProjectCost {
    project_id: number;
    cost: Cost;
}

const groups: { label: string; buckets: ExpiryBucket[] }[] = [
    { label: 'Sudah habis', buckets: ['expired'] },
    { label: 'Dalam 7 hari', buckets: ['week'] },
    { label: 'Dalam 30 hari', buckets: ['month'] },
    { label: 'Dalam 90 hari', buckets: ['quarter'] },
    { label: 'Tanggalnya belum diisi', buckets: ['unknown'] },
    { label: 'Masih lama', buckets: ['later'] },
    { label: 'Tidak punya tanggal habis', buckets: ['not_applicable'] },
];

function sum(costs: Cost[]): Cost {
    const monthly: Record<string, number> = {};

    for (const cost of costs) {
        for (const [currency, amount] of Object.entries(cost.monthly)) {
            monthly[currency] = (monthly[currency] ?? 0) + Number(amount);
        }
    }

    return {
        monthly: Object.fromEntries(Object.entries(monthly).map(([currency, amount]) => [currency, String(amount)])),
        nearest_expiry: null,
    };
}

function Renewals({ renewals }: { renewals: Renewal[] }) {
    return (
        <Table className="border-t border-border-light">
            <TableHeader>
                <TableRow>
                    <TableHead>Langganan</TableHead>
                    <TableHead>Sisa waktu</TableHead>
                    <TableHead>Habis pada</TableHead>
                    <TableHead>Untuk</TableHead>
                    <TableHead>Provider</TableHead>
                    <TableHead>Harga</TableHead>
                    <TableHead>Otomatis</TableHead>
                    <TableHead />
                </TableRow>
            </TableHeader>
            {groups.map(({ label, buckets }) => {
                const rows = renewals
                    .filter(({ billing }) => buckets.includes(billing.bucket))
                    .sort((a, b) => (a.billing.days_left ?? 0) - (b.billing.days_left ?? 0));

                return (
                    rows.length > 0 && (
                        <TableBody key={label}>
                            <TableRow>
                                <TableCell colSpan={8} className="bg-background-secondary text-xs font-medium">
                                    {label} <span className="text-foreground-light">· {rows.length}</span>
                                </TableCell>
                            </TableRow>
                            {rows.map((renewal) => (
                                <TableRow key={renewal.id}>
                                    <TableCell className="max-w-64">
                                        <EntityChip entity={{ entity_type: 'subscription', id: renewal.id }} />
                                    </TableCell>
                                    <TableCell>
                                        <ExpiryBadge billing={renewal.billing} />
                                    </TableCell>
                                    <TableCell>{renewal.expires_on && formatDate(renewal.expires_on)}</TableCell>
                                    <TableCell className="max-w-64">
                                        <EntityChips entities={renewal.covers} limit={2} />
                                    </TableCell>
                                    <TableCell className="max-w-48">
                                        {renewal.provider_id && (
                                            <EntityChip entity={{ entity_type: 'provider', id: renewal.provider_id }} />
                                        )}
                                    </TableCell>
                                    <TableCell>
                                        {renewal.price ? formatMoney(renewal.price, renewal.currency) : <Unknown />}
                                    </TableCell>
                                    <TableCell>
                                        {renewal.auto_renew === null ? (
                                            <Unknown />
                                        ) : renewal.auto_renew ? (
                                            'Ya'
                                        ) : (
                                            'Tidak'
                                        )}
                                    </TableCell>
                                    <TableCell>
                                        {renewal.renewal_url && (
                                            <Button
                                                variant="outline"
                                                size="sm"
                                                nativeButton={false}
                                                render={
                                                    <a href={renewal.renewal_url} target="_blank" rel="noreferrer" />
                                                }
                                            >
                                                <IconExternalLink /> Perpanjang
                                            </Button>
                                        )}
                                    </TableCell>
                                </TableRow>
                            ))}
                        </TableBody>
                    )
                );
            })}
        </Table>
    );
}

function Costs({ costs }: { costs: ProjectCost[] }) {
    return (
        <Table className="border-t border-border-light">
            <TableHeader>
                <TableRow>
                    <TableHead>Project</TableHead>
                    <TableHead>Biaya per bulan</TableHead>
                    <TableHead>Habis paling dekat</TableHead>
                </TableRow>
            </TableHeader>
            <TableBody>
                {costs.map(({ project_id, cost }) => (
                    <TableRow key={project_id}>
                        <TableCell className="max-w-64">
                            <EntityChip entity={{ entity_type: 'project', id: project_id }} />
                        </TableCell>
                        <TableCell>
                            <CostText cost={cost} />
                        </TableCell>
                        <TableCell>{cost.nearest_expiry && formatDate(cost.nearest_expiry)}</TableCell>
                    </TableRow>
                ))}
            </TableBody>
            <TableFooter>
                <TableRow>
                    <TableCell>Total</TableCell>
                    <TableCell>
                        <CostText cost={sum(costs.map(({ cost }) => cost))} />
                    </TableCell>
                    <TableCell />
                </TableRow>
            </TableFooter>
        </Table>
    );
}

export default function Index({ subscriptions, costs }: { subscriptions: Renewal[]; costs: ProjectCost[] }) {
    const { scope, includes } = useScope();
    const [view, setView] = useState('renewals');

    const renewals = subscriptions.filter(({ id }) => includes({ entity_type: 'subscription', id }));
    const projects = costs.filter(({ project_id }) => includes({ entity_type: 'project', id: project_id }));
    const isEmpty = view === 'renewals' ? renewals.length === 0 : projects.length === 0;

    return (
        <Page icon={IconCalendarDue} title="Segera habis">
            <Toolbar
                label={scope ? scope.label : 'Semua'}
                count={view === 'renewals' ? renewals.length : projects.length}
            >
                <Tabs value={view} onValueChange={(value) => setView(String(value))} className="ml-auto">
                    <TabsList>
                        <TabsTrigger value="renewals">Langganan</TabsTrigger>
                        <TabsTrigger value="costs">Biaya per project</TabsTrigger>
                    </TabsList>
                </Tabs>
            </Toolbar>

            <div className="min-h-0 flex-1 overflow-y-auto pl-3">
                {isEmpty ? (
                    <Empty>
                        <p>{view === 'renewals' ? 'Belum ada langganan.' : 'Belum ada project.'}</p>
                    </Empty>
                ) : view === 'renewals' ? (
                    <Renewals renewals={renewals} />
                ) : (
                    <Costs costs={projects} />
                )}
            </div>
        </Page>
    );
}
