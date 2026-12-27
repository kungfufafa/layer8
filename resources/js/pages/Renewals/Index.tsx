import {
    IconBuildingStore,
    IconCalendar,
    IconCalendarDue,
    IconCertificate,
    IconClock,
    IconCoin,
    IconCreditCard,
    IconExternalLink,
    IconFolder,
    IconLink,
    IconRefresh,
    IconWorld,
} from '@tabler/icons-react';
import { usePage } from '@inertiajs/react';
import { useEffect, useMemo, useState } from 'react';

import { CostText, Unknown } from '@/components/inventory/attributes';
import { EntityChip, EntityChips } from '@/components/inventory/entity-chip';
import { ExpiryBadge } from '@/components/inventory/item-facts';
import { Empty, Page, Toolbar } from '@/components/page';
import { CalendarDialog, type CalendarFeed, type CalendarHolder } from '@/components/renewals/calendar-dialog';
import { Button } from '@/components/ui/button';
import {
    createActionsColumn,
    DataTable,
    type DataTableColumnDef,
    type DataTableGroup,
    DataTableViewOptions,
} from '@/components/ui/data-table';
import { TableCell, TableRow } from '@/components/ui/table';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useDirectory } from '@/hooks/use-directory';
import { useScope } from '@/hooks/use-scope';
import { formatDate, formatMoney } from '@/lib/inventory';
import type { Billing, CertificateExpiry, Cost, EntityKey, ExpiryBucket } from '@/types/inventory';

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

/** A certificate that no monitor reads, so that someone renews it by hand. */
interface CertificateRenewal {
    id: number;
    hostnames: string;
    issuer: string | null;
    auto_renew: boolean | null;
    expiry: CertificateExpiry;
}

