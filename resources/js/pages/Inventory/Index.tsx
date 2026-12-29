import { Link, router, usePage } from '@inertiajs/react';
import {
    IconCircleDot,
    IconDownload,
    IconFileImport,
    IconFiles,
    IconPlugConnected,
    IconPlus,
    IconRoute,
    IconTag,
    IconTrash,
} from '@tabler/icons-react';
import type { RowSelectionState, SortingState } from '@tanstack/react-table';
import { useMemo, useState } from 'react';

import { AssignProject } from '@/components/inventory/assign-project';
import { columnsOf } from '@/components/inventory/attributes';
import { DeleteItems } from '@/components/inventory/delete-items';
import { DiscardChanges } from '@/components/inventory/discard-changes';
import { ItemForm } from '@/components/inventory/item-form';
import { ItemPanel } from '@/components/inventory/item-panel';
import { MarkChecked } from '@/components/inventory/mark-checked';
import { SeverityIcon } from '@/components/inventory/problem-list';
import { ServerConnectionForm } from '@/components/inventory/server-connection-form';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
    createSelectColumn,
    DataTable,
    type DataTableColumnDef,
    DataTableFilter,
    DataTableViewOptions,
} from '@/components/ui/data-table';
import {
    DropdownMenu,
    DropdownMenuCheckboxItem,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuRadioGroup,
    DropdownMenuRadioItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useBackLink } from '@/hooks/use-back-link';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { useUnsavedChanges } from '@/hooks/use-unsaved-changes';
import { entities } from '@/lib/entities';
import { lifecycleKeys, lifecycles, splitTags } from '@/lib/inventory';
import { connectLinks, queryOf } from '@/lib/navigation';
import type { EntityType, Item, Kind, Problem, Severity } from '@/types/inventory';

interface Props {
    type: EntityType;
    items: Item[];
    problems: Problem[];
    kinds: Kind[];
}

/** What fills in by itself, and what has to be connected for that. */
const filledFrom: Partial<Record<EntityType, 'account' | 'server'>> = {
    domain: 'account',
    subdomain: 'account',
    dns_record: 'account',
    subscription: 'account',
    compute_node: 'account',
    hop: 'server',
    hop_listener: 'server',
    hop_rule: 'server',
    app: 'server',
    deployment: 'server',
    workload: 'server',
    data_store: 'server',
    data_resource: 'server',
};

const expiryOf = ({ values, facts }: Item) =>
    facts?.care?.expires_on ?? (values.expires_on as string | null | undefined) ?? '9999';

const sorts = {
    name: { label: 'Nama', compare: (a: Item, b: Item) => a.label.localeCompare(b.label, 'id', { numeric: true }) },
    newest: { label: 'Terbaru', compare: (a: Item, b: Item) => b.id - a.id },
    lifecycle: {
        label: 'Status',
        compare: (a: Item, b: Item) =>
            lifecycleKeys.indexOf(a.values.lifecycle) - lifecycleKeys.indexOf(b.values.lifecycle),
    },
    expiry: { label: 'Tanggal habis', compare: (a: Item, b: Item) => expiryOf(a).localeCompare(expiryOf(b)) },
};

function worst(problems: Problem[]): Severity {
    return problems.some(({ severity }) => severity === 'error')
        ? 'error'
        : problems.some(({ severity }) => severity === 'warning')
          ? 'warning'
          : 'info';
}

function matchesText({ label, values }: Item, text: string) {
    return [label, values.tags, values.notes].some((value) => value.toLowerCase().includes(text.trim().toLowerCase()));
}

export default function Index(props: Props) {
    return <Inventory key={props.type} {...props} />;
}

