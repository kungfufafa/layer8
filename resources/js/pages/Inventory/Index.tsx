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
import type { PaginationState, RowSelectionState, SortingState } from '@tanstack/react-table';
import { useEffect, useMemo, useRef, useState } from 'react';

import { AssignProject } from '@/components/inventory/assign-project';
import { columnsOf } from '@/components/inventory/attributes';
import { DeleteItems } from '@/components/inventory/delete-items';
import { DiscardChanges } from '@/components/inventory/discard-changes';
import { EntityIcon } from '@/components/inventory/entity-icon';
import { ItemForm } from '@/components/inventory/item-form';
import { ItemPanel } from '@/components/inventory/item-panel';
import { LifecycleStatus } from '@/components/inventory/lifecycle-status';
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
import { useDnsHost } from '@/hooks/use-dns-host';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { useUnsavedChanges } from '@/hooks/use-unsaved-changes';
import { entities } from '@/lib/entities';
import { keyOf, lifecycleKeys, lifecycles, splitTags } from '@/lib/inventory';
import { connectLinks, queryOf } from '@/lib/navigation';
import type { EntityKey, EntityType, Item, Kind, Picked, Problem, Severity } from '@/types/inventory';

interface Props {
    type: EntityType;
    /** The page of the items that the table lists by what the address says. */
    items: { data: Item[]; current_page: number; per_page: number; total: number };
    /** The item that is open, also when it is on another page or filtered out. */
    open_item: Item | null;
    open_item_listed?: boolean;
    /** The client or project whose items alone are listed. */
    scope: EntityKey | null;
    problems: Problem[];
    /** How many of the listed items the person may select. */
    selectable: number;
    newest: number | null;
    /** Every listed item that may be selected, once someone selects them all. */
    selection?: Picked[];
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

const sorts = { name: 'Nama', newest: 'Terbaru', lifecycle: 'Status', expiry: 'Tanggal habis' };

/** What the address says about the table. The server lists the items by it, and opening an item keeps it. */
const tableParams = ['q', 'status', 'problems', 'sort', 'column', 'desc', 'page', 'per_page'];
const listParams = ['q', 'status', 'problems'];

function worst(problems: Problem[]): Severity {
    return problems.some(({ severity }) => severity === 'error')
        ? 'error'
        : problems.some(({ severity }) => severity === 'warning')
          ? 'warning'
          : 'info';
}

function keptOnList(
    picked: Picked[],
    onPage: Map<number, Item>,
    openItem: Item | null,
    isSinglePage: boolean,
    droppedIds: Set<number>,
    asPicked: (item: Item) => Picked,
): Picked[] {
    return picked.flatMap((one) => {
        const item = onPage.get(one.id);
        if (item) {
            return item.changeable ? [asPicked(item)] : [];
        }
        if (isSinglePage || droppedIds.has(one.id)) {
            return [];
        }
        if (openItem?.id === one.id) {
            return openItem.changeable ? [asPicked(openItem)] : [];
        }

        return [one];
    });
}

export default function Index(props: Props) {
    return <Inventory key={props.type} {...props} />;
}

function Inventory({
    type,
    items,
    open_item,
    open_item_listed,
    scope: listedScope,
    problems,
    selectable,
    newest,
}: Props) {
    const { icon: Icon, label, path, description, links } = entities[type];
    const { url } = usePage();
    const { find } = useDirectory();
    const { scope } = useScope();
    const findDnsHost = useDnsHost();
    const { guard, setHasChanges, isAsking, discard, keepEditing } = useUnsavedChanges();
    const { canEdit, isAdmin, canOpen } = useRole();
    const [deleting, setDeleting] = useState<Picked[]>([]);
    const [isConnecting, setIsConnecting] = useState(false);

    const query = queryOf(url);
    const paramsOf = (names: string[]) => new URLSearchParams([...query].filter(([name]) => names.includes(name)));
    const table = paramsOf(tableParams);
    const scopeKey = scope ? keyOf(scope) : null;
    const listedScopeKey = listedScope ? keyOf(listedScope) : null;
    const listed = `${paramsOf(listParams)} ${listedScopeKey}`;
    const q = query.get('q') ?? '';
    const [text, setText] = useState(q);
    const typing = useRef<ReturnType<typeof setTimeout>>(undefined);
    const queryRef = useRef(query);
    const textRef = useRef(text);
    const requestedQ = useRef<string | null>(null);
    queryRef.current = query;
    textRef.current = text;
    const visible: string[] = query.has('status')
        ? (query.get('status') ?? '').split(',').filter((key) => key in lifecycles)
        : lifecycleKeys;
    const onlyProblems = query.get('problems') === '1';
    const sort = (query.get('sort') ?? 'name') as keyof typeof sorts;
    const column = query.get('column');
    const sorting: SortingState = column ? [{ id: column, desc: query.get('desc') === '1' }] : [];
    const pagination: PaginationState = { pageIndex: items.current_page - 1, pageSize: items.per_page };

    const itemId = Number(query.get('item'));
    const openItem = items.data.find(({ id }) => id === itemId) ?? (open_item?.id === itemId ? open_item : undefined);
    const openItemId = openItem?.id;
    const isAdding = query.has('add');
    const isEditing = canEdit && (isAdding || (openItem !== undefined && query.has('edit')));

    const [selection, setSelection] = useState<{ of: string; picked: Picked[] }>({ of: listed, picked: [] });
    const prev = useRef<{ total: number; selectable: number; editingId: number | null }>({
        total: items.total,
        selectable,
        editingId: isEditing && openItem ? openItem.id : null,
    });
    const pickedOf = (item: Item): Picked => ({
        id: item.id,
        label: item.label,
        confirmed: Boolean(item.confirmed),
        dns_host: findDnsHost(item.values.subdomain_id, item.values.record_type) ?? null,
    });
    const onPage = new Map(items.data.map((item) => [item.id, item]));
    const isSinglePage = items.current_page === 1 && items.data.length === items.total;
    const droppedIds = new Set<number>();
    if (open_item && (!open_item.changeable || open_item_listed === false)) {
        droppedIds.add(open_item.id);
    }
    if (
        open_item_listed !== true &&
        prev.current.editingId !== null &&
        (items.total < prev.current.total || selectable < prev.current.selectable) &&
        !onPage.has(prev.current.editingId)
    ) {
        droppedIds.add(prev.current.editingId);
    }
    const picked =
        selection.of === listed
            ? keptOnList(selection.picked, onPage, open_item, isSinglePage, droppedIds, pickedOf)
            : [];
    const setPicked = (next: Picked[]) => setSelection({ of: listed, picked: next });

    const back = useBackLink();
    const [firstItem] = useState(() => query.get('item'));
    /** Where the item came from that is open now. Any other item was opened here. */
    const backOf = Number(firstItem) === (openItemId ?? 0) ? back : undefined;
    const source = filledFrom[type];

    const hasExpiry = type === 'domain' || type === 'subscription';
    const canHaveProject = links.some(({ rel }) => rel === 'belongs_to_project');
    const problemsByItem = useMemo(() => {
        const map = new Map<number, Problem[]>();

        for (const item of [...items.data, ...(open_item ? [open_item] : [])]) {
            map.set(item.id, [
                ...problems.filter(({ entity }) => entity.id === item.id),
                ...(item.facts?.trace?.findings.filter(({ entity }) => entity.entity_type !== type) ?? []),
            ]);
        }

        return map;
    }, [items, open_item, problems, type]);

    const rowSelection = useMemo<RowSelectionState>(
        () => Object.fromEntries(picked.map(({ id }) => [String(id), true])),
        [picked],
    );
    const selectableOnPage = items.data.filter((item) => item.changeable);
    const isPageSelected = selectableOnPage.length > 0 && selectableOnPage.every((item) => rowSelection[item.id]);
    const pickedItems = picked.map(({ id }) => ({ entity_type: type, id }));

    /** Lists the items again with these changes to the table, from its first page unless the page changes. */
    const list = (changes: Record<string, string | null>) => {
        clearTimeout(typing.current);
        const current = queryRef.current;
        const next = new URLSearchParams(current);
        next.delete('page');
        const pending = textRef.current.trim();
        const withSearch =
            'q' in changes || pending === (current.get('q') ?? '') ? changes : { ...changes, q: pending || null };

        for (const [name, value] of Object.entries(withSearch)) {
            if (value === null) {
                next.delete(name);
            } else {
                next.set(name, value);
            }
        }

        const requested = next.get('q') ?? '';
        if (requested !== (current.get('q') ?? '')) {
            requestedQ.current = requested;
        }

        const search = next.toString();
        router.get(
            search ? `${path}?${search}` : path,
            {},
            { preserveState: true, preserveScroll: true, replace: true },
        );
    };

    useEffect(() => {
        if (listedScopeKey !== scopeKey) {
            list({});
        }
    }, [scopeKey]);

    useEffect(() => {
        if (requestedQ.current === q) {
            requestedQ.current = null;
            return;
        }
        requestedQ.current = null;
        clearTimeout(typing.current);
        setText(q);
        textRef.current = q;
    }, [q]);

    useEffect(() => () => clearTimeout(typing.current), []);

    useEffect(() => {
        prev.current = {
            total: items.total,
            selectable,
            editingId: isEditing && openItem ? openItem.id : null,
        };
        if (selection.of !== listed) {
            if (selection.picked.length > 0) {
                setSelection({ of: listed, picked: [] });
            }
        } else if (
            picked.length !== selection.picked.length ||
            picked.some((one, index) => one.id !== selection.picked[index]?.id)
        ) {
            setSelection({ of: listed, picked });
        }
    }, [listed, items.total, selectable, isEditing, openItem, picked, selection]);

    const filter = (words: string) => {
        setText(words);
        textRef.current = words;
        clearTimeout(typing.current);
        typing.current = setTimeout(() => list({ q: words.trim() || null }), 300);
    };

    const selectAll = () =>
        router.reload({
            only: ['selection'],
            onSuccess: ({ props }) => setPicked((props.selection as Picked[] | undefined) ?? []),
        });

    const columns = useMemo<DataTableColumnDef<Item>[]>(() => {
        const findLabel = (key: { entity_type: EntityType; id: number }) => find(key)?.label;
        const dynamic = columnsOf(type);

        return [
            ...(canEdit
                ? [
                      createSelectColumn<Item>({
                          getLabel: (item) => item.label,
                          onToggleAll: (checked, table) => {
                              if (!checked || !table.getRowModel().rows.some((row) => row.getCanSelect())) {
                                  setSelection((current) => ({ ...current, picked: [] }));
                                  return;
                              }

                              table.toggleAllRowsSelected(true);
                          },
                      }),
                  ]
                : []),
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
                                <EntityIcon type={type} label={item.label} />{' '}
                                <span className="truncate">{item.label}</span>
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
                cell: ({ row }) => <LifecycleStatus lifecycle={row.original.values.lifecycle} />,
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

    /** Opens an item or a form, or closes them, and keeps the table as it is. */
    const show = (search: string) => {
        const next = new URLSearchParams(table);
        new URLSearchParams(search).forEach((value, name) => next.set(name, value));
        const id = Number(next.get('item'));
        const href = next.toString() ? `${path}?${next}` : path;

        if (!id || items.data.some((item) => item.id === id) || open_item?.id === id) {
            router.push({ url: href, preserveState: true, preserveScroll: true });
        } else {
            router.get(href, {}, { preserveState: true, preserveScroll: true });
        }
    };
    const leave = (search: string) => (backOf ? router.visit(backOf.href) : show(search));
    const close = () => guard(() => leave(''));

    const showSaved = (newestNow: number) => {
        setHasChanges(false);
        leave(`?item=${openItem?.id ?? newestNow}`);
    };

    const handleSortMenu = (value: keyof typeof sorts) =>
        list({
            sort: value === 'name' ? null : value,
            column: value === 'name' || value === 'lifecycle' ? value : null,
            desc: null,
        });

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
                        key={paramsOf([...query.keys()].filter((name) => !tableParams.includes(name))).toString()}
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
                            onDelete={() => setDeleting([pickedOf(openItem)])}
                            onClose={close}
                        />
                    )
                )
            }
        >
            <DataTable
                columns={columns}
                data={items.data}
                getRowId={(item) => String(item.id)}
                sorting={sorting}
                onSortingChange={(updater) => {
                    const [next] = typeof updater === 'function' ? updater(sorting) : updater;

                    list({ column: next?.id ?? null, desc: next?.desc ? '1' : null });
                }}
                server={{
                    pagination,
                    rowCount: items.total,
                    onPaginationChange: (updater) => {
                        const next = typeof updater === 'function' ? updater(pagination) : updater;

                        list({
                            page: String(next.pageIndex + 1),
                            per_page: next.pageSize === 50 ? null : String(next.pageSize),
                        });
                    },
                }}
                rowSelection={rowSelection}
                onRowSelectionChange={(updater) => {
                    const next = typeof updater === 'function' ? updater(rowSelection) : updater;
                    const known = new Map([
                        ...picked.map((one) => [one.id, one] as const),
                        ...items.data.map((item) => [item.id, pickedOf(item)] as const),
                    ]);

                    setPicked(
                        Object.keys(next)
                            .filter((id) => next[id])
                            .flatMap((id) => known.get(Number(id)) ?? [])
                            .filter((one) => onPage.get(one.id)?.changeable ?? true),
                    );
                }}
                canSelect={(item) => item.changeable}
                isRowActive={(item) => openItemId === item.id}
                onRowClick={(item) => guard(() => show(`?item=${item.id}`))}
                toolbar={(table) => (
                    <Toolbar label={scope ? scope.label : 'Semua'} count={items.total}>
                        {canEdit && picked.length > 0 && (
                            <span className="ml-2 flex flex-wrap items-center gap-2 text-xs font-normal text-primary">
                                {picked.length === selectable
                                    ? `Semua ${picked.length} dipilih`
                                    : `${picked.length} dipilih`}
                                {isPageSelected && picked.length < selectable && (
                                    <Button variant="link" size="sm" className="h-auto p-0 text-xs" onClick={selectAll}>
                                        Pilih semua {selectable}
                                    </Button>
                                )}
                                {canHaveProject && (
                                    <AssignProject items={pickedItems} onAssigned={() => setPicked([])} />
                                )}
                                <MarkChecked items={pickedItems} onChecked={() => setPicked([])} />
                                <Button
                                    variant="outline"
                                    size="sm"
                                    className="text-destructive"
                                    onClick={() => guard(() => setDeleting(picked))}
                                >
                                    <IconTrash /> Hapus
                                </Button>
                            </span>
                        )}
                        <div className="ml-auto flex items-center gap-1">
                            <DataTableFilter value={text} onChange={filter} />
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
                                            onCheckedChange={(checked) => {
                                                const next = lifecycleKeys.filter((other) =>
                                                    other === key ? checked : visible.includes(other),
                                                );

                                                list({
                                                    status:
                                                        next.length === lifecycleKeys.length
                                                            ? null
                                                            : next.join(',') || 'none',
                                                });
                                            }}
                                        >
                                            <LifecycleStatus lifecycle={key} />
                                        </DropdownMenuCheckboxItem>
                                    ))}
                                    <DropdownMenuSeparator />
                                    <DropdownMenuCheckboxItem
                                        checked={onlyProblems}
                                        onCheckedChange={(checked) => list({ problems: checked ? '1' : null })}
                                    >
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
                                            .map(([key, sortLabel]) => (
                                                <DropdownMenuRadioItem key={key} value={key}>
                                                    {sortLabel}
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
                        {newest === null ? (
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
                        setPicked(picked.filter(({ id }) => !deletedIds.includes(id)));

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
