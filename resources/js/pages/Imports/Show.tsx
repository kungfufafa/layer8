import { Link, router } from '@inertiajs/react';
import { IconAlertTriangle } from '@tabler/icons-react';
import { useEffect, useRef, useState } from 'react';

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
    | { status: 'new' | 'same' | 'saved' }
    | { status: 'changes'; changes: Change[] }
    | { status: 'after'; line: number; is_new: boolean }
    | { status: 'refused'; reasons: Reason[] }
    | { status: 'skipped'; reason: string };

type Result = Outcome & {
    adds: string[];
    warnings: string[];
};

interface Row {
    line: number;
    cells: string[];
    /** Nothing until the row is checked. */
    result: Result | null;
}

interface Props {
    draft: {
        id: number;
        file_name: string;
        /** What the history calls this import. */
        name: string;
        kind: EntityType;
        origin: string | null;
        is_saving: boolean;
        saved: number;
        unsaved: number;
    };
    columns: Column[];
    fields: Field[];
    left_out: number[];
    rows: Row[];
}

type Status = Outcome['status'] | 'unchecked' | 'left_out';

const statuses: Record<Status, { label: string; color: 'green' | 'blue' | 'gray' | 'red' | 'sky' }> = {
    unchecked: { label: 'Belum diperiksa', color: 'gray' },
    new: { label: 'Baru', color: 'green' },
    changes: { label: 'Berubah', color: 'blue' },
    after: { label: 'Menunggu baris lain', color: 'sky' },
    same: { label: 'Sama', color: 'gray' },
    refused: { label: 'Tidak bisa disimpan', color: 'red' },
    skipped: { label: 'Tidak disimpan Layer8', color: 'gray' },
    saved: { label: 'Tersimpan', color: 'green' },
    left_out: { label: 'Tidak dipilih', color: 'gray' },
};

/** How long a request that changed nothing waits before the next, while another request works on the file. */
const PAUSE = 2000;

/** How many requests in a row may change nothing before the page stops asking. */
const PATIENCE = 6;

const thousands = (count: number) => count.toLocaleString('id-ID');

function statusOf({ line, result }: Row, leftOut: number[]): Status {
    if (!result) {
        return 'unchecked';
    }
    if (leftOut.includes(line) && ['new', 'changes', 'after'].includes(result.status)) {
        return 'left_out';
    }

    return result.status;
}

function labelOf(row: Row, status: Status) {
    if (row.result?.status === 'after') {
        return `${row.result.is_new ? 'Baru' : 'Berubah'}, sesudah baris ${row.result.line}`;
    }

    return statuses[status].label;
}

/** Asks the server again and again while there is work left, pausing whenever an answer moved nothing. */
function useRepeat(isWanted: boolean, progress: number, send: (onFinish: () => void) => void) {
    const [isBusy, setIsBusy] = useState(false);
    const [isStuck, setIsStuck] = useState(false);
    const latestSend = useRef(send);
    const asked = useRef<number | null>(null);
    const idle = useRef(0);

    useEffect(() => {
        latestSend.current = send;
    });

    useEffect(() => {
        if (!isWanted || isBusy || isStuck) {
            return;
        }
        if (asked.current !== null) {
            idle.current = asked.current === progress ? idle.current + 1 : 0;
            asked.current = null;
        }
        if (idle.current >= PATIENCE) {
            setIsStuck(true);
            return;
        }

        const timer = setTimeout(
            () => {
                asked.current = progress;
                setIsBusy(true);
                latestSend.current(() => setIsBusy(false));
            },
            idle.current > 0 ? PAUSE : 0,
        );

        return () => clearTimeout(timer);
    }, [isWanted, isBusy, isStuck, progress]);

    const resume = () => {
        idle.current = 0;
        setIsStuck(false);
    };

    return { isStuck, resume };
}