function Inventory({ type, items, problems }: Props) {
    const { icon: Icon, label, path, description, links } = entities[type];
    const { url } = usePage();
    const { find } = useDirectory();
    const { scope, includes } = useScope();
    const { guard, setHasChanges, isAsking, discard, keepEditing } = useUnsavedChanges();
    const { canEdit, isAdmin, canOpen } = useRole();
    const [text, setText] = useState('');
    const [visible, setVisible] = useState(lifecycleKeys);
    const [onlyProblems, setOnlyProblems] = useState(false);
    const [sort, setSort] = useState<keyof typeof sorts>('name');
    const [sorting, setSorting] = useState<SortingState>([]);
    const [selected, setSelected] = useState<number[]>([]);
    const [deleting, setDeleting] = useState<Item[]>([]);
    const [isConnecting, setIsConnecting] = useState(false);

    const query = queryOf(url);
    const openItem = items.find(({ id }) => id === Number(query.get('item')));
    const openItemId = openItem?.id;
    const isAdding = query.has('add');
    const isEditing = canEdit && (isAdding || (openItem !== undefined && query.has('edit')));
    const back = useBackLink();
    const [firstItem] = useState(() => query.get('item'));
    /** Where the item came from that is open now. Any other item was opened here. */
    const backOf = Number(firstItem) === (openItemId ?? 0) ? back : undefined;
    const source = filledFrom[type];

    const hasExpiry = type === 'domain' || type === 'subscription';
    const canHaveProject = links.some(({ rel }) => rel === 'belongs_to_project');
    const problemsByItem = useMemo(() => {
        const map = new Map<number, Problem[]>();

        for (const item of items) {
            map.set(item.id, [
                ...problems.filter(({ entity }) => entity.id === item.id),
                ...(item.facts?.trace?.findings.filter(({ entity }) => entity.entity_type !== type) ?? []),
            ]);
        }

        return map;
    }, [items, problems, type]);

    const rows = useMemo(
        () =>
            items
                .filter(
                    (item) =>
                        visible.includes(item.values.lifecycle) &&
                        (!onlyProblems || (problemsByItem.get(item.id)?.length ?? 0) > 0) &&
                        matchesText(item, text) &&
                        includes({ entity_type: type, id: item.id }),
                )
                .sort(sorts[sort].compare),
        [items, visible, onlyProblems, problemsByItem, text, includes, type, sort],
    );

    const selectedRows = rows.filter(({ id }) => selected.includes(id));
    const rowSelection = useMemo<RowSelectionState>(
        () => Object.fromEntries(selected.map((id) => [String(id), true])),
        [selected],
    );

    const columns = useMemo<DataTableColumnDef<Item>[]>(() => {
        const findLabel = (key: { entity_type: EntityType; id: number }) => find(key)?.label;
        const dynamic = columnsOf(type);

        return [
            ...(canEdit ? [createSelectColumn<Item>({ getLabel: (item) => item.label })] : []),
            {
                id: 'name',
                accessorFn: (item) => item.label,
                enableHiding: false,
                meta: { label, icon: Icon, cellClassName: 'max-w-72' },
                cell: ({ row }) => {
                    const item = row.original;
                    const found = problemsByItem.get(item.id) ?? [];

                    return (
                        <span className="flex items-center gap-1.5">
                            <Badge
                                variant="secondary"
                                className="shrink"
                                title={item.label}
                                render={<button type="button" aria-expanded={openItemId === item.id} />}
                            >
                                <Icon /> <span className="truncate">{item.label}</span>
                            </Badge>
                            {found.length > 0 && (
                                <span title={`${found.length} masalah`}>
                                    <SeverityIcon severity={worst(found)} />
                                </span>
                            )}
                        </span>
                    );
                },
            },
            ...dynamic.map<DataTableColumnDef<Item>>((columnDef) => ({
                id: columnDef.id,
                accessorFn: (item) => columnDef.sortValue(item, findLabel),
                meta: {
                    label: columnDef.label,
                    icon: columnDef.icon,
                    cellClassName: 'max-w-64 truncate',
                },
                cell: ({ row }) => columnDef.render(row.original),
            })),
            {
                id: 'lifecycle',
                accessorFn: (item) => lifecycleKeys.indexOf(item.values.lifecycle),
                meta: { label: 'Status', icon: IconCircleDot },
                cell: ({ row }) => {
                    const lifecycle = lifecycles[row.original.values.lifecycle];

                    return <Badge variant={lifecycle.color}>{lifecycle.label}</Badge>;
                },
            },
            {
                id: 'tags',
                accessorFn: (item) => item.values.tags,
                meta: { label: 'Tag', icon: IconTag },
                cell: ({ row }) => (
                    <span className="flex gap-1">
                        {splitTags(row.original.values.tags).map((tag) => (
                            <Badge key={tag}>{tag}</Badge>
                        ))}
                    </span>
                ),
            },
        ];
    }, [type, label, Icon, find, problemsByItem, openItemId, canEdit]);

    const show = (search: string) =>
        router.push({ url: `${path}${search}`, preserveState: true, preserveScroll: true });
    const leave = (search: string) => (backOf ? router.visit(backOf.href) : show(search));
    const close = () => guard(() => leave(''));

    const showSaved = (saved: Item[]) => {
        const id = openItem?.id ?? Math.max(...saved.map((item) => item.id));

        setHasChanges(false);
        leave(`?item=${id}`);
    };

    const handleSortMenu = (value: keyof typeof sorts) => {
        setSort(value);

        if (value === 'name') {
            setSorting([{ id: 'name', desc: false }]);
        } else if (value === 'lifecycle') {
            setSorting([{ id: 'lifecycle', desc: false }]);
        } else {
            setSorting([]);
        }
    };

    /** The narrow header has no room for the whole label. */
    const addButtons = (labelClass?: string) => (
        <span className="flex justify-center gap-2">
            <DropdownMenu>
                <DropdownMenuTrigger render={<Button variant="outline" size="sm" />}>
                    <IconFiles /> File
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-64">
                    <DropdownMenuItem render={<a href={`/exports/${type}`} download />}>
                        <IconDownload /> Unduh {label} (CSV)
                    </DropdownMenuItem>
                    <DropdownMenuItem render={<a href="/exports/all" download />}>
                        <IconDownload /> Unduh semua inventaris (JSON)
                    </DropdownMenuItem>
                    {canEdit && (
                        <DropdownMenuItem render={<Link href={`/imports/create?kind=${type}`} />}>
                            <IconFileImport /> Impor dari file
                        </DropdownMenuItem>
                    )}
                </DropdownMenuContent>
            </DropdownMenu>
            {type === 'compute_node' && isAdmin && (
                <Button variant="outline" size="sm" onClick={() => setIsConnecting(true)}>
                    <IconPlugConnected />
                    <span className={labelClass}>Hubungkan lewat SSH</span>
                </Button>
            )}
            {type === 'subdomain' && canEdit && (
                <Button variant="outline" size="sm" nativeButton={false} render={<Link href="/paths/create" />}>
                    <IconRoute />
                    <span className={labelClass}>Tambah jalur</span>
                </Button>
            )}
            {canEdit && (
                <Button size="sm" onClick={() => guard(() => show('?add'))}>
                    <IconPlus /> Tambah
                </Button>
            )}
        </span>
    );

    return (
        <Page
            icon={Icon}
            title={label}
            actions={addButtons('max-md:sr-only')}
            onClosePanel={openItem || isAdding ? close : undefined}
            panel={
                isEditing ? (
                    <ItemForm
                        key={url}
                        type={type}
                        item={openItem}
                        query={query}
                        onCancel={() => guard(() => leave(openItem ? `?item=${openItem.id}` : ''))}
                        onSaved={showSaved}
                        onHasChanges={setHasChanges}
                    />
                ) : (
                    openItem && (
                        <ItemPanel
                            key={openItem.id}
                            type={type}
                            item={openItem}
                            problems={problemsByItem.get(openItem.id) ?? []}
                            onEdit={() => show(`?item=${openItem.id}&edit`)}
                            onDelete={() => setDeleting([openItem])}
                            onClose={close}
                        />
                    )
                )
            }
        >
            <DataTable
                columns={columns}
                data={rows}
                getRowId={(item) => String(item.id)}
                sorting={sorting}
                onSortingChange={setSorting}
                rowSelection={rowSelection}
                onRowSelectionChange={(updater) => {
                    const next = typeof updater === 'function' ? updater(rowSelection) : updater;
                    setSelected(
                        Object.keys(next)
                            .filter((id) => next[id])
                            .map(Number),
                    );
                }}
                canSelect={(item) => item.changeable}
                isRowActive={(item) => openItemId === item.id}
                onRowClick={(item) => guard(() => show(`?item=${item.id}`))}
                toolbar={(table) => (
                    <Toolbar label={scope ? scope.label : 'Semua'} count={rows.length}>
                        {canEdit && selectedRows.length > 0 && (
                            <span className="ml-2 flex items-center gap-2 text-xs font-normal text-primary">
                                {selectedRows.length} dipilih
                                {canHaveProject && (
                                    <AssignProject
                                        items={selectedRows.map(({ id }) => ({ entity_type: type, id }))}
                                        onAssigned={() => setSelected([])}
                                    />
                                )}
                                <MarkChecked
                                    items={selectedRows.map(({ id }) => ({ entity_type: type, id }))}
                                    onChecked={() => setSelected([])}
                                />
                                <Button
                                    variant="outline"
                                    size="sm"
                                    className="text-destructive"
                                    onClick={() => guard(() => setDeleting(selectedRows))}
                                >
                                    <IconTrash /> Hapus
                                </Button>
                            </span>
                        )}
                        <div className="ml-auto flex items-center gap-1">
                            <DataTableFilter value={text} onChange={setText} />
                            <DataTableViewOptions table={table} />
                            <DropdownMenu>
                                <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>
                                    Filter
                                </DropdownMenuTrigger>
                                <DropdownMenuContent align="end" className="w-48">
                                    {lifecycleKeys.map((key) => (
                                        <DropdownMenuCheckboxItem
                                            key={key}
                                            checked={visible.includes(key)}
                                            onCheckedChange={(checked) =>
                                                setVisible((current) =>
                                                    checked
                                                        ? [...current, key]
                                                        : current.filter((other) => other !== key),
                                                )
                                            }
                                        >
                                            <Badge variant={lifecycles[key].color}>{lifecycles[key].label}</Badge>
                                        </DropdownMenuCheckboxItem>
                                    ))}
                                    <DropdownMenuSeparator />
                                    <DropdownMenuCheckboxItem checked={onlyProblems} onCheckedChange={setOnlyProblems}>
                                        Hanya yang bermasalah
                                    </DropdownMenuCheckboxItem>
                                </DropdownMenuContent>
                            </DropdownMenu>
                            <DropdownMenu>
                                <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>
                                    Urutkan
                                </DropdownMenuTrigger>
                                <DropdownMenuContent align="end" className="w-40">
                                    <DropdownMenuRadioGroup
                                        value={sort}
                                        onValueChange={(value) => handleSortMenu(value as keyof typeof sorts)}
                                    >
                                        {Object.entries(sorts)
                                            .filter(([key]) => key !== 'expiry' || hasExpiry)
                                            .map(([key, option]) => (
                                                <DropdownMenuRadioItem key={key} value={key}>
                                                    {option.label}
                                                </DropdownMenuRadioItem>
                                            ))}
                                    </DropdownMenuRadioGroup>
                                </DropdownMenuContent>
                            </DropdownMenu>
                        </div>
                    </Toolbar>
                )}
                empty={
                    <Empty>
                        {items.length === 0 ? (
                            <>
                                <p className="max-w-sm">{description}</p>
                                {addButtons()}
                                {source && canOpen(connectLinks[source].href) && (
                                    <p>
                                        Atau{' '}
                                        <Link href={connectLinks[source].href} className="text-primary hover:underline">
                                            {source === 'account'
                                                ? 'hubungkan akun penyedianya'
                                                : 'hubungkan servernya'}
                                        </Link>{' '}
                                        supaya terisi sendiri.
                                    </p>
                                )}
                            </>
                        ) : (
                            <p>Tidak ada yang cocok dengan filter ini.</p>
                        )}
                    </Empty>
                }
            />

            {deleting.length > 0 && (
                <DeleteItems
                    type={type}
                    items={deleting}
                    onClose={() => setDeleting([])}
                    onDeleted={() => {
                        const deletedIds = deleting.map(({ id }) => id);

                        setDeleting([]);
                        setSelected((current) => current.filter((id) => !deletedIds.includes(id)));

                        if (openItemId && deletedIds.includes(openItemId)) {
                            show('');
                        }
                    }}
                />
            )}
            {isConnecting && <ServerConnectionForm onClose={() => setIsConnecting(false)} />}
            <DiscardChanges isOpen={isAsking} onDiscard={discard} onKeep={keepEditing} />
        </Page>
    );
}
