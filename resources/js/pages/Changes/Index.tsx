import { router } from '@inertiajs/react';
import {
    IconActivity,
    IconArrowBackUp,
    IconBox,
    IconChevronLeft,
    IconChevronRight,
    IconClock,
    IconEyeOff,
    IconFileText,
    IconHistory,
    IconUser,
    IconX,
} from '@tabler/icons-react';
import { useMemo, useState } from 'react';
import { toast } from 'sonner';

import { Choice } from '@/components/form-field';
import { EntityChip } from '@/components/inventory/entity-chip';
import { Row } from '@/components/inventory/facts';
import { Empty, Page, Toolbar } from '@/components/page';
import { SidePanel } from '@/components/side-panel';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
    createActionsColumn,
    DataTable,
    type DataTableColumnDef,
    DataTableViewOptions,
} from '@/components/ui/data-table';
import { Input } from '@/components/ui/input';
import { useDirectory } from '@/hooks/use-directory';
import { useIsMobile } from '@/hooks/use-mobile';
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import { changeActions, formatDate, formatDateTime, lifecycles } from '@/lib/inventory';
import type { Change, ChangeAction, EntityKey, EntityType, FieldChange, Kind, SubjectType } from '@/types/inventory';

interface Filters {
    kind: string | null;
    item: string | null;
    action: ChangeAction | null;
    by: string | null;
    imported_from: string | null;
    system: boolean;
    from: string | null;
    to: string | null;
}

interface Props {
    changes: { data: Change[]; current_page: number; last_page: number; total: number; from: number; to: number };
    restorable: number[];
    filters: Filters;
    people: string[];
    kinds: Kind[];
}

type Find = ReturnType<typeof useDirectory>['find'];

const outside: Record<SubjectType, string> = {
    storage: 'Penyimpanan',
    user: 'Orang',
    relation: 'Hubungan',
    channel: 'Saluran',
};

const kindChoices: Record<string, string> = {
    ...Object.fromEntries(Object.entries(entities).map(([type, { label }]) => [type, label])),
    storage: outside.storage,
    user: outside.user,
    relation: outside.relation,
    channel: outside.channel,
};

const actions = Object.fromEntries(Object.entries(changeActions).map(([action, { label }]) => [action, label]));

const system = ':system';

const empty = 'Kosong';

/** The edits whose fields are worth a sentence when none of them can be shown. */
const edits: ChangeAction[] = ['update', 'assign_project', 'apply_template', 'revert'];

/** What every kind of item has besides the fields of its form. */
const details: Record<string, string> = {
    lifecycle: 'Siklus hidup',
    tags: 'Tag',
    notes: 'Catatan',
    reason: 'Alasan',
    not_applicable: 'Tidak berlaku',
    'links.belongs_to_project': 'Project',
};

const noFilters: Filters = {
    kind: null,
    item: null,
    action: null,
    by: null,
    imported_from: null,
    system: false,
    from: null,
    to: null,
};

function show(filters: Filters, page?: number) {
    const tz = filters.from || filters.to ? Intl.DateTimeFormat().resolvedOptions().timeZone : null;
    const query = Object.fromEntries(
        Object.entries({ ...filters, tz, page }).filter(
            ([, value]) => value !== null && value !== undefined && value !== false && value !== '',
        ),
    );

    router.get('/changes', query, { preserveState: true, preserveScroll: true, replace: true });
}

function entityOf(change: Change): EntityKey | null {
    return change.entity_type && change.entity_id ? { entity_type: change.entity_type, id: change.entity_id } : null;
}

function fieldOf(type: EntityType | null, name: string) {
    return type ? entities[type].fields.find((field) => field.name === name || field.from === name) : undefined;
}

/** What the form calls a field, or nothing for one that no form shows. */
function labelOf(type: EntityType | null, name: string): string | undefined {
    if (!type) {
        return details[name];
    }

    const field =
        name === 'protects' ? entities[type].fields.find((one) => one.type === 'targets') : fieldOf(type, name);
    const link = entities[type].links.find(({ rel }) => `links.${rel}` === name);

    return field?.label ?? link?.label ?? details[name];
}

