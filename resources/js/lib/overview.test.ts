import { expect, test } from 'vite-plus/test';

import { keyOf, scopeTest } from '@/lib/inventory';
import {
    clientMap,
    clientsOf,
    countsOf,
    type Ending,
    headlineOf,
    isUrgent,
    kindsOf,
    monthsOf,
    recordedOf,
} from '@/lib/overview';
import type { EntityType, Listing, Problem, Severity } from '@/types/inventory';

const listing = (entity_type: EntityType, id: number, label: string, projects: number[] = [], client_id = null) =>
    ({ entity_type, id, label, lifecycle: 'active', projects, client_id }) as Listing;
const project = (id: number, client: number) => ({
    ...listing('project', id, `Project ${id}`, [id]),
    client_id: client,
});

// Two clients with a project each, a third with nothing, and items in no project at all.
const listings: Listing[] = [
    listing('client', 1, 'Klien Contoh', [10]),
    listing('client', 2, 'Contoh Dua', [20]),
    listing('client', 3, 'Belum Ada Apa-apa'),
    project(10, 1),
    project(20, 2),
    listing('domain', 1, 'example.com', [10]),
    listing('subdomain', 1, 'www.example.com', [10]),
    listing('domain', 2, 'example.org', [20]),
    listing('domain', 3, 'example.net'),
    listing('compute_node', 1, 'server-bersama', [10, 20]),
    listing('subscription', 1, 'Domain example.com', [10]),
    listing('subscription', 2, 'Domain example.org', [20]),
    listing('team', 1, 'Tim infrastruktur'),
];

const problem = (code: string, severity: Severity, entity_type: EntityType, id: number): Problem => ({
    code,
    severity,
    entity: { entity_type, id },
    label: `${entity_type} ${id}`,
    host: null,
    values: {},
});

const problems = [
    problem('dns_dangling', 'error', 'subdomain', 1),
    problem('domain_registrar_unknown', 'warning', 'domain', 2),
    problem('dns_dangling', 'warning', 'domain', 3),
    problem('compute_type_unknown', 'warning', 'compute_node', 1),
    problem('project_missing', 'info', 'domain', 3),
];

const ending = (id: number, days_left: number, is_due = false): Ending => ({
    id,
    label: `Langganan ${id}`,
    days_left,
    is_due,
});

test('an item belongs to the clients of its projects, and an item in no project to none', () => {
    const of = clientsOf(listings);

    expect(of({ entity_type: 'subdomain', id: 1 })).toEqual([1]);
    expect(of({ entity_type: 'compute_node', id: 1 })).toEqual([1, 2]);
    expect(of({ entity_type: 'domain', id: 3 })).toEqual([]);
    expect(of({ entity_type: 'client', id: 3 })).toEqual([3]);
});

test('the headline counts what is urgent at clients apart from what is at none, and the clients without any', () => {
    const urgent = problems.filter(isUrgent);

    expect(headlineOf(urgent, clientsOf(listings), 3)).toEqual({ atClients: 3, outside: 1, touched: 2, calm: 1 });
});

test('counts in a scope leave out what every client shares', () => {
    const find = (key: { entity_type: EntityType; id: number }) => listings.find((one) => keyOf(one) === keyOf(key));
    const includes = scopeTest(listings, find, listings[0]);

    expect(countsOf(listings, includes, true)).toEqual({
        client: 1,
        project: 1,
        domain: 1,
        subdomain: 1,
        compute_node: 1,
        subscription: 1,
    });
    expect(countsOf(listings, () => true, false).team).toBe(1);
});

test('problems are grouped by kind in the order that the first of each came, with the worst severity', () => {
    const kinds = kindsOf(problems.filter(isUrgent), clientsOf(listings));

    expect(kinds.map(({ code, severity, problems, clients }) => [code, severity, problems.length, clients])).toEqual([
        ['dns_dangling', 'error', 2, [1]],
        ['domain_registrar_unknown', 'warning', 1, [2]],
        ['compute_type_unknown', 'warning', 1, [1, 2]],
    ]);
});

test('the client map ranks clients by errors, then warnings, then name, and leaves empty sections out', () => {
    const { columns, rows } = clientMap(listings, problems.filter(isUrgent), [ending(2, 40), ending(1, 400)]);

    expect(columns).toEqual(['domains', 'servers', 'billing']);
    expect(rows.map(({ client }) => client.label)).toEqual(['Klien Contoh', 'Contoh Dua', 'Belum Ada Apa-apa']);
    expect(rows[0].cells).toEqual({
        domains: { items: 2, errors: 1, warnings: 0, first: 'domain' },
        servers: { items: 1, errors: 0, warnings: 1, first: 'compute_node' },
        billing: { items: 1, errors: 0, warnings: 0, first: 'subscription' },
    });
    expect(rows[1].ending?.id).toBe(2);
    expect(rows[2].cells).toEqual({});
});

test('clients that are as bad as each other are in the order of their names', () => {
    const { rows } = clientMap(listings, [], []);

    expect(rows.map(({ client }) => client.label)).toEqual(['Belum Ada Apa-apa', 'Contoh Dua', 'Klien Contoh']);
});

test('a scope sums up each section with what is urgent there', () => {
    const recorded = recordedOf({ domain: 1, subdomain: 1, compute_node: 1 }, problems.slice(0, 1));

    expect(recorded).toEqual([
        {
            section: 'domains',
            counts: [
                ['domain', 1],
                ['subdomain', 1],
            ],
            tally: { items: 2, errors: 1, warnings: 0 },
        },
        { section: 'servers', counts: [['compute_node', 1]], tally: { items: 1, errors: 0, warnings: 0 } },
    ]);
});

test('what ran out already counts in this month, and the rest in the month that it runs out', () => {
    const months = monthsOf(
        [ending(1, -3, true), ending(2, 0), ending(3, 31), ending(4, 200), ending(5, 365)],
        new Date(2026, 11, 31),
    );

    expect(months[0].start).toEqual(new Date(2026, 11, 1));
    expect(months.map(({ endings }) => endings.map(({ id }) => id))).toEqual([
        [1, 2],
        [3],
        [],
        [],
        [],
        [],
        [],
        [4],
        [],
        [],
        [],
        [],
        [5],
    ]);
});
