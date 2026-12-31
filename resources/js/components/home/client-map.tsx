import { Link } from '@inertiajs/react';
import { IconCheck } from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { Monogram } from '@/components/inventory/entity-icon';
import { Section } from '@/components/page';
import { Card } from '@/components/ui/card';
import { useDirectory } from '@/hooks/use-directory';
import { useScope } from '@/hooks/use-scope';
import { entities } from '@/lib/entities';
import { type Cell, type ClientRow, clientMap, type Ending, toneOf } from '@/lib/overview';
import { problemsHref } from '@/lib/problem-filter';
import { hues, iconOfSection, type SectionKey, sections } from '@/lib/sections';
import type { Listing, Problem } from '@/types/inventory';

const SHOWN = 12;

const endingColors = { red: 'text-tag-red-foreground', orange: 'text-tag-orange-foreground', green: '' };

interface Props {
    /** Every error and warning, because the map is of every client. */
    urgent: Problem[];
    endings: Ending[];
}

/** Every client against every section, so that someone sees where the trouble is and goes there in one click. */
export function ClientMap({ urgent, endings }: Props) {
    const { listings } = useDirectory();
    const [showsAll, setShowsAll] = useState(false);
    const { columns, rows } = clientMap(listings, urgent, endings);
    const shown = showsAll ? rows : rows.slice(0, SHOWN);

    return (
        <Section
            title="Peta klien"
            description="Masalah mendesak tiap klien per bagian. Pilih klien untuk membuka halamannya."
        >
            <Card className="@container">
                <table className="w-full table-fixed text-sm">
                    <thead>
                        <tr className="border-b text-xs text-muted-foreground">
                            <th scope="col" className="py-2 pr-1 pl-3 text-left font-medium @sm:pr-3">
                                Klien
                            </th>
                            {columns.map((section) => (
                                <ColumnHead key={section} section={section} />
                            ))}
                            <th scope="col" className="w-2 py-2 text-right font-medium @xl:w-20 @xl:px-3">
                                <span className="@max-xl:sr-only">Habis</span>
                            </th>
                        </tr>
                    </thead>
                    <tbody className="divide-y">
                        {shown.map((row) => (
                            <Row key={row.client.id} row={row} columns={columns} />
                        ))}
                    </tbody>
                </table>
                {rows.length > shown.length && (
                    <div className="border-t px-3 py-2">
                        <button
                            type="button"
                            className="cursor-pointer text-primary hover:underline"
                            onClick={() => setShowsAll(true)}
                        >
                            Tampilkan semua {rows.length} klien
                        </button>
                    </div>
                )}
            </Card>
        </Section>
    );
}

function ColumnHead({ section }: { section: SectionKey }) {
    const Icon = iconOfSection(section);
    const { label, hue } = sections[section];

    return (
        <th scope="col" className="w-8 py-2 font-medium @sm:w-10 @xl:w-14">
            <span className="flex flex-col items-center gap-1" title={label}>
                <span className={cn('flex size-5 items-center justify-center rounded-[5px]', hues[hue].tile)}>
                    <Icon aria-hidden className="size-3.5" />
                </span>
                <span className="text-2xs @max-xl:sr-only">{label.split(' ')[0]}</span>
            </span>
        </th>
    );
}

function Row({ row: { client, cells, ending }, columns }: { row: ClientRow; columns: SectionKey[] }) {
    const { setScope } = useScope();

    return (
        <tr className="hover:bg-background-secondary">
            <th scope="row" className="py-1.5 pr-1 pl-3 text-left font-normal @sm:pr-3">
                <button
                    type="button"
                    title={`Buka halaman ${client.label}`}
                    className="flex w-full min-w-0 cursor-pointer items-center gap-2 rounded-md text-left hover:underline focus-visible:outline-2 focus-visible:outline-ring"
                    onClick={() => setScope(client)}
                >
                    <Monogram name={client.label} size="lg" className="@max-sm:hidden" />
                    <span dir="auto" className="line-clamp-2 font-medium wrap-anywhere">
                        {client.label}
                    </span>
                </button>
            </th>
            {columns.map((section) => (
                <td key={section} className="px-0.5 py-1.5">
                    {cells[section]?.items ? (
                        <CellLink client={client} section={section} cell={cells[section]} />
                    ) : (
                        <span className="sr-only">Tidak ada</span>
                    )}
                </td>
            ))}
            <td className="text-right text-xs whitespace-nowrap tabular-nums @xl:px-3">
                {ending && (
                    <span className={cn('@max-xl:sr-only', endingColors[toneOf(ending)])} title={ending.label}>
                        {ending.days_left < 0 ? `Lewat ${-ending.days_left} hari` : `${ending.days_left} hari`}
                    </span>
                )}
            </td>
        </tr>
    );
}

function CellLink({ client, section, cell }: { client: Listing; section: SectionKey; cell: Cell }) {
    const { setScope } = useScope();
    const count = cell.errors + cell.warnings;

    return (
        <Link
            href={count > 0 ? problemsHref({ section, urgent: true }) : entities[cell.first].path}
            aria-label={`${client.label}, ${sections[section].label}: ${count > 0 ? `${count} masalah` : 'tidak ada yang mendesak'}`}
            onClick={() => setScope(client)}
            className={cn(
                'flex h-7 items-center justify-center rounded-md tabular-nums focus-visible:outline-2 focus-visible:outline-ring',
                cell.errors > 0
                    ? 'bg-tag-red font-medium text-tag-red-foreground hover:brightness-95'
                    : cell.warnings > 0
                      ? 'bg-tag-orange font-medium text-tag-orange-foreground hover:brightness-95'
                      : 'text-tag-green-foreground/80 hover:bg-tag-green',
            )}
        >
            {count > 0 ? count : <IconCheck aria-hidden className="size-3.5" />}
        </Link>
    );
}