export default function Show({ draft, columns, fields, left_out: leftOut, rows }: Props) {
    const { icon, label, path } = entities[draft.kind];
    const [refusal, setRefusal] = useState<string | null>(null);
    const [isStopping, setIsStopping] = useState(false);
    const statusOfRow = rows.map((row) => statusOf(row, leftOut));
    const unchecked = statusOfRow.filter((status) => status === 'unchecked').length;
    const due = statusOfRow.filter((status) => ['new', 'changes', 'after'].includes(status)).length;
    const refused = statusOfRow.filter((status) => status === 'refused').length;
    const counts = (Object.keys(statuses) as Status[])
        .map((status) => [status, statusOfRow.filter((other) => other === status).length] as const)
        .filter(([, count]) => count > 0);
    const choices = Object.fromEntries(fields.map(({ field, label }) => [field, label]));
    const unknown = columns.filter(({ field }) => field === null).map(({ header }) => header);
    const url = `/imports/${draft.id}`;
    const refuse = (errors: Record<string, string>) => setRefusal(Object.values(errors).join(' '));

    const checking = useRepeat(unchecked > 0, unchecked, (onFinish) =>
        router.post(`${url}/check`, {}, { async: true, showProgress: false, preserveScroll: true, onFinish }),
    );
    const saving = useRepeat(draft.is_saving && !isStopping && unchecked === 0, due, (onFinish) =>
        router.post(`${url}/confirmation`, {}, { async: true, preserveScroll: true, onError: refuse, onFinish }),
    );

    useEffect(() => {
        if (!draft.is_saving) {
            setIsStopping(false);
        }
    }, [draft.is_saving]);

    const choose = (change: { leftOut?: number[]; columns?: (string | null)[] }) =>
        router.put(
            url,
            {
                left_out: change.leftOut ?? leftOut,
                columns: change.columns ?? columns.map(({ field }) => field),
            },
            { preserveScroll: true, preserveState: true, onError: refuse },
        );

    const save = () => {
        setRefusal(null);
        saving.resume();
        router.post(`${url}/confirmation`, {}, { preserveScroll: true, onError: refuse });
    };

    const stop = () => {
        setIsStopping(true);
        router.delete(`${url}/confirmation`, { async: true, preserveScroll: true });
    };

    const checkAgain = () => {
        setRefusal(null);
        checking.resume();
        router.post(`${url}/check`, { again: true }, { preserveScroll: true, onError: refuse });
    };

    const isChoosable = (status: Status) => ['new', 'changes', 'after', 'left_out', 'unchecked'].includes(status);
    const onChoose = (line: number) => (isChosen: boolean) =>
        choose({ leftOut: isChosen ? leftOut.filter((other) => other !== line) : [...leftOut, line] });

    return (
        <Page
            icon={icon}
            title={draft.file_name}
            parents={[{ label, href: path }]}
            actions={
                <Button variant="outline" size="sm" onClick={() => router.delete(url)}>
                    {draft.saved > 0 ? 'Tutup file' : 'Batalkan'}
                </Button>
            }
        >
            <Toolbar label={`${label} dari file`} count={rows.length}>
                <span className="flex flex-wrap gap-x-3 text-xs font-normal text-muted-foreground">
                    {counts.map(([status, count]) => (
                        <span key={status}>
                            {statuses[status].label} {thousands(count)}
                        </span>
                    ))}
                </span>
            </Toolbar>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-border-light px-3 py-2 text-xs">
                <div className="flex min-w-0 grow basis-64 flex-col gap-1 text-muted-foreground">
                    {draft.saved > 0 && (
                        <p className="font-medium text-foreground">
                            {thousands(draft.saved)} baris tersimpan, {thousands(draft.unsaved)} belum.{' '}
                            <Link
                                href={`/changes?imported_from=${encodeURIComponent(draft.name)}`}
                                className="font-normal text-muted-foreground underline underline-offset-2"
                            >
                                Lihat di riwayat
                            </Link>
                        </p>
                    )}
                    <p>
                        Baris disimpan satu per satu lewat form yang sama. Yang sudah tersimpan tetap tersimpan walau
                        baris lain ditolak. Impor tidak menghapus apa pun
                        {draft.kind === 'dns_record' && ' dan tidak mengubah DNS di provider'}.
                    </p>
                    {draft.kind === 'dns_record' && draft.origin && (
                        <p>SOA dan TTL tidak ikut diimpor, karena Layer8 tidak menyimpannya.</p>
                    )}
                    {unknown.length > 0 && (
                        <p className="text-tag-orange-foreground">
                            Kolom yang tidak dikenal: {unknown.join(', ')}.{' '}
                            <span className="max-md:hidden">
                                Pilih isiannya di judul kolom, atau biarkan tidak dipakai.
                            </span>
                            <span className="md:hidden">
                                Kolom ini tidak dipakai. Isiannya bisa dipilih di layar yang lebih lebar.
                            </span>
                        </p>
                    )}
                    {unchecked > 0 && (
                        <p aria-live="polite">
                            {checking.isStuck
                                ? 'Pemeriksaan berhenti.'
                                : `Memeriksa baris… ${thousands(rows.length - unchecked)} dari ${thousands(rows.length)}`}
                        </p>
                    )}
                    {refusal && <p className="text-destructive">{refusal}</p>}
                </div>
                <div className="flex flex-wrap items-center gap-2">
                    {checking.isStuck && unchecked > 0 && (
                        <Button variant="outline" size="sm" onClick={checking.resume}>
                            Lanjutkan pemeriksaan
                        </Button>
                    )}
                    {refused > 0 && unchecked === 0 && !draft.is_saving && (
                        <Button variant="outline" size="sm" onClick={checkAgain}>
                            Periksa lagi yang ditolak
                        </Button>
                    )}
                    {draft.is_saving ? (
                        <>
                            <span aria-live="polite" className="text-muted-foreground">
                                {saving.isStuck ? 'Penyimpanan berhenti.' : `Menyimpan… ${thousands(due)} baris lagi`}
                            </span>
                            {saving.isStuck ? (
                                <Button size="sm" onClick={saving.resume}>
                                    Lanjutkan
                                </Button>
                            ) : (
                                <Button variant="outline" size="sm" disabled={isStopping} onClick={stop}>
                                    {isStopping ? 'Menghentikan…' : 'Hentikan'}
                                </Button>
                            )}
                        </>
                    ) : (
                        <Button size="sm" disabled={due === 0 || unchecked > 0} onClick={save}>
                            Simpan {thousands(due)} baris
                        </Button>
                    )}
                </div>
            </div>
            <ul className="flex flex-col border-t border-border-light md:hidden">
                {rows.map((row, index) => (
                    <RowCard
                        key={row.line}
                        row={row}
                        status={statusOfRow[index]}
                        columns={columns}
                        isChoosable={isChoosable(statusOfRow[index])}
                        onChoose={onChoose(row.line)}
                    />
                ))}
            </ul>
            <Table className="min-h-0 max-md:hidden">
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
                                        disabled={draft.is_saving}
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
                    {rows.map((row, index) => (
                        <FileRow
                            key={row.line}
                            row={row}
                            status={statusOfRow[index]}
                            columns={columns.length}
                            isChoosable={isChoosable(statusOfRow[index])}
                            onChoose={onChoose(row.line)}
                        />
                    ))}
                </TableBody>
            </Table>
        </Page>
    );
}