interface Reference extends EntityKey {
    label?: string;
    dns_url?: string;
    share_pct?: string;
    strength?: string;
}

function isReference(value: unknown): value is Reference {
    return typeof value === 'object' && value !== null && 'entity_type' in value && 'id' in value;
}

function textOf(type: EntityType | null, name: string, value: unknown, kinds: Kind[], find: Find): string {
    if (isReference(value)) {
        const extra = value.dns_url ?? (value.share_pct && `${value.share_pct}%`) ?? value.strength;
        const label = value.label ?? find(value)?.label ?? `#${value.id}`;

        return [label, extra && `(${extra})`].filter(Boolean).join(' ');
    }

    const field = fieldOf(type, name);

    if (typeof value === 'boolean') {
        return value ? 'Ya' : 'Tidak';
    } else if (name === 'lifecycle') {
        return lifecycles[value as keyof typeof lifecycles]?.label ?? String(value);
    } else if (name === 'not_applicable') {
        return labelOf(type, String(value)) ?? String(value);
    } else if (field?.type === 'choice') {
        return field.choices[String(value)] ?? String(value);
    } else if (field?.type === 'kind' || field?.type === 'kinds') {
        const category = field.category;

        return kinds.find((kind) => kind.category === category && kind.kind === value)?.label ?? String(value);
    } else if (field?.type === 'date' && typeof value === 'string') {
        return formatDate(value);
    }

    return typeof value === 'string' || typeof value === 'number' ? String(value) : JSON.stringify(value);
}

/** How a side of a change reads, the same way for both sides, so that equal ones can be left out. */
function describe(type: EntityType | null, name: string, value: unknown, kinds: Kind[], find: Find): string {
    const isList = fieldOf(type, name)?.type === 'kinds' && typeof value === 'string';
    const values = Array.isArray(value) ? value : isList ? value.split(',') : [value];
    const shown = values.filter((one) => one !== null && one !== '');

    return shown.length === 0 ? empty : shown.map((one) => textOf(type, name, one, kinds, find)).join(', ');
}

function Value({ text }: { text: string }) {
    return text === empty ? (
        <span className="text-foreground-light">{empty}</span>
    ) : (
        <span className="wrap-anywhere">{text}</span>
    );
}

interface Line {
    field: FieldChange;
    label: string;
    before: string;
    after: string;
}

/** The fields of a change that a form shows, and whose two sides read differently. */
function linesOf(change: Change, kinds: Kind[], find: Find): Line[] {
    return (change.diff ?? []).flatMap((field) => {
        const label = labelOf(change.entity_type, field.field);
        const before = describe(change.entity_type, field.field, field.before, kinds, find);
        const after = describe(change.entity_type, field.field, field.after, kinds, find);

        return label && (field.hidden || before !== after) ? [{ field, label, before, after }] : [];
    });
}

function Item({ change }: { change: Change }) {
    const { find } = useDirectory();
    const entity = entityOf(change);

    if (entity && find(entity)) {
        return <EntityChip entity={entity} />;
    }

    if (change.subject_type && !change.entity_type) {
        return (
            <span className="truncate" title={change.subject_name}>
                <span className="text-muted-foreground">{outside[change.subject_type]} · </span>
                {change.subject_name}
            </span>
        );
    }

    return <span className="text-muted-foreground">{change.entity_type && entities[change.entity_type].label}</span>;
}

function nameOf(item: string, changes: Change[], find: Find) {
    const [type, id] = item.split(':');

    if (type in entities) {
        return find({ entity_type: type as EntityType, id: Number(id) })?.label ?? item;
    }

    return (
        changes.find((change) => change.subject_type === type && String(change.subject_id) === id)?.subject_name ?? item
    );
}

function undo(change: Change) {
    router.post(
        `/changes/${change.id}/restoration`,
        {},
        {
            preserveScroll: true,
            onError: (errors) =>
                toast.error(
                    Object.entries(errors)
                        .map(([field, message]) => {
                            const label = field === 'restoration' ? undefined : labelOf(change.entity_type, field);

                            return label ? `${label}: ${message}` : message;
                        })
                        .join(' '),
                ),
        },
    );
}

