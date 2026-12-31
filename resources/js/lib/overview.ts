import { keyOf, sharedTypes } from '@/lib/inventory';
import { type SectionKey, sectionKeys, sectionOf, sections } from '@/lib/sections';
import type { EntityKey, EntityType, Listing, Problem, Severity } from '@/types/inventory';

/** A subscription that runs out within a year, or already did. */
export interface Ending {
    id: number;
    label: string;
    days_left: number;
    /** Whether someone has to renew it soon, because it doesn't renew by itself. */
    is_due: boolean;
}

const severityRank: Record<Severity, number> = { error: 0, warning: 1, info: 2 };

const indexes = new WeakMap<Listing[], Map<string, number[]>>();

/** The clients that an item belongs to, through the projects that it is in. Worked out once per directory. */
export function clientsOf(listings: Listing[]): (key: EntityKey) => number[] {
    let index = indexes.get(listings);

    if (!index) {
        const clientOfProject = new Map<number, number>();

        for (const listing of listings) {
            if (listing.entity_type === 'project' && listing.client_id !== null) {
                clientOfProject.set(listing.id, listing.client_id);
            }
        }

        index = new Map();

        for (const listing of listings) {
            const clients =
                listing.entity_type === 'client'
                    ? [listing.id]
                    : [...new Set(listing.projects.flatMap((project) => clientOfProject.get(project) ?? []))];

            if (clients.length > 0) {
                index.set(keyOf(listing), clients);
            }
        }

        indexes.set(listings, index);
    }

    const found = index;

    return (key) => found.get(keyOf(key)) ?? [];
}

export const isUrgent = ({ severity }: { severity: Severity }) => severity !== 'info';

/** How many urgent problems there are at clients, how many apart from any client, and how many clients have none. */
export function headlineOf(urgent: Problem[], clientsOfItem: (key: EntityKey) => number[], clientCount: number) {
    const touched = new Set<number>();
    let outside = 0;

    for (const problem of urgent) {
        const clients = clientsOfItem(problem.entity);
        clients.forEach((client) => touched.add(client));
        outside += clients.length === 0 ? 1 : 0;
    }

    return { atClients: urgent.length - outside, outside, touched: touched.size, calm: clientCount - touched.size };
}

/** How many items of each kind are in the scope. Kinds that every client shares are left out of a scope. */
export function countsOf(listings: Listing[], includes: (key: EntityKey) => boolean, isScoped: boolean) {
    const counts: Partial<Record<EntityType, number>> = {};

    for (const listing of listings) {
        if ((!isScoped || !sharedTypes.includes(listing.entity_type)) && includes(listing)) {
            counts[listing.entity_type] = (counts[listing.entity_type] ?? 0) + 1;
        }
    }

    return counts;
}

export interface ProblemKind {
    code: string;
    /** The worst of its problems. */
    severity: Severity;
    problems: Problem[];
    /** The clients that its problems are at, in the order that they came. */
    clients: number[];
}

/** The problems of each kind together, in the order that the first of each came in, because the server ranks them. */
export function kindsOf(problems: Problem[], clientsOfItem: (key: EntityKey) => number[] = () => []): ProblemKind[] {
    const kinds = new Map<string, ProblemKind>();
    const seen = new Map<string, Set<number>>();

    for (const problem of problems) {
        let kind = kinds.get(problem.code);

        if (!kind) {
            kind = { code: problem.code, severity: problem.severity, problems: [], clients: [] };
            kinds.set(problem.code, kind);
            seen.set(problem.code, new Set());
        }

        kind.problems.push(problem);

        if (severityRank[problem.severity] < severityRank[kind.severity]) {
            kind.severity = problem.severity;
        }

        for (const client of clientsOfItem(problem.entity)) {
            if (!seen.get(problem.code)!.has(client)) {
                seen.get(problem.code)!.add(client);
                kind.clients.push(client);
            }
        }
    }

    return [...kinds.values()];
}

export interface Tally {
    items: number;
    errors: number;
    warnings: number;
}

const emptyTally = (): Tally => ({ items: 0, errors: 0, warnings: 0 });

const add = (tally: Pick<Tally, 'errors' | 'warnings'>, severity: Severity) => {
    if (severity === 'error') {
        tally.errors++;
    } else if (severity === 'warning') {
        tally.warnings++;
    }
};