interface RowProps {
    row: Row;
    status: Status;
    isChoosable: boolean;
    onChoose: (isChosen: boolean) => void;
}

function Notes({ result }: { result: Result | null }) {
    if (!result) {
        return null;
    }
    const notes = [
        ...(result.status === 'changes'
            ? result.changes.map(({ column, from, to }) => `${column}: ${from || '(kosong)'} → ${to || '(kosong)'}`)
            : []),
        ...(result.status === 'refused'
            ? result.reasons.map(({ column, message }) => (column ? `${column}: ${message}` : message))
            : []),
        ...(result.status === 'skipped' ? [result.reason] : []),
        ...result.adds.map((name) => `Ditambahkan juga: ${name}`),
    ];
    if (notes.length === 0 && result.warnings.length === 0) {
        return null;
    }

    return (
        <ul className="flex flex-col gap-0.5 text-xs">
            {notes.map((note) => (
                <li key={note} className={result.status === 'refused' ? 'text-destructive' : 'text-muted-foreground'}>
                    {note}
                </li>
            ))}
            {result.warnings.map((warning) => (
                <li key={warning} className="flex gap-1 text-tag-orange-foreground">
                    <IconAlertTriangle className="size-3.5 shrink-0" /> {warning}
                </li>
            ))}
        </ul>
    );
}

function Chooser({ row, status, isChoosable, onChoose }: RowProps) {
    return (
        <Checkbox
            aria-label={`Pilih baris ${row.line}`}
            checked={isChoosable && status !== 'left_out'}
            disabled={!isChoosable}
            onCheckedChange={onChoose}
        />
    );
}

function RowCard({ columns, ...props }: RowProps & { columns: Column[] }) {
    const { row, status } = props;

    return (
        <li className="flex gap-3 border-b border-border-light px-3 py-2.5">
            <Chooser {...props} />
            <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                <div className="flex items-center gap-2 text-xs text-muted-foreground">
                    <span className="tabular-nums">Baris {row.line}</span>
                    <Badge variant={statuses[status].color}>{labelOf(row, status)}</Badge>
                </div>
                <dl className="grid grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-x-3 gap-y-0.5 text-xs">
                    {columns.map((column, index) =>
                        row.cells[index] ? (
                            <div key={index} className="contents">
                                <dt className="truncate text-muted-foreground">{column.header}</dt>
                                <dd className="break-words">{row.cells[index]}</dd>
                            </div>
                        ) : null,
                    )}
                </dl>
                <Notes result={row.result} />
            </div>
        </li>
    );
}

function FileRow({ columns, ...props }: RowProps & { columns: number }) {
    const { row, status } = props;
    const notes = <Notes result={row.result} />;
    const hasNotes =
        row.result !== null &&
        (row.result.status === 'changes' ||
            row.result.status === 'refused' ||
            row.result.status === 'skipped' ||
            row.result.adds.length > 0 ||
            row.result.warnings.length > 0);

    return (
        <>
            <TableRow>
                <TableCell className={hasNotes ? 'border-b-0' : undefined}>
                    <Chooser {...props} />
                </TableCell>
                <TableCell className="text-muted-foreground tabular-nums">{row.line}</TableCell>
                <TableCell>
                    <Badge variant={statuses[status].color}>{labelOf(row, status)}</Badge>
                </TableCell>
                {Array.from({ length: columns }, (_, index) => (
                    <TableCell key={index} className="max-w-64 truncate" title={row.cells[index]}>
                        {row.cells[index]}
                    </TableCell>
                ))}
            </TableRow>
            {hasNotes && (
                <TableRow>
                    <TableCell />
                    <TableCell colSpan={columns + 2} className="py-1.5 whitespace-normal">
                        <div className="sticky left-3 max-w-2xl">{notes}</div>
                    </TableCell>
                </TableRow>
            )}
        </>
    );
}