function UndoButton({ change }: { change: Change }) {
    return (
        <Button variant="outline" size="sm" onClick={() => undo(change)}>
            <IconArrowBackUp /> {change.action === 'delete' ? 'Pulihkan' : 'Kembalikan'}
        </Button>
    );
}

function Undone({ change }: { change: Change }) {
    return (
        <span className="text-muted-foreground">
            {change.action === 'delete' ? 'Sudah dipulihkan' : 'Sudah dikembalikan'}
        </span>
    );
}

function ChangePanel({
    change,
    canUndo,
    kinds,
    onItem,
    onImport,
    onClose,
}: {
    change: Change;
    canUndo: boolean;
    kinds: Kind[];
    onItem: (item: string) => void;
    onImport: (importedFrom: string) => void;
    onClose: () => void;
}) {
    const { find } = useDirectory();
    const { canEdit } = useRole();
    const action = changeActions[change.action];
    const entity = entityOf(change);
    const lines = linesOf(change, kinds, find);
    const isHiding = lines.some(({ field }) => field.hidden);
    const isQuiet = lines.length === 0 && change.diff !== null && edits.includes(change.action);

    return (
        <SidePanel
            label={`Rincian ${change.summary}`}
            onClose={onClose}
            header={
                <>
                    <Badge variant={action.color}>{action.label}</Badge>
                    <h2 className="truncate text-sm font-medium" title={change.summary}>
                        {change.summary}
                    </h2>
                </>
            }
        >
            <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-3">
                <dl className="flex flex-col gap-1">
                    <Row label="Waktu">{formatDateTime(change.changed_at)}</Row>
                    <Row label="Oleh">{change.changed_by || 'Sistem'}</Row>
                    {change.imported_from && (
                        <Row label="Dari impor">
                            <button
                                type="button"
                                className="text-left underline-offset-2 hover:underline"
                                title="Tampilkan semua yang disimpan impor ini"
                                onClick={() => onImport(change.imported_from ?? '')}
                            >
                                {change.imported_from}
                            </button>
                        </Row>
                    )}
                    <Row label="Item">
                        <Item change={change} />
                    </Row>
                </dl>
                {isQuiet && <p className="text-muted-foreground">Isian yang terlihat di form tidak berubah.</p>}
                {lines.length > 0 && (
                    <section className="flex flex-col gap-1.5">
                        <h3 className="font-medium">Yang berubah</h3>
                        <table className="w-full table-fixed text-left">
                            <thead className="text-xs text-muted-foreground">
                                <tr>
                                    <th className="w-1/4 py-1 font-normal">Kolom</th>
                                    <th className="py-1 font-normal">Sebelum</th>
                                    <th className="py-1 font-normal">Sesudah</th>
                                </tr>
                            </thead>
                            <tbody className="divide-y divide-border-light">
                                {lines.map(({ field, label, before, after }) => (
                                    <tr key={field.field} className="align-top">
                                        <td className="py-1.5 pr-2 text-muted-foreground">{label}</td>
                                        {field.hidden ? (
                                            <td colSpan={2} className="py-1.5 text-muted-foreground">
                                                <span className="flex items-center gap-1">
                                                    <IconEyeOff className="size-4 shrink-0" /> Isinya tidak ditampilkan
                                                </span>
                                            </td>
                                        ) : (
                                            <>
                                                <td className="py-1.5 pr-2">
                                                    <Value text={before} />
                                                </td>
                                                <td className="py-1.5">
                                                    <Value text={after} />
                                                </td>
                                            </>
                                        )}
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                        {isHiding && (
                            <p className="text-xs text-muted-foreground">
                                {canEdit
                                    ? 'Isi yang mirip password atau kunci tidak ditampilkan. Isinya disimpan terkunci dan tetap bisa dikembalikan.'
                                    : 'Isi catatan dan yang mirip password hanya terlihat oleh yang boleh mengubah data.'}
                            </p>
                        )}
                    </section>
                )}
            </div>
            <div className="flex shrink-0 flex-wrap gap-2 border-t border-border-light bg-background-secondary p-2">
                {entity && (
                    <Button
                        variant="outline"
                        size="sm"
                        className="mr-auto"
                        onClick={() => onItem(`${entity.entity_type}:${entity.id}`)}
                    >
                        <IconHistory /> Riwayat item ini
                    </Button>
                )}
                {canUndo ? <UndoButton change={change} /> : change.restored_at && <Undone change={change} />}
            </div>
        </SidePanel>
    );
}

function Pager({ changes, onPage }: { changes: Props['changes']; onPage: (page: number) => void }) {
    if (changes.last_page <= 1) {
        return null;
    }

    return (
        <div className="flex h-9 shrink-0 items-center justify-between gap-2 border-t border-border-light bg-background px-3 text-xs text-muted-foreground">
            <span className="truncate">
                {changes.from}–{changes.to} dari {changes.total}
            </span>
            <div className="flex shrink-0 items-center gap-2">
                <span className="whitespace-nowrap">
                    Hal. {changes.current_page} / {changes.last_page}
                </span>
                <div className="flex items-center gap-0.5">
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Halaman sebelumnya"
                        disabled={changes.current_page <= 1}
                        onClick={() => onPage(changes.current_page - 1)}
                    >
                        <IconChevronLeft />
                    </Button>
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Halaman berikutnya"
                        disabled={changes.current_page >= changes.last_page}
                        onClick={() => onPage(changes.current_page + 1)}
                    >
                        <IconChevronRight />
                    </Button>
                </div>
            </div>
        </div>
    );
}

function DateFilter({
    label,
    value,
    onChange,
}: {
    label: string;
    value: string | null;
    onChange: (value: string | null) => void;
}) {
    return (
        <label className="flex items-center gap-1 text-xs text-muted-foreground">
            {label}
            <Input
                type="date"
                className="h-7 w-36 text-xs text-foreground"
                value={value ?? ''}
                onChange={(event) => onChange(event.target.value || null)}
            />
        </label>
    );
}

export default function Index({ changes, restorable, filters, people, kinds }: Props) {
    const { find } = useDirectory();
    const { canEdit } = useRole();
    const isMobile = useIsMobile();
    const [openId, setOpenId] = useState<number | null>(null);
    const open = changes.data.find((change) => change.id === openId);
    const isFiltered = Object.values(filters).some(Boolean);
    const filter = (changed: Partial<Filters>) => show({ ...filters, ...changed });

    const columns = useMemo<DataTableColumnDef<Change>[]>(() => {
        const summary: DataTableColumnDef<Change> = {
            id: 'summary',
            accessorFn: (change) => change.summary,
            meta: { label: 'Ringkasan', icon: IconFileText, cellClassName: 'max-w-md truncate' },
            cell: ({ row }) => <span title={row.original.summary}>{row.original.summary}</span>,
        };
        const rest: DataTableColumnDef<Change>[] = [
            {
                id: 'changed_at',
                enableHiding: false,
                accessorFn: (change) => change.changed_at,
                meta: { label: 'Waktu', icon: IconClock, cellClassName: 'text-muted-foreground' },
                cell: ({ row }) => formatDateTime(row.original.changed_at),
            },
            {
                id: 'action',
                accessorFn: (change) => changeActions[change.action].label,
                meta: { label: 'Aksi', icon: IconActivity },
                cell: ({ row }) => {
                    const action = changeActions[row.original.action];

                    return <Badge variant={action.color}>{action.label}</Badge>;
                },
            },
            {
                id: 'item',
                accessorFn: (change) => change.subject_name || change.entity_type,
                meta: { label: 'Item', icon: IconBox, cellClassName: 'max-w-64' },
                cell: ({ row }) => <Item change={row.original} />,
            },
            {
                id: 'changed_by',
                accessorFn: (change) => change.changed_by || 'Sistem',
                meta: { label: 'Oleh', icon: IconUser },
                cell: ({ row }) => row.original.changed_by || 'Sistem',
            },
        ];

        if (isMobile) {
            return [summary, ...rest];
        }

        const [changedAt, action, ...others] = rest;

        return [
            changedAt,
            action,
            summary,
            ...others,
            createActionsColumn((change) => {
                if (canEdit && restorable.includes(change.id)) {
                    return <UndoButton change={change} />;
                }

                return change.restored_at && <Undone change={change} />;
            }),
        ];
    }, [restorable, canEdit, isMobile]);
    const isPastLastPage = changes.data.length === 0 && changes.current_page > Math.max(changes.last_page, 1);

    return (
        <Page
            icon={IconHistory}
            title="Riwayat"
            panel={
                open && (
                    <ChangePanel
                        change={open}
                        canUndo={canEdit && restorable.includes(open.id)}
                        kinds={kinds}
                        onItem={(item) => filter({ item })}
                        onImport={(importedFrom) => filter({ imported_from: importedFrom })}
                        onClose={() => setOpenId(null)}
                    />
                )
            }
            onClosePanel={() => setOpenId(null)}
        >
            <DataTable
                columns={columns}
                data={changes.data}
                getRowId={(change) => String(change.id)}
                isRowActive={(change) => change.id === openId}
                onRowClick={(change) => setOpenId(change.id)}
                pager={<Pager changes={changes} onPage={(page) => show(filters, page)} />}
                toolbar={(table) => (
                    <Toolbar label="Perubahan" count={changes.total}>
                        {filters.item && (
                            <Badge variant="secondary" className="ml-1">
                                {nameOf(filters.item, changes.data, find)}
                                <button
                                    type="button"
                                    aria-label="Hapus filter item"
                                    onClick={() => filter({ item: null })}
                                >
                                    <IconX className="size-3" />
                                </button>
                            </Badge>
                        )}
                        {filters.imported_from && (
                            <Badge variant="secondary" className="ml-1">
                                {filters.imported_from}
                                <button
                                    type="button"
                                    aria-label="Hapus filter impor"
                                    onClick={() => filter({ imported_from: null })}
                                >
                                    <IconX className="size-3" />
                                </button>
                            </Badge>
                        )}
                        <div className="ml-auto flex flex-wrap items-center gap-1">
                            <Choice
                                size="sm"
                                aria-label="Jenis"
                                className="w-36 text-xs"
                                value={filters.kind ?? ''}
                                choices={kindChoices}
                                blank="Semua jenis"
                                onChange={(kind) => filter({ kind: kind || null, item: null })}
                            />
                            <Choice
                                size="sm"
                                aria-label="Aksi"
                                className="w-36 text-xs"
                                value={filters.action ?? ''}
                                choices={actions}
                                blank="Semua aksi"
                                onChange={(action) => filter({ action: (action || null) as ChangeAction | null })}
                            />
                            <Choice
                                size="sm"
                                aria-label="Oleh"
                                className="w-36 text-xs"
                                value={filters.system ? system : (filters.by ?? '')}
                                choices={{
                                    [system]: 'Sistem',
                                    ...Object.fromEntries(people.map((name) => [name, name])),
                                }}
                                blank="Semua orang"
                                onChange={(by) =>
                                    filter({ by: by && by !== system ? by : null, system: by === system })
                                }
                            />
                            <DateFilter
                                label="Dari tanggal"
                                value={filters.from}
                                onChange={(from) => filter({ from })}
                            />
                            <DateFilter label="Sampai tanggal" value={filters.to} onChange={(to) => filter({ to })} />
                            {isFiltered && (
                                <Button variant="ghost" size="sm" onClick={() => show(noFilters)}>
                                    Hapus filter
                                </Button>
                            )}
                            <DataTableViewOptions table={table} />
                        </div>
                    </Toolbar>
                )}
                empty={
                    isPastLastPage ? (
                        <Empty>
                            <p>Halaman ini sudah lewat dari halaman terakhir.</p>
                            <Button variant="outline" size="sm" onClick={() => show(filters, changes.last_page)}>
                                Ke halaman terakhir
                            </Button>
                        </Empty>
                    ) : (
                        <Empty>
                            <p>{isFiltered ? 'Tidak ada yang cocok.' : 'Belum ada perubahan yang tercatat.'}</p>
                        </Empty>
                    )
                }
            />
        </Page>
    );
}
