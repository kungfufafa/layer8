'use client';

import {
    IconArrowDown,
    IconArrowsSort,
    IconArrowUp,
    IconChevronDown,
    IconChevronLeft,
    IconChevronRight,
    IconChevronsLeft,
    IconChevronsRight,
    IconColumns3,
    IconEyeOff,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import {
    type Column,
    type ColumnDef,
    columnResizingFeature,
    columnSizingFeature,
    columnVisibilityFeature,
    createPaginatedRowModel,
    createSortedRowModel,
    type Header,
    type OnChangeFn,
    type PaginationState,
    type ReactTable,
    type RowData,
    type RowSelectionState,
    rowPaginationFeature,
    rowSelectionFeature,
    rowSortingFeature,
    sortFn_alphanumeric,
    sortFn_basic,
    sortFn_datetime,
    sortFn_text,
    type SortingState,
    type Table as CoreTable,
    tableFeatures,
    useTable,
} from '@tanstack/react-table';
import { cn } from 'cn';
import { Fragment, type MouseEvent, type ReactNode, type TouchEvent, useEffect, useRef, useState } from 'react';

import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    DropdownMenu,
    DropdownMenuCheckboxItem,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Table, TableBody, TableCell, TableFooter, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { isFilterShortcut } from '@/lib/shortcuts';

export interface DataTableMeta {
    label?: string;
    icon?: TablerIcon;
    headerClassName?: string;
    cellClassName?: string;
    fixedWidth?: boolean;
    stopRowClick?: boolean;
}

export const dataTableFeatures = tableFeatures({
    columnVisibilityFeature,
    columnSizingFeature,
    columnResizingFeature,
    rowSortingFeature,
    rowSelectionFeature,
    rowPaginationFeature,
    sortedRowModel: createSortedRowModel(),
    paginatedRowModel: createPaginatedRowModel(),
    sortFns: {
        alphanumeric: sortFn_alphanumeric,
        basic: sortFn_basic,
        text: sortFn_text,
        datetime: sortFn_datetime,
    },
    columnMeta: {} as DataTableMeta,
});

export type DataTableFeatures = typeof dataTableFeatures;
export type DataTableColumnDef<TData extends RowData> = ColumnDef<DataTableFeatures, TData, unknown>;
export type DataTableInstance<TData extends RowData> = ReactTable<DataTableFeatures, TData>;

export interface DataTableGroup<TData> {
    key: string;
    label: string;
    icon?: ReactNode;
    /** Until the reader opens it. */
    startsClosed?: boolean;
    match: (row: TData) => boolean;
}

interface DataTableColumnHeaderProps<TData extends RowData, TValue> {
    column: Column<DataTableFeatures, TData, TValue>;
    title: string;
    icon?: TablerIcon;
}

export function DataTableColumnHeader<TData extends RowData, TValue>({
    column,
    title,
    icon,
}: DataTableColumnHeaderProps<TData, TValue>) {
    'use no memo';

    const meta = column.columnDef.meta;
    const Icon = icon ?? meta?.icon;
    const canSort = column.getCanSort();
    const canHide = column.getCanHide();
    const sorted = column.getIsSorted();

    if (!canSort && !canHide) {
        return (
            <span className="flex items-center gap-1.5">
                {Icon && <Icon className="size-3.5 shrink-0 text-muted-foreground" />}
                <span className="truncate">{title}</span>
            </span>
        );
    }

    return (
        <DropdownMenu>
            <DropdownMenuTrigger
                render={
                    <button
                        type="button"
                        className="-mx-1 flex h-6 w-[calc(100%+0.5rem)] cursor-pointer items-center gap-1.5 rounded-md px-1 text-left font-medium text-muted-foreground transition-colors outline-none hover:bg-accent hover:text-foreground focus-visible:bg-accent data-popup-open:bg-accent data-popup-open:text-foreground"
                    />
                }
            >
                {Icon && <Icon className="size-3.5 shrink-0" />}
                <span className="truncate">{title}</span>
                {sorted === 'asc' && <IconArrowUp className="ml-auto size-3.5 shrink-0 text-primary" />}
                {sorted === 'desc' && <IconArrowDown className="ml-auto size-3.5 shrink-0 text-primary" />}
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" className="w-44">
                {canSort && (
                    <>
                        <DropdownMenuItem onClick={() => column.toggleSorting(false)}>
                            <IconArrowUp /> Urutkan naik
                        </DropdownMenuItem>
                        <DropdownMenuItem onClick={() => column.toggleSorting(true)}>
                            <IconArrowDown /> Urutkan turun
                        </DropdownMenuItem>
                        {sorted && (
                            <DropdownMenuItem onClick={() => column.clearSorting()}>
                                <IconArrowsSort /> Hapus urutan
                            </DropdownMenuItem>
                        )}
                    </>
                )}
                {canSort && canHide && <DropdownMenuSeparator />}
                {canHide && (
                    <DropdownMenuItem onClick={() => column.toggleVisibility(false)}>
                        <IconEyeOff /> Sembunyikan kolom
                    </DropdownMenuItem>
                )}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

/** Narrows a table down while typing. */
export function DataTableFilter({ value, onChange }: { value: string; onChange: (value: string) => void }) {
    const input = useRef<HTMLInputElement>(null);

    useEffect(() => {
        const onKeyDown = (event: KeyboardEvent) => {
            if (isFilterShortcut(event)) {
                event.preventDefault();
                input.current?.focus();
            }
        };

        document.addEventListener('keydown', onKeyDown);

        return () => document.removeEventListener('keydown', onKeyDown);
    }, []);

    return (
        <Input
            ref={input}
            aria-label="Saring"
            aria-keyshortcuts="/"
            title="Tekan / untuk menyaring"
            placeholder="Saring..."
            className="h-6 w-36 max-md:w-24"
            value={value}
            onChange={(event) => onChange(event.target.value)}
            onKeyDown={(event) => {
                // Handled here, so that the same key doesn't close the panel next to the table too.
                if (event.key === 'Escape' && !event.nativeEvent.isComposing) {
                    event.preventDefault();
                    event.currentTarget.blur();
                }
            }}
        />
    );
}

export function DataTableViewOptions<TData extends RowData>({ table }: { table: DataTableInstance<TData> }) {
    'use no memo';

    const hideable = table.getAllColumns().filter((column) => column.getCanHide());

    if (hideable.length === 0) {
        return null;
    }

    const hiddenCount = hideable.filter((column) => !column.getIsVisible()).length;

    return (
        <DropdownMenu>
            <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>
                <IconColumns3 />
                <span className="max-md:sr-only">Kolom</span>
                {hiddenCount > 0 && (
                    <span className="text-xs text-primary">
                        {hideable.length - hiddenCount}/{hideable.length}
                    </span>
                )}
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-48">
                {hideable.map((column) => {
                    const meta = column.columnDef.meta;
                    const Icon = meta?.icon;

                    return (
                        <DropdownMenuCheckboxItem
                            key={column.id}
                            checked={column.getIsVisible()}
                            onCheckedChange={(checked) => column.toggleVisibility(Boolean(checked))}
                        >
                            {Icon && <Icon className="size-3.5 text-muted-foreground" />}
                            <span className="truncate">{meta?.label ?? column.id}</span>
                        </DropdownMenuCheckboxItem>
                    );
                })}
                {hiddenCount > 0 && (
                    <>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem onClick={() => table.resetColumnVisibility()}>
                            Tampilkan semua
                        </DropdownMenuItem>
                    </>
                )}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

interface DataTablePaginationProps<TData extends RowData> {
    table: DataTableInstance<TData>;
    pagination: PaginationState;
    totalRows: number;
    selectedCount: number;
}

const pageSizes = [25, 50, 100];

export function DataTablePagination<TData extends RowData>({
    table,
    pagination,
    totalRows,
    selectedCount,
}: DataTablePaginationProps<TData>) {
    'use no memo';

    const pageCount = table.getPageCount();

    if (totalRows <= pageSizes[0] && pageCount <= 1) {
        return null;
    }

    const { pageIndex, pageSize } = pagination;
    const start = totalRows === 0 ? 0 : pageIndex * pageSize + 1;
    const end = Math.min(totalRows, (pageIndex + 1) * pageSize);

    return (
        <div className="flex h-9 shrink-0 items-center justify-between gap-2 border-t border-border-light bg-background px-3 text-xs text-muted-foreground">
            <span className="truncate">
                {start}–{end} dari {totalRows}
                {selectedCount > 0 && <span className="text-primary"> · {selectedCount} dipilih</span>}
            </span>
            <div className="flex shrink-0 items-center gap-2">
                <div className="flex items-center gap-1.5 max-sm:hidden">
                    <Select
                        value={String(pageSize)}
                        onValueChange={(value) => {
                            if (value) {
                                table.setPageSize(Number(value));
                            }
                        }}
                    >
                        <SelectTrigger size="sm" className="w-24 text-xs" aria-label="Baris per halaman">
                            <SelectValue>{pageSize} baris</SelectValue>
                        </SelectTrigger>
                        <SelectContent align="end">
                            {pageSizes.map((size) => (
                                <SelectItem key={size} value={String(size)}>
                                    {size} baris
                                </SelectItem>
                            ))}
                        </SelectContent>
                    </Select>
                </div>
                <span className="whitespace-nowrap">
                    Hal. {pageIndex + 1} / {Math.max(pageCount, 1)}
                </span>
                <div className="flex items-center gap-0.5">
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Halaman pertama"
                        disabled={!table.getCanPreviousPage()}
                        onClick={() => table.firstPage()}
                    >
                        <IconChevronsLeft />
                    </Button>
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Halaman sebelumnya"
                        disabled={!table.getCanPreviousPage()}
                        onClick={() => table.previousPage()}
                    >
                        <IconChevronLeft />
                    </Button>
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Halaman berikutnya"
                        disabled={!table.getCanNextPage()}
                        onClick={() => table.nextPage()}
                    >
                        <IconChevronRight />
                    </Button>
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Halaman terakhir"
                        disabled={!table.getCanNextPage()}
                        onClick={() => table.lastPage()}
                    >
                        <IconChevronsRight />
                    </Button>
                </div>
            </div>
        </div>
    );
}

export function createSelectColumn<TData extends RowData>({
    getLabel,
    onToggleAll,
}: {
    getLabel: (row: TData) => string;
    onToggleAll?: (checked: boolean, table: CoreTable<DataTableFeatures, TData>) => void;
}): DataTableColumnDef<TData> {
    return {
        id: 'select',
        size: 36,
        minSize: 0,
        enableSorting: false,
        enableHiding: false,
        enableResizing: false,
        meta: {
            fixedWidth: true,
            stopRowClick: true,
            headerClassName: 'w-9 border-r-0 pr-1',
            cellClassName: 'w-9 border-r-0 pr-1',
        },
        header: ({ table }) => {
            const allSelected = table.getIsAllRowsSelected();
            const someSelected = table.getIsSomeRowsSelected();

            return (
                <Checkbox
                    aria-label="Pilih semua"
                    checked={allSelected}
                    indeterminate={someSelected && !allSelected}
                    onCheckedChange={(checked) =>
                        onToggleAll
                            ? onToggleAll(Boolean(checked), table)
                            : table.toggleAllRowsSelected(Boolean(checked))
                    }
                />
            );
        },
        cell: ({ row }) => (
            <Checkbox
                aria-label={`Pilih ${getLabel(row.original)}`}
                checked={row.getIsSelected()}
                disabled={!row.getCanSelect()}
                onCheckedChange={(checked) => row.toggleSelected(Boolean(checked))}
            />
        ),
    };
}

const actionsDivider = 'before:absolute before:inset-y-0 before:-left-px before:w-px before:bg-border-light';

/** The last column, which stays in view while the rest scrolls sideways. */
export function createActionsColumn<TData extends RowData>(
    render: (row: TData) => ReactNode,
): DataTableColumnDef<TData> {
    return {
        id: 'actions',
        minSize: 0,
        enableSorting: false,
        enableHiding: false,
        enableResizing: false,
        meta: {
            stopRowClick: true,
            headerClassName: cn('right-0 z-20 w-px', actionsDivider),
            cellClassName: cn('sticky right-0 w-px bg-inherit', actionsDivider),
        },
        header: () => <span className="sr-only">Aksi</span>,
        cell: ({ row }) => <div className="flex items-center justify-end gap-1">{render(row.original)}</div>,
    };
}

/** Calls a column's template instead of mounting it, so that new columns don't close what is open in a cell. */
function render<TContext extends object>(
    template: string | ((context: TContext) => ReactNode) | undefined,
    context: TContext,
) {
    return typeof template === 'function' ? template(context) : template;
}

interface DataTableProps<TData extends RowData> {
    columns: DataTableColumnDef<TData>[];
    data: TData[];
    getRowId?: (originalRow: TData, index: number) => string;
    sorting?: SortingState;
    onSortingChange?: OnChangeFn<SortingState>;
    rowSelection?: RowSelectionState;
    onRowSelectionChange?: OnChangeFn<RowSelectionState>;
    /** Which rows may be picked, when not every one may. */
    canSelect?: (row: TData) => boolean;
    initialPageSize?: number;
    /** Takes the height of its rows, for a table in a card instead of one that fills the page. */
    isEmbedded?: boolean;
    isRowActive?: (row: TData) => boolean;
    onRowClick?: (row: TData) => void;
    groups?: DataTableGroup<TData>[];
    toolbar?: (table: DataTableInstance<TData>) => ReactNode;
    footer?: (table: DataTableInstance<TData>) => ReactNode;
    /** Page controls for rows that the server pages, shown instead of paging them here. */
    pager?: ReactNode;
    /** Rows that the server sorts and pages, of which `data` is the page that is shown. */
    server?: { pagination: PaginationState; rowCount: number; onPaginationChange: OnChangeFn<PaginationState> };
    empty?: ReactNode;
}

export function DataTable<TData extends RowData>({
    columns,
    data,
    getRowId,
    sorting,
    onSortingChange,
    rowSelection,
    onRowSelectionChange,
    canSelect,
    isEmbedded = false,
    initialPageSize = isEmbedded ? 25 : 50,
    isRowActive,
    onRowClick,
    groups,
    toolbar,
    footer,
    pager,
    server,
    empty,
}: DataTableProps<TData>) {
    'use no memo';

    const [internalSorting, setInternalSorting] = useState<SortingState>([]);
    const [pagination, setPagination] = useState<PaginationState>({ pageIndex: 0, pageSize: initialPageSize });
    const [pagedCount, setPagedCount] = useState(data.length);
    const [closedByReader, setClosedByReader] = useState<Record<string, boolean>>({});

    const activeSorting = sorting ?? internalSorting;
    const showFirstPage = () => setPagination((current) => ({ ...current, pageIndex: 0 }));
    const handleSortingChange: OnChangeFn<SortingState> = (updater) => {
        showFirstPage();
        (onSortingChange ?? setInternalSorting)(updater);
    };

    if (pagedCount !== data.length) {
        setPagedCount(data.length);
        showFirstPage();
    }

    const table = useTable({
        features: dataTableFeatures,
        columns,
        defaultColumn: {
            minSize: 64,
            header: ({ column }) => (
                <DataTableColumnHeader column={column} title={column.columnDef.meta?.label ?? ''} />
            ),
        },
        data,
        getRowId,
        // Pages that refresh by themselves would jump back to the first rows every time.
        autoResetPageIndex: false,
        enableRowSelection: onRowSelectionChange ? (row) => canSelect?.(row.original) ?? true : false,
        columnResizeMode: 'onChange',
        manualSorting: Boolean(server),
        manualPagination: Boolean(server),
        rowCount: server?.rowCount,
        state: {
            sorting: activeSorting,
            pagination: server?.pagination ?? pagination,
            ...(rowSelection !== undefined && { rowSelection }),
        },
        onSortingChange: handleSortingChange,
        onPaginationChange: server?.onPaginationChange ?? setPagination,
        ...(onRowSelectionChange && { onRowSelectionChange }),
    });

    const isGrouped = Boolean(groups && activeSorting.length === 0);
    const allSortedRows = table.getSortedRowModel().rows;
    const displayRows = isGrouped || pager || server ? allSortedRows : table.getPaginatedRowModel().rows;
    const totalRows = server?.rowCount ?? allSortedRows.length;
    const visibleColumnCount = table.getVisibleLeafColumns().length;
    const isResized = Object.keys(table.state.columnSizing).length > 0;
    const selectedCount = server
        ? Object.values(table.state.rowSelection).filter(Boolean).length
        : allSortedRows.filter((row) => row.getIsSelected()).length;

    /** Starts from the widths on the screen, because the browser picks those until a column is resized. */
    const startResizing = (
        header: Header<DataTableFeatures, TData>,
        event: MouseEvent<HTMLElement> | TouchEvent<HTMLElement>,
    ) => {
        const cells = event.currentTarget.closest('tr')?.cells;

        if (cells && !isResized) {
            table.setColumnSizing(
                Object.fromEntries(
                    header.headerGroup!.headers.map(({ column }, index) => [column.id, cells[index].offsetWidth]),
                ),
            );
        }

        header.getResizeHandler()(event);
    };

    const renderRow = (row: (typeof displayRows)[number]) => {
        const isSelected = row.getIsSelected() || Boolean(isRowActive?.(row.original));

        return (
            <TableRow
                key={row.id}
                data-state={isSelected ? 'selected' : undefined}
                className={cn(
                    'bg-background hover:bg-background-secondary data-[state=selected]:bg-primary-subtle',
                    onRowClick && 'cursor-pointer',
                )}
                onClick={onRowClick ? () => onRowClick(row.original) : undefined}
            >
                {row.getVisibleCells().map((cell) => {
                    const meta = cell.column.columnDef.meta;
                    const isSized = isResized || meta?.fixedWidth;

                    return (
                        <TableCell
                            key={cell.id}
                            className={cn(
                                meta?.cellClassName,
                                isResized && cell.column.getCanResize() && 'overflow-hidden text-ellipsis',
                            )}
                            style={isSized ? { width: cell.column.getSize() } : undefined}
                            onClick={meta?.stopRowClick ? (event) => event.stopPropagation() : undefined}
                        >
                            {render(cell.column.columnDef.cell, cell.getContext())}
                        </TableCell>
                    );
                })}
            </TableRow>
        );
    };

    return (
        <>
            {toolbar?.(table)}
            {allSortedRows.length === 0 ? (
                <div className={isEmbedded ? undefined : 'min-h-0 flex-1 overflow-y-auto'}>{empty}</div>
            ) : (
                <>
                    <div
                        className={cn(
                            'border-t border-border-light first:border-t-0',
                            isEmbedded
                                ? 'overflow-x-auto [&_tbody_tr:last-child_td]:border-b-0'
                                : 'min-h-0 flex-1 overflow-auto',
                        )}
                    >
                        <Table
                            bare
                            className={isResized ? 'min-w-full table-fixed' : undefined}
                            style={isResized ? { width: table.getTotalSize() } : undefined}
                        >
                            <TableHeader>
                                {table.getHeaderGroups().map((headerGroup) => (
                                    <TableRow key={headerGroup.id}>
                                        {headerGroup.headers.map((header) => {
                                            const meta = header.column.columnDef.meta;
                                            const isSized = isResized || meta?.fixedWidth;
                                            const canResize = header.column.getCanResize();
                                            const isResizing = header.column.getIsResizing();

                                            return (
                                                <TableHead
                                                    key={header.id}
                                                    className={cn('sticky top-0 z-10', meta?.headerClassName)}
                                                    style={isSized ? { width: header.getSize() } : undefined}
                                                >
                                                    {render(header.column.columnDef.header, header.getContext())}
                                                    {canResize && (
                                                        <div
                                                            role="separator"
                                                            aria-orientation="vertical"
                                                            onDoubleClick={() => table.resetColumnSizing()}
                                                            onMouseDown={(event) => startResizing(header, event)}
                                                            onTouchStart={(event) => startResizing(header, event)}
                                                            className={cn(
                                                                'absolute top-0 -right-1 z-20 h-full w-2 cursor-col-resize touch-none select-none after:absolute after:inset-y-0 after:left-1/2 after:w-0.5 after:-translate-x-1/2 after:transition-colors [th:last-child>&]:right-0 hover:after:bg-primary/60',
                                                                isResizing && 'after:bg-primary',
                                                            )}
                                                        />
                                                    )}
                                                </TableHead>
                                            );
                                        })}
                                    </TableRow>
                                ))}
                            </TableHeader>
                            {isGrouped && groups ? (
                                <TableBody>
                                    {groups.map((group) => {
                                        const groupRows = allSortedRows.filter((row) => group.match(row.original));

                                        if (groupRows.length === 0) {
                                            return null;
                                        }

                                        const isCollapsed = closedByReader[group.key] ?? group.startsClosed ?? false;

                                        return (
                                            <Fragment key={group.key}>
                                                <TableRow>
                                                    <TableCell
                                                        colSpan={visibleColumnCount}
                                                        className="bg-background-secondary p-0 first:pl-0"
                                                    >
                                                        <button
                                                            type="button"
                                                            aria-expanded={!isCollapsed}
                                                            onClick={() =>
                                                                setClosedByReader((current) => ({
                                                                    ...current,
                                                                    [group.key]: !isCollapsed,
                                                                }))
                                                            }
                                                            className="flex h-8 w-full cursor-pointer items-center gap-1.5 px-3 text-left text-xs font-medium text-foreground-secondary hover:bg-accent-lighter"
                                                        >
                                                            {isCollapsed ? (
                                                                <IconChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
                                                            ) : (
                                                                <IconChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
                                                            )}
                                                            {group.icon}
                                                            <span>{group.label}</span>
                                                            <span className="text-foreground-light">
                                                                · {groupRows.length}
                                                            </span>
                                                        </button>
                                                    </TableCell>
                                                </TableRow>
                                                {!isCollapsed && groupRows.map(renderRow)}
                                            </Fragment>
                                        );
                                    })}
                                </TableBody>
                            ) : (
                                <TableBody>{displayRows.map(renderRow)}</TableBody>
                            )}
                            {footer && <TableFooter>{footer(table)}</TableFooter>}
                        </Table>
                    </div>
                    {!isGrouped &&
                        (pager ?? (
                            <DataTablePagination
                                table={table}
                                pagination={table.state.pagination}
                                totalRows={totalRows}
                                selectedCount={selectedCount}
                            />
                        ))}
                </>
            )}
        </>
    );
}
