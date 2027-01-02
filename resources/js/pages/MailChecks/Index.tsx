import { router, usePage } from '@inertiajs/react';
import {
    IconActivity,
    IconBuildingStore,
    IconInbox,
    IconMail,
    IconMailForward,
    IconRefresh,
    IconRoute,
    IconServer,
    IconWorldWww,
} from '@tabler/icons-react';
import { cn } from 'cn';
import { useMemo, useState } from 'react';

import { ConnectHint } from '@/components/connect-hint';
import { Unknown } from '@/components/inventory/attributes';
import { DomainPanel } from '@/components/mail/domain-panel';
import { IssueBadges } from '@/components/mail/issue-badges';
import { TracePanel } from '@/components/mail/trace-panel';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { DataTable, type DataTableColumnDef, DataTableFilter, DataTableViewOptions } from '@/components/ui/data-table';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { severities } from '@/lib/inventory';
import { issuesOf } from '@/lib/mail';
import type { MailDomain, MailService } from '@/types/mail';

const severityOrder = Object.keys(severities);

/** What needs attention comes first, and domains without email last. */
function rankOf(domain: MailDomain) {
    const issues = issuesOf(domain);

    if (issues.length > 0) {
        return Math.min(...issues.map(({ severity }) => severityOrder.indexOf(severity)));
    }

    return domain.route?.arrivals.length ? 3 : 4;
}

const columns: DataTableColumnDef<MailDomain>[] = [
    {
        id: 'name',
        enableHiding: false,
        accessorFn: ({ name }) => name,
        meta: { label: 'Domain', icon: IconWorldWww, cellClassName: 'max-w-64 max-md:max-w-44' },
        cell: ({ row: { original: domain } }) => (
            <Badge variant="secondary" title={domain.name} render={<button type="button" />}>
                <IconWorldWww /> <span className="truncate">{domain.name}</span>
            </Badge>
        ),
    },
    {
        id: 'issues',
        accessorFn: rankOf,
        meta: { label: 'Kondisi', icon: IconActivity, cellClassName: 'min-w-44 max-w-80 whitespace-normal' },
        cell: ({ row }) => (
            <div className="flex flex-wrap gap-1 py-1.5">
                <IssueBadges domain={row.original} />
            </div>
        ),
    },
    {
        id: 'dns_host',
        accessorFn: ({ route }) => route?.dns_host ?? '',
        meta: { label: 'DNS diatur di', icon: IconServer, cellClassName: 'max-w-48 truncate' },
        cell: ({ row }) => row.original.route?.dns_host,
    },
    {
        id: 'arrivals',
        accessorFn: ({ route }) => route?.arrivals.join(', ') ?? '',
        meta: { label: 'Email masuk ke', icon: IconMailForward, cellClassName: 'max-w-56 truncate' },
        cell: ({ row }) => row.original.route?.arrivals.join(', '),
    },
    {
        id: 'mailbox',
        accessorFn: ({ route }) => route?.mailbox ?? '',
        meta: { label: 'Dibaca di', icon: IconInbox, cellClassName: 'max-w-48 truncate' },
        cell: ({ row: { original: domain } }) =>
            domain.route?.mailbox ?? (domain.route?.arrivals.length ? <Unknown /> : null),
    },
    {
        id: 'registrar',
        accessorFn: ({ registrar }) => registrar ?? '',
        meta: { label: 'Didaftarkan di', icon: IconBuildingStore, cellClassName: 'max-w-48 truncate' },
        cell: ({ row }) => row.original.registrar ?? <Unknown />,
    },
];

interface Props {
    domains: MailDomain[];
    services: MailService[];
}

export default function Index({ domains, services }: Props) {
    const { url } = usePage();
    const { canEdit } = useRole();
    const { scope, includes } = useScope();
    const [openId, setOpenId] = useState(() => Number(new URLSearchParams(url.split('?')[1]).get('domain')) || null);
    const [isTracing, setIsTracing] = useState(false);
    const [isChecking, setIsChecking] = useState(false);
    const [text, setText] = useState('');

    const inScope = useMemo(
        () =>
            domains
                .filter(({ id }) => includes({ entity_type: 'domain', id }))
                .toSorted((a, b) => rankOf(a) - rankOf(b) || a.name.localeCompare(b.name)),
        [domains, includes],
    );
    const rows = useMemo(() => {
        const needle = text.trim().toLowerCase();

        return inScope.filter(({ name, route }) =>
            [name, route?.dns_host ?? '', route?.mailbox ?? '', ...(route?.arrivals ?? [])].some((value) =>
                value.toLowerCase().includes(needle),
            ),
        );
    }, [inScope, text]);
    const open = domains.find(({ id }) => id === openId);

    const closePanel = () => {
        setOpenId(null);
        setIsTracing(false);
    };
    const openDomain = ({ id }: MailDomain) => {
        setOpenId(id);
        setIsTracing(false);
    };
    const check = () =>
        router.post(
            '/mail-checks',
            {},
            {
                preserveScroll: true,
                preserveState: true,
                onStart: () => setIsChecking(true),
                onFinish: () => setIsChecking(false),
            },
        );

    return (
        <Page
            icon={IconMail}
            title="Email"
            actions={
                <>
                    <Button variant="outline" size="sm" onClick={() => setIsTracing(true)}>
                        <IconRoute /> <span className="max-md:sr-only">Lacak email lambat</span>
                    </Button>
                    {canEdit && domains.length > 0 && (
                        <Button size="sm" disabled={isChecking} onClick={check}>
                            <IconRefresh className={cn(isChecking && 'animate-spin')} />
                            {isChecking ? 'Mengecek...' : 'Cek sekarang'}
                        </Button>
                    )}
                </>
            }
            panel={
                isTracing ? (
                    <TracePanel services={services} onClose={closePanel} />
                ) : (
                    open && <DomainPanel key={open.id} domain={open} onClose={closePanel} />
                )
            }
            onClosePanel={closePanel}
        >
            <DataTable
                columns={columns}
                data={rows}
                getRowId={({ id }) => String(id)}
                isRowActive={({ id }) => !isTracing && id === openId}
                onRowClick={openDomain}
                toolbar={(table) => (
                    <Toolbar label={scope ? scope.label : 'Semua'} count={rows.length}>
                        <div className="ml-auto flex items-center gap-1.5">
                            <DataTableFilter value={text} onChange={setText} />
                            <DataTableViewOptions table={table} />
                        </div>
                    </Toolbar>
                )}
                empty={
                    <Empty>
                        <p>{inScope.length > 0 ? 'Tidak ada yang cocok.' : 'Belum ada domain.'}</p>
                        {domains.length === 0 && <ConnectHint source="account" />}
                    </Empty>
                }
            />
        </Page>
    );
}
