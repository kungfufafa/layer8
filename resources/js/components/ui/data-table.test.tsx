import { cleanup, render, screen } from '@testing-library/react';
import fs from 'node:fs';
import { afterEach, describe, expect, it } from 'vite-plus/test';

import { DataTable, type DataTableColumnDef } from '@/components/ui/data-table';

/** The orders that inventory tables had in the browser, which `src/http/inventory/table.rs` checks that the server
 * keeps. The file is written here when it is missing. */
const orders = 'tests/snapshots/table_orders.json';

interface ColumnCase {
    name: string;
    cells: (string | number)[];
    /** The rows by index, as the table shows them. */
    asc?: number[];
    desc?: number[];
}

interface Orders {
    names: string[];
    /** The names in the order of `localeCompare` in Indonesian with numbers, by their place in `names`. */
    sorted_names?: number[];
    dates: string[];
    sorted_dates?: number[];
    columns: ColumnCase[];
}

const words = [
    'web',
    'Web',
    'WEB',
    'wéb',
    'Wéb',
    'web-',
    'web_',
    'web.',
    'web ',
    'Émile',
    'emile',
    'Emile',
    'émile',
    'Ölmez',
    'olmez',
    'zeta',
    'Zeta',
    'ßeta',
    'sseta',
    'ae',
    'æ',
    'Æ',
    'a b',
    'a-b',
    'ab',
    'a_b',
    'ña',
    'na',
    'nz',
    'İstanbul',
    'istanbul',
    'Istanbul',
    'ıi',
    'Ωmega',
    'omega',
    '日本',
    'にほん',
    'x',
    'X',
    '',
    ' ',
    '#',
    '(a)',
    '[a]',
    '_a',
    '-a',
    '😀',
    'a\u0301',
    'á',
    'a',
    'A',
    'à',
    'â',
    'ä',
    'Ä',
    'ǎ',
    'z',
    'Z',
    'ž',
    'ç',
    'c',
    'č',
    'đ',
    'd',
    'ð',
    'þ',
    'ł',
    'l',
    'œ',
    'oe',
    'ø',
    'o',
    'Ǆ',
    'ǅ',
    'Σσς',
    'ΣΑΣ',
    'ﬁle',
    'file',
];
const numbers = ['', '1', '2', '10', '02', '007', '100', '1.5', '1,5', '9999999999999999', '10000000000000000', '-1'];

function generated(): Orders {
    const names = words.flatMap((word) => numbers.map((number) => `${word}${number}`));
    const repeated = names.filter((_, index) => index % 7 === 0);
    const dates = ['2027-01-05', '2026-12-31', '9999', '2027-01-05', '', '2027-1-5', '2027-01-05T00:00:00Z'];
    const withoutDigits = words.filter((word) => !/[0-9]/.test(word));

    return {
        names: [...names, ...repeated],
        dates: [...dates, '2026-02-28', '2027-12-01', '9999', '2028-01-01', '0001-01-01'],
        columns: [
            { name: 'text', cells: [...withoutDigits, ...withoutDigits.slice(0, 9).map((word) => `${word}9`)] },
            { name: 'alphanumeric', cells: [...names.slice(0, 400), ...repeated.slice(0, 50)] },
            { name: 'digits after the first ten rows', cells: [...withoutDigits.slice(0, 10), ...names.slice(0, 60)] },
            { name: 'numbers', cells: [3, -1, 0, 2.5, 10, -1, 1e21, 0.1, 3, 45, 7, 3, -0.5, 1000000, 2] },
            { name: 'blanks', cells: ['', 'Ya', '', 'tidak', '', 'Tidak', 'ya', ''] },
        ],
    };
}

function sortedBy(values: string[], compare: (a: string, b: string) => number) {
    return values.map((_, index) => index).sort((a, b) => compare(values[a], values[b]));
}

/** The rows of a table that sorts its one column, by the index of each row. */
function rowsOf(cells: (string | number)[], desc: boolean) {
    const columns: DataTableColumnDef<{ index: number; cell: string | number }>[] = [
        { id: 'cell', accessorFn: (row) => row.cell, cell: ({ row }) => String(row.original.index) },
    ];
    const data = cells.map((cell, index) => ({ index, cell }));

    render(
        <DataTable
            columns={columns}
            data={data}
            getRowId={(row) => String(row.index)}
            sorting={[{ id: 'cell', desc }]}
            onSortingChange={() => {}}
            initialPageSize={cells.length}
        />,
    );
    const rows = screen.getAllByRole('row').slice(1);
    cleanup();

    return rows.map((row) => Number(row.textContent));
}

afterEach(() => {
    cleanup();
});

describe('the orders that the server lists inventory items in', () => {
    it('are those of the browser and its tables', () => {
        const written = fs.existsSync(orders) ? (JSON.parse(fs.readFileSync(orders, 'utf8')) as Orders) : undefined;
        const input = written ?? generated();
        const found: Orders = {
            names: input.names,
            sorted_names: sortedBy(input.names, (a, b) => a.localeCompare(b, 'id', { numeric: true })),
            dates: input.dates,
            sorted_dates: sortedBy(input.dates, (a, b) => a.localeCompare(b)),
            columns: input.columns.map(({ name, cells }) => ({
                name,
                cells,
                asc: rowsOf(cells, false),
                desc: rowsOf(cells, true),
            })),
        };

        if (!written) {
            fs.writeFileSync(orders, `${JSON.stringify(found, null, 4)}\n`);
        }

        expect(found).toEqual(written ?? found);
    });
});