interface ProjectCost {
    /** Empty for what doesn't belong to any project. */
    project_id: number | null;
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

const renewalGroups: DataTableGroup<Renewal>[] = groups.map(({ label, buckets }) => ({
    key: label,
    label,
    match: (renewal) => buckets.includes(renewal.billing.bucket),
}));

const certificateGroups: DataTableGroup<CertificateRenewal>[] = groups
    .filter(({ buckets }) => !buckets.includes('not_applicable'))
    .map(({ label, buckets }) => ({
        key: label,
        label,
        match: (certificate) => buckets.includes(certificate.expiry.bucket),
    }));

const noProject = 'Belum masuk project';

function sum(costs: Cost[]): Cost {
    const monthly: Record<string, number> = {};

    for (const cost of costs) {
        for (const [currency, amount] of Object.entries(cost.monthly)) {
            monthly[currency] = (monthly[currency] ?? 0) + Number(amount);
        }
    }

    return {
        monthly: Object.fromEntries(Object.entries(monthly).map(([currency, amount]) => [currency, String(amount)])),
        unpriced: [...new Set(costs.flatMap(({ unpriced }) => unpriced))],
        nearest_expiry: null,
    };
}

function Renewals({ renewals, toolbarControls }: { renewals: Renewal[]; toolbarControls: React.ReactNode }) {
    const { scope } = useScope();
    const { find } = useDirectory();
    const sorted = useMemo(
        () => [...renewals].sort((a, b) => (a.billing.days_left ?? 0) - (b.billing.days_left ?? 0)),
        [renewals],
    );

    const columns = useMemo<DataTableColumnDef<Renewal>[]>(
        () => [
            {
                id: 'label',
                enableHiding: false,
                accessorFn: (renewal) => renewal.label,
                meta: { label: 'Langganan', icon: IconCreditCard, cellClassName: 'max-w-64' },
                cell: ({ row }) => <EntityChip entity={{ entity_type: 'subscription', id: row.original.id }} />,
            },
            {
                id: 'days_left',
                accessorFn: (renewal) => renewal.billing.days_left ?? 99999,
                meta: { label: 'Sisa waktu', icon: IconClock },
                cell: ({ row }) => <ExpiryBadge billing={row.original.billing} />,
            },
            {
                id: 'expires_on',
                accessorFn: (renewal) => renewal.expires_on ?? '9999-12-31',
                meta: { label: 'Habis pada', icon: IconCalendar },
                cell: ({ row }) => row.original.expires_on && formatDate(row.original.expires_on),
            },
            {
                id: 'covers',
                accessorFn: (renewal) =>
                    renewal.covers
                        .map((entity) => find(entity)?.label ?? '')
                        .filter(Boolean)
                        .join(', '),
                meta: { label: 'Untuk', icon: IconLink, cellClassName: 'max-w-64' },
                cell: ({ row }) => <EntityChips entities={row.original.covers} limit={2} />,
            },
            {
                id: 'provider',
                accessorFn: (renewal) =>
                    renewal.provider_id
                        ? (find({ entity_type: 'provider', id: renewal.provider_id })?.label ?? '')
                        : '',
                meta: { label: 'Provider', icon: IconBuildingStore, cellClassName: 'max-w-48' },
                cell: ({ row }) =>
                    row.original.provider_id && (
                        <EntityChip entity={{ entity_type: 'provider', id: row.original.provider_id }} />
                    ),
            },
            {
                id: 'price',
                accessorFn: (renewal) => (renewal.price ? Number(renewal.price) : -1),
                meta: { label: 'Harga', icon: IconCoin },
                cell: ({ row }) =>
                    row.original.price ? formatMoney(row.original.price, row.original.currency) : <Unknown />,
            },
            {
                id: 'auto_renew',
                accessorFn: (renewal) => (renewal.auto_renew === null ? -1 : renewal.auto_renew ? 1 : 0),
                meta: { label: 'Otomatis', icon: IconRefresh },
                cell: ({ row }) =>
                    row.original.auto_renew === null ? <Unknown /> : row.original.auto_renew ? 'Ya' : 'Tidak',
            },
            createActionsColumn(
                ({ renewal_url }) =>
                    renewal_url && (
                        <Button
                            variant="outline"
                            size="sm"
                            nativeButton={false}
                            render={<a href={renewal_url} target="_blank" rel="noreferrer" />}
                        >
                            <IconExternalLink /> <span className="max-md:sr-only">Perpanjang</span>
                        </Button>
                    ),
            ),
        ],
        [find],
    );

    return (
        <DataTable
            columns={columns}
            data={sorted}
            getRowId={(renewal) => String(renewal.id)}
            groups={renewalGroups}
            toolbar={(table) => (
                <Toolbar label={scope ? scope.label : 'Semua'} count={renewals.length}>
                    <div className="ml-auto flex items-center gap-1.5">
                        <DataTableViewOptions table={table} />
                        {toolbarControls}
                    </div>
                </Toolbar>
            )}
            empty={
                <Empty>
                    <p>Belum ada langganan.</p>
                </Empty>
            }
        />
    );
}

function Certificates({
    certificates,
    toolbarControls,
}: {
    certificates: CertificateRenewal[];
    toolbarControls: React.ReactNode;
}) {
    const { scope } = useScope();
    const sorted = useMemo(
        () => [...certificates].sort((a, b) => (a.expiry.days_left ?? 99999) - (b.expiry.days_left ?? 99999)),
        [certificates],
    );

    const columns = useMemo<DataTableColumnDef<CertificateRenewal>[]>(
        () => [
            {
                id: 'label',
                enableHiding: false,
                accessorFn: (certificate) => certificate.hostnames,
                meta: { label: 'Sertifikat', icon: IconCertificate, cellClassName: 'max-w-64' },
                cell: ({ row }) => <EntityChip entity={{ entity_type: 'certificate', id: row.original.id }} />,
            },
            {
                id: 'days_left',
                accessorFn: (certificate) => certificate.expiry.days_left ?? 99999,
                meta: { label: 'Sisa waktu', icon: IconClock },
                cell: ({ row }) => <ExpiryBadge billing={row.original.expiry} />,
            },
            {
                id: 'expires_on',
                accessorFn: (certificate) => certificate.expiry.expires_on ?? '9999-12-31',
                meta: { label: 'Habis pada', icon: IconCalendar },
                cell: ({ row }) =>
                    row.original.expiry.expires_on ? formatDate(row.original.expiry.expires_on) : <Unknown />,
            },
            {
                id: 'hostnames',
                accessorFn: (certificate) => certificate.hostnames,
                meta: { label: 'Untuk host', icon: IconWorld, cellClassName: 'max-w-64 truncate' },
            },
            {
                id: 'issuer',
                accessorFn: (certificate) => certificate.issuer ?? '',
                meta: { label: 'Penerbit', icon: IconBuildingStore },
                cell: ({ row }) => row.original.issuer ?? <Unknown />,
            },
            {
                id: 'auto_renew',
                accessorFn: (certificate) => (certificate.auto_renew === null ? -1 : certificate.auto_renew ? 1 : 0),
                meta: { label: 'Otomatis', icon: IconRefresh },
                cell: ({ row }) =>
                    row.original.auto_renew === null ? <Unknown /> : row.original.auto_renew ? 'Ya' : 'Tidak',
            },
        ],
        [],
    );

    return (
        <DataTable
            columns={columns}
            data={sorted}
            getRowId={(certificate) => String(certificate.id)}
            groups={certificateGroups}
            toolbar={(table) => (
                <Toolbar label={scope ? scope.label : 'Semua'} count={certificates.length}>
                    <div className="ml-auto flex items-center gap-1.5">
                        <DataTableViewOptions table={table} />
                        {toolbarControls}
                    </div>
                </Toolbar>
            )}
            empty={
                <Empty>
                    <p>Tidak ada sertifikat yang perlu diperpanjang sendiri.</p>
                    <p>Sertifikat yang dibaca monitor tidak masuk sini, tanggalnya ikut monitor.</p>
                </Empty>
            }
        />
    );
}

function Costs({ costs, toolbarControls }: { costs: ProjectCost[]; toolbarControls: React.ReactNode }) {
    const { scope } = useScope();
    const { find } = useDirectory();
    const total = useMemo(() => sum(costs.map(({ cost }) => cost)), [costs]);

    const columns = useMemo<DataTableColumnDef<ProjectCost>[]>(
        () => [
            {
                id: 'project',
                enableHiding: false,
                accessorFn: ({ project_id }) =>
                    project_id === null ? noProject : (find({ entity_type: 'project', id: project_id })?.label ?? ''),
                meta: { label: 'Project', icon: IconFolder, cellClassName: 'max-w-64' },
                cell: ({ row: { original } }) =>
                    original.project_id === null ? (
                        <Unknown>{noProject}</Unknown>
                    ) : (
                        <EntityChip entity={{ entity_type: 'project', id: original.project_id }} />
                    ),
            },
            {
                id: 'monthly',
                accessorFn: ({ cost }) => Object.values(cost.monthly).reduce((acc, value) => acc + Number(value), 0),
                meta: { label: 'Biaya per bulan', icon: IconCoin },
                cell: ({ row }) => <CostText cost={row.original.cost} />,
            },
            {
                id: 'nearest_expiry',
                accessorFn: ({ cost }) => cost.nearest_expiry ?? '9999-12-31',
                meta: { label: 'Habis paling dekat', icon: IconCalendar },
                cell: ({ row }) => row.original.cost.nearest_expiry && formatDate(row.original.cost.nearest_expiry),
            },
        ],
        [find],
    );

    return (
        <DataTable
            columns={columns}
            data={costs}
            getRowId={({ project_id }) => String(project_id)}
            toolbar={(table) => (
                <Toolbar label={scope ? scope.label : 'Semua'} count={costs.length}>
                    <div className="ml-auto flex items-center gap-1.5">
                        <DataTableViewOptions table={table} />
                        {toolbarControls}
                    </div>
                </Toolbar>
            )}
            footer={(table) => (
                <TableRow>
                    {table.getVisibleLeafColumns().map((column) => (
                        <TableCell key={column.id}>
                            {column.id === 'project' ? (
                                'Total'
                            ) : column.id === 'monthly' ? (
                                <CostText cost={total} />
                            ) : null}
                        </TableCell>
                    ))}
                </TableRow>
            )}
            empty={
                <Empty>
                    <p>Belum ada project.</p>
                </Empty>
            }
        />
    );
}

export default function Index({
    subscriptions,
    certificates,
    costs,
    calendar_feed,
    calendar_feeds,
}: {
    subscriptions: Renewal[];
    certificates: CertificateRenewal[];
    costs: ProjectCost[];
    calendar_feed: CalendarFeed | null;
    calendar_feeds: CalendarHolder[];
}) {
    const { scope, includes } = useScope();
    const [view, setView] = useState('renewals');
    const [isCalendarOpen, setIsCalendarOpen] = useState(false);
    const [calendarUrl, setCalendarUrl] = useState<string | null>(null);
    const { flash } = usePage();

    useEffect(() => {
        if (flash.calendar_url) {
            setCalendarUrl(flash.calendar_url);
        }
    }, [flash.calendar_url]);

    const renewals = useMemo(
        () => subscriptions.filter(({ id }) => includes({ entity_type: 'subscription', id })),
        [subscriptions, includes],
    );
    const ownCertificates = useMemo(
        () => certificates.filter(({ id }) => includes({ entity_type: 'certificate', id })),
        [certificates, includes],
    );
    const projects = useMemo(
        () =>
            costs.filter(({ project_id }) =>
                project_id === null ? !scope : includes({ entity_type: 'project', id: project_id }),
            ),
        [costs, includes, scope],
    );

    const tabs = (
        <Tabs value={view} onValueChange={(value) => setView(String(value))}>
            <TabsList>
                <TabsTrigger value="renewals">Langganan</TabsTrigger>
                <TabsTrigger value="certificates">Sertifikat</TabsTrigger>
                <TabsTrigger value="costs">Biaya per project</TabsTrigger>
            </TabsList>
        </Tabs>
    );

    return (
        <Page
            icon={IconCalendarDue}
            title="Segera habis"
            actions={
                <Button size="sm" variant="outline" onClick={() => setIsCalendarOpen(true)}>
                    <IconCalendar /> Kalender
                </Button>
            }
        >
            {view === 'renewals' && <Renewals renewals={renewals} toolbarControls={tabs} />}
            {view === 'certificates' && <Certificates certificates={ownCertificates} toolbarControls={tabs} />}
            {view === 'costs' && <Costs costs={projects} toolbarControls={tabs} />}
            {(isCalendarOpen || calendarUrl) && (
                <CalendarDialog
                    feed={calendar_feed}
                    holders={calendar_feeds}
                    url={calendarUrl}
                    onClose={() => {
                        setIsCalendarOpen(false);
                        setCalendarUrl(null);
                    }}
                />
            )}
        </Page>
    );
}
