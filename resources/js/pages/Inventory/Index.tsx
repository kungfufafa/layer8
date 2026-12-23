import { router, usePage } from '@inertiajs/react';
import { IconPlugConnected, IconPlus } from '@tabler/icons-react';
import { useState } from 'react';

import { AssignProject } from '@/components/inventory/assign-project';
import { columnsOf } from '@/components/inventory/attributes';
import { DeleteItem } from '@/components/inventory/delete-item';
import { DiscardChanges } from '@/components/inventory/discard-changes';
import { ItemForm } from '@/components/inventory/item-form';
import { ItemPanel } from '@/components/inventory/item-panel';
import { SeverityIcon } from '@/components/inventory/problem-list';
import { ServerConnectionForm } from '@/components/inventory/server-connection-form';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    DropdownMenu,
    DropdownMenuCheckboxItem,
    DropdownMenuContent,
    DropdownMenuRadioGroup,
    DropdownMenuRadioItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { useScope } from '@/hooks/use-scope';
import { useUnsavedChanges } from '@/hooks/use-unsaved-changes';
import { entities } from '@/lib/entities';
import { lifecycleKeys, lifecycles, splitTags } from '@/lib/inventory';
import type { EntityType, Item, Kind, Problem, Severity } from '@/types/inventory';

