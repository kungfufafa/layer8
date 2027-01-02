import { router, usePage } from '@inertiajs/react';
import {
    IconActivity,
    IconInbox,
    IconListDetails,
    IconRefresh,
    IconServer,
    IconWand,
    IconWorldWww,
} from '@tabler/icons-react';
import { cn } from 'cn';
import { useMemo, useState } from 'react';

import { ConnectHint } from '@/components/connect-hint';
import { Unknown } from '@/components/inventory/attributes';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { DataTable, type DataTableColumnDef, DataTableFilter, DataTableViewOptions } from '@/components/ui/data-table';
import { ConditionBadges } from '@/components/zones/condition-badges';
import { ZonePanel } from '@/components/zones/zone-panel';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { issueKinds, nameOfPlace, startWithPlace } from '@/lib/zones';
import type { IssueKind, Zone, ZoneDomain } from '@/types/zones';

const kinds = Object.keys(issueKinds) as IssueKind[];

/** Conflicts come first, and what wasn't read yet last. */
function rankOf({ mail, issues }: ZoneDomain) {
    if (!mail) {
        return kinds.length + 1;
    }

    return Math.min(kinds.length, ...issues.map(({ kind }) => kinds.indexOf(kind)));
}

const placesOf = ({ mail }: ZoneDomain) =>
    startWithPlace((mail?.place ? [mail.place] : (mail?.choices ?? [])).map(nameOfPlace).join(' atau '));

const columns: DataTableColumnDef<ZoneDomain>[] = [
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
        meta: { label: 'Kondisi', icon: IconActivity, cellClassName: 'min-w-44 max-w-96 whitespace-normal' },
        cell: ({ row }) => (
            <div className="flex flex-wrap gap-1 py-1.5">
                <ConditionBadges domain={row.original} />
            </div>
        ),
    },
    {
        id: 'dns_host',
        accessorFn: ({ account, dns_host }) => account ?? dns_host ?? '',
        meta: { label: 'DNS diatur di', icon: IconServer, cellClassName: 'max-w-72 truncate' },
        cell: ({ row: { original: domain } }) =>
            domain.account ?? (
                <span className="flex gap-1.5">
                    <span className="truncate" title={domain.dns_host ?? undefined}>
                        {domain.dns_host ?? <Unknown />}
                    </span>
                    <span className="shrink-0 text-foreground-light">belum terhubung</span>
                </span>
            ),
    },
    {
        id: 'mail',
        accessorFn: placesOf,
        meta: { label: 'Email di', icon: IconInbox, cellClassName: 'max-w-56 truncate' },
        cell: ({ row }) => placesOf(row.original),
    },
    {
        id: 'records',
        accessorFn: ({ records }) => records ?? 0,
        meta: { label: 'Record', icon: IconListDetails, cellClassName: 'text-muted-foreground' },
        cell: ({ row }) => row.original.records,
    },
];

interface Props {
    domains: ZoneDomain[];
    zone: Zone | null;
}

export default function Index({ domains, zone }: Props) {
    const { url } = usePage();
    const { canEdit } = useRole();
    const { scope, includes } = useScope();
    const [openId, setOpenId] = useState(() => Number(new URLSearchParams(url.split('?')[1]).get('domain')) || null);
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

        return inScope.filter((domain) =>
            [domain.name, domain.account ?? '', domain.dns_host ?? '', placesOf(domain)].some((value) =>
                value.toLowerCase().includes(needle),
            ),
        );
    }, [inScope, text]);
    const open = domains.find(({ id }) => id === openId);

    const show = (id: number | null, mailbox?: string) => {
        setOpenId(id);
        router.get(
            '/zone-checks',
            { domain: id ?? undefined, mailbox },
            { only: ['zone'], preserveState: true, preserveScroll: true, replace: true },
        );
    };
    const check = () =>
        router.post(
            '/zone-checks',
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
            icon={IconWand}
            title="Rapikan DNS"
            actions={
                canEdit &&
                domains.length > 0 && (
                    <Button size="sm" disabled={isChecking} onClick={check}>
                        <IconRefresh className={cn(isChecking && 'animate-spin')} />
                        {isChecking ? 'Mengecek...' : 'Cek sekarang'}
                    </Button>
                )
            }
            panel={
                open && (
                    <ZonePanel
                        key={open.id}
                        domain={open}
                        zone={zone?.domain_id === open.id ? zone : null}
                        onChooseMailbox={(place) => show(open.id, place)}
                        onClose={() => show(null)}
                    />
                )
            }
            onClosePanel={() => show(null)}
        >
            <DataTable
                columns={columns}
                data={rows}
                getRowId={({ id }) => String(id)}
                isRowActive={({ id }) => id === openId}
                onRowClick={({ id }) => show(id)}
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