/** The sections that a client map or a scope has columns or tiles for. The clients themselves are the rows. */
const mappedSections = sectionKeys.filter((key) => key !== 'clients');

/** What a client has in one section, with the first kind of it that it has, for a link to that list. */
export interface Cell extends Tally {
    first: EntityType;
}

export interface ClientRow {
    client: Listing;
    cells: Partial<Record<SectionKey, Cell>>;
    errors: number;
    warnings: number;
    /** What runs out first within a year. */
    ending: Ending | null;
}

/** Every client with what it has and what is wrong in each section, the ones with the most errors first. */
export function clientMap(listings: Listing[], urgent: Problem[], endings: Ending[]) {
    const clientsOfItem = clientsOf(listings);
    const rows = new Map<number, ClientRow>();
    const cellOf = (client: number, type: EntityType) => {
        const row = rows.get(client)!;
        const section = sectionOf[type];
        const cell = (row.cells[section] ??= { ...emptyTally(), first: type });
        const order: readonly EntityType[] = sections[section].types;

        if (order.indexOf(type) < order.indexOf(cell.first)) {
            cell.first = type;
        }

        return cell;
    };

    for (const listing of listings) {
        if (listing.entity_type === 'client') {
            rows.set(listing.id, { client: listing, cells: {}, errors: 0, warnings: 0, ending: null });
        }
    }

    for (const listing of listings) {
        if (sectionOf[listing.entity_type] !== 'clients') {
            clientsOfItem(listing).forEach((client) => cellOf(client, listing.entity_type).items++);
        }
    }

    for (const problem of urgent) {
        if (sectionOf[problem.entity.entity_type] !== 'clients') {
            for (const client of clientsOfItem(problem.entity)) {
                const row = rows.get(client);

                if (row) {
                    add(cellOf(client, problem.entity.entity_type), problem.severity);
                    add(row, problem.severity);
                }
            }
        }
    }

    for (const ending of endings) {
        for (const client of clientsOfItem({ entity_type: 'subscription', id: ending.id })) {
            const row = rows.get(client);

            if (row && (!row.ending || ending.days_left < row.ending.days_left)) {
                row.ending = ending;
            }
        }
    }

    const sorted = [...rows.values()].sort(
        (a, b) => b.errors - a.errors || b.warnings - a.warnings || a.client.label.localeCompare(b.client.label, 'id'),
    );

    return {
        columns: mappedSections.filter((section) => sorted.some((row) => row.cells[section]?.items)),
        rows: sorted,
    };
}

export interface Recorded {
    section: SectionKey;
    counts: [EntityType, number][];
    tally: Tally;
}

/** What a client or project has in each section, with what is urgent there. */
export function recordedOf(counts: Partial<Record<EntityType, number>>, urgent: Problem[]): Recorded[] {
    return mappedSections.flatMap((section) => {
        const types = sections[section].types.filter((type) => counts[type]);

        if (types.length === 0) {
            return [];
        }

        const tally = emptyTally();
        tally.items = types.reduce((sum, type) => sum + counts[type]!, 0);
        urgent
            .filter((problem) => sectionOf[problem.entity.entity_type] === section)
            .forEach((problem) => add(tally, problem.severity));

        return [{ section, counts: types.map((type): [EntityType, number] => [type, counts[type]!]), tally }];
    });
}

/** What has to be renewed by hand soon stands out, the more the sooner, and the rest stays calm. */
export const toneOf = ({ is_due, days_left }: Ending): 'red' | 'orange' | 'green' =>
    is_due ? (days_left <= 7 ? 'red' : 'orange') : 'green';

/**
 * The calendar months from this one to a year from today, with what runs out in each. What ran out already counts
 * in this one. A year touches 13 calendar months, so twelve would hide what ends in the last weeks.
 */
export function monthsOf(endings: Ending[], now: Date) {
    const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
    const months = Array.from({ length: 13 }, (_, index) => ({
        start: new Date(now.getFullYear(), now.getMonth() + index, 1),
        endings: [] as Ending[],
    }));

    for (const ending of endings) {
        const day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + ending.days_left);
        const index = Math.max(0, (day.getFullYear() - now.getFullYear()) * 12 + day.getMonth() - now.getMonth());

        months[index]?.endings.push(ending);
    }

    return months;
}
