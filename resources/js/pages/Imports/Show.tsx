import { router } from '@inertiajs/react';
import { IconAlertTriangle } from '@tabler/icons-react';
import { useState } from 'react';
import { toast } from 'sonner';

import { Choice } from '@/components/form-field';
import { Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { entities } from '@/lib/entities';
import type { EntityType } from '@/types/inventory';

interface Column {
    header: string;
    field: string | null;
}

interface Field {
    field: string;
    label: string;
}

interface Change {
    column: string;
    from: string;
    to: string;
}

interface Reason {
    column: string | null;
    message: string;
}

type Outcome =
    | { status: 'new' | 'same' | 'left_out' }
    | { status: 'changes'; changes: Change[] }
    | { status: 'refused'; reasons: Reason[] };

type Result = Outcome & {
    line: number;
    /** The item as the preview found it, which the save sends back to be found the same. */
    seen: string;
    adds: string[];
    warnings: string[];
};

interface Row {
    cells: string[];
    result: Result;
}

interface Props {
    draft: { id: number; file_name: string; kind: EntityType; origin: string | null };
    columns: Column[];
    fields: Field[];
    rows: Row[];
}

const statuses = {
    new: { label: 'Baru', color: 'green' },
    changes: { label: 'Berubah', color: 'blue' },
    same: { label: 'Sama', color: 'gray' },
    refused: { label: 'Tidak bisa disimpan', color: 'red' },
    left_out: { label: 'Tidak dipilih', color: 'gray' },
} as const;

const saves = (result: Result) => result.status === 'new' || result.status === 'changes';

const refuse = (errors: Record<string, string>) => toast.error(Object.values(errors).join(' '));

export default function Show({ draft, columns, fields, rows }: Props) {
    const { icon, label, path } = entities[draft.kind];
    const [isSaving, setIsSaving] = useState(false);
    const leftOut = rows.filter(({ result }) => result.status === 'left_out').map(({ result }) => result.line);
    const chosen = rows.filter(({ result }) => result.status !== 'left_out' && result.status !== 'refused');
    const saving = chosen.filter(({ result }) => saves(result)).length;
    const counts = Object.entries(statuses)
        .map(([status, { label }]) => [label, rows.filter(({ result }) => result.status === status).length] as const)
        .filter(([, count]) => count > 0);
    const choices = Object.fromEntries(fields.map(({ field, label }) => [field, label]));

    const choose = (change: { leftOut?: number[]; columns?: (string | null)[] }) =>
        router.put(
            `/imports/${draft.id}`,
            {
                left_out: change.leftOut ?? leftOut,
                columns: change.columns ?? columns.map(({ field }) => field),
            },
            { preserveScroll: true, preserveState: true, onError: refuse },
        );

    const save = () => {
        const seen = Object.fromEntries(chosen.map(({ result }) => [result.line, result.seen]));

        router.post(
            `/imports/${draft.id}/confirmation`,
            { seen },
            { onStart: () => setIsSaving(true), onFinish: () => setIsSaving(false), onError: refuse },
        );
    };

    return (
        <Page
            icon={icon}
            title={draft.file_name}
            parents={[{ label, href: path }]}
            actions={
                <>
                    <Button variant="outline" size="sm" onClick={() => router.delete(`/imports/${draft.id}`)}>
                        Batalkan
                    </Button>
                    <Button size="sm" disabled={saving === 0 || isSaving} onClick={save}>
                        Simpan {saving} baris
                    </Button>
                </>
            }
        >
            <Toolbar label={`${label} dari file`} count={rows.length}>
                <span className="flex flex-wrap gap-x-3 text-xs font-normal text-muted-foreground">
                    {counts.map(([label, count]) => (
                        <span key={label}>
                            {label} {count}
                        </span>
                    ))}
                </span>
            </Toolbar>
            <p className="border-t border-border-light px-3 py-2 text-xs text-muted-foreground">
                Baris yang dipilih disimpan bersama lewat form yang sama, atau tidak satu pun kalau ada yang gagal.
                Impor tidak menghapus apa pun
                {draft.kind === 'dns_record' && ' dan tidak mengubah DNS di provider'}.
            </p>
            <Table className="min-h-0">
                <TableHeader>
                    <TableRow>
                        <TableHead className="w-8">
                            <span className="sr-only">Dipilih</span>
                        </TableHead>
                        <TableHead className="w-12">Baris</TableHead>
                        <TableHead>Status</TableHead>
                        {columns.map((column, index) => (
                            <TableHead key={index} className="min-w-40 py-1.5 align-top">
                                <div className="flex flex-col gap-1">
                                    <span className="truncate">{column.header}</span>
                                    <Choice
                                        size="sm"
                                        aria-label={`Isian untuk kolom ${column.header}`}
                                        value={column.field ?? ''}
                                        choices={choices}
                                        blank="Tidak dipakai"
                                        onChange={(field) =>
                                            choose({
                                                columns: columns.map((other, at) =>
                                                    at === index ? field || null : other.field,
                                                ),
                                            })
                                        }
                                    />
                                </div>
                            </TableHead>
                        ))}
                    </TableRow>
                </TableHeader>
                <TableBody>
                    {rows.map(({ cells, result }) => (
                        <FileRow
                            key={result.line}
                            cells={cells}
                            result={result}
                            columns={columns.length}
                            onChoose={(isChosen) =>
                                choose({
                                    leftOut: isChosen
                                        ? leftOut.filter((line) => line !== result.line)
                                        : [...leftOut, result.line],
                                })
                            }
                        />
                    ))}
                </TableBody>
            </Table>
        </Page>
    );
}

function FileRow({
    cells,
    result,
    columns,
    onChoose,
}: {
    cells: string[];
    result: Result;
    columns: number;
    onChoose: (isChosen: boolean) => void;
}) {
    const { label, color } = statuses[result.status];
    const notes = [
        ...(result.status === 'changes'
            ? result.changes.map(({ column, from, to }) => `${column}: ${from || '(kosong)'} → ${to || '(kosong)'}`)
            : []),
        ...(result.status === 'refused'
            ? result.reasons.map(({ column, message }) => (column ? `${column}: ${message}` : message))
            : []),
        ...result.adds.map((name) => `Ditambahkan juga: ${name}`),
    ];
    const hasNotes = notes.length > 0 || result.warnings.length > 0;

    return (
        <>
            <TableRow>
                <TableCell className={hasNotes ? 'border-b-0' : undefined}>
                    <Checkbox
                        aria-label={`Pilih baris ${result.line}`}
                        checked={result.status !== 'left_out' && result.status !== 'refused'}
                        disabled={result.status === 'refused'}
                        onCheckedChange={onChoose}
                    />
                </TableCell>
                <TableCell className="text-muted-foreground tabular-nums">{result.line}</TableCell>
                <TableCell>
                    <Badge variant={color}>{label}</Badge>
                </TableCell>
                {Array.from({ length: columns }, (_, index) => (
                    <TableCell key={index} className="max-w-64 truncate" title={cells[index]}>
                        {cells[index]}
                    </TableCell>
                ))}
            </TableRow>
            {hasNotes && (
                <TableRow>
                    <TableCell />
                    <TableCell colSpan={columns + 2} className="py-1.5 whitespace-normal">
                        <ul className="sticky left-3 flex max-w-[calc(100vw-5rem)] flex-col gap-0.5 text-xs md:max-w-2xl">
                            {notes.map((note) => (
                                <li
                                    key={note}
                                    className={
                                        result.status === 'refused' ? 'text-destructive' : 'text-muted-foreground'
                                    }
                                >
                                    {note}
                                </li>
                            ))}
                            {result.warnings.map((warning) => (
                                <li key={warning} className="flex gap-1 text-tag-orange-foreground">
                                    <IconAlertTriangle className="size-3.5 shrink-0" /> {warning}
                                </li>
                            ))}
                        </ul>
                    </TableCell>
                </TableRow>
            )}
        </>
    );
}
