import { Head, usePage } from '@inertiajs/react';
import {
    IconActivity,
    IconBox,
    IconDatabase,
    IconLink,
    IconList,
    IconRoute,
    IconSearch,
    IconServer,
    IconUsers,
    IconWorld,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import { useEffect, useState } from 'react';

import { CommandPanel } from '@/components/subdomains/command-panel';
import { environments, statuses, viewFromUrl, views } from '@/components/subdomains/meta';
import { SubdomainPanel } from '@/components/subdomains/subdomain-panel';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    DropdownMenu,
    DropdownMenuCheckboxItem,
    DropdownMenuContent,
    DropdownMenuRadioGroup,
    DropdownMenuRadioItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Kbd } from '@/components/ui/kbd';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AppLayout } from '@/layouts/app-layout';
import type { HopKind, Subdomain } from '@/types/subdomain';

interface Props {
    subdomains: Subdomain[];
}

type Panel = { type: 'command' } | { type: 'subdomain'; subdomain: Subdomain };
type Status = Subdomain['status'];

const statusKeys = Object.keys(statuses) as Status[];

const sorts = {
    name: { label: 'Nama', compare: (a: Subdomain, b: Subdomain) => a.name.localeCompare(b.name, 'en') },
    status: {
        label: 'Status',
        compare: (a: Subdomain, b: Subdomain) => statusKeys.indexOf(b.status) - statusKeys.indexOf(a.status),
    },
    hops: { label: 'Jumlah hop', compare: (a: Subdomain, b: Subdomain) => b.hops.length - a.hops.length },
};

const columns: { label: string; icon: TablerIcon }[] = [
    { label: 'Subdomain', icon: IconWorld },
    { label: 'Target DNS', icon: IconLink },
    { label: 'Workload', icon: IconBox },
    { label: 'Data', icon: IconDatabase },
    { label: 'Status', icon: IconActivity },
    { label: 'Environment', icon: IconServer },
    { label: 'Pemilik', icon: IconUsers },
    { label: 'Hop', icon: IconRoute },
];

function hopName(subdomain: Subdomain, kind: HopKind) {
    return subdomain.hops.find((hop) => hop.kind === kind)?.name;
}