interface Props {
    type: EntityType;
    items: Item[];
    problems: Problem[];
    kinds: Kind[];
}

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
    const { scope, includes } = useScope();
    const { guard, setHasChanges, isAsking, discard, keepEditing } = useUnsavedChanges();
    const [text, setText] = useState('');
    const [visible, setVisible] = useState(lifecycleKeys);
    const [onlyProblems, setOnlyProblems] = useState(false);
    const [sort, setSort] = useState<keyof typeof sorts>('name');
    const [selected, setSelected] = useState<number[]>([]);
    const [deleting, setDeleting] = useState<Item | null>(null);
    const [isConnecting, setIsConnecting] = useState(false);

    const query = new URLSearchParams(url.split('?')[1]);
    const openItem = items.find(({ id }) => id === Number(query.get('item')));
    const isAdding = query.has('add');
    const isEditing = isAdding || (openItem !== undefined && query.has('edit'));

    const columns = columnsOf(type);
    const hasExpiry = type === 'domain' || type === 'subscription';
    const canHaveProject = links.some(({ rel }) => rel === 'belongs_to_project');
    const problemsOf = (item: Item) => [
        ...problems.filter(({ entity }) => entity.id === item.id),
        ...(item.facts?.trace?.findings.filter(({ entity }) => entity.entity_type !== type) ?? []),
    ];

    const rows = items
        .filter(
            (item) =>
                visible.includes(item.values.lifecycle) &&
                (!onlyProblems || problemsOf(item).length > 0) &&
                matchesText(item, text) &&
                includes({ entity_type: type, id: item.id }),
        )
        .sort(sorts[sort].compare);
    const selectedRows = rows.filter(({ id }) => selected.includes(id));
    const allSelected = rows.length > 0 && selectedRows.length === rows.length;

    const show = (search: string) =>
        router.push({ url: `${path}${search}`, preserveState: true, preserveScroll: true });
    const close = () => guard(() => show(''));

    const showSaved = (saved: Item[]) => {
        const id = openItem?.id ?? Math.max(...saved.map((item) => item.id));

        setHasChanges(false);
        show(`?item=${id}`);
    };

    /** The narrow header has no room for the whole label. */
    const addButtons = (labelClass?: string) => (
        <span className="flex justify-center gap-2">
            {type === 'compute_node' && (
                <Button variant="outline" size="sm" onClick={() => setIsConnecting(true)}>
                    <IconPlugConnected />
                    <span className={labelClass}>Hubungkan lewat SSH</span>
                </Button>
            )}
            <Button size="sm" onClick={() => guard(() => show('?add'))}>
                <IconPlus /> Tambah
            </Button>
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
                        onCancel={() => guard(() => show(openItem ? `?item=${openItem.id}` : ''))}
                        onSaved={showSaved}
                        onHasChanges={setHasChanges}
                    />
                ) : (
                    openItem && (
                        <ItemPanel
                            key={openItem.id}
                            type={type}
                            item={openItem}
                            problems={problemsOf(openItem)}
                            onEdit={() => show(`?item=${openItem.id}&edit`)}
                            onDelete={() => setDeleting(openItem)}
                            onClose={close}
                        />
                    )
                )
            }
        >
            <Toolbar label={scope ? scope.label : 'Semua'} count={rows.length}>
                {selectedRows.length > 0 && (
                    <span className="ml-2 flex items-center gap-2 text-xs font-normal text-primary">
                        {selectedRows.length} dipilih
                        {canHaveProject && (
                            <AssignProject
                                items={selectedRows.map(({ id }) => ({ entity_type: type, id }))}
                                onAssigned={() => setSelected([])}
                            />
                        )}
                    </span>
                )}
                <div className="ml-auto flex items-center gap-1">
                    <Input
                        aria-label="Saring"
                        placeholder="Saring..."
                        className="h-6 w-36 max-md:w-24"
                        value={text}
                        onChange={(event) => setText(event.target.value)}
                    />
                    <DropdownMenu>
                        <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>Filter</DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-48">
                            {lifecycleKeys.map((key) => (
                                <DropdownMenuCheckboxItem
                                    key={key}
                                    checked={visible.includes(key)}
                                    onCheckedChange={(checked) =>
                                        setVisible((current) =>
                                            checked ? [...current, key] : current.filter((other) => other !== key),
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
                        <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>Urutkan</DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-40">
                            <DropdownMenuRadioGroup
                                value={sort}
                                onValueChange={(value) => setSort(value as keyof typeof sorts)}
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

            <div className="min-h-0 flex-1 overflow-y-auto pl-3">
                {rows.length > 0 ? (
                    <Table className="border-t border-border-light">
                        <TableHeader>
                            <TableRow>
                                <TableHead className="w-8 border-r-0">
                                    <Checkbox
                                        aria-label="Pilih semua"
                                        checked={allSelected}
                                        indeterminate={selectedRows.length > 0 && !allSelected}
                                        onCheckedChange={(checked) =>
                                            setSelected(checked ? rows.map(({ id }) => id) : [])
                                        }
                                    />
                                </TableHead>
                                <TableHead>
                                    <span className="flex items-center gap-1">
                                        <Icon className="size-4" /> {label}
                                    </span>
                                </TableHead>
                                {columns.map(({ label: column, icon: ColumnIcon }) => (
                                    <TableHead key={column}>
                                        <span className="flex items-center gap-1">
                                            <ColumnIcon className="size-4" /> {column}
                                        </span>
                                    </TableHead>
                                ))}
                                <TableHead>Status</TableHead>
                                <TableHead>Tag</TableHead>
                            </TableRow>
                        </TableHeader>
                        <TableBody>
                            {rows.map((item) => {
                                const isOpen = openItem?.id === item.id;
                                const isSelected = selected.includes(item.id);
                                const found = problemsOf(item);
                                const lifecycle = lifecycles[item.values.lifecycle];

                                return (
                                    <TableRow
                                        key={item.id}
                                        data-state={isOpen || isSelected ? 'selected' : undefined}
                                        className="cursor-pointer hover:bg-background-secondary data-[state=selected]:bg-primary-subtle"
                                        onClick={() => guard(() => show(`?item=${item.id}`))}
                                    >
                                        <TableCell className="border-r-0" onClick={(event) => event.stopPropagation()}>
                                            <Checkbox
                                                aria-label={`Pilih ${item.label}`}
                                                checked={isSelected}
                                                onCheckedChange={(checked) =>
                                                    setSelected((current) =>
                                                        checked
                                                            ? [...current, item.id]
                                                            : current.filter((id) => id !== item.id),
                                                    )
                                                }
                                            />
                                        </TableCell>
                                        <TableCell className="max-w-72">
                                            <span className="flex items-center gap-1.5">
                                                <Badge
                                                    variant="secondary"
                                                    className="shrink"
                                                    title={item.label}
                                                    render={<button type="button" aria-expanded={isOpen} />}
                                                >
                                                    <Icon /> <span className="truncate">{item.label}</span>
                                                </Badge>
                                                {found.length > 0 && (
                                                    <span title={`${found.length} masalah`}>
                                                        <SeverityIcon severity={worst(found)} />
                                                    </span>
                                                )}
                                            </span>
                                        </TableCell>
                                        {columns.map((column) => (
                                            <TableCell key={column.label} className="max-w-64 truncate">
                                                {column.render(item)}
                                            </TableCell>
                                        ))}
                                        <TableCell>
                                            <Badge variant={lifecycle.color}>{lifecycle.label}</Badge>
                                        </TableCell>
                                        <TableCell>
                                            <span className="flex gap-1">
                                                {splitTags(item.values.tags).map((tag) => (
                                                    <Badge key={tag}>{tag}</Badge>
                                                ))}
                                            </span>
                                        </TableCell>
                                    </TableRow>
                                );
                            })}
                        </TableBody>
                    </Table>
                ) : (
                    <Empty>
                        {items.length === 0 ? (
                            <>
                                <p className="max-w-sm">{description}</p>
                                {addButtons()}
                            </>
                        ) : (
                            <p>Tidak ada yang cocok dengan filter ini.</p>
                        )}
                    </Empty>
                )}
            </div>

            {deleting && (
                <DeleteItem
                    type={type}
                    item={deleting}
                    onClose={() => setDeleting(null)}
                    onDeleted={() => {
                        setDeleting(null);
                        show('');
                    }}
                />
            )}
            {isConnecting && <ServerConnectionForm onClose={() => setIsConnecting(false)} />}
            <DiscardChanges isOpen={isAsking} onDiscard={discard} onKeep={keepEditing} />
        </Page>
    );
}