export default function Index({ subdomains }: Props) {
    const view = views[viewFromUrl(usePage().url)];
    const [panel, setPanel] = useState<Panel | null>(null);
    const [selected, setSelected] = useState<number[]>([]);
    const [visibleStatuses, setVisibleStatuses] = useState<Status[]>(statusKeys);
    const [sort, setSort] = useState<keyof typeof sorts>('name');

    const rows = subdomains
        .filter((subdomain) => view.matches(subdomain) && visibleStatuses.includes(subdomain.status))
        .sort(sorts[sort].compare);
    const selectedRows = rows.filter((row) => selected.includes(row.id));
    const allSelected = rows.length > 0 && selectedRows.length === rows.length;

    const toggleCommand = () => setPanel((current) => (current?.type === 'command' ? null : { type: 'command' }));

    useEffect(() => {
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key.toLowerCase() === 'k' && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                toggleCommand();
            } else if (event.key === 'Escape' && !event.defaultPrevented) {
                setPanel(null);
            }
        };

        document.addEventListener('keydown', onKeyDown);

        return () => document.removeEventListener('keydown', onKeyDown);
    }, []);

    return (
        <AppLayout
            icon={IconWorld}
            title="Subdomain"
            onSearch={toggleCommand}
            actions={
                <Button variant="outline" size="sm" onClick={toggleCommand}>
                    <IconSearch /> Cari <Kbd>⌘K</Kbd>
                </Button>
            }
            panel={
                panel?.type === 'command' ? (
                    <CommandPanel
                        subdomains={subdomains}
                        onSelect={(subdomain) => setPanel({ type: 'subdomain', subdomain })}
                        onClose={() => setPanel(null)}
                    />
                ) : (
                    panel && (
                        <SubdomainPanel
                            key={panel.subdomain.id}
                            subdomain={panel.subdomain}
                            onClose={() => setPanel(null)}
                        />
                    )
                )
            }
        >
            <Head title={`${view.label} - Layer8`} />

            <div className="flex h-10 shrink-0 items-center gap-1 px-3 font-medium text-foreground-secondary">
                <IconList className="size-4" />
                {view.label}
                <span className="text-foreground-light">· {rows.length}</span>
                {selectedRows.length > 0 && (
                    <span className="ml-2 text-xs font-normal text-primary">{selectedRows.length} dipilih</span>
                )}
                <div className="ml-auto flex gap-1">
                    <DropdownMenu>
                        <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>Filter</DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-40">
                            {statusKeys.map((key) => (
                                <DropdownMenuCheckboxItem
                                    key={key}
                                    checked={visibleStatuses.includes(key)}
                                    onCheckedChange={(checked) =>
                                        setVisibleStatuses((current) =>
                                            checked ? [...current, key] : current.filter((status) => status !== key),
                                        )
                                    }
                                >
                                    <Badge variant={statuses[key].color}>{statuses[key].label}</Badge>
                                </DropdownMenuCheckboxItem>
                            ))}
                        </DropdownMenuContent>
                    </DropdownMenu>
                    <DropdownMenu>
                        <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>Urutkan</DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-40">
                            <DropdownMenuRadioGroup
                                value={sort}
                                onValueChange={(value) => setSort(value as keyof typeof sorts)}
                            >
                                {Object.entries(sorts).map(([key, option]) => (
                                    <DropdownMenuRadioItem key={key} value={key}>
                                        {option.label}
                                    </DropdownMenuRadioItem>
                                ))}
                            </DropdownMenuRadioGroup>
                        </DropdownMenuContent>
                    </DropdownMenu>
                </div>
            </div>

            <div className="min-h-0 flex-1 overflow-y-auto pl-3">
                <Table className="border-t border-border-light">
                    <TableHeader>
                        <TableRow>
                            <TableHead className="w-8 border-r-0">
                                <Checkbox
                                    aria-label="Pilih semua"
                                    checked={allSelected}
                                    indeterminate={selectedRows.length > 0 && !allSelected}
                                    onCheckedChange={(checked) => setSelected(checked ? rows.map((row) => row.id) : [])}
                                />
                            </TableHead>
                            {columns.map(({ label, icon: Icon }) => (
                                <TableHead key={label}>
                                    <span className="flex items-center gap-1">
                                        <Icon className="size-4" /> {label}
                                    </span>
                                </TableHead>
                            ))}
                        </TableRow>
                    </TableHeader>
                    <TableBody>
                        {rows.map((subdomain) => {
                            const status = statuses[subdomain.status];
                            const environment = environments[subdomain.environment];
                            const isOpen = panel?.type === 'subdomain' && panel.subdomain.id === subdomain.id;
                            const isSelected = selected.includes(subdomain.id);

                            return (
                                <TableRow
                                    key={subdomain.id}
                                    data-state={isOpen || isSelected ? 'selected' : undefined}
                                    className="cursor-pointer hover:bg-background-secondary data-[state=selected]:bg-primary-subtle"
                                    onClick={() => setPanel({ type: 'subdomain', subdomain })}
                                >
                                    <TableCell className="border-r-0" onClick={(event) => event.stopPropagation()}>
                                        <Checkbox
                                            aria-label={`Pilih ${subdomain.name}`}
                                            checked={isSelected}
                                            onCheckedChange={(checked) =>
                                                setSelected((current) =>
                                                    checked
                                                        ? [...current, subdomain.id]
                                                        : current.filter((id) => id !== subdomain.id),
                                                )
                                            }
                                        />
                                    </TableCell>
                                    <TableCell>
                                        <Badge
                                            variant="secondary"
                                            render={<button type="button" aria-expanded={isOpen} />}
                                        >
                                            <IconWorld /> {subdomain.name}
                                        </Badge>
                                    </TableCell>
                                    <TableCell>
                                        <Badge variant="outline">{hopName(subdomain, 'dns')}</Badge>
                                    </TableCell>
                                    <TableCell>{hopName(subdomain, 'workload')}</TableCell>
                                    <TableCell>{hopName(subdomain, 'data')}</TableCell>
                                    <TableCell>
                                        <Badge variant={status.color}>{status.label}</Badge>
                                    </TableCell>
                                    <TableCell>
                                        <Badge variant={environment.color}>{environment.label}</Badge>
                                    </TableCell>
                                    <TableCell>{subdomain.owner}</TableCell>
                                    <TableCell>{subdomain.hops.length}</TableCell>
                                </TableRow>
                            );
                        })}
                    </TableBody>
                </Table>
                {rows.length === 0 && (
                    <p className="py-6 text-center text-muted-foreground">Tidak ada subdomain yang cocok.</p>
                )}
            </div>
        </AppLayout>
    );
}
